import React, { useEffect, useRef, useState } from 'react'
import { ChevronRight, ChevronsLeft, ChevronsRight, Eye, EyeOff, Lock, Magnet, Trash2, Unlock } from 'lucide-react'
import { ALL_DRAWING_TOOLS_COUNT, DRAWING_TOOL_GROUPS, DrawingToolIcon } from '../chart/drawingIcons'
import { useWorkspaceStore } from '../store/workspaceStore'

export const LeftDrawingRail: React.FC = () => {
  const activeDrawingTool = useWorkspaceStore((s) => s.activeDrawingTool)
  const magnetMode = useWorkspaceStore((s) => s.magnetMode)
  const drawingsLocked = useWorkspaceStore((s) => s.drawingsLocked)
  const drawingsHidden = useWorkspaceStore((s) => s.drawingsHidden)
  const leftRailCollapsed = useWorkspaceStore((s) => s.leftRailCollapsed)

  const setActiveDrawingTool = useWorkspaceStore((s) => s.setActiveDrawingTool)
  const setMagnetMode = useWorkspaceStore((s) => s.setMagnetMode)
  const toggleDrawingsLocked = useWorkspaceStore((s) => s.toggleDrawingsLocked)
  const toggleDrawingsHidden = useWorkspaceStore((s) => s.toggleDrawingsHidden)
  const triggerClearDrawings = useWorkspaceStore((s) => s.triggerClearDrawings)
  const setLeftRailCollapsed = useWorkspaceStore((s) => s.setLeftRailCollapsed)

  // Remember last selected tool per group just like TradingView Supercharts
  const [groupChoice, setGroupChoice] = useState<Record<string, string>>(() =>
    Object.fromEntries(DRAWING_TOOL_GROUPS.map((g) => [g.id, g.defaultTool])),
  )
  const [openGroupId, setOpenGroupId] = useState<string | null>(null)
  const [popoverTop, setPopoverTop] = useState<number>(48)
  const railRef = useRef<HTMLElement | null>(null)
  const flyoutRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    const el = flyoutRef.current
    if (!el || !openGroupId || typeof window === 'undefined') return
    const rect = el.getBoundingClientRect()
    const winH = window.innerHeight || 760
    if (rect.bottom > winH - 8) {
      setPopoverTop(Math.max(42, Math.round(winH - rect.height - 8)))
    }
  }, [openGroupId])

  useEffect(() => {
    const onPointerDown = (e: PointerEvent) => {
      if (railRef.current && !railRef.current.contains(e.target as Node)) {
        setOpenGroupId(null)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpenGroupId(null)
        setActiveDrawingTool(null)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [setActiveDrawingTool])

  const openGroup = DRAWING_TOOL_GROUPS.find((g) => g.id === openGroupId) ?? null

  const cycleMagnet = () => {
    if (magnetMode === 'normal') setMagnetMode('weak_magnet')
    else if (magnetMode === 'weak_magnet') setMagnetMode('strong_magnet')
    else setMagnetMode('normal')
  }

  if (leftRailCollapsed) {
    return (
      <button
        type="button"
        data-testid="left-drawing-rail-expand"
        aria-label="Mở thanh công cụ vẽ biểu đồ"
        title={`Mở lại thanh công cụ vẽ biểu đồ (${ALL_DRAWING_TOOLS_COUNT} công cụ)`}
        onClick={() => setLeftRailCollapsed(false)}
        className="absolute bottom-2 left-1.5 z-25 inline-flex items-center gap-1 min-h-[28px] px-2.5 py-1 rounded text-[11px] font-semibold shadow-lg cursor-pointer select-none"
        style={{
          backgroundColor: 'var(--tv-bg-elevated)',
          border: '1px solid var(--tv-border)',
          color: 'var(--tv-text-primary)',
        }}
      >
        <ChevronsRight className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
        <span>Vẽ</span>
      </button>
    )
  }

  return (
    <aside
      ref={railRef}
      aria-label="Thanh công cụ vẽ biểu đồ"
      className="relative z-20 flex flex-col items-center py-1 shrink-0 select-none h-full min-h-0"
      style={{
        width: 42,
        backgroundColor: 'var(--tv-bg-panel)',
        borderRight: '1px solid var(--tv-border)',
      }}
    >
      <div className="flex-1 min-h-0 w-full flex flex-col items-center gap-1 overflow-y-auto no-scrollbar py-0.5">
      {/* Crosshair / Cursor reset */}
      <button
        type="button"
        aria-label="Con trỏ chữ thập (Esc)"
        className="tv-icon-btn w-[32px] h-[32px] min-w-[32px] min-h-[32px]"
        data-active={activeDrawingTool === null}
        onClick={() => {
          setActiveDrawingTool(null)
          setOpenGroupId(null)
        }}
        title="Con trỏ chữ thập (Esc)"
      >
        <DrawingToolIcon name="cursor" />
      </button>

      <div className="w-6 h-px my-0.5" style={{ backgroundColor: 'var(--tv-border)' }} />

      {/* Grouped Drawing Tools (37+ tools total) */}
      {DRAWING_TOOL_GROUPS.map((group) => {
        const currentTool = groupChoice[group.id] ?? group.defaultTool
        const isGroupActive = group.items.some((it) => it.key === activeDrawingTool)
        const activeToolLabel = group.items.find((i) => i.key === currentTool)?.labelVi ?? currentTool
        return (
          <div
            key={group.id}
            className={`relative flex items-start justify-center w-full group ${
              group.items.length > 1 ? 'h-[36px]' : 'h-[32px]'
            }`}
          >
            <button
              type="button"
              aria-label={`${group.labelVi} — ${activeToolLabel}`}
              className="tv-icon-btn w-[32px] h-[32px] min-w-[32px] min-h-[32px]"
              data-active={isGroupActive}
              onClick={(e) => {
                setActiveDrawingTool(currentTool)
                if (isGroupActive && group.items.length > 1) {
                  const rect = e.currentTarget.getBoundingClientRect()
                  const winH = typeof window !== 'undefined' ? window.innerHeight : 800
                  const estFlyoutH = Math.min(376, 40 + group.items.length * 32)
                  setPopoverTop(Math.max(42, Math.min(rect.top, winH - estFlyoutH - 8)))
                  setOpenGroupId(openGroupId === group.id ? null : group.id)
                } else {
                  setOpenGroupId(null)
                }
              }}
              onContextMenu={(e) => {
                if (group.items.length <= 1) return
                e.preventDefault()
                const rect = e.currentTarget.getBoundingClientRect()
                const winH = typeof window !== 'undefined' ? window.innerHeight : 800
                const estFlyoutH = Math.min(376, 40 + group.items.length * 32)
                setPopoverTop(Math.max(42, Math.min(rect.top, winH - estFlyoutH - 8)))
                setOpenGroupId(openGroupId === group.id ? null : group.id)
              }}
              title={`${group.labelVi} — ${activeToolLabel}${group.items.length > 1 ? ' (Nhấp lần 2 hoặc chuột phải mở nhóm)' : ''}`}
            >
              <DrawingToolIcon name={currentTool} />
            </button>
            {group.items.length > 1 && (
              <button
                type="button"
                aria-label={`Mở nhóm ${group.labelVi}`}
                className="absolute right-0 bottom-0 w-[24px] h-[24px] min-w-[24px] min-h-[24px] flex items-end justify-end pr-0.5 pb-0.5 border-0 bg-transparent p-0 cursor-pointer opacity-65 hover:opacity-100"
                style={{ color: 'var(--tv-text-secondary)' }}
                onClick={(e) => {
                  const rect = (e.currentTarget.parentElement as HTMLElement).getBoundingClientRect()
                  const winH = typeof window !== 'undefined' ? window.innerHeight : 800
                  const estFlyoutH = Math.min(376, 40 + group.items.length * 32)
                  setPopoverTop(Math.max(42, Math.min(rect.top, winH - estFlyoutH - 8)))
                  setOpenGroupId(openGroupId === group.id ? null : group.id)
                }}
              >
                <ChevronRight className="w-3 h-3" />
              </button>
            )}
          </div>
        )
      })}

      <div className="w-6 h-px my-1" style={{ backgroundColor: 'var(--tv-border)' }} />

      {/* Magnet Mode (Off / Weak / Strong) */}
      <button
        type="button"
        aria-label={
          magnetMode === 'normal'
            ? 'Chế độ Hút nến (Magnet): Tắt'
            : magnetMode === 'weak_magnet'
              ? 'Chế độ Hút nến (Magnet): Hút yếu'
              : 'Chế độ Hút nến (Magnet): Hút mạnh'
        }
        className="tv-icon-btn w-[32px] h-[32px] min-w-[32px] min-h-[32px] relative"
        data-active={magnetMode !== 'normal'}
        onClick={cycleMagnet}
        title={
          magnetMode === 'normal'
            ? 'Chế độ Hút nến (Magnet): TẮT — Nhấp để bật Hút yếu'
            : magnetMode === 'weak_magnet'
              ? 'Chế độ Hút nến (Magnet): HÚT YẾU — Nhấp để bật Hút mạnh'
              : 'Chế độ Hút nến (Magnet): HÚT MẠNH — Nhấp để tắt'
        }
      >
        <Magnet className="w-4 h-4" />
        {magnetMode === 'strong_magnet' && (
          <span
            aria-hidden="true"
            className="absolute -top-0.5 right-0.5 text-[11px] font-extrabold leading-none text-[var(--tv-accent-text)]"
          >
            +
          </span>
        )}
      </button>

      {/* Lock all drawings */}
      <button
        type="button"
        aria-label={drawingsLocked ? 'Mở khóa toàn bộ hình vẽ' : 'Khóa toàn bộ hình vẽ'}
        className="tv-icon-btn w-[32px] h-[32px] min-w-[32px] min-h-[32px]"
        data-active={drawingsLocked}
        onClick={toggleDrawingsLocked}
        title={drawingsLocked ? 'Mở khóa toàn bộ hình vẽ' : 'Khóa toàn bộ hình vẽ'}
      >
        {drawingsLocked ? <Lock className="w-4 h-4" /> : <Unlock className="w-4 h-4" />}
      </button>

      {/* Show / Hide all drawings */}
      <button
        type="button"
        aria-label={drawingsHidden ? 'Hiện toàn bộ hình vẽ' : 'Ẩn toàn bộ hình vẽ'}
        className="tv-icon-btn w-[32px] h-[32px] min-w-[32px] min-h-[32px]"
        data-active={drawingsHidden}
        onClick={toggleDrawingsHidden}
        title={drawingsHidden ? 'Hiện toàn bộ hình vẽ' : 'Ẩn toàn bộ hình vẽ'}
      >
        {drawingsHidden ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
      </button>

      {/* Delete all drawings */}
      <button
        type="button"
        aria-label="Xóa toàn bộ hình vẽ trên mã đang xem"
        className="tv-icon-btn w-[32px] h-[32px] min-w-[32px] min-h-[32px] hover:text-[var(--tv-down-text)] shrink-0"
        onClick={triggerClearDrawings}
        title="Xóa toàn bộ hình vẽ trên mã đang xem"
      >
        <Trash2 className="w-4 h-4" />
      </button>
      </div>

      {/* Collapse Left Rail Latch (`+42px` horizontal chart room) */}
      <div
        className="pt-1 mt-0.5 w-full flex justify-center shrink-0"
        style={{ borderTop: '1px solid var(--tv-border)' }}
      >
        <button
          type="button"
          data-testid="left-drawing-rail-collapse"
          aria-label="Thu gọn thanh công cụ vẽ"
          title="Thu gọn thanh công cụ vẽ (+42px cho biểu đồ)"
          className="tv-icon-btn w-[32px] h-[24px] min-w-[32px] min-h-[24px]"
          onClick={() => {
            setOpenGroupId(null)
            setLeftRailCollapsed(true)
          }}
        >
          <ChevronsLeft className="w-3.5 h-3.5" />
        </button>
      </div>

      {/* Flyout Popover for Active Group */}
      {openGroup && (
        <div
          ref={flyoutRef}
          className="fixed left-[46px] w-[324px] rounded-md p-1.5 shadow-2xl z-50"
          style={{
            top: Math.max(42, popoverTop),
            backgroundColor: 'var(--tv-bg-elevated)',
            border: '1px solid var(--tv-border)',
          }}
        >
          <div
            className="flex items-center justify-between gap-2 px-2 py-1 text-[11px] font-semibold uppercase tracking-wider"
            style={{ color: 'var(--tv-text-secondary)' }}
          >
            <span className="truncate">{openGroup.labelVi}</span>
            <span className="whitespace-nowrap shrink-0">{ALL_DRAWING_TOOLS_COUNT} công cụ</span>
          </div>
          <div className="max-h-[340px] overflow-y-auto tv-scroll space-y-0.5">
            {openGroup.items.map((item) => {
              const selected = activeDrawingTool === item.key
              return (
                <button
                  key={item.key}
                  type="button"
                  className="w-full min-h-[28px] flex items-center gap-2.5 px-2 py-1.5 rounded text-left text-[12px] border-0 cursor-pointer hover:bg-[var(--tv-hover)]"
                  style={{
                    backgroundColor: selected ? 'var(--tv-accent-soft)' : 'transparent',
                    color: selected ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                  }}
                  onClick={() => {
                    setGroupChoice((prev) => ({ ...prev, [openGroup.id]: item.key }))
                    setActiveDrawingTool(item.key)
                    setOpenGroupId(null)
                  }}
                >
                  <DrawingToolIcon name={item.key} className="w-4 h-4 shrink-0" />
                  <span className="flex-1 whitespace-nowrap">{item.labelVi}</span>
                  {item.shortcut && (
                    <span className="text-[10px] whitespace-nowrap shrink-0" style={{ color: 'var(--tv-text-secondary)' }}>
                      {item.shortcut}
                    </span>
                  )}
                </button>
              )
            })}
          </div>
        </div>
      )}
    </aside>
  )
}
