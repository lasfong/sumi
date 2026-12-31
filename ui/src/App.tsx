import React, { Suspense, useEffect, useMemo, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import * as api from './api/tauri'
import { KLineViewport } from './chart/KLineViewport'
import { timeRangeBus } from './chart/crosshairBus'
import { drawingSyncBus, type DrawingSyncEvent } from './chart/drawingSyncBus'
import { ALL_INTERVALS } from './chart/periods'
import type {
  DeepLinkPayload,
  IntervalKey,
  LabToolKey,
  ReplaySnapshotResponse,
  UiMode,
} from './types/market'

export function resolveWorkstationToastPositionClasses(params: {
  uiMode: UiMode
  replayBarVisible: boolean
  companionZen?: boolean
  sumiAgentOpen?: boolean
  activeLabTool?: LabToolKey
}): string {
  if (params.uiMode === 'lab') {
    if (params.activeLabTool === 'ai_skill_lab') {
      return params.sumiAgentOpen ? 'bottom-4 left-[36%]' : 'bottom-4 left-[50%]'
    }
    return params.replayBarVisible ? 'top-[148px] left-[52%]' : 'top-[116px] left-[52%]'
  }
  if (params.uiMode === 'companion' && !params.companionZen) {
    return params.sumiAgentOpen ? 'top-[112px] left-[53.5%]' : 'top-[112px] left-[66%]'
  }
  return 'top-[112px] left-[38%]'
}
import { BottomTradingDock } from './components/BottomTradingDock'
import { CompanionHomePanel } from './components/CompanionHomePanel'
import { LeftDrawingRail } from './components/LeftDrawingRail'
import { ReplayControlBar } from './components/ReplayControlBar'
import { RightActivityRail, RightWidgetBar } from './components/RightWidgetBar'
import { SumiAgentDrawer } from './components/SumiAgentDrawer'
import { TopDownContextStrip } from './components/TopDownContextStrip'
import { TopHeader } from './components/TopHeader'
import { useWorkspaceStore } from './store/workspaceStore'
import { formatShortcut } from './utils/platform'
import {
  isSyntheticFormulaTicker,
  resolveCanonicalPlanNoteTicker,
  resolveEffectiveShowVnBands,
} from './utils/vnMarket'

export function parseQuickIntervalShorthand(
  raw: string,
): { interval: IntervalKey; labelVi: string } | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  if (trimmed === '1M') {
    return { interval: '1M', labelVi: '1 tháng (1M)' }
  }
  const lower = trimmed.toLowerCase()
  switch (lower) {
    case '1':
    case '1m':
      return { interval: '1m', labelVi: '1 phút (1m)' }
    case '5':
    case '5m':
      return { interval: '5m', labelVi: '5 phút (5m)' }
    case '15':
    case '15m':
      return { interval: '15m', labelVi: '15 phút (15m)' }
    case '30':
    case '30m':
      return { interval: '30m', labelVi: '30 phút (30m)' }
    case '60':
    case '60m':
    case '1h':
    case 'h':
      return { interval: '1h', labelVi: '1 giờ (1H)' }
    case '240':
    case '240m':
    case '4h':
      return { interval: '4h', labelVi: '4 giờ (4H)' }
    case '1d':
    case 'd':
      return { interval: '1D', labelVi: '1 ngày (1D)' }
    case '1w':
    case 'w':
      return { interval: '1W', labelVi: '1 tuần (1W)' }
    case '1mo':
    case '1th':
    case 'm':
      return { interval: '1M', labelVi: '1 tháng (1M)' }
    default:
      return null
  }
}

const LazyLabWorkspacePanel = React.lazy(() =>
  import('./components/LabWorkspacePanel').then((m) => ({ default: m.LabWorkspacePanel })),
)
const LazyCommandPaletteModal = React.lazy(() =>
  import('./components/modals/CommandPaletteModal').then((m) => ({
    default: m.CommandPaletteModal,
  })),
)
const LazyHelpAndGuideModal = React.lazy(() =>
  import('./components/modals/HelpAndGuideModal').then((m) => ({ default: m.HelpAndGuideModal })),
)
const LazyIndicatorSettingsModal = React.lazy(() =>
  import('./components/modals/IndicatorSettingsModal').then((m) => ({
    default: m.IndicatorSettingsModal,
  })),
)
const LazyIndicatorsModal = React.lazy(() =>
  import('./components/modals/IndicatorsModal').then((m) => ({ default: m.IndicatorsModal })),
)
const LazySessionDebriefModal = React.lazy(() =>
  import('./components/modals/SessionDebriefModal').then((m) => ({
    default: m.SessionDebriefModal,
  })),
)
const LazySymbolSearchModal = React.lazy(() =>
  import('./components/modals/SymbolSearchModal').then((m) => ({ default: m.SymbolSearchModal })),
)
const LazyTradePlannerModal = React.lazy(() =>
  import('./components/modals/TradePlannerModal').then((m) => ({ default: m.TradePlannerModal })),
)

export const App: React.FC = () => {
  const bootstrap = useWorkspaceStore((s) => s.bootstrap)
  const gridLayout = useWorkspaceStore((s) => s.gridLayout)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const maximizedSlotId = useWorkspaceStore((s) => s.maximizedSlotId)
  const rightPanelOpen = useWorkspaceStore((s) => s.rightPanelOpen)
  const rightPanelWidth = useWorkspaceStore((s) => s.rightPanelWidth)
  const bottomDockOpen = useWorkspaceStore((s) => s.bottomDockOpen)
  const bottomDockMaximized = useWorkspaceStore((s) => s.bottomDockMaximized)
  const bottomDockFullTableMode = useWorkspaceStore((s) => s.bottomDockFullTableMode)
  const bottomDockHeight = useWorkspaceStore((s) => s.bottomDockHeight)
  const watchlists = useWorkspaceStore((s) => s.watchlists)
  const activeWatchlistId = useWorkspaceStore((s) => s.activeWatchlistId)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const symbolPlanNotes = useWorkspaceStore((s) => s.symbolPlanNotes)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const replay = useWorkspaceStore((s) => s.replay)
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const toasts = useWorkspaceStore((s) => s.toasts)
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const activeLabTool = useWorkspaceStore((s) => s.activeLabTool)
  const companionPreset = useWorkspaceStore((s) => s.companionPreset)
  const sumiAgentOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const sumiAgentWidth = useWorkspaceStore((s) => s.sumiAgentWidth)
  const proZenMode = useWorkspaceStore((s) => s.proZenMode)
  const clampGeometryToViewport = useWorkspaceStore((s) => s.clampGeometryToViewport)
  const commandPaletteOpen = useWorkspaceStore((s) => s.commandPaletteOpen)
  const helpGuideModalOpen = useWorkspaceStore((s) => s.helpGuideModalOpen)
  const symbolSearchOpen = useWorkspaceStore((s) => s.symbolSearchOpen)
  const indicatorsModalOpen = useWorkspaceStore((s) => s.indicatorsModalOpen)
  const hasEditingIndicator = useWorkspaceStore((s) => Boolean(s.editingIndicator))
  const tradePlannerOpen = useWorkspaceStore((s) => s.tradePlannerOpen)
  const debriefModalOpen = useWorkspaceStore((s) => s.debriefModalOpen)

  const setActiveSlotId = useWorkspaceStore((s) => s.setActiveSlotId)
  const toggleMaximizeSlot = useWorkspaceStore((s) => s.toggleMaximizeSlot)
  const setCommandPaletteOpen = useWorkspaceStore((s) => s.setCommandPaletteOpen)
  const setRightPanelWidth = useWorkspaceStore((s) => s.setRightPanelWidth)
  const setBottomDockHeight = useWorkspaceStore((s) => s.setBottomDockHeight)
  const applyLiveQuote = useWorkspaceStore((s) => s.applyLiveQuote)
  const openSymbolSearch = useWorkspaceStore((s) => s.openSymbolSearch)
  const setActiveInterval = useWorkspaceStore((s) => s.setActiveInterval)
  const setActiveDrawingTool = useWorkspaceStore((s) => s.setActiveDrawingTool)
  const setReplayPlaying = useWorkspaceStore((s) => s.setReplayPlaying)
  const dismissToast = useWorkspaceStore((s) => s.dismissToast)

  const [draggingHandle, setDraggingHandle] = useState<'right' | 'bottom' | null>(null)
  const dragStartRef = useRef<{ x: number; y: number; startSize: number }>({ x: 0, y: 0, startSize: 0 })
  const pendingSearchCharsRef = useRef<string>('')
  const [timeframeHudOpen, setTimeframeHudOpen] = useState<boolean>(false)
  const [timeframeHudDraft, setTimeframeHudDraft] = useState<string>('')
  const timeframeHudOpenRef = useRef<boolean>(false)
  timeframeHudOpenRef.current = timeframeHudOpen
  const timeframeHudWrapRef = useRef<HTMLDivElement | null>(null)
  const timeframeHudInputRef = useRef<HTMLInputElement | null>(null)

  useEffect(() => {
    if (!symbolSearchOpen) {
      pendingSearchCharsRef.current = ''
    }
  }, [symbolSearchOpen])

  useEffect(() => {
    if (!timeframeHudOpen) return
    if (typeof window !== 'undefined') {
      window.requestAnimationFrame(() => {
        const el = timeframeHudInputRef.current
        if (el) {
          el.focus()
          const len = el.value.length
          el.setSelectionRange(len, len)
        }
      })
    }
    const onPointerDown = (ev: PointerEvent) => {
      if (timeframeHudWrapRef.current && !timeframeHudWrapRef.current.contains(ev.target as Node)) {
        setTimeframeHudOpen(false)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    return () => document.removeEventListener('pointerdown', onPointerDown)
  }, [timeframeHudOpen])

  useEffect(() => {
    if (!timeframeHudOpen || typeof window === 'undefined') return
    const matched = parseQuickIntervalShorthand(timeframeHudDraft)
    if (!matched) return
    const timer = window.setTimeout(() => {
      setActiveInterval(matched.interval)
      setTimeframeHudOpen(false)
      setTimeframeHudDraft('')
    }, 1100)
    return () => window.clearTimeout(timer)
  }, [timeframeHudOpen, timeframeHudDraft, setActiveInterval])

  // 1. Bootstrap SQLite workspace state on startup + listen for cross-window sync events (`BUG-043`)
  useEffect(() => {
    void bootstrap()
  }, [bootstrap])

  useEffect(() => {
    if (!api.isTauriRuntime()) return
    const unlisteners: Array<() => void> = []
    let disposed = false

    void Promise.all([
      listen<{ action: 'start' | 'step' | 'jump' | 'stop'; snapshot?: ReplaySnapshotResponse | null }>(
        'sumi:sync_replay',
        (ev) => {
          useWorkspaceStore.getState().applyRemoteReplaySync(ev.payload)
        },
      ),
      listen<DrawingSyncEvent>('sumi:sync_drawing', (ev) => {
        drawingSyncBus.emit(ev.payload, false)
      }),
      listen<{ ticker: string }>('sumi:sync_symbol', (ev) => {
        const st = useWorkspaceStore.getState()
        if (st.sync.symbol && ev.payload?.ticker) {
          const cur = st.panes[0]?.ticker
          if (cur?.toUpperCase() !== ev.payload.ticker.toUpperCase()) {
            const nextTicker = ev.payload.ticker
            useWorkspaceStore.setState((s) => ({
              panes: s.panes.map((p) => ({
                ...p,
                ticker: nextTicker,
                showVnBands: resolveEffectiveShowVnBands(
                  p.interval,
                  nextTicker,
                  p.vnBandsMode,
                  p.showVnBands,
                ),
              })),
            }))
          }
        }
      }),
      listen<{ centerTimestamp: number; barSpace?: number | null }>('sumi:sync_range', (ev) => {
        if (typeof ev.payload?.centerTimestamp === 'number') {
          timeRangeBus.applyRemote(ev.payload.centerTimestamp, ev.payload.barSpace ?? null)
        }
      }),
      listen<DeepLinkPayload>('sumi:deeplink', (ev) => {
        if (ev.payload?.ticker) {
          useWorkspaceStore.getState().applyDeepLink(ev.payload)
        }
      }),
      listen<{ ticker?: string; healedSplitsBars?: number }>(
        'sumi://unadjusted-synced',
        (ev) => {
          if (ev.payload?.ticker) {
            void useWorkspaceStore.getState().notifySymbolBarsRefreshed([ev.payload.ticker])
          }
        },
      ),
      listen<{ merged?: boolean; syncedAtMs?: number } | null>(
        'sumi://cloud-sync-pulled',
        (ev) => {
          void useWorkspaceStore.getState().handleBackendCloudSyncPulledEvent(ev.payload)
        },
      ),
    ])
      .then((fns) => {
        if (disposed) {
          for (const fn of fns) fn()
        } else {
          unlisteners.push(...fns)
          // Drain any cold-start `sumi://` deep-link queued before React mounted (`W6-01`)
          void api
            .takePendingDeepLink()
            .then((pending) => {
              if (!disposed && pending?.ticker) {
                useWorkspaceStore.getState().applyDeepLink(pending)
              }
            })
            .catch(() => {})
        }
      })
      .catch(() => {
        // Native event plugin unavailable: still drain any cold-start `sumi://` deep-link
        void api
          .takePendingDeepLink()
          .then((pending) => {
            if (!disposed && pending?.ticker) {
              useWorkspaceStore.getState().applyDeepLink(pending)
            }
          })
          .catch(() => {})
      })

    return () => {
      disposed = true
      for (const fn of unlisteners) fn()
    }
  }, [])

  // 2. Live Quote streaming for active watchlist + VNINDEX + real portfolio holdings via Tauri Channel
  const isBlindDrillUnrevealed = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )
  const activeWatchlistTickersKey = useMemo(() => {
    const activeWl = watchlists.find((w) => w.id === activeWatchlistId) ?? watchlists[0]
    const holdingTickers = !isBlindDrillUnrevealed
      ? (realPortfolioOverview?.shield.holdings ?? []).map((h) => h.canonicalTicker)
      : []
    const planNoteTickers = !isBlindDrillUnrevealed
      ? Object.values(symbolPlanNotes)
          .map((n) =>
            resolveCanonicalPlanNoteTicker(n.ticker, {
              holdings: realPortfolioOverview?.shield.holdings,
              watchlists,
            }),
          )
          .filter((t) => t.includes(':'))
      : []
    const combined = Array.from(
      new Set([
        ...(activeWl?.tickers ?? []),
        ...holdingTickers,
        ...planNoteTickers,
        ...(!isBlindDrillUnrevealed ? ['HOSE:VNINDEX'] : []),
      ]),
    )
    return combined
      .filter(
        (t) =>
          Boolean(t) &&
          !t.trim().startsWith('###') &&
          !t.trim().startsWith('MÃ ẨN') &&
          !isSyntheticFormulaTicker(t),
      )
      .join(',')
  }, [
    watchlists,
    activeWatchlistId,
    realPortfolioOverview?.shield.holdings,
    symbolPlanNotes,
    isBlindDrillUnrevealed,
  ])

  useEffect(() => {
    if (!activeWatchlistTickersKey || dataStatus?.offlineMode) return
    const tickers = activeWatchlistTickersKey.split(',').filter(Boolean)
    if (tickers.length === 0) return

    let active = true
    void api.subscribeQuotes(tickers, (quote) => {
      if (active) {
        applyLiveQuote(quote)
      }
    })
    return () => {
      active = false
      void api.unsubscribeQuotes()
    }
  }, [activeWatchlistTickersKey, dataStatus?.offlineMode, applyLiveQuote])

  // 2b. Background Watchlist Alerts, Routine Reminder Dispatcher & Autonomous Post-ATC EOD/Backup Settle (+1.2s startup & 60s heartbeat)
  useEffect(() => {
    if (!api.isTauriRuntime()) return
    const startupSettleTimer = window.setTimeout(() => {
      void useWorkspaceStore.getState().maybeRunAutonomousPostAtcSettle('startup')
    }, 1_200)
    const timer = window.setInterval(() => {
      const st = useWorkspaceStore.getState()
      if (st.replay?.active) return
      if (st.alerts.some((a) => a.status === 'armed')) {
        void st.scanAllWatchlistAlerts(true)
      }
      void st.refreshCompanionData(true).then(() => {
        void useWorkspaceStore.getState().maybeRunPostAtcPersonalFillSync()
      })
      void st.maybeRunAutonomousPostAtcSettle('interval_60s')
    }, 60_000)
    return () => {
      window.clearTimeout(startupSettleTimer)
      window.clearInterval(timer)
    }
  }, [])

  // 2c. 0-Click Cloud Sync Window Lifecycle: `< 1 KB` Remote Check on Focus (>= 45s cooldown) & Flush on Close
  useEffect(() => {
    if (typeof window === 'undefined') return
    const onWindowFocus = () => {
      if (!api.isTauriRuntime()) return
      void useWorkspaceStore.getState().checkAndAutoPullCloudIfNewer()
    }
    const onVisibilityChange = () => {
      if (
        api.isTauriRuntime() &&
        typeof document !== 'undefined' &&
        document.visibilityState === 'visible'
      ) {
        void useWorkspaceStore.getState().checkAndAutoPullCloudIfNewer()
      }
    }
    const onWindowUnload = () => {
      void useWorkspaceStore.getState().flushPendingWritesBeforeUnload()
    }
    window.addEventListener('focus', onWindowFocus)
    window.addEventListener('pagehide', onWindowUnload)
    window.addEventListener('beforeunload', onWindowUnload)
    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', onVisibilityChange)
    }
    return () => {
      window.removeEventListener('focus', onWindowFocus)
      window.removeEventListener('pagehide', onWindowUnload)
      window.removeEventListener('beforeunload', onWindowUnload)
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', onVisibilityChange)
      }
    }
  }, [])

  // 1b. Clamp device-local splitter geometry on window resize & sync `--sumi-agent-open-w` CSS variable
  useEffect(() => {
    if (typeof document !== 'undefined') {
      document.documentElement.style.setProperty(
        '--sumi-agent-open-w',
        `min(${sumiAgentWidth}px, 760px, 60vw)`,
      )
    }
  }, [sumiAgentWidth])

  useEffect(() => {
    if (typeof window === 'undefined') return
    clampGeometryToViewport(window.innerWidth, window.innerHeight)
    const onResize = () => {
      clampGeometryToViewport(window.innerWidth, window.innerHeight)
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [clampGeometryToViewport])

  // 3. Global TradingView Hotkeys (F1 -> Help Guide, ⌘J -> Agent, Alt+C -> Focus AI, Alt+Z / Shift+F / Esc -> Zen Chart, A-Z -> Zero-Drop Symbol Search, 1..9 / , -> Timeframe HUD)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      // Sumi v3.4.0: Global `F1` opens the 5-chapter Vietnamese Help & Guide Modal anywhere!
      if (e.key === 'F1') {
        e.preventDefault()
        const cur = useWorkspaceStore.getState()
        cur.setHelpGuideModalOpen(!cur.helpGuideModalOpen)
        return
      }

      // Sumi v4.5.1: Global `⌘⇧J` / `Ctrl+Shift+J` opens/toggles 100% Full-Screen Multi-Session Sumi AI Workspace!
      if (
        (e.metaKey || e.ctrlKey) &&
        !e.altKey &&
        e.shiftKey &&
        (e.code === 'KeyJ' || e.key.toLowerCase() === 'j')
      ) {
        e.preventDefault()
        useWorkspaceStore.getState().toggleSumiAgentFullscreen()
        return
      }

      // Milestone M6: Global `⌘J` / `Ctrl+J` toggles Sumi Agent Co-Pilot Drawer anywhere!
      if (
        (e.metaKey || e.ctrlKey) &&
        !e.altKey &&
        !e.shiftKey &&
        (e.code === 'KeyJ' || e.key.toLowerCase() === 'j')
      ) {
        e.preventDefault()
        useWorkspaceStore.getState().toggleSumiAgentDrawer()
        return
      }

      const state = useWorkspaceStore.getState()
      const hasOtherModal = Boolean(
        state.commandPaletteOpen ||
          state.helpGuideModalOpen ||
          state.indicatorsModalOpen ||
          state.editingIndicator ||
          state.tradePlannerOpen ||
          state.debriefModalOpen,
      )
      const hasOpenModal = Boolean(state.symbolSearchOpen || hasOtherModal)

      // Global `⌘K` / `Ctrl+K` opens Command Palette even while typing inside SumiAgentDrawer `<textarea>` or `<input>`!
      if (
        (!hasOpenModal || state.commandPaletteOpen) &&
        (e.metaKey || e.ctrlKey) &&
        !e.altKey &&
        !e.shiftKey &&
        (e.code === 'KeyK' || e.key.toLowerCase() === 'k')
      ) {
        e.preventDefault()
        setCommandPaletteOpen(!state.commandPaletteOpen)
        return
      }

      // Sumi v4.3.3: Physical keycode `Alt+C` (`KeyC`, macOS `ç`) & `Alt+Z` (`KeyZ`, macOS `Ω`)
      // work even while typing inside SumiAgentDrawer input/textarea (`inInput === true`)!
      if (!hasOpenModal && !timeframeHudOpenRef.current && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
        if (e.code === 'KeyC') {
          e.preventDefault()
          state.toggleCompanionFocusAi()
          return
        }
        if (e.code === 'KeyZ') {
          e.preventDefault()
          state.toggleZenChartMode()
          return
        }
      }

      const target = e.target as HTMLElement | null
      const inInput = Boolean(
        target &&
          (target.tagName === 'INPUT' ||
            target.tagName === 'TEXTAREA' ||
            target.tagName === 'SELECT' ||
            target.isContentEditable),
      )

      // Escape closes Timeframe Quick-Switch HUD or exits 100% Zen Mode (`[P1-05]`)
      if (e.key === 'Escape') {
        if (timeframeHudOpenRef.current) {
          e.preventDefault()
          timeframeHudOpenRef.current = false
          setTimeframeHudOpen(false)
          setTimeframeHudDraft('')
          return
        }
        const isZenNow =
          (state.uiMode === 'pro' && state.proZenMode) ||
          (state.uiMode === 'companion' && state.companionPreset === 'zen_chart')
        if (
          isZenNow &&
          !hasOpenModal &&
          !state.activeDrawingTool &&
          !state.replaySelectingCut &&
          !(typeof document !== 'undefined' && document.querySelector('dialog[open]'))
        ) {
          e.preventDefault()
          state.toggleZenChartMode()
          return
        }
      }

      // `[P0-04]` Zero-Drop Cold-Start Symbol Search Buffer (`"VCB"` at `25ms/key` while LazySymbolSearchModal chunk is mounting!)
      if (state.symbolSearchOpen && !hasOtherModal && !inInput) {
        if (!e.ctrlKey && !e.metaKey && !e.altKey && /^[a-zA-Z0-9]$/.test(e.key)) {
          e.preventDefault()
          const nextQuery = `${pendingSearchCharsRef.current || state.symbolSearchInitialQuery}${e.key.toUpperCase()}`
          pendingSearchCharsRef.current = nextQuery
          openSymbolSearch(nextQuery)
          return
        }
        if (e.key === 'Backspace') {
          e.preventDefault()
          const nextQuery = (pendingSearchCharsRef.current || state.symbolSearchInitialQuery).slice(0, -1)
          pendingSearchCharsRef.current = nextQuery
          openSymbolSearch(nextQuery)
          return
        }
      }

      // Buffer rapid digits/letters into Timeframe Quick-Switch HUD before its `<input>` mounts/focuses
      if (timeframeHudOpenRef.current && !inInput) {
        if (!e.ctrlKey && !e.metaKey && !e.altKey && /^[a-zA-Z0-9]$/.test(e.key)) {
          e.preventDefault()
          setTimeframeHudDraft((prev) => `${prev}${e.key}`)
          return
        }
        if (e.key === 'Backspace') {
          e.preventDefault()
          setTimeframeHudDraft((prev) => prev.slice(0, -1))
          return
        }
      }

      if (inInput || hasOpenModal || timeframeHudOpenRef.current) {
        return
      }

      // Wave 5: Alt + Enter toggles single-pane maximize in multi-chart mode
      if (e.altKey && !e.ctrlKey && !e.metaKey && e.key === 'Enter') {
        e.preventDefault()
        toggleMaximizeSlot()
        return
      }

      // Drawing hotkeys — match `e.code` so macOS Option+T/H/J/V/F (`†/˙/∆/√/ƒ`) work on physical keyboards (`BUG-021`)!
      if (e.altKey && !e.ctrlKey && !e.metaKey) {
        const k = e.key.toLowerCase()
        if (e.code === 'KeyT' || k === 't') {
          e.preventDefault()
          setActiveDrawingTool('segment')
          return
        }
        if (e.code === 'KeyH' || k === 'h') {
          e.preventDefault()
          setActiveDrawingTool('horizontalStraightLine')
          return
        }
        if (e.code === 'KeyJ' || k === 'j') {
          e.preventDefault()
          setActiveDrawingTool('horizontalRayLine')
          return
        }
        if (e.code === 'KeyV' || k === 'v') {
          e.preventDefault()
          setActiveDrawingTool('verticalStraightLine')
          return
        }
        if (e.code === 'KeyF' || k === 'f') {
          e.preventDefault()
          setActiveDrawingTool('fibonacciLine')
          return
        }
      }

      // TradingView `Shift+F` toggles 100% Fullscreen Zen Chart (`[P1-05]`)
      if (
        e.shiftKey &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        (e.code === 'KeyF' || e.key.toLowerCase() === 'f')
      ) {
        e.preventDefault()
        state.toggleZenChartMode()
        return
      }

      if (e.shiftKey && e.key.toLowerCase() === 'm' && !e.ctrlKey && !e.metaKey) {
        e.preventDefault()
        setActiveDrawingTool('priceDateRange')
        return
      }

      if (e.key === ' ' && state.replay?.active) {
        e.preventDefault()
        setReplayPlaying(!state.replayPlaying)
        return
      }

      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setCommandPaletteOpen(true)
        return
      }

      const inFullscreenAi = Boolean(
        state.sumiAgentOpen && state.sumiAgentViewMode === 'fullscreen',
      )
      if (inFullscreenAi) {
        return
      }

      // `[P0-04]` TradingView signature: typing `,` or digits `1..9` opens Quick Timeframe Switcher HUD (NEVER dumps `"15"` into Symbol Search!)
      if (!e.ctrlKey && !e.metaKey && !e.altKey && (e.key === ',' || /^[1-9]$/.test(e.key))) {
        e.preventDefault()
        const initChar = e.key === ',' ? '' : e.key
        timeframeHudOpenRef.current = true
        setTimeframeHudOpen(true)
        setTimeframeHudDraft(initChar)
        return
      }

      // `[P0-04]` TradingView signature: typing any letter `A–Z` buffers all rapid keystrokes into Symbol Search (`0` dropped chars)!
      if (!e.ctrlKey && !e.metaKey && !e.altKey && /^[a-zA-Z]$/.test(e.key)) {
        e.preventDefault()
        const firstChar = e.key.toUpperCase()
        pendingSearchCharsRef.current = firstChar
        openSymbolSearch(firstChar)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [openSymbolSearch, setActiveDrawingTool, setReplayPlaying, setCommandPaletteOpen, toggleMaximizeSlot])

  // 4. Smooth pointer-based Resizable Split Panes (Right Widgetbar + Bottom Dock)
  useEffect(() => {
    if (!draggingHandle) return
    const onPointerMove = (e: PointerEvent) => {
      if (draggingHandle === 'right') {
        const delta = dragStartRef.current.x - e.clientX
        setRightPanelWidth(dragStartRef.current.startSize + delta)
      } else if (draggingHandle === 'bottom') {
        const delta = dragStartRef.current.y - e.clientY
        setBottomDockHeight(dragStartRef.current.startSize + delta)
      }
    }
    const onPointerUp = () => setDraggingHandle(null)
    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', onPointerUp)
    return () => {
      window.removeEventListener('pointermove', onPointerMove)
      window.removeEventListener('pointerup', onPointerUp)
    }
  }, [draggingHandle, setRightPanelWidth, setBottomDockHeight])

  const isDetachedWindow =
    typeof window !== 'undefined' && Boolean(window.location?.search?.includes('detached=1'))

  const visiblePanes = useMemo(() => {
    if (isBlindDrillUnrevealed) {
      const active = panes.find((p) => p.slotId === activeSlotId) ?? panes[0]
      return active ? [active] : panes.slice(0, 1)
    }
    if (gridLayout === '1') return panes.slice(0, 1)
    if (maximizedSlotId) {
      const target = panes.find((p) => p.slotId === maximizedSlotId)
      if (target) return [target]
    }
    if (gridLayout === '2v' || gridLayout === '2h') return panes.slice(0, 2)
    if (gridLayout === '3') return panes.slice(0, 3)
    return panes.slice(0, 4)
  }, [isBlindDrillUnrevealed, activeSlotId, gridLayout, panes, maximizedSlotId])

  const effectiveGridClass =
    isBlindDrillUnrevealed || gridLayout === '1' || (maximizedSlotId && visiblePanes.length === 1)
      ? 'grid-cols-1 grid-rows-1'
      : gridLayout === '2v'
        ? 'grid-cols-2 grid-rows-1'
        : gridLayout === '2h'
          ? 'grid-cols-1 grid-rows-2'
          : 'grid-cols-2 grid-rows-2'

  const isZenActive =
    !isDetachedWindow &&
    ((uiMode === 'pro' && proZenMode) ||
      (uiMode === 'companion' && companionPreset === 'zen_chart'))
  const matchedTimeframeHud = parseQuickIntervalShorthand(timeframeHudDraft)

  return (
    <div
      className="flex flex-col w-screen h-screen overflow-hidden"
      style={{ backgroundColor: 'var(--tv-bg-chart)', color: 'var(--tv-text-primary)' }}
    >
      {/* 38px Supercharts Top Header (hidden in 100% Zen Mode `[P1-05]`) */}
      {!isZenActive && <TopHeader />}

      {/* Main Workstation Body: 3 Clean Workspaces (`🧭 Hôm Nay` · `📈 Phân Tích & Lọc Mã` · `🧪 Luyện Tập & Lab`) + True Flex `⌘J` Sumi AI Column + 42px Right Activity Rail */}
      <div className="relative flex flex-1 min-h-0 overflow-hidden">
        {uiMode === 'companion' && !isDetachedWindow ? (
          <>
            <CompanionHomePanel />
            {!isZenActive && <SumiAgentDrawer />}
          </>
        ) : uiMode === 'lab' && !isDetachedWindow ? (
          <>
            <Suspense fallback={null}>
              <LazyLabWorkspacePanel />
            </Suspense>
            {!isZenActive && <SumiAgentDrawer />}
          </>
        ) : (
          <div className="flex flex-1 min-h-0 overflow-hidden relative">
            {/* 42px Left Drawing Rail (37+ tools, collapsible) */}
            {!proZenMode && <LeftDrawingRail />}

            {/* Center Workspace Column */}
            <main className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
              {/* Yumeko Read-Only Top-Down Context Strip (VM01 -> HP01 -> DN01 -> DM01 + as_of PIT + KT01) */}
              {!proZenMode && <TopDownContextStrip />}

              {/* Multi-Chart Viewport Grid (1 / 2v / 2h / 3 / 4) + Alt+Enter Single-Pane Maximize */}
              <div
                className={
                  !proZenMode && bottomDockOpen && (bottomDockMaximized || bottomDockFullTableMode)
                    ? 'hidden'
                    : 'relative flex flex-1 min-w-0 min-h-0 overflow-hidden'
                }
              >
                <div className={`relative grid ${effectiveGridClass} flex-1 min-w-0 min-h-0 overflow-hidden`}>
                  {maximizedSlotId && gridLayout !== '1' && (
                    <button
                      type="button"
                      onClick={() => toggleMaximizeSlot(maximizedSlotId)}
                      className="absolute top-1.5 left-1/2 -translate-x-1/2 z-30 min-h-[26px] px-2.5 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 shadow-lg cursor-pointer"
                      title={`Thu gọn về lưới đa biểu đồ (${formatShortcut('Enter', { alt: true })})`}
                    >
                      Đang phóng to 1 ô · Nhấn để khôi phục lưới ({formatShortcut('Enter', { alt: true })})
                    </button>
                  )}
                  {visiblePanes.map((pane, idx) => (
                    <div
                      key={pane.slotId}
                      className={`min-w-0 min-h-0 overflow-hidden ${
                        !maximizedSlotId && gridLayout === '3' && idx === 0 ? 'row-span-2' : ''
                      }`}
                    >
                      <KLineViewport
                        pane={pane}
                        isActive={pane.slotId === activeSlotId}
                        isMultiPane={gridLayout !== '1'}
                        gridLayout={gridLayout}
                        onActivate={() => setActiveSlotId(pane.slotId)}
                      />
                    </div>
                  ))}
                </div>
              </div>

              {/* Dedicated 32px Causal Bar Replay Strip (`0px` overlap on `<canvas>` / bottom sub-panes, `[P1-VISION-05]`) */}
              <ReplayControlBar dockPosition="bottom-strip" />

              {/* Horizontal Resize Handle for Bottom Trading Dock */}
              {!proZenMode && bottomDockOpen && !bottomDockMaximized && !bottomDockFullTableMode && (
                <div
                  role="separator"
                  tabIndex={0}
                  aria-orientation="horizontal"
                  aria-label="Kéo thay đổi chiều cao thanh giao dịch dưới"
                  aria-valuemin={150}
                  aria-valuemax={540}
                  aria-valuenow={bottomDockHeight}
                  className="split-handle-h"
                  data-dragging={draggingHandle === 'bottom'}
                  onPointerDown={(e) => {
                    dragStartRef.current = { x: e.clientX, y: e.clientY, startSize: bottomDockHeight }
                    setDraggingHandle('bottom')
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'ArrowUp') {
                      e.preventDefault()
                      setBottomDockHeight(bottomDockHeight + 24)
                    } else if (e.key === 'ArrowDown') {
                      e.preventDefault()
                      setBottomDockHeight(bottomDockHeight - 24)
                    }
                  }}
                />
              )}

              {/* Bottom Trading Dock (Real Portfolio & Forensics / Paper Trading VN T+2 / Screener / RRG) */}
              {!proZenMode && <BottomTradingDock />}
            </main>

            {/* Vertical Resize Handle for Right Widgetbar */}
            {!proZenMode && rightPanelOpen && (
              <div
                role="separator"
                tabIndex={0}
                aria-orientation="vertical"
                aria-label="Kéo thay đổi độ rộng bảng Watchlist"
                aria-valuemin={220}
                aria-valuemax={460}
                aria-valuenow={rightPanelWidth}
                className="split-handle-v"
                data-dragging={draggingHandle === 'right'}
                onPointerDown={(e) => {
                  dragStartRef.current = { x: e.clientX, y: e.clientY, startSize: rightPanelWidth }
                  setDraggingHandle('right')
                }}
                onKeyDown={(e) => {
                  if (e.key === 'ArrowLeft') {
                    e.preventDefault()
                    setRightPanelWidth(rightPanelWidth + 24)
                  } else if (e.key === 'ArrowRight') {
                    e.preventDefault()
                    setRightPanelWidth(rightPanelWidth - 24)
                  }
                }}
              />
            )}

            {/* Right Widgetbar Content Column (Watchlist / Alerts / Objects / Co-Pilot / Yumeko) */}
            {!proZenMode && rightPanelOpen && <RightWidgetBar showActivityRail={false} />}

            {/* True Flex `Sumi AI (⌘J)` Side Column (`0%` Y-Axis Overlap, immediately left of the 42px Right Activity Rail!) */}
            {!isDetachedWindow && !proZenMode && <SumiAgentDrawer />}

            {/* Always-Visible 42px TradingView Right Activity Rail (6 crisp 28×28px tools in 1 click) */}
            {!proZenMode && <RightActivityRail />}
          </div>
        )}
      </div>

      {/* TradingView-Style Quick Timeframe Switcher HUD (`1..9` / `,` on chart, `[P0-04]`) */}
      {timeframeHudOpen && (
        <div
          ref={timeframeHudWrapRef}
          data-testid="timeframe-quick-hud"
          role="dialog"
          aria-label="Đổi nhanh khung thời gian biểu đồ"
          className="fixed top-14 left-1/2 -translate-x-1/2 z-50 w-[320px] rounded-lg p-3 shadow-2xl space-y-2.5 text-[11.5px]"
          style={{
            backgroundColor: 'var(--tv-bg-elevated)',
            border: '1px solid var(--tv-accent)',
            color: 'var(--tv-text-primary)',
          }}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="font-bold text-[12px]">⏱ Đổi khung thời gian</span>
            <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
              Enter áp dụng · Esc hủy
            </span>
          </div>
          <form
            className="flex items-center gap-1.5"
            onSubmit={(e) => {
              e.preventDefault()
              if (!matchedTimeframeHud) return
              setActiveInterval(matchedTimeframeHud.interval)
              setTimeframeHudOpen(false)
              setTimeframeHudDraft('')
            }}
          >
            <input
              ref={timeframeHudInputRef}
              type="text"
              data-testid="timeframe-quick-hud-input"
              aria-label="Nhập mã khung thời gian (VD: 15, 1h, 4h, 1D, 1W)"
              value={timeframeHudDraft}
              onChange={(e) => setTimeframeHudDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault()
                  e.stopPropagation()
                  setTimeframeHudOpen(false)
                  setTimeframeHudDraft('')
                }
              }}
              placeholder="VD: 1, 5, 15, 30, 60/1h, 240/4h, 1D, 1W..."
              className="flex-1 min-w-0 h-[30px] px-2.5 rounded text-[13px] font-bold tabular-nums"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            />
            <button
              type="submit"
              disabled={!matchedTimeframeHud}
              className="min-w-[28px] min-h-[30px] px-3 rounded text-[11.5px] font-bold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-45 shrink-0"
            >
              Áp dụng
            </button>
          </form>
          <div className="text-[11px] min-h-[16px]" style={{ color: matchedTimeframeHud ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)' }}>
            {matchedTimeframeHud
              ? `→ Khung giờ: ${matchedTimeframeHud.labelVi}`
              : 'Gõ số phút (1, 5, 15, 30, 60, 240) hoặc 1h, 4h, 1D, 1W, 1M'}
          </div>
          <div className="flex flex-wrap gap-1 pt-1 border-t" style={{ borderColor: 'var(--tv-border)' }}>
            {ALL_INTERVALS.map((iv) => (
              <button
                key={iv.key}
                type="button"
                onClick={() => {
                  setActiveInterval(iv.key)
                  setTimeframeHudOpen(false)
                  setTimeframeHudDraft('')
                }}
                className="min-w-[30px] min-h-[26px] px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
                style={{
                  backgroundColor:
                    matchedTimeframeHud?.interval === iv.key ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                  borderColor:
                    matchedTimeframeHud?.interval === iv.key ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color:
                    matchedTimeframeHud?.interval === iv.key ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                }}
              >
                {iv.label}
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Native <dialog> Modals (lazy-loaded on demand) */}
      <Suspense fallback={null}>
        {commandPaletteOpen && <LazyCommandPaletteModal />}
        {helpGuideModalOpen && <LazyHelpAndGuideModal />}
        {symbolSearchOpen && <LazySymbolSearchModal />}
        {indicatorsModalOpen && <LazyIndicatorsModal />}
        {hasEditingIndicator && <LazyIndicatorSettingsModal />}
        {tradePlannerOpen && <LazyTradePlannerModal />}
        {debriefModalOpen && <LazySessionDebriefModal />}
      </Suspense>

      {/* Non-intrusive Workspace-Aware Top-Floating HUD Toast Stack (`[P2-03]`: clears TopHeader, TopDownContextStrip, [+ Kế hoạch @MÃ] pill, LabToolTabs, LabDescriptionBar, ReplayControlBar, LeftRail, CompanionHomePanel, RightWidgetBar, Split-Dock & Blind Dojo PaperBrokerTab!) */}
      {toasts.length > 0 && (
        <div
          role="region"
          aria-label="Thông báo hệ thống"
          aria-live="polite"
          data-testid="workstation-toast-stack"
          className={`fixed ${resolveWorkstationToastPositionClasses({
            uiMode,
            replayBarVisible: Boolean(replay?.active || replaySelectingCut),
            companionZen: companionPreset === 'zen_chart',
            sumiAgentOpen,
            activeLabTool,
          })} -translate-x-1/2 z-[110] flex flex-col items-center gap-1.5 w-max max-w-[min(340px,calc(100vw-72px))] pointer-events-none`}
        >
          {toasts.map((t) => (
            <div
              key={t.id}
              className="pointer-events-auto flex items-center justify-between gap-2 px-3 py-2 rounded-md shadow-xl text-[12px]"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: `1px solid ${
                    t.kind === 'error'
                      ? '#F23645'
                      : t.kind === 'success'
                        ? '#047857'
                        : t.kind === 'warning'
                          ? 'var(--tv-warn-text)'
                          : 'var(--tv-accent)'
                }`,
                color: 'var(--tv-text-primary)',
              }}
            >
              <span>{t.message}</span>
              <button
                type="button"
                aria-label="Đóng thông báo"
                className="min-w-[26px] min-h-[26px] inline-flex items-center justify-center border-0 bg-transparent cursor-pointer text-[var(--tv-text-secondary)] hover:text-[var(--tv-text-primary)]"
                onClick={() => dismissToast(t.id)}
              >
                ×
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

export default App
