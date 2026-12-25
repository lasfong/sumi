import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Briefcase, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Compass, Maximize2, Minimize2, Radar, ShieldCheck } from 'lucide-react'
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
    fullTitle: 'Danh Mục Thật & Giải Phẫu 2021–2026 (141 Chiến Dịch)',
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
  const bottomDockTab = useWorkspaceStore((s) => s.bottomDockTab)
  const replayActive = useWorkspaceStore((s) => Boolean(s.replay?.active))

  const setBottomDockOpen = useWorkspaceStore((s) => s.setBottomDockOpen)
  const setBottomDockMaximized = useWorkspaceStore((s) => s.setBottomDockMaximized)
  const toggleBottomDockFullTableMode = useWorkspaceStore((s) => s.toggleBottomDockFullTableMode)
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

  const isFullTable = bottomDockOpen && bottomDockFullTableMode

  const heightStyle: React.CSSProperties = !bottomDockOpen
    ? { height: 32 }
    : isFullTable
      ? {}
      : bottomDockMaximized
        ? { height: 'min(62vh, calc(100vh - 300px))' }
        : { height: bottomDockHeight, maxHeight: 'calc(100vh - 300px)' }

  return (
    <section
      aria-label="Thanh giao dịch, Backtest và Bộ lọc cổ phiếu"
      className={
        isFullTable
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
            className="tv-icon-btn w-5 h-6 shrink-0"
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
            title="Xem tiếp Sổ Tiền Kiểm & Đài Khảo Nghiệm 16 Năm"
            onClick={() => scrollTabsBy(220)}
            className="tv-icon-btn w-5 h-6 shrink-0"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
        )}

        <div className="flex items-center gap-1 shrink-0">
          {bottomDockOpen && (
            <button
              type="button"
              data-testid="dock-toggle-hide-chart-btn"
              aria-pressed={bottomDockFullTableMode}
              onClick={toggleBottomDockFullTableMode}
              className="px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer whitespace-nowrap"
              style={{
                backgroundColor: bottomDockFullTableMode
                  ? '#2962FF'
                  : 'rgba(41, 98, 255, 0.12)',
                borderColor: 'rgba(41, 98, 255, 0.45)',
                color: bottomDockFullTableMode ? '#FFFFFF' : 'var(--tv-accent-text)',
              }}
              title={
                bottomDockFullTableMode
                  ? 'Hiện lại Đồ thị phía trên'
                  : 'Ẩn tạm Đồ thị để mở rộng Full bảng 100% chiều cao cho Bộ lọc / RRG / 141 Chiến dịch (nhấp đúp dòng hoặc bấm 📍 Chart tự mở lại đồ thị)'
              }
            >
              {bottomDockFullTableMode ? '📈 Hiện lại Đồ thị' : '⤢ Ẩn đồ thị · Full bảng'}
            </button>
          )}
          {bottomDockOpen && !bottomDockFullTableMode && (
            <button
              type="button"
              aria-label={bottomDockMaximized ? 'Thu về kích thước thường' : 'Phóng to bảng dưới'}
              className="tv-icon-btn w-6 h-6"
              onClick={() => setBottomDockMaximized(!bottomDockMaximized)}
              title={bottomDockMaximized ? 'Thu về kích thước thường' : 'Phóng to bảng dưới'}
            >
              {bottomDockMaximized ? <Minimize2 className="w-3.5 h-3.5" /> : <Maximize2 className="w-3.5 h-3.5" />}
            </button>
          )}
          <button
            type="button"
            aria-label={bottomDockOpen ? 'Thu gọn bảng dưới' : 'Mở rộng bảng dưới'}
            className="tv-icon-btn w-6 h-6"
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
