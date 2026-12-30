import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  BookOpen,
  Bot,
  Brain,
  Check,
  CheckCircle2,
  ChevronDown,
  History,
  Maximize2,
  Minimize2,
  Minus,
  PanelLeft,
  Pencil,
  Pin,
  Plus,
  RotateCcw,
  Search,
  Send,
  Settings,
  ShieldAlert,
  Trash2,
  X,
  XCircle,
} from 'lucide-react'
import * as api from '../api/tauri'
import { drawingSyncBus } from '../chart/drawingSyncBus'
import { DEFAULT_SUMI_AGENT_WIDTH, useWorkspaceStore } from '../store/workspaceStore'
import { SUMI_WORKSTATION_VERSION, formatShortcut } from '../utils/platform'
import { sanitizeAgentMarkdownForDisplay } from '../utils/vietnameseDisplaySanitizer'
import { matchesViQuery } from '../utils/vnMarket'
import type {
  AgentActionChipDto,
  AgentChatTurnResponseDto,
  AgentSkillLabSnapshotDto,
  AutonomousDojoSparringReportDto,
  CompanionActionChipDto,
  CompanionChatSessionSummaryDto,
  CompanionRenderedChatItem,
  BottomDockTab,
  ForwardScorecardDashboardDto,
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

function splitGfmTableCells(rawLine: string): string[] {
  let trimmed = rawLine.trim()
  if (trimmed.startsWith('|')) {
    trimmed = trimmed.slice(1)
  }
  if (trimmed.endsWith('|') && !trimmed.endsWith('\\|')) {
    trimmed = trimmed.slice(0, -1)
  }
  const cells: string[] = []
  let current = ''
  for (let i = 0; i < trimmed.length; i++) {
    const ch = trimmed[i]
    if (ch === '\\' && i + 1 < trimmed.length && trimmed[i + 1] === '|') {
      current += '|'
      i++
    } else if (ch === '|') {
      cells.push(current.trim())
      current = ''
    } else {
      current += ch
    }
  }
  cells.push(current.trim())
  return cells
}

function isGfmTableDelimiterRow(rawLine: string): boolean {
  const trimmed = rawLine.trim()
  if (!trimmed.includes('|') || !trimmed.includes('-')) return false
  const cells = splitGfmTableCells(trimmed)
  if (cells.length === 0) return false
  return cells.every((c) => /^:?-{2,}:?$/.test(c))
}

function parseGfmTableAlignments(delimLine: string): Array<'left' | 'center' | 'right'> {
  return splitGfmTableCells(delimLine).map((c) => {
    const left = c.startsWith(':')
    const right = c.endsWith(':')
    if (left && right) return 'center'
    if (right) return 'right'
    return 'left'
  })
}

export const FormattedAgentMarkdown: React.FC<{ text: string; fullscreen?: boolean }> = ({
  text,
  fullscreen = false,
}) => {
  const safeText = sanitizeAgentMarkdownForDisplay(text)
  const lines = safeText.split(/\r?\n/)
  const elements: React.ReactNode[] = []
  let bulletBuffer: string[] = []

  const flushBullets = (idx: number) => {
    if (bulletBuffer.length === 0) return
    elements.push(
      <ul key={`ul_${idx}`} className="list-disc pl-4 my-1 space-y-0.5">
        {bulletBuffer.map((b, bi) => (
          <li key={`li_${idx}_${bi}`} className={fullscreen ? 'leading-relaxed' : 'leading-snug'}>
            {renderInlineMarkdown(b, `li_${idx}_${bi}`)}
          </li>
        ))}
      </ul>,
    )
    bulletBuffer = []
  }

  let i = 0
  while (i < lines.length) {
    const rawLine = lines[i]!
    const trimmed = rawLine.trim()
    if (!trimmed) {
      flushBullets(i)
      i++
      continue
    }

    // GFM Markdown Table (`| Cột 1 | Cột 2 |` + `| :--- | :---: | ---: |`)
    if (
      trimmed.includes('|') &&
      !isGfmTableDelimiterRow(trimmed) &&
      i + 1 < lines.length &&
      isGfmTableDelimiterRow(lines[i + 1]!)
    ) {
      flushBullets(i)
      const tableStartIdx = i
      const headers = splitGfmTableCells(trimmed)
      const aligns = parseGfmTableAlignments(lines[i + 1]!)
      i += 2
      const bodyRows: string[][] = []
      while (i < lines.length) {
        const rowTrim = lines[i]!.trim()
        if (
          !rowTrim ||
          !rowTrim.includes('|') ||
          rowTrim === '---' ||
          rowTrim.startsWith('#') ||
          rowTrim.startsWith('> ')
        ) {
          break
        }
        if (!isGfmTableDelimiterRow(rowTrim)) {
          bodyRows.push(splitGfmTableCells(rowTrim))
        }
        i++
      }
      elements.push(
        <div
          key={`tbl_wrap_${tableStartIdx}`}
          className="overflow-x-auto my-2 tv-scroll rounded"
          style={{ border: '1px solid var(--tv-border)' }}
        >
          <table
            className={`w-full text-left border-collapse tabular-nums ${
              fullscreen ? 'text-[12.5px]' : 'text-[11px]'
            }`}
          >
            <thead>
              <tr
                style={{
                  backgroundColor: 'var(--tv-bg-elevated)',
                  borderBottom: '1px solid var(--tv-border)',
                }}
              >
                {headers.map((hCell, ci) => {
                  const align = aligns[ci] ?? 'left'
                  const alignCls =
                    align === 'right'
                      ? 'text-right'
                      : align === 'center'
                        ? 'text-center'
                        : 'text-left'
                  return (
                    <th
                      key={`th_${tableStartIdx}_${ci}`}
                      scope="col"
                      className={`px-2.5 py-1.5 font-bold whitespace-nowrap ${alignCls}`}
                      style={{ color: 'var(--tv-text-primary)' }}
                    >
                      {renderInlineMarkdown(hCell, `th_${tableStartIdx}_${ci}`)}
                    </th>
                  )
                })}
              </tr>
            </thead>
            <tbody>
              {bodyRows.map((rowCells, ri) => (
                <tr
                  key={`tr_${tableStartIdx}_${ri}`}
                  style={{
                    borderBottom:
                      ri < bodyRows.length - 1
                        ? '1px solid color-mix(in srgb, var(--tv-border) 60%, transparent)'
                        : undefined,
                  }}
                >
                  {headers.map((_, ci) => {
                    const cellText = rowCells[ci] ?? ''
                    const align = aligns[ci] ?? 'left'
                    const alignCls =
                      align === 'right'
                        ? 'text-right'
                        : align === 'center'
                          ? 'text-center'
                          : 'text-left'
                    return (
                      <td
                        key={`td_${tableStartIdx}_${ri}_${ci}`}
                        className={`px-2.5 py-1.5 align-top ${alignCls}`}
                      >
                        {renderInlineMarkdown(cellText, `td_${tableStartIdx}_${ri}_${ci}`)}
                      </td>
                    )
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      )
      continue
    }

    if (isGfmTableDelimiterRow(trimmed)) {
      i++
      continue
    }

    if (trimmed === '---') {
      flushBullets(i)
      elements.push(<hr key={`hr_${i}`} className="my-1.5 border-0 border-t" style={{ borderColor: 'var(--tv-border)' }} />)
      i++
      continue
    }
    if (trimmed.startsWith('#### ')) {
      flushBullets(i)
      elements.push(
        <h5
          key={`h4_${i}`}
          className={`font-bold ${fullscreen ? 'text-[13px]' : 'text-[11px]'} mt-1.5 mb-0.5`}
          style={{ color: 'var(--tv-cyan-text)' }}
        >
          {renderInlineMarkdown(trimmed.slice(5), `h4_${i}`)}
        </h5>,
      )
      i++
      continue
    }
    if (trimmed.startsWith('### ')) {
      flushBullets(i)
      elements.push(
        <h4
          key={`h3_${i}`}
          className={`font-extrabold ${fullscreen ? 'text-[14px]' : 'text-[11.5px]'} mt-1.5 mb-0.5`}
        >
          {renderInlineMarkdown(trimmed.slice(4), `h3_${i}`)}
        </h4>,
      )
      i++
      continue
    }
    if (trimmed.startsWith('## ') || trimmed.startsWith('# ')) {
      flushBullets(i)
      const content = trimmed.replace(/^#{1,2}\s+/, '')
      elements.push(
        <h3
          key={`h2_${i}`}
          className={`font-extrabold ${fullscreen ? 'text-[15px]' : 'text-[12px]'} mt-1.5 mb-0.5`}
        >
          {renderInlineMarkdown(content, `h2_${i}`)}
        </h3>,
      )
      i++
      continue
    }
    if (trimmed.startsWith('> ')) {
      flushBullets(i)
      elements.push(
        <blockquote
          key={`bq_${i}`}
          className={`pl-3 py-1.5 my-1.5 rounded-r ${fullscreen ? 'text-[12.5px] leading-relaxed' : 'text-[11px] leading-snug'}`}
          style={{
            borderLeft: '2.5px solid var(--tv-warn-text)',
            backgroundColor: 'rgba(251, 192, 45, 0.08)',
          }}
        >
          {renderInlineMarkdown(trimmed.slice(2), `bq_${i}`)}
        </blockquote>,
      )
      i++
      continue
    }
    if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      bulletBuffer.push(trimmed.slice(2))
      i++
      continue
    }
    flushBullets(i)
    elements.push(
      <p key={`p_${i}`} className={`m-0 ${fullscreen ? 'leading-relaxed' : 'leading-snug'}`}>
        {renderInlineMarkdown(trimmed, `p_${i}`)}
      </p>,
    )
    i++
  }
  flushBullets(lines.length)

  return (
    <div
      className={
        fullscreen
          ? 'space-y-1.5 text-[13px] leading-relaxed'
          : 'space-y-1 text-[11px] leading-relaxed'
      }
    >
      {elements}
    </div>
  )
}

export interface ParsedSkillMarkdown {
  frontmatterName: string | null
  description: string | null
  triggers: string[]
  bodyMarkdown: string
}

export function parseSkillMarkdownFrontmatter(rawMd: string): ParsedSkillMarkdown {
  const match = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/.exec(rawMd.trim())
  if (!match) {
    return { frontmatterName: null, description: null, triggers: [], bodyMarkdown: rawMd }
  }
  const yamlBlock = match[1] ?? ''
  const bodyMarkdown = (match[2] ?? '').trim()
  let frontmatterName: string | null = null
  let description: string | null = null
  const triggers: string[] = []
  let inTriggersList = false
  for (const line of yamlBlock.split(/\r?\n/)) {
    const trimmed = line.trim()
    if (!trimmed) continue
    const nameM = /^name:\s*(.+)$/i.exec(trimmed)
    if (nameM) {
      inTriggersList = false
      frontmatterName = nameM[1]!.trim().replace(/^["']|["']$/g, '')
      continue
    }
    const descM = /^description:\s*(.+)$/i.exec(trimmed)
    if (descM) {
      inTriggersList = false
      description = descM[1]!.trim().replace(/^["']|["']$/g, '')
      continue
    }
    const trigInline = /^triggers:\s*\[(.*)\]$/i.exec(trimmed)
    if (trigInline) {
      inTriggersList = false
      for (const part of trigInline[1]!.split(',')) {
        const clean = part.trim().replace(/^["']|["']$/g, '')
        if (clean) triggers.push(clean)
      }
      continue
    }
    if (/^triggers:\s*$/i.test(trimmed)) {
      inTriggersList = true
      continue
    }
    if (inTriggersList) {
      const listItem = /^-\s*(.+)$/.exec(trimmed)
      if (listItem) {
        const clean = listItem[1]!.trim().replace(/^["']|["']$/g, '')
        if (clean && triggers.length < 16) triggers.push(clean)
        continue
      }
      inTriggersList = false
    }
  }
  return {
    frontmatterName,
    description,
    triggers,
    bodyMarkdown: bodyMarkdown || rawMd,
  }
}

export function SumiGlobalQuickAskStrip(): React.ReactElement {
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replay = useWorkspaceStore((s) => s.replay)
  const sumiAgentOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const submitQuickAskToSumiAgent = useWorkspaceStore((s) => s.submitQuickAskToSumiAgent)
  const toggleSumiAgentDrawer = useWorkspaceStore((s) => s.toggleSumiAgentDrawer)
  const toggleSumiAgentFullscreen = useWorkspaceStore((s) => s.toggleSumiAgentFullscreen)

  const [quickAskInput, setQuickAskInput] = useState<string>('')

  const activePane =
    (uiMode !== 'pro' ? panes[0] : panes.find((p) => p.slotId === activeSlotId)) ?? panes[0]
  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )
  const rawTicker = activePane?.ticker ?? 'HOSE:FPT'
  const shortSym = isBlindMasked
    ? (replay?.blindDrill?.aliasCode ?? 'MÃ ẨN')
    : rawTicker.includes(':')
      ? rawTicker.split(':')[1]!
      : rawTicker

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

  return (
    <form
      data-testid="global-sumi-quick-ask-strip"
      onSubmit={handleQuickAskSubmit}
      className="flex items-center gap-1.5 px-2.5 shrink-0"
      style={{
        height: 38,
        backgroundColor: 'var(--tv-bg-elevated)',
        borderTop: '1px solid var(--tv-border)',
      }}
    >
      <Bot className="w-4 h-4 text-[var(--tv-accent-text)] shrink-0" />
      <input
        type="text"
        data-testid="global-sumi-quick-ask-input"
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
            ? `💬 Hỏi nhanh Sumi AI về ${shortSym} (0% lộ đề)...`
            : `💬 Hỏi nhanh Sumi AI về @${shortSym} hoặc Danh mục...`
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
          data-testid="global-sumi-quick-ask-submit"
          aria-label="Gửi câu hỏi nhanh tới Sumi AI"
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
            data-testid="global-sumi-quick-ask-open-btn"
            aria-label="Mở hoặc thu gọn ngăn kéo Sumi AI"
            onClick={toggleSumiAgentDrawer}
            className="h-[28px] px-2 rounded text-[11px] font-semibold border cursor-pointer shrink-0 whitespace-nowrap"
            style={{
              backgroundColor: sumiAgentOpen ? '#2962FF' : 'rgba(41, 98, 255, 0.14)',
              borderColor: 'rgba(41, 98, 255, 0.45)',
              color: sumiAgentOpen ? '#FFFFFF' : 'var(--tv-accent-text)',
            }}
            title={`Mở / Thu gọn Hộp Chat Sumi AI (${formatShortcut('J', { mod: true })} · Esc thu gọn)`}
          >
            {sumiAgentOpen ? 'Thu gọn' : `Mở ${formatShortcut('J', { mod: true })}`}
          </button>
          <button
            type="button"
            data-testid="global-sumi-quick-ask-fullscreen-btn"
            aria-label="Mở Sumi AI Toàn màn hình"
            onClick={toggleSumiAgentFullscreen}
            className="tv-icon-btn !w-[28px] !h-[28px] shrink-0"
            title={`Mở không gian Chat Sumi AI Toàn màn hình 100% (${formatShortcut('J', { mod: true, shift: true })} / ${formatShortcut('C', { alt: true })})`}
          >
            <Maximize2 className="w-3.5 h-3.5" />
          </button>
        </div>
      )}
    </form>
  )
}

export const SumiAgentDrawer: React.FC<{
  embeddedInCompanion?: boolean
  labModeSection?: 'arena' | 'ai_skill_lab'
}> = ({ embeddedInCompanion = false, labModeSection }) => {
  const isEmbedded = embeddedInCompanion || Boolean(labModeSection)
  const drawerOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const open = isEmbedded || drawerOpen
  const width = useWorkspaceStore((s) => s.sumiAgentWidth)
  const sumiAgentViewMode = useWorkspaceStore((s) => s.sumiAgentViewMode)
  const sumiAgentOnboardingOpen = useWorkspaceStore((s) => s.sumiAgentOnboardingOpen)
  const activeSessionKey = useWorkspaceStore((s) => s.activeCompanionSessionKey)
  const companionSessions = useWorkspaceStore((s) => s.companionSessions)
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
  const setSumiAgentViewMode = useWorkspaceStore((s) => s.setSumiAgentViewMode)
  const toggleSumiAgentFullscreen = useWorkspaceStore((s) => s.toggleSumiAgentFullscreen)
  const setSumiAgentOnboardingOpen = useWorkspaceStore((s) => s.setSumiAgentOnboardingOpen)
  const setActiveCompanionSessionKey = useWorkspaceStore((s) => s.setActiveCompanionSessionKey)
  const setCompanionSessions = useWorkspaceStore((s) => s.setCompanionSessions)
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
  const [activeTurnSessionKey, setActiveTurnSessionKey] = useState<string | null>(null)
  const [liveStreamText, setLiveStreamText] = useState<string>('')
  const [liveStreamThought, setLiveStreamThought] = useState<string>('')
  const [liveStreamTools, setLiveStreamTools] = useState<string[]>([])
  const chatBusyRef = useRef<boolean>(false)
  const activeTurnBlindRef = useRef<boolean | null>(null)
  const activeTurnSessionKeyRef = useRef<string | null>(null)
  const sendPromptRef = useRef<((customText?: string) => Promise<void>) | null>(null)
  const [blindMessages, setBlindMessages] = useState<CompanionRenderedChatItem[]>([])
  const messages = isBlindMasked ? blindMessages : companionMessages
  const onboardingPanelRef = useRef<HTMLDivElement | null>(null)
  const messagesEndRef = useRef<HTMLDivElement | null>(null)
  const textareaRef = useRef<HTMLTextAreaElement | null>(null)
  const runtimePopoverWrapRef = useRef<HTMLDivElement | null>(null)
  const [runtimePopoverOpen, setRuntimePopoverOpen] = useState<boolean>(false)
  const runtimePopoverOpenRef = useRef<boolean>(false)
  runtimePopoverOpenRef.current = runtimePopoverOpen
  const historyPopoverWrapRef = useRef<HTMLDivElement | null>(null)
  const [historyPopoverOpen, setHistoryPopoverOpen] = useState<boolean>(false)
  const historyPopoverOpenRef = useRef<boolean>(false)
  historyPopoverOpenRef.current = historyPopoverOpen
  const [sessionSearchQuery, setSessionSearchQuery] = useState<string>('')
  const [renamingSessionKey, setRenamingSessionKey] = useState<string | null>(null)
  const [renameDraftTitle, setRenameDraftTitle] = useState<string>('')
  const [confirmDeleteSessionKey, setConfirmDeleteSessionKey] = useState<string | null>(null)
  const [emptySessionDismissedKey, setEmptySessionDismissedKey] = useState<string | null>(null)
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(false)
  const [draggingDrawerEdge, setDraggingDrawerEdge] = useState<boolean>(false)
  const [userResizedDrawer, setUserResizedDrawer] = useState<boolean>(
    () => width !== DEFAULT_SUMI_AGENT_WIDTH,
  )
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
  const viewingSkillRef = useRef<HTMLDivElement | null>(null)
  const [scorecardHealthDash, setScorecardHealthDash] =
    useState<ForwardScorecardDashboardDto | null>(null)
  const [newSkillSlug, setNewSkillSlug] = useState<string>('learned-sumi-v4-tight-retest')
  const [newSkillPlaybook, setNewSkillPlaybook] = useState<string>('SUMI_V4')
  const [newSkillMd, setNewSkillMd] = useState<string>(
    '---\ndescription: Điều kiện lọc xác suất M3 Retest Flip-Zone Tiết Cung cho Sumi v4 (Advisory-Only)\n---\n# Giả thuyết Nghiên cứu Sumi v4 (Tham chiếu Xác suất)\nQuan sát xác suất phản ứng cầu tại vùng M3 Retest Flip-Zone khi VPA cạn cung (RVol < 0.8x) và cấu trúc phủ nhận kịch bản rõ ràng dưới đáy Flip-Zone (R:R dự kiến >= 1.5).',
  )
  const [skillBusy, setSkillBusy] = useState<boolean>(false)

  const isOfflineNow = Boolean(dataStatus?.offlineMode ?? status?.offlineMode)

  const blindAliasKey = isBlindMasked ? (replay?.blindDrill?.aliasCode ?? 'BLIND') : null

  const refreshSessionsList = useCallback(() => {
    if (isBlindMasked) {
      setCompanionSessions([])
      return
    }
    void api
      .agentListCompanionChatSessions(60)
      .then((list) => {
        if (Array.isArray(list)) {
          setCompanionSessions(list)
        }
      })
      .catch(() => {})
  }, [isBlindMasked, setCompanionSessions])

  useEffect(() => {
    if (blindAliasKey) {
      setBlindMessages([])
      setHistoryPopoverOpen(false)
      setConfirmDeleteSessionKey(null)
      setRenamingSessionKey(null)
    }
  }, [blindAliasKey])

  useEffect(() => {
    if (!open || isBlindMasked) return
    refreshSessionsList()
  }, [open, isBlindMasked, chatHydrationNonce, refreshSessionsList])

  useEffect(() => {
    if (!open || isBlindMasked) return
    let cancelled = false
    const reqEpoch = companionChatHydrationEpoch
    const reqSessionKey = activeSessionKey
    void api
      .agentListCompanionChat(120, reqSessionKey)
      .then((rows) => {
        if (
          cancelled ||
          !rows ||
          reqEpoch !== companionChatHydrationEpoch ||
          useWorkspaceStore.getState().activeCompanionSessionKey !== reqSessionKey
        ) {
          return
        }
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
  }, [open, isBlindMasked, activeSessionKey, uiMode, chatHydrationNonce, setCompanionMessages])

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
        if (
          !isBlindMasked &&
          activeTurnSessionKeyRef.current &&
          ev.sessionKey !== activeTurnSessionKeyRef.current
        ) {
          return
        }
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
      if (runtimePopoverOpenRef.current || historyPopoverOpenRef.current) return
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
    if (!isBlindMasked) {
      void api
        .forwardScorecardGetDashboard('live_eod')
        .then(setScorecardHealthDash)
        .catch(() => {})
    }
  }, [open, effectiveTab, isBlindMasked, chatHydrationNonce])

  useEffect(() => {
    if (!viewingSkill || typeof window === 'undefined') return
    window.requestAnimationFrame(() => {
      viewingSkillRef.current?.scrollIntoView({ behavior: 'smooth', block: 'nearest' })
    })
  }, [viewingSkill])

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
    if (!historyPopoverOpen) return
    const onPointerDown = (e: PointerEvent) => {
      if (
        historyPopoverWrapRef.current &&
        !historyPopoverWrapRef.current.contains(e.target as Node)
      ) {
        setHistoryPopoverOpen(false)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        e.stopImmediatePropagation()
        setHistoryPopoverOpen(false)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [historyPopoverOpen])

  const displaySessions = useMemo<CompanionChatSessionSummaryDto[]>(() => {
    if (isBlindMasked) return []
    const base = [...companionSessions]
    if (!base.some((s) => s.sessionKey === activeSessionKey)) {
      base.unshift({
        sessionKey: activeSessionKey,
        title:
          activeSessionKey === 'copilot:daily_companion'
            ? 'Phiên đồng hành chính'
            : 'Cuộc trò chuyện mới',
        lastSymbolContext: null,
        lastTradingDate: null,
        previewSnippet: '',
        messageCount: companionMessages.length,
        pinned: false,
        createdAtMs: 0,
        updatedAtMs: 0,
      })
    }
    const q = sessionSearchQuery.trim()
    if (!q) return base
    return base.filter((s) =>
      matchesViQuery(q, s.title, s.previewSnippet, s.lastSymbolContext ?? ''),
    )
  }, [isBlindMasked, companionSessions, activeSessionKey, companionMessages.length, sessionSearchQuery])

  const activeSessionSummary = useMemo(
    () =>
      companionSessions.find((s) => s.sessionKey === activeSessionKey) ?? {
        sessionKey: activeSessionKey,
        title:
          activeSessionKey === 'copilot:daily_companion'
            ? 'Phiên đồng hành chính'
            : 'Cuộc trò chuyện mới',
        lastSymbolContext: null,
        lastTradingDate: null,
        previewSnippet: '',
        messageCount: companionMessages.length,
        pinned: false,
        createdAtMs: 0,
        updatedAtMs: 0,
      },
    [companionSessions, activeSessionKey, companionMessages.length],
  )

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

  useEffect(() => {
    if (!open || !sumiAgentOnboardingOpen) return
    setEmptySessionDismissedKey(null)
    if (typeof window !== 'undefined') {
      window.requestAnimationFrame(() => {
        onboardingPanelRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' })
      })
    }
  }, [open, sumiAgentOnboardingOpen])

  if (!open) return null

  const selectSession = (targetSessionKey: string) => {
    if (isBlindMasked || chatBusy) return
    setHistoryPopoverOpen(false)
    setConfirmDeleteSessionKey(null)
    setRenamingSessionKey(null)
    setEmptySessionDismissedKey(null)
    if (targetSessionKey === activeSessionKey) {
      if (typeof window !== 'undefined') {
        window.requestAnimationFrame(() => textareaRef.current?.focus())
      }
      return
    }
    bumpCompanionChatHydrationEpoch()
    setCompanionMessages([])
    setActiveCompanionSessionKey(targetSessionKey)
  }

  const handleCreateNewSession = async () => {
    if (isBlindMasked || chatBusy) return
    try {
      bumpCompanionChatHydrationEpoch()
      const created = await api.agentCreateCompanionChatSession(null)
      useWorkspaceStore.getState().scheduleCloudAutoPush()
      setCompanionMessages([])
      setEmptySessionDismissedKey(null)
      setActiveCompanionSessionKey(created.sessionKey)
      setCompanionSessions([
        created,
        ...companionSessions.filter((s) => s.sessionKey !== created.sessionKey),
      ])
      setHistoryPopoverOpen(false)
      setConfirmDeleteSessionKey(null)
      setRenamingSessionKey(null)
      setSumiAgentOnboardingOpen(true)
      if (typeof window !== 'undefined') {
        window.requestAnimationFrame(() => textareaRef.current?.focus())
      }
    } catch (err) {
      pushToast('error', `Không thể tạo phiên mới: ${String(err)}`)
    }
  }

  const handleCommitRenameSession = async (sessionKey: string) => {
    const clean = renameDraftTitle.trim()
    if (!clean) {
      setRenamingSessionKey(null)
      return
    }
    try {
      const updated = await api.agentRenameCompanionChatSession(sessionKey, clean)
      useWorkspaceStore.getState().scheduleCloudAutoPush()
      setCompanionSessions(
        companionSessions.some((s) => s.sessionKey === sessionKey)
          ? companionSessions.map((s) => (s.sessionKey === sessionKey ? updated : s))
          : [updated, ...companionSessions],
      )
      setRenamingSessionKey(null)
    } catch (err) {
      pushToast('error', `Không thể đổi tên phiên: ${String(err)}`)
    }
  }

  const handleDeleteSession = async (sessionKey: string) => {
    if (isBlindMasked || chatBusy) return
    try {
      bumpCompanionChatHydrationEpoch()
      await api.agentClearCompanionChat(sessionKey)
      useWorkspaceStore.getState().scheduleCloudAutoPush()
      const freshList = await api
        .agentListCompanionChatSessions(60)
        .catch(() => companionSessions.filter((s) => s.sessionKey !== sessionKey))
      setCompanionSessions(freshList)
      setConfirmDeleteSessionKey(null)
      if (sessionKey === activeSessionKey) {
        const nextKey = freshList[0]?.sessionKey ?? 'copilot:daily_companion'
        setCompanionMessages([])
        setActiveCompanionSessionKey(nextKey)
      }
    } catch (err) {
      pushToast('error', `Không thể xóa phiên: ${String(err)}`)
    }
  }

  const sendPrompt = async (
    customText?: string,
    opts?: { forceDeterministicGuide?: boolean },
  ) => {
    const q = (customText ?? promptInput).trim()
    if (!q || chatBusy) return
    if (!customText) setPromptInput('')
    setSumiAgentOnboardingOpen(false)

    const sendInBlind = isBlindMasked
    const turnSessionKey = sendInBlind ? null : activeSessionKey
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
    activeTurnSessionKeyRef.current = turnSessionKey
    setActiveTurnBlind(sendInBlind)
    setActiveTurnSessionKey(turnSessionKey)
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
        preferLiveAcp: opts?.forceDeterministicGuide ? false : preferLiveAcp,
        sessionKey: turnSessionKey,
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
      if (sendInBlind || useWorkspaceStore.getState().activeCompanionSessionKey === turnSessionKey) {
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
      }
      if (!sendInBlind) {
        refreshSessionsList()
        useWorkspaceStore.getState().scheduleCloudAutoPush()
      }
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
      setActiveTurnSessionKey(null)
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
        if (!isEmbedded && sumiAgentViewMode === 'fullscreen') {
          setSumiAgentViewMode('drawer')
        }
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
        openLabTool('wfo')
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
        `Đã vẽ các lệnh mô phỏng của Sumi Agent (Lam) lên biểu đồ ${activePane.ticker} — bạn chưa có lịch sử khớp lệnh hoặc lệnh tập trên mã này.`,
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
  const isFullscreen = !isEmbedded && sumiAgentViewMode === 'fullscreen'
  const showOnboardingPanel =
    !isBlindMasked &&
    (sumiAgentOnboardingOpen ||
      (messages.length === 0 && emptySessionDismissedKey !== activeSessionKey))
  const maxDrawerW =
    typeof window !== 'undefined' && window.innerWidth > 0
      ? Math.max(300, Math.min(760, Math.round(window.innerWidth * 0.6)))
      : 760

  const onboardingGuideCards = [
    {
      testId: 'sumi-ai-guide-card-routine',
      label: '🧭 Hướng dẫn quy trình 15 phút mỗi ngày ở mục Hôm Nay',
    },
    {
      testId: 'sumi-ai-guide-card-screener',
      label: '📈 Cách lọc cổ phiếu chuẩn QMV, đọc RRG & phóng full bảng Phân Tích',
    },
    {
      testId: 'sumi-ai-guide-card-plan',
      label: '📌 Cách ghim Kế hoạch lên Biểu đồ & dùng Lập Lệnh kiểm tra lỗi cũ',
    },
    {
      testId: 'sumi-ai-guide-card-dojo',
      label: '🧪 Cách luyện tập mù Dojo, xem lại 141 Chiến dịch & Sao lưu dữ liệu',
    },
  ] as const

  const tacticalCards = [
    {
      testId: 'sumi-ai-tactical-card-plan',
      label: '📋 Kế hoạch hành động hôm nay của tôi là gì? (Trần Hộp số vốn)',
    },
    {
      testId: 'sumi-ai-tactical-card-portfolio',
      label: '💼 Thứ tự ưu tiên xử lý các mã đang cầm trong Danh mục',
    },
    {
      testId: 'sumi-ai-tactical-card-guard',
      label: `🔍 Kiểm tra mã ${displayTicker} xem có phạm lỗi lịch sử M01..M10 nếu mua/giữ không`,
    },
  ] as const

  const renderSessionListEntries = () => {
    if (isBlindMasked) {
      return (
        <div
          data-testid="sumi-ai-blind-session-guard"
          className="p-2.5 rounded text-[11px] leading-relaxed"
          style={{
            backgroundColor: 'rgba(251, 192, 45, 0.12)',
            border: '1px solid rgba(180, 83, 9, 0.45)',
            color: 'var(--tv-warn-text)',
          }}
        >
          🔒 <strong>Đang thi mù Dojo</strong> — Lịch sử các phiên trò chuyện chính đang được
          ẩn bảo mật 100% để chống lộ đề.
        </div>
      )
    }
    if (displaySessions.length === 0) {
      return (
        <div className="text-[11px] py-3 text-center" style={{ color: 'var(--tv-text-secondary)' }}>
          Không tìm thấy phiên hội thoại khớp từ khóa.
        </div>
      )
    }
    return displaySessions.map((sess) => {
      const isActive = sess.sessionKey === activeSessionKey
      const isRenaming = renamingSessionKey === sess.sessionKey
      const isConfirmingDelete = confirmDeleteSessionKey === sess.sessionKey
      const shortSym = sess.lastSymbolContext
        ? sess.lastSymbolContext.includes(':')
          ? sess.lastSymbolContext.split(':')[1]
          : sess.lastSymbolContext
        : null
      return (
        <div
          key={sess.sessionKey}
          data-testid={`sumi-ai-session-item-${sess.sessionKey}`}
          className="rounded p-1.5 space-y-1"
          style={{
            backgroundColor: isActive ? 'var(--tv-accent-soft)' : 'transparent',
            border: `1px solid ${isActive ? 'var(--tv-accent)' : 'var(--tv-border)'}`,
          }}
        >
          {isRenaming ? (
            <form
              className="flex items-center gap-1"
              onSubmit={(e) => {
                e.preventDefault()
                void handleCommitRenameSession(sess.sessionKey)
              }}
            >
              <input
                type="text"
                data-testid={`sumi-ai-rename-input-${sess.sessionKey}`}
                aria-label="Tên phiên hội thoại"
                autoFocus
                value={renameDraftTitle}
                onChange={(e) => setRenameDraftTitle(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.preventDefault()
                    e.stopPropagation()
                    setRenamingSessionKey(null)
                  }
                }}
                className="flex-1 min-w-0 px-1.5 py-0.5 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-accent)',
                }}
              />
              <button
                type="submit"
                aria-label="Lưu tên phiên"
                className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px]"
                title="Lưu tên mới"
              >
                <Check className="w-3 h-3" style={{ color: 'var(--tv-up-text)' }} />
              </button>
              <button
                type="button"
                aria-label="Hủy đổi tên"
                onClick={() => setRenamingSessionKey(null)}
                className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px]"
                title="Hủy"
              >
                <X className="w-3 h-3" />
              </button>
            </form>
          ) : (
            <div className="flex items-start justify-between gap-1">
              <button
                type="button"
                disabled={chatBusy}
                onClick={() => selectSession(sess.sessionKey)}
                title={sess.previewSnippet ? `${sess.title}\n${sess.previewSnippet}` : sess.title}
                className="flex-1 min-w-0 text-left bg-transparent border-0 p-0 cursor-pointer disabled:opacity-60 space-y-0.5"
                style={{ color: 'var(--tv-text-primary)' }}
              >
                <div className="text-[11.5px] font-semibold leading-snug truncate">
                  {sess.title}
                </div>
                <div
                  className="flex items-center gap-1 text-[11px] flex-wrap"
                  style={{ color: 'var(--tv-text-secondary)' }}
                >
                  {shortSym && (
                    <span
                      className="px-1 rounded font-semibold"
                      style={{
                        backgroundColor: 'rgba(41, 98, 255, 0.14)',
                        color: 'var(--tv-accent-text)',
                      }}
                    >
                      @{shortSym}
                    </span>
                  )}
                  <span>{sess.messageCount} tin</span>
                  {sess.lastTradingDate && <span>· {sess.lastTradingDate}</span>}
                </div>
              </button>
              <div className="flex items-center gap-0.5 shrink-0">
                <button
                  type="button"
                  data-testid={`sumi-ai-rename-btn-${sess.sessionKey}`}
                  aria-label={`Đổi tên phiên ${sess.title}`}
                  title="Đổi tên phiên"
                  disabled={chatBusy}
                  onClick={() => {
                    setConfirmDeleteSessionKey(null)
                    setRenamingSessionKey(sess.sessionKey)
                    setRenameDraftTitle(sess.title)
                  }}
                  className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px] disabled:opacity-50"
                >
                  <Pencil className="w-3 h-3" />
                </button>
                <button
                  type="button"
                  data-testid={`sumi-ai-delete-btn-${sess.sessionKey}`}
                  aria-label={`Xóa phiên ${sess.title}`}
                  title="Xóa phiên này (có xác nhận an toàn)"
                  disabled={chatBusy}
                  onClick={() => {
                    setRenamingSessionKey(null)
                    setConfirmDeleteSessionKey(isConfirmingDelete ? null : sess.sessionKey)
                  }}
                  className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px] disabled:opacity-50"
                >
                  <Trash2 className="w-3 h-3" />
                </button>
              </div>
            </div>
          )}

          {isConfirmingDelete && (
            <div
              data-testid={`sumi-ai-confirm-delete-${sess.sessionKey}`}
              className="flex items-center justify-between gap-1 pt-1 border-t text-[11px]"
              style={{ borderColor: 'var(--tv-border)' }}
            >
              <span style={{ color: 'var(--tv-down-text)' }}>Xóa phiên này?</span>
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  data-testid={`sumi-ai-confirm-delete-yes-${sess.sessionKey}`}
                  onClick={() => void handleDeleteSession(sess.sessionKey)}
                  className="min-h-[26px] px-2 py-0.5 rounded font-semibold bg-[#C81E1E] hover:bg-[#B91C1C] text-white border-0 cursor-pointer"
                >
                  Xóa
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmDeleteSessionKey(null)}
                  className="min-h-[26px] px-2 py-0.5 rounded border bg-transparent cursor-pointer"
                  style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                >
                  Hủy
                </button>
              </div>
            </div>
          )}
        </div>
      )
    })
  }

  const useCustomDrawerWidth =
    !isEmbedded && (userResizedDrawer || width !== DEFAULT_SUMI_AGENT_WIDTH)
  const shortDisplaySym = isBlindMasked
    ? displayTicker
    : displayTicker.includes(':')
      ? displayTicker.split(':')[1]!
      : displayTicker
  const headerTitleVi =
    labModeSection === 'arena'
      ? 'So Găng Bạn vs. Sumi AI'
      : labModeSection === 'ai_skill_lab'
        ? 'Phòng Lab Huấn Luyện Sumi AI'
        : isBlindMasked
          ? `Phòng Tập Mù Dojo (${displayTicker})`
          : isFullscreen
            ? activeSessionSummary.title
            : 'Sumi AI'

  return (
    <aside
      data-testid="sumi-agent-workspace"
      data-view-mode={isFullscreen ? 'fullscreen' : 'drawer'}
      aria-label={
        labModeSection === 'arena'
          ? 'Đối chiếu Thực chiến vs Máy (So Găng)'
          : labModeSection === 'ai_skill_lab'
            ? 'Phòng Lab Huấn luyện AI (Tự Dojo & Skills WFO)'
            : isFullscreen
              ? 'Không gian Trợ lý Hội thoại Sumi AI Toàn màn hình'
              : 'Trợ lý Hội thoại Sumi AI'
      }
      className={
        isFullscreen
          ? 'absolute inset-0 z-40 flex flex-row w-full h-full overflow-hidden select-text'
          : `relative flex flex-col h-full shrink-0 overflow-hidden select-text ${
              isEmbedded ? 'w-full' : useCustomDrawerWidth ? '' : 'w-[340px] xl:w-[372px] shrink-0'
            }`
      }
      style={
        isFullscreen
          ? {
              width: '100%',
              backgroundColor: 'var(--tv-bg-chart)',
            }
          : {
              width: isEmbedded ? '100%' : useCustomDrawerWidth ? `${width}px` : undefined,
              maxWidth: !isEmbedded ? 'min(760px, 60vw)' : undefined,
              backgroundColor: 'var(--tv-bg-panel)',
              borderLeft: isEmbedded ? 'none' : '1px solid var(--tv-border)',
            }
      }
    >
      {/* Left Resize Edge ONLY in Side Drawer Mode (`300px .. min(760px, 60vw)`) */}
      {!isEmbedded && !isFullscreen && (
        <div
          data-testid="sumi-agent-resize-handle"
          role="separator"
          tabIndex={0}
          aria-orientation="vertical"
          aria-label="Kéo thay đổi độ rộng Sumi Agent (Nhấp đúp để khôi phục mặc định)"
          aria-valuemin={300}
          aria-valuemax={maxDrawerW}
          aria-valuenow={width}
          title="Kéo thay đổi độ rộng Sumi Agent · Nhấp đúp khôi phục mặc định"
          data-dragging={draggingDrawerEdge}
          className="absolute left-0 top-0 bottom-0 w-1.5 z-30 cursor-col-resize hover:bg-[var(--tv-accent)] data-[dragging=true]:bg-[var(--tv-accent)] transition-colors"
          onDoubleClick={() => {
            setSumiAgentWidth(DEFAULT_SUMI_AGENT_WIDTH)
            setUserResizedDrawer(false)
          }}
          onPointerDown={(e) => {
            e.preventDefault()
            try {
              e.currentTarget.setPointerCapture(e.pointerId)
            } catch {
              // ignore synthetic pointer events
            }
            const currentBoxW =
              e.currentTarget.parentElement?.getBoundingClientRect().width || width
            drawerDragRef.current = { startX: e.clientX, startWidth: Math.round(currentBoxW) }
            setUserResizedDrawer(true)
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
              setUserResizedDrawer(true)
              setSumiAgentWidth(width + 24)
            } else if (e.key === 'ArrowRight') {
              e.preventDefault()
              setUserResizedDrawer(true)
              setSumiAgentWidth(width - 24)
            } else if (e.key === 'Home') {
              e.preventDefault()
              setUserResizedDrawer(true)
              setSumiAgentWidth(300)
            } else if (e.key === 'End') {
              e.preventDefault()
              setUserResizedDrawer(true)
              setSumiAgentWidth(maxDrawerW)
            }
          }}
        />
      )}

      {/* 248px Left Session History & Onboarding Guide Sidebar (Full-Screen 100% Mode) */}
      {isFullscreen && !sidebarCollapsed && (
        <div
          data-testid="sumi-ai-session-sidebar"
          className="flex flex-col h-full shrink-0 overflow-hidden"
          style={{
            width: 248,
            backgroundColor: 'var(--tv-bg-panel)',
            borderRight: '1px solid var(--tv-border)',
          }}
        >
          <div className="p-2.5 space-y-2 shrink-0" style={{ borderBottom: '1px solid var(--tv-border)' }}>
            <button
              type="button"
              data-testid="sumi-ai-new-session-btn"
              disabled={isBlindMasked || chatBusy}
              onClick={() => void handleCreateNewSession()}
              className="w-full py-1.5 px-2.5 rounded text-[11.5px] font-bold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer inline-flex items-center justify-center gap-1.5 disabled:opacity-50"
              title={
                isBlindMasked
                  ? 'Đang thi mù Blind Dojo — hãy Lật mở đề trước khi tạo phiên mới'
                  : 'Tạo cuộc trò chuyện mới mà vẫn giữ nguyên toàn bộ các phiên cũ'
              }
            >
              <Plus className="w-3.5 h-3.5" />
              <span>Cuộc trò chuyện mới</span>
            </button>

            {!isBlindMasked && (
              <div className="relative flex items-center">
                <Search className="w-3.5 h-3.5 absolute left-2 top-1/2 -translate-y-1/2 opacity-60 pointer-events-none" />
                <input
                  type="text"
                  data-testid="sumi-ai-session-search"
                  aria-label="Tìm kiếm phiên hội thoại cũ"
                  value={sessionSearchQuery}
                  onChange={(e) => setSessionSearchQuery(e.target.value)}
                  placeholder="Tìm phiên hội thoại cũ..."
                  className="w-full pl-7 pr-6 py-1 rounded text-[11px]"
                  style={{
                    backgroundColor: 'var(--tv-bg-input)',
                    color: 'var(--tv-text-primary)',
                    border: '1px solid var(--tv-border)',
                  }}
                />
                {sessionSearchQuery && (
                  <button
                    type="button"
                    aria-label="Xóa từ khóa tìm phiên"
                    onClick={() => setSessionSearchQuery('')}
                    className="absolute right-0.5 top-1/2 -translate-y-1/2 w-[24px] h-[24px] flex items-center justify-center bg-transparent border-0 cursor-pointer"
                    style={{ color: 'var(--tv-text-secondary)' }}
                  >
                    <X className="w-3 h-3" />
                  </button>
                )}
              </div>
            )}
          </div>

          <div className="px-2.5 pt-2 pb-1 text-[11px] font-bold uppercase tracking-wide shrink-0" style={{ color: 'var(--tv-text-secondary)' }}>
            🕘 Lịch sử Session {!isBlindMasked ? `(${displaySessions.length})` : ''}
          </div>
          <div className="flex-1 min-h-0 overflow-y-auto tv-scroll px-2.5 pb-2 space-y-1.5">
            {renderSessionListEntries()}
          </div>

          {/* Pinned Bottom Guide & Onboarding Shortcuts */}
          <div
            className="p-2.5 space-y-1.5 shrink-0 text-[11px]"
            style={{
              backgroundColor: 'var(--tv-bg-elevated)',
              borderTop: '1px solid var(--tv-border)',
            }}
          >
            <div className="font-bold flex items-center gap-1" style={{ color: 'var(--tv-text-primary)' }}>
              <span>📖 Cẩm Nang &amp; Hướng Dẫn Sumi</span>
            </div>
            <button
              type="button"
              disabled={chatBusy || isBlindMasked}
              onClick={() => {
                setSumiAgentOnboardingOpen(true)
                setEmptySessionDismissedKey(null)
              }}
              className="w-full text-left px-2 py-1 rounded border cursor-pointer text-[11px] font-semibold disabled:opacity-50"
              style={{
                backgroundColor: 'var(--tv-bg-panel)',
                borderColor: 'var(--tv-border)',
                color: 'var(--tv-accent-text)',
              }}
            >
              🧭 Mở 7 Thẻ Hướng Dẫn &amp; Thực Hành
            </button>
            <button
              type="button"
              onClick={() => setHelpGuideModalOpen(true, 'guide_01')}
              className="w-full text-left px-2 py-1 rounded border cursor-pointer text-[11px] font-semibold"
              style={{
                backgroundColor: 'var(--tv-bg-panel)',
                borderColor: 'var(--tv-border)',
                color: 'var(--tv-text-primary)',
              }}
            >
              📚 Đọc Sách Cẩm Nang 5 Tập (F1)
            </button>
          </div>
        </div>
      )}

      {/* Main Conversational Column */}
      <div className="flex flex-col flex-1 min-w-0 h-full overflow-hidden">
        {/* Compact Top Bar (`36px` in Full-Screen, `32px` in Drawer) */}
        <div
          data-testid="sumi-agent-topbar"
          className="relative flex items-center justify-between gap-1 px-2.5 shrink-0"
          style={{
            height: isFullscreen ? 38 : 32,
            backgroundColor: 'var(--tv-bg-panel)',
            borderBottom: '1px solid var(--tv-border)',
          }}
        >
          <div className="flex items-center gap-1 min-w-0 flex-1 overflow-hidden">
            {isFullscreen && (
              <button
                type="button"
                aria-label={sidebarCollapsed ? 'Hiện cột lịch sử phiên' : 'Ẩn cột lịch sử phiên'}
                title={sidebarCollapsed ? 'Hiện cột trái Lịch sử Session' : 'Thu gọn cột trái Lịch sử Session'}
                onClick={() => setSidebarCollapsed((v) => !v)}
                className="tv-icon-btn !w-[24px] !h-[24px] shrink-0"
                data-active={!sidebarCollapsed}
              >
                <PanelLeft className="w-3.5 h-3.5" />
              </button>
            )}
            <Bot className="w-3.5 h-3.5 text-[var(--tv-accent-text)] shrink-0" />
            <span
              className={`text-[11.5px] font-bold ${
                isFullscreen || isBlindMasked ? 'truncate max-w-[220px]' : 'shrink-0 whitespace-nowrap'
              }`}
              title={
                !isBlindMasked && !isFullscreen && !labModeSection
                  ? `Sumi AI ${SUMI_WORKSTATION_VERSION}`
                  : headerTitleVi
              }
            >
              {headerTitleVi}
            </span>

            {/* Quick Session History Popover & `+ Mới` right on Side-Drawer Topbar */}
            {!labModeSection && !isBlindMasked && (
              <>
                {!isFullscreen && (
                  <div ref={historyPopoverWrapRef} className="relative shrink-0">
                    <button
                      type="button"
                      data-testid="sumi-ai-history-popover-btn"
                      aria-expanded={historyPopoverOpen}
                      aria-label="Lịch sử phiên hội thoại"
                      title="Xem lại & chuyển nhanh giữa các phiên hội thoại cũ"
                      onClick={() => setHistoryPopoverOpen((v) => !v)}
                      className="min-h-[24px] min-w-[24px] inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
                      style={{
                        backgroundColor: historyPopoverOpen ? 'var(--tv-accent-soft)' : 'transparent',
                        borderColor: historyPopoverOpen ? 'var(--tv-accent)' : 'var(--tv-border)',
                        color: historyPopoverOpen ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                      }}
                    >
                      <History className="w-3 h-3 shrink-0" />
                      <span>
                        {!isEmbedded && width < 350
                          ? `(${Math.max(1, companionSessions.length)})`
                          : `Lịch sử (${Math.max(1, companionSessions.length)})`}
                      </span>
                      <ChevronDown className="w-3 h-3 shrink-0 opacity-70" />
                    </button>

                    {historyPopoverOpen && (
                      <div
                        data-testid="sumi-ai-history-popover"
                        className="absolute left-0 top-[30px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2 text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-elevated)',
                          border: '1px solid var(--tv-border)',
                          color: 'var(--tv-text-primary)',
                        }}
                      >
                        <div className="flex items-center justify-between gap-1.5">
                          <span className="font-bold">🕘 Lịch Sử Phiên Hội Thoại</span>
                          <button
                            type="button"
                            disabled={chatBusy}
                            onClick={() => void handleCreateNewSession()}
                            className="min-h-[24px] min-w-[24px] px-2 py-0.5 rounded text-[11px] font-bold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1 disabled:opacity-50"
                          >
                            <Plus className="w-3 h-3" />
                            <span>Phiên mới</span>
                          </button>
                        </div>
                        <input
                          type="text"
                          aria-label="Tìm phiên hội thoại cũ"
                          value={sessionSearchQuery}
                          onChange={(e) => setSessionSearchQuery(e.target.value)}
                          placeholder="Tìm không dấu phiên cũ..."
                          className="w-full px-2 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                        <div className="max-h-60 overflow-y-auto tv-scroll space-y-1.5">
                          {renderSessionListEntries()}
                        </div>
                      </div>
                    )}
                  </div>
                )}

                <button
                  type="button"
                  data-testid="sumi-ai-topbar-new-btn"
                  aria-label="Tạo cuộc trò chuyện mới"
                  disabled={chatBusy}
                  onClick={() => void handleCreateNewSession()}
                  className="min-h-[24px] min-w-[24px] inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0 whitespace-nowrap disabled:opacity-50"
                  style={{
                    backgroundColor: 'rgba(41, 98, 255, 0.14)',
                    borderColor: 'rgba(41, 98, 255, 0.45)',
                    color: 'var(--tv-accent-text)',
                  }}
                  title="Tạo cuộc trò chuyện mới (giữ nguyên toàn bộ phiên cũ)"
                >
                  <Plus className="w-3 h-3 shrink-0" />
                  {(isFullscreen || isEmbedded || width >= 350) && <span>Mới</span>}
                </button>
              </>
            )}

            {(isBlindMasked || isFullscreen || isEmbedded || width >= 440) && (
              <span
                className="px-1.5 py-0 rounded text-[11px] font-semibold min-w-0 truncate"
                style={{
                  backgroundColor: isBlindMasked ? 'rgba(251, 192, 45, 0.18)' : 'rgba(41, 98, 255, 0.15)',
                  color: isBlindMasked ? 'var(--tv-warn-text)' : 'var(--tv-accent-text)',
                }}
                title={isBlindMasked ? `🔒 ${displayTicker}` : `@${displayTicker} · ${activePane.interval}`}
              >
                {isBlindMasked ? `🔒 ${displayTicker}` : `@${shortDisplaySym}·${activePane.interval}`}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1 shrink-0">
            {/* Interactive Sumi Onboarding & Guide Toggle (`[📖 Hướng dẫn]`) */}
            {effectiveTab === 'copilot' && !isBlindMasked && (
              <button
                type="button"
                data-testid="sumi-ai-onboarding-btn"
                aria-pressed={showOnboardingPanel}
                aria-label="Hướng dẫn sử dụng Sumi"
                title="Mở / Ẩn bảng Hướng dẫn tương tác sử dụng Sumi (7 Thẻ Hướng Dẫn & Thực Hành 1 chạm)"
                onClick={() => {
                  if (showOnboardingPanel) {
                    setSumiAgentOnboardingOpen(false)
                    if (messages.length === 0) {
                      setEmptySessionDismissedKey(activeSessionKey)
                    }
                  } else {
                    setEmptySessionDismissedKey(null)
                    setSumiAgentOnboardingOpen(true)
                  }
                }}
                className={
                  isFullscreen
                    ? 'inline-flex items-center gap-1 min-h-[26px] px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer bg-transparent shrink-0 whitespace-nowrap'
                    : 'tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px] border shrink-0'
                }
                style={{
                  borderColor: showOnboardingPanel ? '#089981' : 'var(--tv-border)',
                  color: showOnboardingPanel ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
                }}
              >
                <BookOpen className="w-3.5 h-3.5 shrink-0" />
                {isFullscreen && <span>Hướng dẫn</span>}
              </button>
            )}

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
                className="inline-flex items-center gap-1 min-h-[26px] px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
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
                  className="absolute right-0 top-[30px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2 text-[11px]"
                  style={{
                    backgroundColor: 'var(--tv-bg-elevated)',
                    border: '1px solid var(--tv-border)',
                    color: 'var(--tv-text-primary)',
                  }}
                >
                  <div className="flex items-center justify-between font-bold text-[11px]">
                    <span>Động Cơ &amp; Mô Hình Sumi Agent</span>
                    <span
                      className="px-1.5 py-0.5 rounded text-[11px]"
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
                      <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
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
                      <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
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
                    <span>Ưu tiên kết nối Live Antigravity ACP</span>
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

            {/* 100% Full-Screen AI Workspace Toggle (`⌘⇧J / Alt+C`) */}
            {!labModeSection && (
              <button
                type="button"
                data-testid="sumi-agent-fullscreen-toggle"
                aria-pressed={isFullscreen}
                aria-label={isFullscreen ? 'Thu về ngăn kéo cạnh' : 'Mở Toàn màn hình Sumi AI (100%)'}
                title={
                  isFullscreen
                    ? `Thu về Ngăn kéo cạnh (${formatShortcut('J', { mod: true, shift: true })} / ${formatShortcut('C', { alt: true })})`
                    : `Mở Không gian Chat Sumi AI Toàn màn hình 100% kèm cột Lịch sử Session (${formatShortcut('J', { mod: true, shift: true })} / ${formatShortcut('C', { alt: true })})`
                }
                onClick={() =>
                  embeddedInCompanion ? toggleCompanionFocusAi() : toggleSumiAgentFullscreen()
                }
                className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px]"
                data-active={isFullscreen}
              >
                {isFullscreen ? (
                  <Minimize2 className="w-3.5 h-3.5" />
                ) : (
                  <Maximize2 className="w-3.5 h-3.5" />
                )}
              </button>
            )}

            {!isEmbedded && (
              <button
                type="button"
                data-testid="sumi-agent-collapse-btn"
                aria-label="Thu gọn hộp chat Sumi AI"
                onClick={() => setSumiAgentOpen(false)}
                className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px]"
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
                  label: 'Cổng Phong Thần Skills WFO & SHA-256 Ledger',
                  icon: BookOpen,
                },
                {
                  key: 'dojo' as const,
                  label: 'Tự Luyện Tập Mù Nhân Quả (Tự Dojo)',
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

        {/* PURE CONVERSATIONAL SUMI AI (`🧭 Hôm Nay` · `📈 Phân Tích ⌘J` · `Toàn màn hình 100% ⌘⇧J`) */}
        {effectiveTab === 'copilot' && (
          <div className="flex flex-col flex-1 min-h-0">
            {/* Blind Dojo Quick Prompt Pills */}
            {isBlindMasked && messages.length === 0 && (
              <div
                data-testid="sumi-agent-quick-prompts"
                className="flex items-center gap-1 px-2 overflow-x-auto no-scrollbar whitespace-nowrap shrink-0"
                style={{ height: 28, borderBottom: '1px solid var(--tv-border)' }}
              >
                {[
                  'Khám 6 bước Tam Hợp & chọn Playbook tối ưu',
                  'Đo Keylevel Medio, 123BO Nukida & phương án 3 lô 1/3',
                  'Đóng vai Cáo phản biện bẫy Bull-trap hiện tại',
                ].map((q) => (
                  <button
                    key={q}
                    type="button"
                    disabled={chatBusy}
                    onClick={() => void sendPrompt(q)}
                    className="min-h-[24px] min-w-[24px] inline-flex items-center px-2 py-0.5 rounded text-[11px] border cursor-pointer bg-transparent hover:opacity-90 shrink-0"
                    style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                  >
                    {q}
                  </button>
                ))}
              </div>
            )}

            {/* Message Stream & Interactive Onboarding Panel (`max-w-[768px]` centered in Full-Screen) */}
            <div
              className={`flex-1 overflow-y-auto tv-scroll ${
                isFullscreen ? 'px-6 py-5 text-[13px]' : 'p-2.5 text-[11.5px]'
              }`}
            >
              <div
                className={
                  isFullscreen
                    ? 'w-full max-w-3xl max-w-[768px] mx-auto space-y-3.5'
                    : 'space-y-2.5'
                }
                style={isFullscreen ? { maxWidth: 768 } : undefined}
              >
                {/* Interactive `📖 Hướng dẫn tôi sử dụng Sumi` Panel */}
                {showOnboardingPanel && (
                  <div
                    ref={onboardingPanelRef}
                    data-testid="sumi-ai-onboarding-panel"
                    className="p-3 rounded-md space-y-2.5"
                    style={{
                      backgroundColor: isFullscreen ? 'var(--tv-bg-panel)' : 'var(--tv-bg-chart)',
                      border: '1px solid var(--tv-border)',
                    }}
                  >
                    <div className="flex items-center justify-between gap-2 flex-wrap">
                      <div className="font-bold text-[12px] flex items-center gap-1.5" style={{ color: 'var(--tv-text-primary)' }}>
                        <span>📖 Hướng dẫn tôi sử dụng Sumi</span>
                      </div>
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          data-testid="sumi-ai-open-f1-btn"
                          onClick={() => setHelpGuideModalOpen(true, 'guide_01')}
                          className="min-h-[24px] px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer bg-transparent"
                          style={{
                            borderColor: 'var(--tv-border)',
                            color: 'var(--tv-up-text)',
                          }}
                        >
                          📚 Sách Cẩm Nang 5 Tập (F1)
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setSumiAgentOnboardingOpen(false)
                            if (messages.length === 0) {
                              setEmptySessionDismissedKey(activeSessionKey)
                            }
                          }}
                          className="min-h-[24px] px-1.5 py-0.5 rounded text-[11px] border cursor-pointer bg-transparent"
                          style={{
                            borderColor: 'var(--tv-border)',
                            color: 'var(--tv-text-secondary)',
                          }}
                        >
                          Ẩn
                        </button>
                      </div>
                    </div>

                    <div className="space-y-1.5">
                      <div className="text-[11px] font-bold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                        Nhóm 1 · Bắt đầu &amp; Làm chủ Sumi (1 chạm)
                      </div>
                      <div className={isFullscreen ? 'grid grid-cols-1 md:grid-cols-2 gap-1.5' : 'grid grid-cols-1 gap-1.5'}>
                        {onboardingGuideCards.map((card) => (
                          <button
                            key={card.testId}
                            type="button"
                            data-testid={card.testId}
                            disabled={chatBusy}
                            onClick={() =>
                              void sendPrompt(card.label, { forceDeterministicGuide: true })
                            }
                            className="text-left px-2.5 py-2 rounded text-[11.5px] font-medium border cursor-pointer transition-colors hover:border-[#089981] disabled:opacity-50"
                            style={{
                              backgroundColor: 'var(--tv-bg-elevated)',
                              borderColor: 'var(--tv-border)',
                              color: 'var(--tv-text-primary)',
                            }}
                          >
                            {card.label}
                          </button>
                        ))}
                      </div>
                    </div>

                    <div className="space-y-1.5 pt-1 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                      <div className="text-[11px] font-bold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                        Nhóm 2 · Tác chiến tài khoản hôm nay
                      </div>
                      <div className="grid grid-cols-1 gap-1.5">
                        {tacticalCards.map((card) => (
                          <button
                            key={card.testId}
                            type="button"
                            data-testid={card.testId}
                            disabled={chatBusy}
                            onClick={() =>
                              void sendPrompt(card.label, { forceDeterministicGuide: true })
                            }
                            className="text-left px-2.5 py-1.5 rounded text-[11.5px] font-medium border cursor-pointer transition-colors hover:border-[#2962FF] disabled:opacity-50"
                            style={{
                              backgroundColor: 'var(--tv-bg-elevated)',
                              borderColor: 'var(--tv-border)',
                              color: 'var(--tv-text-primary)',
                            }}
                          >
                            {card.label}
                          </button>
                        ))}
                      </div>
                    </div>
                  </div>
                )}

                {messages.length === 0 && isBlindMasked ? (
                  <div
                    className="p-3 rounded text-[11px] leading-relaxed"
                    style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                  >
                    <div className="font-semibold mb-1 text-[var(--tv-accent-text)]">
                      {`🔒 Phòng Tập Mù Dojo (${displayTicker} · 0% Lộ Đề)`}
                    </div>
                    <p style={{ color: 'var(--tv-text-secondary)' }}>
                      Lịch sử trò chuyện cá nhân đang được <strong>tách biệt hoàn toàn</strong> để chống lộ mã gốc. Hãy phân tích cấu trúc{' '}
                      <strong>Medio Keylevel</strong>, <strong>123BO Nukida</strong> và chọn <strong>Playbook</strong> thuần đồ thị!
                    </p>
                  </div>
                ) : (
                  messages.map((m) => (
                    <div
                      key={m.id}
                      className={`${isFullscreen ? 'p-3.5 rounded-md' : 'p-2.5 rounded'} space-y-2`}
                      style={{
                        backgroundColor:
                          m.role === 'user'
                            ? 'rgba(41, 98, 255, 0.12)'
                            : isFullscreen
                              ? 'var(--tv-bg-panel)'
                              : 'var(--tv-bg-chart)',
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
                                  ? 'var(--tv-up-text)'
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
                          ⚠️ {sanitizeAgentMarkdownForDisplay(m.meta.acpErrorNote)}
                        </div>
                      )}
                      <FormattedAgentMarkdown text={m.text} fullscreen={isFullscreen} />
                      {m.meta?.companionChips && m.meta.companionChips.length > 0 && (
                        <div className="flex flex-wrap gap-1.5 pt-1">
                          {m.meta.companionChips.map((cchip) => (
                            <button
                              key={cchip.chipId}
                              type="button"
                              onClick={() => handleCompanionChip(cchip)}
                              className="min-h-[24px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#089981]/15 hover:bg-[#089981]/25 border border-[#089981]/40 cursor-pointer"
                              style={{ color: 'var(--tv-up-text)' }}
                            >
                              {sanitizeAgentMarkdownForDisplay(cchip.label)}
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
                              className="w-full text-left min-h-[24px] px-2.5 py-1.5 rounded text-[11px] font-semibold bg-[#2962FF]/15 hover:bg-[#2962FF]/25 border border-[#2962FF]/40 cursor-pointer"
                              style={{ color: 'var(--tv-accent-text)' }}
                            >
                              {sanitizeAgentMarkdownForDisplay(chip.labelVi)}
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  ))
                )}
                {chatBusy &&
                  activeTurnBlind === isBlindMasked &&
                  (isBlindMasked || activeTurnSessionKey === activeSessionKey) && (
                  <div
                    className="p-2.5 rounded-lg space-y-1.5 mr-3"
                    style={{
                      backgroundColor: isFullscreen ? 'var(--tv-bg-panel)' : 'var(--tv-bg-chart)',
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
                              color: 'var(--tv-accent-text)',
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
                    {liveStreamText && (
                      <FormattedAgentMarkdown text={liveStreamText} fullscreen={isFullscreen} />
                    )}
                  </div>
                )}
                <div ref={messagesEndRef} />
              </div>
            </div>

            {/* Multi-Line Auto-Growing Input Box (`1–4` lines, Vietnamese Telex/VNI IME-safe) */}
            <div
              className={isFullscreen ? 'px-6 py-3 shrink-0' : 'p-2 shrink-0'}
              style={{
                backgroundColor: isFullscreen ? 'var(--tv-bg-panel)' : undefined,
                borderTop: '1px solid var(--tv-border)',
              }}
            >
              <form
                onSubmit={(e) => {
                  e.preventDefault()
                  void sendPrompt()
                }}
                className={
                  isFullscreen
                    ? 'w-full max-w-3xl max-w-[768px] mx-auto flex items-end gap-2'
                    : 'flex items-end gap-1.5'
                }
                style={isFullscreen ? { maxWidth: 768 } : undefined}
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
              className={`flex-1 px-2.5 py-1.5 rounded ${isFullscreen ? 'text-[13px]' : 'text-[11.5px]'} leading-snug resize-none max-h-28 overflow-y-auto tv-scroll`}
              style={{
                minHeight: isFullscreen ? 36 : 30,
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
                className="min-w-[28px] min-h-[28px] px-2.5 py-1.5 rounded bg-[#C81E1E] hover:bg-[#B91C1C] text-white border-0 cursor-pointer text-[11px] font-semibold shrink-0"
              >
                Dừng
              </button>
            ) : (
              <button
                type="submit"
                disabled={!promptInput.trim()}
                title="Gửi câu hỏi (Enter)"
                className="min-w-[28px] min-h-[28px] px-2.5 py-1.5 rounded bg-[#2962FF] text-white border-0 cursor-pointer disabled:opacity-50 inline-flex items-center justify-center shrink-0"
              >
                <Send className="w-3.5 h-3.5" />
              </button>
            )}
              </form>
            </div>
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
                  <div className="font-bold text-[var(--tv-up-text)]">{dojoReport.avgDisciplineScore.toFixed(0)}/100</div>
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
                  <span className="px-1.5 py-0.5 rounded font-bold text-[11px] bg-[#089981]/20 text-[var(--tv-up-text)]">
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
              <span>Dùng Sổ khớp lệnh &amp; lệnh tập của tôi (tách riêng lỗi "Vào sai quy tắc")</span>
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
                <span>Ưu tiên đối chiếu trực tiếp Lịch sử khớp lệnh 2021–2026</span>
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
              <div className="font-semibold text-[var(--tv-up-text)]">{arenaReport.verdictVi}</div>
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
                    <div className="text-[var(--tv-down-text)] mt-1 font-semibold">
                      Cách ly {arenaReport.human.quarantinedRuleViolations} lệnh Sai quy tắc
                    </div>
                  )}
                </div>
                <div className="p-2 rounded" style={{ border: '1px solid var(--tv-border)' }}>
                  <div className="font-bold mb-1 text-[var(--tv-accent-text)]">🤖 {arenaReport.sumiAgent.label}</div>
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
                className="w-full py-1.5 rounded text-[11px] font-semibold bg-[#089981]/20 text-[var(--tv-up-text)] border border-[#089981]/40 cursor-pointer"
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
          {/* Strategy Health & Kill-Line (2.0x OOS MaxDD) Telemetry Strip */}
          {!isBlindMasked && (
            <div
              data-testid="skill-lab-kill-line-strip"
              className="p-2.5 rounded space-y-1.5 tabular-nums"
              style={{
                backgroundColor: 'var(--tv-bg-chart)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="flex items-center justify-between gap-2 flex-wrap">
                <span className="font-bold text-[11.5px]">
                  🩺 Sức Khỏe Chiến Lược &amp; Kill-Line (2.0× OOS MaxDD)
                </span>
                <button
                  type="button"
                  data-testid="skill-lab-open-scorecard-btn"
                  onClick={() => openLabTool('scorecard')}
                  className="min-h-[24px] min-w-[24px] inline-flex items-center px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0"
                  style={{
                    backgroundColor: 'var(--tv-accent-soft)',
                    borderColor: 'var(--tv-accent)',
                    color: 'var(--tv-accent-text)',
                  }}
                >
                  Mở Sổ Tiền Kiểm →
                </button>
              </div>
              {scorecardHealthDash ? (
                <div className="space-y-1">
                  <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>
                      Thử lửa Live EOD:{' '}
                      <strong style={{ color: 'var(--tv-text-primary)' }}>
                        {scorecardHealthDash.distinctSealedDays}/{scorecardHealthDash.burnInTargetSessions ?? 60} phiên
                      </strong>{' '}
                      ({scorecardHealthDash.totalSealedEntries} bản ghi SHA-256)
                    </span>
                    <span>
                      Toàn vẹn:{' '}
                      <strong
                        style={{
                          color: scorecardHealthDash.sha256AllVerified
                            ? 'var(--tv-up-text)'
                            : 'var(--tv-down-text)',
                        }}
                      >
                        {scorecardHealthDash.sha256AllVerified ? '100% Hợp lệ' : 'Cảnh báo SHA-256'}
                      </strong>
                    </span>
                  </div>
                  {(scorecardHealthDash.strategyHealth ?? []).length > 0 && (
                    <div className="flex flex-wrap gap-1.5 pt-0.5">
                      {(scorecardHealthDash.strategyHealth ?? []).map((row) => {
                        const isAlert = row.healthStatus === 'KILL_LINE_ALERT'
                        const isWatch =
                          row.healthStatus === 'WATCH' || row.healthStatus === 'FREQ_DRIFT'
                        const toneColor = isAlert
                          ? 'var(--tv-down-text)'
                          : isWatch
                            ? 'var(--tv-warn-text)'
                            : 'var(--tv-up-text)'
                        return (
                          <span
                            key={row.strategyId}
                            className="px-2 py-0.5 rounded border text-[11px] font-medium"
                            style={{
                              backgroundColor: 'var(--tv-bg-panel)',
                              borderColor: isAlert ? 'rgba(242, 54, 69, 0.45)' : 'var(--tv-border)',
                            }}
                            title={row.advisoryNoteVi}
                          >
                            <strong style={{ color: toneColor }}>
                              {isAlert ? 'KILL-LINE' : isWatch ? 'THEO DÕI' : 'KHỎE'}
                            </strong>{' '}
                            · {row.strategyLabelVi}: DD <strong>-{row.liveDdPct.toFixed(1)}%</strong> / Kill -{row.killLineDdPct.toFixed(1)}%
                          </span>
                        )
                      })}
                    </div>
                  )}
                </div>
              ) : (
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  Đang đồng bộ trạng thái thử lửa 60 phiên &amp; khoảng cách tới Kill-Line từ Sổ Tiền Kiểm SHA-256...
                </div>
              )}
            </div>
          )}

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
                      useWorkspaceStore.getState().scheduleCloudAutoPush()
                      await refreshSkillLab()
                      pushToast('success', `Đã duyệt thăng cấp kỹ năng ${prop.skillName}!`)
                    } catch (err) {
                      pushToast('error', `Không thể duyệt đề xuất: ${String(err)}`)
                    } finally {
                      setSkillBusy(false)
                    }
                  }}
                  className="flex-1 min-h-[28px] flex items-center justify-center gap-1 py-1 rounded bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer text-[11px] font-semibold disabled:opacity-50"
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
                      useWorkspaceStore.getState().scheduleCloudAutoPush()
                      await refreshSkillLab()
                      pushToast('info', `Đã bác bỏ đề xuất ${prop.skillName}`)
                    } catch (err) {
                      pushToast('error', `Không thể bác bỏ đề xuất: ${String(err)}`)
                    } finally {
                      setSkillBusy(false)
                    }
                  }}
                  className="flex-1 min-h-[28px] flex items-center justify-center gap-1 py-1 rounded bg-[#C81E1E] hover:bg-[#B91C1C] text-white border-0 cursor-pointer text-[11px] font-semibold disabled:opacity-50"
                >
                  <XCircle aria-hidden="true" className="w-3 h-3" /> Bác bỏ
                </button>
              </div>
            </div>
          ))}

          {/* Viewing Skill Detail Card — Mounted Immediately ABOVE Kho Kỹ Năng Hiện Hành so it is 100% Above-Fold! */}
          {viewingSkill && (() => {
            const rawMd =
              isBlindMasked && viewingSkill.tier === 'learned'
                ? redactBlindLessonMarkdown(viewingSkill.markdown)
                : viewingSkill.markdown
            const parsed = parseSkillMarkdownFrontmatter(rawMd)
            return (
              <div
                ref={viewingSkillRef}
                data-testid="skill-lab-viewing-skill-card"
                className="p-2.5 rounded space-y-2"
                style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-accent)' }}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 min-w-0 flex-wrap">
                    <span className="font-bold text-[12px]" style={{ color: 'var(--tv-accent-text)' }}>
                      {parsed.frontmatterName ?? viewingSkill.name}
                    </span>
                    <span
                      className="px-1.5 py-0.5 rounded text-[11px] font-semibold"
                      style={{
                        backgroundColor: 'var(--tv-accent-soft)',
                        color: 'var(--tv-accent-text)',
                      }}
                    >
                      {viewingSkill.tier}
                    </span>
                  </div>
                  <button
                    type="button"
                    aria-label="Đóng chi tiết kỹ năng"
                    onClick={() => setViewingSkill(null)}
                    className="min-h-[24px] min-w-[24px] inline-flex items-center px-2 py-0.5 rounded text-[11px] font-semibold border bg-transparent cursor-pointer shrink-0"
                    style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                  >
                    Đóng ✕
                  </button>
                </div>
                {parsed.description && (
                  <div className="text-[11px] leading-snug" style={{ color: 'var(--tv-text-secondary)' }}>
                    {parsed.description}
                  </div>
                )}
                {parsed.triggers.length > 0 && (
                  <div className="flex flex-wrap items-center gap-1">
                    <span className="text-[11px] font-semibold" style={{ color: 'var(--tv-text-secondary)' }}>
                      Từ khóa kích hoạt:
                    </span>
                    {parsed.triggers.map((trig) => (
                      <span
                        key={trig}
                        className="px-1.5 py-0.5 rounded text-[11px] font-medium"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          border: '1px solid var(--tv-border)',
                          color: 'var(--tv-cyan-text)',
                        }}
                      >
                        {trig}
                      </span>
                    ))}
                  </div>
                )}
                <div
                  className="max-h-60 overflow-y-auto tv-scroll pr-1 pt-1.5 border-t"
                  style={{ borderColor: 'var(--tv-border)' }}
                >
                  <FormattedAgentMarkdown text={parsed.bodyMarkdown} />
                </div>
              </div>
            )
          })()}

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
                      <span className="text-[11px] px-1 py-0.5 rounded bg-[#2962FF]/20 text-[var(--tv-accent-text)] shrink-0">
                        {sk.tier}
                      </span>
                      {sk.tier === 'learned' && isPinned && (
                        <span className="text-[11px] px-1 py-0.5 rounded bg-[#089981]/20 text-[var(--tv-up-text)] shrink-0">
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
                            useWorkspaceStore.getState().scheduleCloudAutoPush()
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
                            ? 'bg-[#089981]/25 text-[var(--tv-up-text)]'
                            : 'bg-[#2962FF]/15 text-[var(--tv-accent-text)]'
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
                              useWorkspaceStore.getState().scheduleCloudAutoPush()
                              await refreshSkillLab()
                              pushToast('success', `Đã khôi phục kỹ năng ${sk.name} về trạng thái đang bật`)
                            } catch (err) {
                              pushToast('error', `Không thể khôi phục kỹ năng: ${String(err)}`)
                            } finally {
                              setSkillBusy(false)
                            }
                          }}
                          className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#089981]/20 text-[var(--tv-up-text)] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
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
                            useWorkspaceStore.getState().scheduleCloudAutoPush()
                            await refreshSkillLab()
                            pushToast('info', `Đã hoàn tác SHA-256 kỹ năng ${sk.name}`)
                          } catch (err) {
                            pushToast('error', `Không thể hoàn tác kỹ năng: ${String(err)}`)
                          } finally {
                            setSkillBusy(false)
                          }
                        }}
                        className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#F23645]/20 text-[var(--tv-down-text)] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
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
                          useWorkspaceStore.getState().scheduleCloudAutoPush()
                          await refreshSkillLab()
                          pushToast('success', `Đã khôi phục 1 chạm kỹ năng ${sk.name}!`)
                        } catch (err) {
                          pushToast('error', `Không thể khôi phục kỹ năng: ${String(err)}`)
                        } finally {
                          setSkillBusy(false)
                        }
                      }}
                      className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#089981]/20 text-[var(--tv-up-text)] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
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
                          useWorkspaceStore.getState().scheduleCloudAutoPush()
                          await refreshSkillLab()
                          pushToast('success', `Đã khôi phục và ghim kỹ năng ${sk.name}!`)
                        } catch (err) {
                          pushToast('error', `Không thể ghim kỹ năng: ${String(err)}`)
                        } finally {
                          setSkillBusy(false)
                        }
                      }}
                      className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF]/15 text-[var(--tv-accent-text)] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
                      title="Ghim và kích hoạt lại kỹ năng"
                    >
                      <Pin aria-hidden="true" className="w-3 h-3" /> Ghim
                    </button>
                  </div>
                </div>
              ))}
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
                    <span className="font-semibold text-[var(--tv-accent-text)]">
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
      </div>
    </aside>
  )
}
