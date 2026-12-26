import fs from 'node:fs'
import path from 'node:path'
import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it, vi } from 'vitest'

vi.mock('klinecharts', () => ({
  init: vi.fn(),
  dispose: vi.fn(),
  registerIndicator: vi.fn(),
  registerOverlay: vi.fn(),
  utils: {
    formatPrecision: (v: number | string, p = 2) => Number(v).toFixed(p),
    getLinearYFromCoordinates: () => 0,
  },
}))

import * as api from '../api/tauri'
import { webFallbackApi } from '../api/webFallback'
import { BottomTradingDock } from '../components/BottomTradingDock'
import { CompanionHomePanel } from '../components/CompanionHomePanel'
import { SumiAgentDrawer } from '../components/SumiAgentDrawer'
import { TopHeader } from '../components/TopHeader'
import { CommandPaletteModal } from '../components/modals/CommandPaletteModal'
import { HelpAndGuideModal } from '../components/modals/HelpAndGuideModal'
import { useWorkspaceStore } from '../store/workspaceStore'
import type { ReplaySnapshotResponse } from '../types/market'
import { SUMI_WORKSTATION_VERSION } from '../utils/platform'
import { matchesViQuery } from '../utils/vnMarket'

const COMPANION_DAILY_SESSION_KEY = 'copilot:daily_companion'

function renderSsrWithStorePatch(
  element: React.ReactElement,
  patch: Partial<ReturnType<typeof useWorkspaceStore.getState>>,
): string {
  const initRef = useWorkspaceStore.getInitialState() as unknown as Record<string, unknown>
  const prevState = useWorkspaceStore.getState()
  const backupInit: Record<string, unknown> = {}
  const restoreLive: Record<string, unknown> = {}
  for (const k of Object.keys(patch)) {
    backupInit[k] = initRef[k]
    restoreLive[k] = (prevState as unknown as Record<string, unknown>)[k]
    initRef[k] = (patch as Record<string, unknown>)[k]
  }
  useWorkspaceStore.setState(patch)
  try {
    return renderToStaticMarkup(element)
  } finally {
    for (const k of Object.keys(patch)) {
      initRef[k] = backupInit[k]
    }
    useWorkspaceStore.setState(restoreLive as Partial<ReturnType<typeof useWorkspaceStore.getState>>)
  }
}

const REPO_ROOT = path.resolve(__dirname, '../../..')

const BLIND_REPLAY_SNAPSHOT: ReplaySnapshotResponse = {
  active: true,
  status: 'Paused',
  ticker: 'MÃ ẨN #01',
  interval: '1D',
  cursorIndex: 42,
  totalBars: 120,
  cutoffTimestampMs: 1_765_000_000_000,
  speedMultiplier: 1,
  visibleBars: [],
  steppedBar: null,
  broker: null,
  blindDrill: {
    enabled: true,
    aliasCode: 'MÃ ẨN #01',
    priceScale: 1,
    revealed: false,
    realTicker: '',
    cutDate: 'Phiên #42',
  },
}

describe('Sumi Supercharts v4.5.1 — Subtractive Unslop Consolidation, 100% Full-Screen Multi-Session Sumi AI & Guide Parity', () => {
  it('renders TopHeader, BottomTradingDock, CompanionHomePanel, SumiAgentDrawer (drawer & fullscreen) and HelpAndGuideModal SSR-safely without window', () => {
    expect(typeof window).toBe('undefined')
    expect(SUMI_WORKSTATION_VERSION).toBe('v4.5.1')

    for (const uiMode of ['companion', 'pro', 'lab'] as const) {
      const headerHtml = renderSsrWithStorePatch(React.createElement(TopHeader), { uiMode })
      expect(headerHtml).toContain('topheader-toggle-sumi-ai-btn')
      expect(headerHtml.split('topheader-toggle-sumi-ai-btn').length - 1).toBe(1)
      expect(headerHtml).not.toContain('companion-layout-presets')
      expect(headerHtml).not.toContain('companion-preset-focus-ai')
    }

    const companionZenHeader = renderSsrWithStorePatch(React.createElement(TopHeader), {
      uiMode: 'companion',
      companionPreset: 'zen_chart',
    })
    expect(companionZenHeader).toContain('companion-zen-toggle-btn')
    expect(companionZenHeader).toContain('aria-pressed="true"')

    const companionHomeZenHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      uiMode: 'companion',
      companionPreset: 'zen_chart',
      sumiAgentOpen: false,
    })
    expect(companionHomeZenHtml).toContain('companion-zen-restore-pill')
    expect(companionHomeZenHtml).toContain('Thoát Zen Chart')

    const companionHomeBalancedHtml = renderSsrWithStorePatch(
      React.createElement(CompanionHomePanel),
      {
        uiMode: 'companion',
        companionPreset: 'balanced',
        sumiAgentOpen: false,
      },
    )
    expect(companionHomeBalancedHtml).toContain('companion-quick-ask-bar')
    expect(companionHomeBalancedHtml).toContain('companion-quick-ask-fullscreen-btn')

    const drawerHtml = renderSsrWithStorePatch(React.createElement(SumiAgentDrawer), {
      sumiAgentOpen: true,
      sumiAgentViewMode: 'drawer',
      activeCompanionSessionKey: COMPANION_DAILY_SESSION_KEY,
    })
    expect(drawerHtml).toContain('data-view-mode="drawer"')
    expect(drawerHtml).toContain('sumi-ai-history-popover-btn')
    expect(drawerHtml).toContain('sumi-ai-topbar-new-btn')
    expect(drawerHtml).toContain('sumi-ai-onboarding-btn')
    expect(drawerHtml).toContain('sumi-agent-fullscreen-toggle')
    expect(drawerHtml).toContain('sumi-agent-collapse-btn')
    expect(drawerHtml).toContain('sumi-ai-onboarding-panel')
    expect(drawerHtml).not.toContain('sumi-ai-session-sidebar')
    expect(drawerHtml).not.toContain('>Xóa<')

    const fullscreenHtml = renderSsrWithStorePatch(React.createElement(SumiAgentDrawer), {
      sumiAgentOpen: true,
      sumiAgentViewMode: 'fullscreen',
      activeCompanionSessionKey: COMPANION_DAILY_SESSION_KEY,
    })
    expect(fullscreenHtml).toContain('data-view-mode="fullscreen"')
    expect(fullscreenHtml).toContain('inset-0')
    expect(fullscreenHtml).toContain('sumi-ai-session-sidebar')
    expect(fullscreenHtml).toContain('sumi-ai-new-session-btn')
    expect(fullscreenHtml).toContain('sumi-ai-session-search')
    expect(fullscreenHtml).toContain('📖 Cẩm Nang &amp; Hướng Dẫn Sumi')
    expect(fullscreenHtml).toContain('max-w-3xl')
    expect(fullscreenHtml).toContain('max-width:768px')
    expect(fullscreenHtml).not.toContain('>Xóa<')

    const helpHtml = renderSsrWithStorePatch(React.createElement(HelpAndGuideModal), {
      helpGuideModalOpen: true,
    })
    expect(helpHtml).toContain('help-guide-goto-today-btn')
    expect(helpHtml).toContain('🧭 Về Hôm Nay')
    expect(helpHtml).toContain('help-guide-goto-pro-btn')
    expect(helpHtml).toContain('📈 Mở Phân Tích &amp; Lọc Mã')
    expect(helpHtml).toContain('help-guide-ask-ai-mentor-btn')
    expect(helpHtml).toContain('🤖 Nhờ Sumi AI Hướng Dẫn Từng Bước')

    const paletteHtml = renderSsrWithStorePatch(React.createElement(CommandPaletteModal), {
      commandPaletteOpen: true,
    })
    expect(paletteHtml).toContain('Sumi v4.5.1 Command Palette')
    const paletteSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'ui/src/components/modals/CommandPaletteModal.tsx'),
      'utf8',
    )
    expect(paletteSrc).toContain('Sumi AI Toàn Màn Hình 100% (Đa Phiên)')
  })

  it('consolidates BottomTradingDock into a single working 100%-height [⤢] maximize toggle and unifies store invariants', () => {
    const dockNormalHtml = renderSsrWithStorePatch(React.createElement(BottomTradingDock), {
      uiMode: 'pro',
      bottomDockOpen: true,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
    })
    expect(dockNormalHtml.split('dock-maximize-toggle-btn').length - 1).toBe(1)
    expect(dockNormalHtml.split('dock-collapse-toggle-btn').length - 1).toBe(1)
    expect(dockNormalHtml).not.toContain('dock-toggle-hide-chart-btn')
    expect(dockNormalHtml).toContain('shrink-0')
    expect(dockNormalHtml).toContain('height:276px')

    const dockMaxHtml = renderSsrWithStorePatch(React.createElement(BottomTradingDock), {
      uiMode: 'pro',
      bottomDockOpen: true,
      bottomDockMaximized: true,
      bottomDockFullTableMode: true,
    })
    expect(dockMaxHtml).toContain('flex-1 min-h-0')
    expect(dockMaxHtml).not.toContain('height:276px')
    expect(dockMaxHtml).toContain('aria-pressed="true"')

    const dockSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'ui/src/components/BottomTradingDock.tsx'),
      'utf8',
    )
    expect(dockSrc).not.toContain('min(62vh')
    expect(dockSrc).not.toContain('dock-toggle-hide-chart-btn')

    const prev = useWorkspaceStore.getState()
    try {
      useWorkspaceStore.setState({
        uiMode: 'pro',
        bottomDockOpen: true,
        bottomDockMaximized: false,
        bottomDockFullTableMode: false,
      })

      useWorkspaceStore.getState().setBottomDockMaximized(true)
      expect(useWorkspaceStore.getState().bottomDockMaximized).toBe(true)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)

      // Double-click / `📍 Chart` row handlers call `setBottomDockFullTableMode(false)`, restoring chart split
      useWorkspaceStore.getState().setBottomDockFullTableMode(false)
      expect(useWorkspaceStore.getState().bottomDockMaximized).toBe(false)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(false)

      // Backward-compatible alias controls the exact same unified 100%-height state
      useWorkspaceStore.getState().toggleBottomDockFullTableMode()
      expect(useWorkspaceStore.getState().bottomDockMaximized).toBe(true)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)

      // Collapsing `[⌄]` folds down to 32px and clears maximized state cleanly
      useWorkspaceStore.getState().setBottomDockOpen(false)
      expect(useWorkspaceStore.getState().bottomDockOpen).toBe(false)
      expect(useWorkspaceStore.getState().bottomDockMaximized).toBe(false)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(false)
    } finally {
      useWorkspaceStore.setState({
        uiMode: prev.uiMode,
        bottomDockOpen: prev.bottomDockOpen,
        bottomDockMaximized: prev.bottomDockMaximized,
        bottomDockFullTableMode: prev.bottomDockFullTableMode,
      })
    }
  })

  it('transitions cleanly across 3 Sumi AI display tiers (closed -> drawer ⌘J <-> 100% fullscreen ⌘⇧J / Alt+C)', () => {
    const prev = useWorkspaceStore.getState()
    try {
      useWorkspaceStore.setState({
        uiMode: 'companion',
        companionPreset: 'balanced',
        companionLeftWidth: 488,
        proZenMode: true,
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
      })

      useWorkspaceStore.getState().toggleSumiAgentDrawer()
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')

      useWorkspaceStore.getState().toggleSumiAgentFullscreen()
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('fullscreen')

      // Pressing `[⤡]` while fullscreen steps back to drawer without losing open state
      useWorkspaceStore.getState().toggleSumiAgentFullscreen()
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')

      // `Alt+C` (`toggleCompanionFocusAi` & legacy `setCompanionPreset('focus_ai')`) opens 100% fullscreen while preserving Companion Balanced width
      useWorkspaceStore.getState().setSumiAgentOpen(false)
      useWorkspaceStore.getState().toggleCompanionFocusAi()
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('fullscreen')
      expect(useWorkspaceStore.getState().companionLeftWidth).toBe(488)
      expect(useWorkspaceStore.getState().companionPreset).toBe('balanced')

      useWorkspaceStore.getState().setSumiAgentOpen(false)
      useWorkspaceStore.getState().setCompanionPreset('focus_ai')
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('fullscreen')
      expect(useWorkspaceStore.getState().companionLeftWidth).toBe(488)
      expect(useWorkspaceStore.getState().companionPreset).toBe('balanced')

      // Quick Ask 1-click `[⤢]` opens straight into 100% fullscreen
      useWorkspaceStore.getState().setSumiAgentOpen(false)
      useWorkspaceStore.getState().submitQuickAskToSumiAgent('', true)
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('fullscreen')

      // Navigating to any workspace, Lab tool, Dock tab, Companion card, or Zen Chart NEVER stays trapped behind 100% fullscreen!
      useWorkspaceStore.getState().setUiMode('pro')
      expect(useWorkspaceStore.getState().uiMode).toBe('pro')
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')

      useWorkspaceStore.getState().setSumiAgentViewMode('fullscreen')
      useWorkspaceStore.getState().setBottomDockTab('screener')
      expect(useWorkspaceStore.getState().bottomDockTab).toBe('screener')
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')

      useWorkspaceStore.getState().setSumiAgentViewMode('fullscreen')
      useWorkspaceStore.getState().openLabTool('wfo')
      expect(useWorkspaceStore.getState().uiMode).toBe('lab')
      expect(useWorkspaceStore.getState().activeLabTool).toBe('wfo')
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')

      useWorkspaceStore.getState().setSumiAgentViewMode('fullscreen')
      useWorkspaceStore.getState().setUiMode('companion')
      useWorkspaceStore.getState().setSumiAgentViewMode('fullscreen')
      useWorkspaceStore.getState().setCompanionCard('plan')
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')

      // Entering Zen Chart (`Alt+Z`) in `🧭 Hôm Nay` closes Sumi AI overlay so 100% chart renders cleanly
      useWorkspaceStore.getState().setSumiAgentViewMode('fullscreen')
      useWorkspaceStore.getState().toggleZenChartMode()
      expect(useWorkspaceStore.getState().companionPreset).toBe('zen_chart')
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(false)
      expect(useWorkspaceStore.getState().sumiAgentViewMode).toBe('drawer')
    } finally {
      useWorkspaceStore.setState({
        uiMode: prev.uiMode,
        companionPreset: prev.companionPreset,
        companionLeftWidth: prev.companionLeftWidth,
        proZenMode: prev.proZenMode,
        sumiAgentOpen: prev.sumiAgentOpen,
        sumiAgentViewMode: prev.sumiAgentViewMode,
      })
    }
  })

  it('preserves legacy copilot:daily_companion history, isolates multi-session threads, supports rename/single-delete & locks Blind Dojo 100%', async () => {
    webFallbackApi.replayStop()
    await api.agentClearCompanionChat(COMPANION_DAILY_SESSION_KEY)

    // 1. Legacy daily session turn
    await api.agentChatTurn({
      prompt: 'Kiểm tra mã FPT trước khi mua phiên hôm nay',
      ticker: 'HOSE:FPT',
      interval: '1D',
      sessionKey: COMPANION_DAILY_SESSION_KEY,
    })
    const dailyBefore = await api.agentListCompanionChat(30, COMPANION_DAILY_SESSION_KEY)
    expect(dailyBefore.length).toBe(2)
    expect(dailyBefore[0]?.contentMarkdown).toContain('FPT')

    // 2. Create a brand-new session & verify legacy daily session stays 100% intact
    const sessionB = await api.agentCreateCompanionChatSession()
    expect(sessionB.sessionKey.startsWith('copilot:thread_')).toBe(true)
    const sessionBInitialMsgs = await api.agentListCompanionChat(30, sessionB.sessionKey)
    expect(sessionBInitialMsgs).toHaveLength(0)

    const turnB = await api.agentChatTurn({
      prompt: 'Hướng dẫn quy trình 15 phút mỗi ngày ở mục Hôm Nay',
      ticker: 'HOSE:VCB',
      interval: '1D',
      sessionKey: sessionB.sessionKey,
    })
    expect(turnB.replyMarkdown).toContain('v4.5.1')
    expect(turnB.replyMarkdown).toContain('🧭 Hôm Nay')

    const sessionsList = await api.agentListCompanionChatSessions(40)
    expect(sessionsList.map((s) => s.sessionKey)).toContain(COMPANION_DAILY_SESSION_KEY)
    expect(sessionsList.map((s) => s.sessionKey)).toContain(sessionB.sessionKey)

    // Accent-insensitive Vietnamese search matches session titles & previews
    const foundFpt = sessionsList.filter((s) =>
      matchesViQuery(
        'kiem tra ma fpt',
        s.title,
        s.previewSnippet,
        s.lastSymbolContext ?? '',
      ),
    )
    expect(foundFpt.some((s) => s.sessionKey === COMPANION_DAILY_SESSION_KEY)).toBe(true)

    // 3. Rename Session B & verify blank rename throws without corrupting title
    const renamed = await api.agentRenameCompanionChatSession(
      sessionB.sessionKey,
      'Phiên học sử dụng Sumi v4.5.1',
    )
    expect(renamed.title).toBe('Phiên học sử dụng Sumi v4.5.1')
    await expect(
      api.agentRenameCompanionChatSession(sessionB.sessionKey, '   '),
    ).rejects.toThrow()

    // 4. Switching back to legacy daily session preserves exact messages without cross-contamination
    const dailyAfter = await api.agentListCompanionChat(30, COMPANION_DAILY_SESSION_KEY)
    expect(dailyAfter).toHaveLength(2)
    expect(dailyAfter[0]?.contentMarkdown).toBe(dailyBefore[0]?.contentMarkdown)

    // 5. Blind Dojo firewall: 0% leakage of real session history in UI or fallback API
    const blindHtml = renderSsrWithStorePatch(React.createElement(SumiAgentDrawer), {
      sumiAgentOpen: true,
      sumiAgentViewMode: 'fullscreen',
      replay: BLIND_REPLAY_SNAPSHOT,
    })
    expect(blindHtml).toContain('sumi-ai-blind-session-guard')
    expect(blindHtml).toContain('Đang thi mù Dojo')

    webFallbackApi.replayStartRandomBlindDrill('1D')
    try {
      const blindSessions = await api.agentListCompanionChatSessions(40)
      expect(blindSessions).toEqual([])
      await expect(api.agentCreateCompanionChatSession()).rejects.toThrow(/Dojo/i)
      await expect(
        api.agentRenameCompanionChatSession(sessionB.sessionKey, 'Thử đổi tên khi mù'),
      ).rejects.toThrow(/Dojo/i)
    } finally {
      webFallbackApi.replayStop()
    }

    // 6. Deleting ONLY Session B removes it while keeping legacy daily session intact
    await api.agentClearCompanionChat(sessionB.sessionKey)
    const afterDeleteList = await api.agentListCompanionChatSessions(40)
    expect(afterDeleteList.some((s) => s.sessionKey === sessionB.sessionKey)).toBe(false)
    expect(afterDeleteList.some((s) => s.sessionKey === COMPANION_DAILY_SESSION_KEY)).toBe(true)
    const dailyStillIntact = await api.agentListCompanionChat(30, COMPANION_DAILY_SESSION_KEY)
    expect(dailyStillIntact).toHaveLength(2)
  })

  it('enforces 100% Guide-to-UI Parity, routes run_playbook_backtest to Lab WFO, and preserves >= 11px HUD typography floor', () => {
    const guideDir = path.join(REPO_ROOT, 'agent_pack/guides')
    const guideFiles = fs
      .readdirSync(guideDir)
      .filter((f) => f.startsWith('guide_0') && f.endsWith('.md'))
      .sort()
    expect(guideFiles).toHaveLength(5)

    const auditedPaths = [
      ...guideFiles.map((f) => path.join(guideDir, f)),
      path.join(REPO_ROOT, 'agent_pack/skills/canonical/sumi-app-onboarding-mentor/SKILL.md'),
      path.join(REPO_ROOT, 'ui/src/components/modals/HelpAndGuideModal.tsx'),
      path.join(REPO_ROOT, 'ui/src/components/modals/CommandPaletteModal.tsx'),
      path.join(REPO_ROOT, 'ui/src/components/SumiAgentDrawer.tsx'),
      path.join(REPO_ROOT, 'ui/src/components/BottomTradingDock.tsx'),
      path.join(REPO_ROOT, 'ui/src/components/TopHeader.tsx'),
    ]

    const bannedCaseInsensitive = [
      'chế độ đồng hành',
      'về chế độ đồng hành',
      'supercharts chuyên sâu',
      'kỷ luật & sai lầm',
      'mở gương sai lầm',
      'gương sai lầm 2021',
    ]
    const bannedExact = [
      "setBottomDockTab('strategy')",
      'setBottomDockTab("strategy")',
      "setCompanionCard('checklist')",
      "setCompanionCard('forensics')",
      "setCompanionCard('discipline')",
      'dock-toggle-hide-chart-btn',
      'companion-preset-focus-ai',
      'companion-layout-presets',
    ]

    for (const filePath of auditedPaths) {
      const content = fs.readFileSync(filePath, 'utf8')
      const lower = content.toLowerCase()
      for (const phrase of bannedCaseInsensitive) {
        expect(lower, `Stale phrase "${phrase}" in ${filePath}`).not.toContain(phrase)
      }
      for (const target of bannedExact) {
        expect(content, `Dead target "${target}" in ${filePath}`).not.toContain(target)
      }
    }

    const guide02 = fs.readFileSync(
      path.join(guideDir, 'guide_02_companion_vs_pro_map.md'),
      'utf8',
    )
    expect(guide02).toContain('🧭 Hôm Nay')
    expect(guide02).toContain('📈 Phân Tích & Lọc Mã')
    expect(guide02).toContain('🧪 Luyện Tập & Lab')
    expect(guide02).toContain('Toàn màn hình')

    const drawerSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'ui/src/components/SumiAgentDrawer.tsx'),
      'utf8',
    )
    expect(drawerSrc).toContain("openLabTool('wfo')")
    expect(drawerSrc).not.toMatch(/text-\[(?:8|8\.5|9|9\.5|10|10\.5)px\]/)
  })
})
