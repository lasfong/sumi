import React, { useEffect, useLayoutEffect, useRef, useState } from 'react'
import {
  BellPlus,
  Check,
  Eye,
  RotateCcw,
  Scissors,
  ShieldAlert,
  SlidersHorizontal,
  Target,
  Trash2,
  TrendingDown,
  TrendingUp,
} from 'lucide-react'

import type { ChartContextMenuState } from '../types/market'

export type { ChartContextMenuState }

const useIsomorphicLayoutEffect =
  typeof window !== 'undefined' ? useLayoutEffect : useEffect

interface ChartContextMenuProps {
  menu: ChartContextMenuState
  ticker: string
  isReplayActive?: boolean
  hasOpenPosition?: boolean
  canToggleVnBands?: boolean
  showVnBands?: boolean
  onToggleVnBands?: () => void
  canTogglePositionPlanLines?: boolean
  showPositionPlanLines?: boolean
  onTogglePositionPlanLines?: () => void
  onClose: () => void
  onResetView: () => void
  onReplayCutHere: () => void
  onCreateAlertAtPrice: () => void
  onBuyLimitAtPrice: () => void
  onSellLimitAtPrice: () => void
  onSetStopLossAtPrice?: () => void
  onSetTakeProfitAtPrice?: () => void
  onDeleteSelectedDrawing: () => void
  onClearAllDrawings: () => void
}

export const ChartContextMenu: React.FC<ChartContextMenuProps> = ({
  menu,
  ticker,
  isReplayActive = false,
  hasOpenPosition = false,
  canToggleVnBands = false,
  showVnBands = false,
  onToggleVnBands,
  canTogglePositionPlanLines = false,
  showPositionPlanLines = true,
  onTogglePositionPlanLines,
  onClose,
  onResetView,
  onReplayCutHere,
  onCreateAlertAtPrice,
  onBuyLimitAtPrice,
  onSellLimitAtPrice,
  onSetStopLossAtPrice,
  onSetTakeProfitAtPrice,
  onDeleteSelectedDrawing,
  onClearAllDrawings,
}) => {
  const menuRef = useRef<HTMLDivElement | null>(null)
  const [measuredPos, setMeasuredPos] = useState<{ left: number; top: number } | null>(null)
  const hasNativeFocusGroup =
    typeof HTMLElement !== 'undefined' && 'focusGroup' in HTMLElement.prototype

  // Measure actual rendered height (`+64px` extra items when `hasOpenPosition` or quick toggles are visible)
  // before first paint so bottom/right edges never clip off `1280×760` viewports!
  useIsomorphicLayoutEffect(() => {
    const el = menuRef.current
    if (!el || typeof window === 'undefined') return
    const rect = el.getBoundingClientRect()
    const winW = window.innerWidth || 1280
    const winH = window.innerHeight || 760
    const nextLeft = Math.max(8, Math.min(menu.x, winW - rect.width - 8))
    const nextTop = Math.max(8, Math.min(menu.y, winH - rect.height - 8))
    setMeasuredPos((prev) =>
      prev && prev.left === nextLeft && prev.top === nextTop
        ? prev
        : { left: nextLeft, top: nextTop },
    )
  }, [
    menu.x,
    menu.y,
    menu.hasSelectedDrawing,
    isReplayActive,
    hasOpenPosition,
    canToggleVnBands,
    canTogglePositionPlanLines,
  ])

  // Focus first item on open + dismiss on outside click or Escape + fallback arrow navigation
  useEffect(() => {
    const el = menuRef.current
    if (!el) return
    const first = el.querySelector<HTMLElement>('button:not([disabled])')
    first?.focus()

    const onPointerDown = (e: PointerEvent) => {
      if (!el.contains(e.target as Node)) {
        onClose()
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        onClose()
        return
      }
      if (hasNativeFocusGroup) return
      const items = Array.from(el.querySelectorAll<HTMLElement>('button:not([disabled])'))
      const idx = items.indexOf(document.activeElement as HTMLElement)
      if (items.length === 0) return
      if (e.key === 'ArrowDown') {
        e.preventDefault()
        items[(idx + 1) % items.length].focus({ preventScroll: true })
      } else if (e.key === 'ArrowUp') {
        e.preventDefault()
        items[(idx - 1 + items.length) % items.length].focus({ preventScroll: true })
      } else if (e.key === 'Home') {
        e.preventDefault()
        items[0].focus({ preventScroll: true })
      } else if (e.key === 'End') {
        e.preventDefault()
        items[items.length - 1].focus({ preventScroll: true })
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [hasNativeFocusGroup, onClose])

  const menuW = 268
  const estMenuH =
    236 +
    (menu.hasSelectedDrawing ? 32 : 0) +
    (isReplayActive && hasOpenPosition ? 64 : 0) +
    (canToggleVnBands ? 30 : 0) +
    (canTogglePositionPlanLines ? 30 : 0)
  const fallbackLeft = Math.max(
    8,
    Math.min(menu.x, (typeof window !== 'undefined' ? window.innerWidth : 1280) - menuW - 8),
  )
  const fallbackTop = Math.max(
    8,
    Math.min(menu.y, (typeof window !== 'undefined' ? window.innerHeight : 760) - estMenuH - 8),
  )
  const left = measuredPos?.left ?? fallbackLeft
  const top = measuredPos?.top ?? fallbackTop

  const itemCls =
    'w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded text-left text-[12px] border-0 bg-transparent text-[var(--tv-text-primary)] hover:bg-[var(--tv-hover)] focus-visible:bg-[var(--tv-hover)] outline-none cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed'

  const menuRole = hasNativeFocusGroup ? undefined : 'menu'
  const itemRole = hasNativeFocusGroup ? undefined : 'menuitem'

  return (
    <div
      ref={menuRef}
      role={menuRole}
      data-testid="chart-context-menu"
      aria-label={`Menu ngữ cảnh biểu đồ ${ticker}`}
      onContextMenu={(e) => e.preventDefault()}
      onMouseDown={(e) => e.stopPropagation()}
      className="fixed z-[70] w-[268px] rounded-md p-1.5 shadow-2xl space-y-0.5 select-none"
      style={{
        left,
        top,
        backgroundColor: 'var(--tv-bg-elevated)',
        border: '1px solid var(--tv-border)',
      }}
      {...({ focusgroup: 'menu nomemory' } as Record<string, string>)}
    >
      <button
        type="button"
        role={itemRole}
        className={itemCls}
        onClick={() => {
          onResetView()
          onClose()
        }}
      >
        <span className="flex items-center gap-2">
          <RotateCcw aria-hidden="true" className="w-3.5 h-3.5" style={{ color: 'var(--tv-text-secondary)' }} />
          <span>Đặt lại khung nhìn (Reset View)</span>
        </span>
        <span aria-hidden="true" className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
          Alt+R
        </span>
      </button>

      <button
        type="button"
        role={itemRole}
        disabled={menu.timestamp === null}
        className={itemCls}
        onClick={() => {
          onReplayCutHere()
          onClose()
        }}
      >
        <span className="flex items-center gap-2">
          <Scissors aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
          <span>Cắt nến Replay tại vị trí này</span>
        </span>
      </button>

      {(canToggleVnBands || canTogglePositionPlanLines) && (
        <>
          <hr className="my-1 border-0 h-px" style={{ backgroundColor: 'var(--tv-border)' }} />
          {canToggleVnBands && onToggleVnBands && (
            <button
              type="button"
              role={itemRole}
              data-testid="ctx-menu-toggle-vn-bands"
              className={itemCls}
              onClick={() => {
                onToggleVnBands()
                onClose()
              }}
            >
              <span className="flex items-center gap-2">
                <SlidersHorizontal aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-up-text)]" />
                <span>Đường Trần / TC / Sàn</span>
              </span>
              {showVnBands && <Check aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-up-text)]" />}
            </button>
          )}
          {canTogglePositionPlanLines && onTogglePositionPlanLines && (
            <button
              type="button"
              role={itemRole}
              data-testid="ctx-menu-toggle-position-plan-lines"
              className={itemCls}
              onClick={() => {
                onTogglePositionPlanLines()
                onClose()
              }}
            >
              <span className="flex items-center gap-2">
                <Eye aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
                <span>Đường Vị thế &amp; Kế hoạch (GV/SL/KH)</span>
              </span>
              {showPositionPlanLines && (
                <Check aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-up-text)]" />
              )}
            </button>
          )}
        </>
      )}

      <hr className="my-1 border-0 h-px" style={{ backgroundColor: 'var(--tv-border)' }} />

      {menu.price !== null ? (
        <>
          <button
            type="button"
            role={itemRole}
            className={itemCls}
            onClick={() => {
              onCreateAlertAtPrice()
              onClose()
            }}
          >
            <span className="flex items-center gap-2 truncate">
              <BellPlus aria-hidden="true" className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-warn-text)' }} />
              <span className="truncate">Cảnh báo giá tại {menu.priceLabel}</span>
            </span>
          </button>

          <button
            type="button"
            role={itemRole}
            data-testid="ctx-menu-buy-at-price"
            className={itemCls}
            onClick={() => {
              onBuyLimitAtPrice()
              onClose()
            }}
          >
            <span className="flex items-center gap-2 truncate">
              <TrendingUp aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-up-text)] shrink-0" />
              <span className="truncate">
                {isReplayActive
                  ? `Đặt lệnh [Giả lập] MUA (LO) @ ${menu.priceLabel}`
                  : `Lập Kế Hoạch Mua @ ${menu.priceLabel}`}
              </span>
            </span>
          </button>

          <button
            type="button"
            role={itemRole}
            data-testid="ctx-menu-sell-at-price"
            className={itemCls}
            onClick={() => {
              onSellLimitAtPrice()
              onClose()
            }}
          >
            <span className="flex items-center gap-2 truncate">
              <TrendingDown aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-down-text)] shrink-0" />
              <span className="truncate">
                {isReplayActive
                  ? `Đặt lệnh [Giả lập] BÁN (LO) @ ${menu.priceLabel}`
                  : `Lập Kế Hoạch Bán/Hạ @ ${menu.priceLabel}`}
              </span>
            </span>
          </button>
        </>
      ) : (
        <div
          className="px-3 py-1.5 text-[11px] leading-snug"
          style={{ color: 'var(--tv-text-muted)' }}
        >
          Nhấp chuột phải trên vùng đồ thị nến để đặt Cảnh báo hoặc Kế hoạch lệnh theo mức giá.
        </div>
      )}

      {isReplayActive && hasOpenPosition && onSetStopLossAtPrice && onSetTakeProfitAtPrice && (
        <>
          <button
            type="button"
            role={itemRole}
            disabled={menu.price === null}
            className={itemCls}
            onClick={() => {
              onSetStopLossAtPrice()
              onClose()
            }}
          >
            <span className="flex items-center gap-2 truncate">
              <ShieldAlert aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-down-text)] shrink-0" />
              <span className="truncate">Đặt [Giả lập] Cắt lỗ (SL) @ {menu.priceLabel}</span>
            </span>
          </button>
          <button
            type="button"
            role={itemRole}
            disabled={menu.price === null}
            className={itemCls}
            onClick={() => {
              onSetTakeProfitAtPrice()
              onClose()
            }}
          >
            <span className="flex items-center gap-2 truncate">
              <Target aria-hidden="true" className="w-3.5 h-3.5 text-[var(--tv-up-text)] shrink-0" />
              <span className="truncate">Đặt [Giả lập] Chốt lời (TP) @ {menu.priceLabel}</span>
            </span>
          </button>
        </>
      )}

      <hr className="my-1 border-0 h-px" style={{ backgroundColor: 'var(--tv-border)' }} />

      {menu.hasSelectedDrawing && (
        <button
          type="button"
          role={itemRole}
          className={`${itemCls} text-[var(--tv-down-text)]`}
          onClick={() => {
            onDeleteSelectedDrawing()
            onClose()
          }}
        >
          <span className="flex items-center gap-2">
            <Trash2 aria-hidden="true" className="w-3.5 h-3.5" />
            <span>Xóa hình vẽ đang chọn</span>
          </span>
          <span aria-hidden="true" className="text-[11px] opacity-75">Del</span>
        </button>
      )}

      <button
        type="button"
        role={itemRole}
        className={itemCls}
        onClick={() => {
          onClearAllDrawings()
          onClose()
        }}
      >
        <span className="flex items-center gap-2">
          <Trash2 aria-hidden="true" className="w-3.5 h-3.5" style={{ color: 'var(--tv-text-secondary)' }} />
          <span>Xóa toàn bộ hình vẽ</span>
        </span>
      </button>
    </div>
  )
}
