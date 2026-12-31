import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Briefcase, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Compass, Maximize2, Minimize2, Radar, ShieldCheck } from 'lucide-react'
import { computeRenderedSplitBottomDockHeight } from '../store/layoutGeometryPersistence'
import { useWorkspaceStore } from '../store/workspaceStore'
import type { BottomDockTab } from '../types/market'
import { MarketBreadthRrgTab } from './dock/MarketBreadthRrgTab'
import { PaperBrokerTab } from './dock/PaperBrokerTab'
import { RealPortfolioAndForensicsTab } from './dock/RealPortfolioAndForensicsTab'
import { StockScreenerTab } from './dock/StockScreenerTab'

const LIVE_DOCK_TABS: Array<{
  id: BottomDockTab
  label: string
  fullTitle: string
  Icon: React.ComponentType<{ className?: string }>
}> = [
  {
    id: 'real_portfolio',
    label: 'Danh Mục & 141 Chiến Dịch',
    fullTitle: 'Danh Mục & Giải Phẫu 2021–2026 (141 Chiến Dịch)',
    Icon: ShieldCheck,
  },
  {
    id: 'screener',
    label: 'Bộ Lọc QMV',
    fullTitle: 'Bộ lọc Kỹ thuật QMV (Screener 2 Bước)',
    Icon: Radar,
  },
  {
    id: 'breadth',
    label: 'Bản Đồ Ngành RRG',
    fullTitle: 'Thị trường & Bản đồ Xoay tua Ngành RRG (Heatmap)',
    Icon: Compass,
  },
]

const REPLAY_PAPER_TAB = {
  id: 'paper' as BottomDockTab,
  label: 'Sổ Lệnh Tập Replay T+2',
  fullTitle: 'Sổ Lệnh Tập Replay T+2 (Chỉ hiện khi đang bật tua lịch sử)',
  Icon: Briefcase,
}

export const BottomTradingDock: React.FC = () => {
  const bottomDockOpen = useWorkspaceStore((s) => s.bottomDockOpen)
  const bottomDockMaximized = useWorkspaceStore((s) => s.bottomDockMaximized)
  const bottomDockFullTableMode = useWorkspaceStore((s) => s.bottomDockFullTableMode)
  const bottomDockHeight = useWorkspaceStore((s) => s.bottomDockHeight)
  const bottomDockResizedInSession = useWorkspaceStore((s) => s.bottomDockResizedInSession)
  const bottomDockTab = useWorkspaceStore((s) => s.bottomDockTab)
  const replayActive = useWorkspaceStore((s) => Boolean(s.replay?.active))

  const setBottomDockOpen = useWorkspaceStore((s) => s.setBottomDockOpen)
  const setBottomDockMaximized = useWorkspaceStore((s) => s.setBottomDockMaximized)
  const setBottomDockTab = useWorkspaceStore((s) => s.setBottomDockTab)

  const dockTabs = useMemo(
    () => (replayActive ? [...LIVE_DOCK_TABS, REPLAY_PAPER_TAB] : LIVE_DOCK_TABS),
    [replayActive],
  )
  const effectiveDockTab: BottomDockTab = dockTabs.some((t) => t.id === bottomDockTab)
    ? bottomDockTab
    : 'real_portfolio'

  const tabListRef = useRef<HTMLDivElement | null>(null)
  const [hasScrollLeft, setHasScrollLeft] = useState(false)
  const [hasScrollRight, setHasScrollRight] = useState(false)

  const updateTabScrollState = useCallback(() => {
    const el = tabListRef.current
    if (!el) return
    setHasScrollLeft(el.scrollLeft > 2)
    setHasScrollRight(el.scrollLeft + el.clientWidth < el.scrollWidth - 2)
  }, [])

  useEffect(() => {
    updateTabScrollState()
    const el = tabListRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => updateTabScrollState())
    ro.observe(el)
    return () => ro.disconnect()
  }, [updateTabScrollState])

  const scrollTabsBy = (deltaPx: number) => {
    const el = tabListRef.current
    if (!el) return
    el.scrollBy({ left: deltaPx, behavior: 'smooth' })
  }

  const [viewportH, setViewportH] = useState<number>(() =>
    typeof window !== 'undefined' && window.innerHeight > 0 ? window.innerHeight : 900,
  )

  useEffect(() => {
    if (typeof window === 'undefined') return
    const onResize = () => {
      if (window.innerHeight > 0) setViewportH(window.innerHeight)
    }
    onResize()
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])

  const isDockMaximized = bottomDockOpen && (bottomDockMaximized || bottomDockFullTableMode)
  const clampedSplitDockHeight = computeRenderedSplitBottomDockHeight({
    persistedOrCurrentHeight: bottomDockHeight,
    viewportH,
    replayActive,
    userResizedInCurrentSession: bottomDockResizedInSession,
    isSsr: typeof window === 'undefined',
  })

  const heightStyle: React.CSSProperties = !bottomDockOpen
    ? { height: 32 }
    : isDockMaximized
      ? {}
      : { height: clampedSplitDockHeight }

  return (
    <section
      aria-label="Thanh Danh mục, Bộ lọc QMV và Bản đồ ngành RRG"
      className={
        isDockMaximized
          ? 'flex flex-col flex-1 min-h-0 overflow-hidden'
          : 'flex flex-col shrink-0 overflow-hidden'
      }
      style={{
        ...heightStyle,
        backgroundColor: 'var(--tv-bg-panel)',
        borderTop: '1px solid var(--tv-border)',
      }}
    >
      {/* Dock Tab Bar */}
      <div
        className="flex items-center justify-between px-2 shrink-0 gap-1"
        style={{ height: 32, borderBottom: bottomDockOpen ? '1px solid var(--tv-border)' : 'none' }}
      >
        {hasScrollLeft && (
          <button
            type="button"
            aria-label="Cuộn thanh công cụ sang trái"
            title="Cuộn sang các tab bên trái"
            onClick={() => scrollTabsBy(-220)}
            className="tv-icon-btn min-w-[24px] min-h-[24px] !w-[24px] !h-[24px] shrink-0"
          >
            <ChevronLeft className="w-3.5 h-3.5" />
          </button>
        )}
        <div className="relative flex-1 min-w-0 h-full flex items-center">
          <div
            ref={tabListRef}
            role="tablist"
            aria-label="Các công cụ giao dịch"
            onScroll={updateTabScrollState}
            className="flex items-center h-full gap-1 w-full min-w-0 overflow-x-auto no-scrollbar"
            onKeyDown={(e) => {
              if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft' && e.key !== 'Home' && e.key !== 'End') return
              e.preventDefault()
              const idx = dockTabs.findIndex((t) => t.id === effectiveDockTab)
              const nextIdx =
                e.key === 'Home'
                  ? 0
                  : e.key === 'End'
                    ? dockTabs.length - 1
                    : (idx + (e.key === 'ArrowRight' ? 1 : -1) + dockTabs.length) % dockTabs.length
              const nextTab = dockTabs[nextIdx]
              if (!nextTab) return
              setBottomDockTab(nextTab.id)
              if (typeof document !== 'undefined') {
                const btn = document.getElementById(`dock-tab-${nextTab.id}`)
                btn?.focus()
                btn?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
              }
            }}
          >
            {dockTabs.map(({ id, label, fullTitle, Icon }) => (
              <button
                key={id}
                type="button"
                role="tab"
                id={`dock-tab-${id}`}
                title={fullTitle}
                tabIndex={effectiveDockTab === id ? 0 : -1}
                aria-selected={bottomDockOpen && effectiveDockTab === id}
                className="tv-tab !px-2.5 !gap-1 text-[11.5px] shrink-0"
                onClick={(e) => {
                  setBottomDockTab(id)
                  e.currentTarget.scrollIntoView({ block: 'nearest', inline: 'nearest' })
                }}
              >
                <Icon className="w-3.5 h-3.5 shrink-0" />
                <span>{label}</span>
              </button>
            ))}
          </div>
          {hasScrollLeft && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute left-0 top-0 bottom-0 w-5"
              style={{
                background: 'linear-gradient(to right, var(--tv-bg-panel), transparent)',
              }}
            />
          )}
          {hasScrollRight && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute right-0 top-0 bottom-0 w-6"
              style={{
                background: 'linear-gradient(to left, var(--tv-bg-panel), transparent)',
              }}
            />
          )}
        </div>
        {hasScrollRight && (
          <button
            type="button"
            aria-label="Cuộn thanh công cụ sang phải"
            title="Cuộn sang các tab bên phải"
            onClick={() => scrollTabsBy(220)}
            className="tv-icon-btn min-w-[24px] min-h-[24px] !w-[24px] !h-[24px] shrink-0"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
        )}

        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            data-testid="dock-maximize-toggle-btn"
            aria-pressed={isDockMaximized}
            aria-label={
              isDockMaximized
                ? 'Thu về khung chia đôi cùng đồ thị'
                : 'Phóng to toàn khung bảng phân tích (ẩn tạm đồ thị)'
            }
            data-active={isDockMaximized}
            className="tv-icon-btn !w-[24px] !h-[24px]"
            style={
              isDockMaximized
                ? {
                    backgroundColor: 'var(--tv-accent-soft)',
                    color: 'var(--tv-accent-text)',
                    border: '1px solid var(--tv-accent)',
                  }
                : undefined
            }
            onClick={() => setBottomDockMaximized(!isDockMaximized)}
            title={
              isDockMaximized
                ? 'Thu về khung chia đôi cùng đồ thị (nhấp đúp dòng mã hoặc bấm 📍 Chart cũng tự hiện lại đồ thị)'
                : 'Phóng to bảng phân tích 100% chiều cao (ẩn tạm đồ thị phía trên)'
            }
          >
            {isDockMaximized ? (
              <Minimize2 className="w-3.5 h-3.5" />
            ) : (
              <Maximize2 className="w-3.5 h-3.5" />
            )}
          </button>
          <button
            type="button"
            data-testid="dock-collapse-toggle-btn"
            aria-label={bottomDockOpen ? 'Thu gọn bảng dưới' : 'Mở rộng bảng dưới'}
            className="tv-icon-btn !w-[24px] !h-[24px]"
            onClick={() => setBottomDockOpen(!bottomDockOpen)}
            title={bottomDockOpen ? 'Thu gọn bảng dưới' : 'Mở rộng bảng dưới'}
          >
            {bottomDockOpen ? <ChevronDown className="w-4 h-4" /> : <ChevronUp className="w-4 h-4" />}
          </button>
        </div>
      </div>

      {/* Active Tab Panel */}
      {bottomDockOpen && (
        <div role="tabpanel" aria-labelledby={`dock-tab-${effectiveDockTab}`} className="flex-1 min-h-0 overflow-hidden">
          {effectiveDockTab === 'real_portfolio' && <RealPortfolioAndForensicsTab />}
          {effectiveDockTab === 'paper' && <PaperBrokerTab />}
          {effectiveDockTab === 'screener' && <StockScreenerTab />}
          {effectiveDockTab === 'breadth' && <MarketBreadthRrgTab />}
        </div>
      )}
    </section>
  )
}
