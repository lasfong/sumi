import React, { Suspense, useEffect, useMemo, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import * as api from './api/tauri'
import { KLineViewport } from './chart/KLineViewport'
import { timeRangeBus } from './chart/crosshairBus'
import { drawingSyncBus, type DrawingSyncEvent } from './chart/drawingSyncBus'
import type { DeepLinkPayload, ReplaySnapshotResponse } from './types/market'
import { BottomTradingDock } from './components/BottomTradingDock'
import { CompanionHomePanel } from './components/CompanionHomePanel'
import { LeftDrawingRail } from './components/LeftDrawingRail'
import { ReplayControlBar } from './components/ReplayControlBar'
import { RightWidgetBar } from './components/RightWidgetBar'
import { SumiAgentDrawer, SumiGlobalQuickAskStrip } from './components/SumiAgentDrawer'
import { TopDownContextStrip } from './components/TopDownContextStrip'
import { TopHeader } from './components/TopHeader'
import { useWorkspaceStore } from './store/workspaceStore'
import { formatShortcut } from './utils/platform'
import {
  isSyntheticFormulaTicker,
  resolveCanonicalPlanNoteTicker,
  resolveEffectiveShowVnBands,
} from './utils/vnMarket'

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
  const toasts = useWorkspaceStore((s) => s.toasts)
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const companionPreset = useWorkspaceStore((s) => s.companionPreset)
  const sumiAgentOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const sumiAgentWidth = useWorkspaceStore((s) => s.sumiAgentWidth)
  const sumiAgentViewMode = useWorkspaceStore((s) => s.sumiAgentViewMode)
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
  const setActiveDrawingTool = useWorkspaceStore((s) => s.setActiveDrawingTool)
  const setReplayPlaying = useWorkspaceStore((s) => s.setReplayPlaying)
  const dismissToast = useWorkspaceStore((s) => s.dismissToast)

  const [draggingHandle, setDraggingHandle] = useState<'right' | 'bottom' | null>(null)
  const dragStartRef = useRef<{ x: number; y: number; startSize: number }>({ x: 0, y: 0, startSize: 0 })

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
    const onResize = () => {
      clampGeometryToViewport(window.innerWidth, window.innerHeight)
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [clampGeometryToViewport])

  // 3. Global TradingView Hotkeys (F1 -> Help Guide, ⌘J -> Agent, Alt+C -> Focus AI, Alt+Z -> Zen Chart, Alt+T/H/V/F -> Draw, Space -> Replay)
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
      const hasOpenModal = Boolean(
        state.symbolSearchOpen ||
          state.commandPaletteOpen ||
          state.helpGuideModalOpen ||
          state.indicatorsModalOpen ||
          state.editingIndicator ||
          state.tradePlannerOpen ||
          state.debriefModalOpen,
      )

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
      if (!hasOpenModal && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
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
      const inInput =
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable)
      if (inInput || hasOpenModal) {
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

      // TradingView signature: typing any alphanumeric character opens Symbol Search immediately!
      if (!e.ctrlKey && !e.metaKey && !e.altKey && /^[a-zA-Z0-9]$/.test(e.key)) {
        e.preventDefault()
        openSymbolSearch(e.key.toUpperCase())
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

  return (
    <div
      className="flex flex-col w-screen h-screen overflow-hidden"
      style={{ backgroundColor: 'var(--tv-bg-chart)', color: 'var(--tv-text-primary)' }}
    >
      {/* 38px Supercharts Top Header */}
      <TopHeader />

      {/* Main Workstation Body: 3 Clean Workspaces (`🧭 Hôm Nay` · `📈 Phân Tích & Lọc Mã` · `🧪 Luyện Tập & Lab`) + Unified Slide-Over `⌘J` Sumi AI Chat Box */}
      <div className="relative flex flex-1 min-h-0 overflow-hidden">
        {uiMode === 'companion' && !isDetachedWindow ? (
          <CompanionHomePanel />
        ) : uiMode === 'lab' && !isDetachedWindow ? (
          <Suspense fallback={null}>
            <LazyLabWorkspacePanel />
          </Suspense>
        ) : (
          <div className="flex flex-1 min-h-0 overflow-hidden relative">
            {/* 42px Left Drawing Rail (37+ tools, collapsible) */}
            {!proZenMode && <LeftDrawingRail />}

            {/* Center Workspace Column */}
            <main className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
              {/* Causal Bar Replay Floating Control Strip (when active) */}
              <ReplayControlBar />

              {/* Yumeko Read-Only Top-Down Context Strip (VM01 -> HP01 -> DN01 -> DM01 + as_of PIT + KT01) */}
              {!proZenMode && <TopDownContextStrip />}

              {/* Multi-Chart Viewport Grid (1 / 2v / 2h / 3 / 4) + Alt+Enter Single-Pane Maximize */}
              <div
                className={
                  !proZenMode && bottomDockOpen && (bottomDockMaximized || bottomDockFullTableMode)
                    ? 'hidden'
                    : `relative grid ${effectiveGridClass} flex-1 min-w-0 min-h-0 overflow-hidden`
                }
              >
                {maximizedSlotId && gridLayout !== '1' && (
                  <button
                    type="button"
                    onClick={() => toggleMaximizeSlot(maximizedSlotId)}
                    className="absolute top-1.5 left-1/2 -translate-x-1/2 z-30 px-2.5 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 shadow-lg cursor-pointer"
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

            {/* Right Widgetbar (Theo dõi Realtime + Chẩn đoán Nhanh + Cảnh báo + Yumeko) */}
            {!proZenMode && rightPanelOpen && <RightWidgetBar />}
          </div>
        )}

        {/* Unified Full-Height Resizable Slide-Over Sumi AI Chat Box (`⌘J`, `Esc` / `[—]` to collapse) */}
        {!isDetachedWindow && <SumiAgentDrawer />}
      </div>

      {/* Shared 40px Tier-1 Global Sumi AI Quick Ask Strip on `📈 Phân Tích`, `🧪 Luyện Tập & Lab`, and Companion Zen Chart */}
      {!isDetachedWindow &&
        !sumiAgentOpen &&
        !proZenMode &&
        !(uiMode === 'companion' && companionPreset !== 'zen_chart') && (
          <SumiGlobalQuickAskStrip />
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

      {/* Non-intrusive Toast Stack (bottom-right, GPU-composited translateX left of SumiAgentDrawer in drawer mode) */}
      {toasts.length > 0 && (
        <div
          role="region"
          aria-label="Thông báo hệ thống"
          aria-live="polite"
          data-testid="workstation-toast-stack"
          className="fixed bottom-4 right-4 z-50 flex flex-col gap-1.5 max-w-sm pointer-events-none transition-transform duration-150 motion-reduce:transition-none"
          style={{
            transform:
              sumiAgentOpen && sumiAgentViewMode !== 'fullscreen'
                ? 'translateX(calc(-1 * var(--sumi-agent-open-w, 380px)))'
                : 'translateX(0)',
          }}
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
                        ? '#089981'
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
                className="border-0 bg-transparent cursor-pointer text-[var(--tv-text-secondary)] hover:text-[var(--tv-text-primary)]"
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
