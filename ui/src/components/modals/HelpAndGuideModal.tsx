import React, { useEffect, useMemo, useRef, useState } from 'react'
import { BookOpen, Bot, Compass, HelpCircle, LineChart, Search, X } from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type { CompanionGuideChapterDto } from '../../types/market'
import { SUMI_WORKSTATION_VERSION } from '../../utils/platform'
import { matchesViQuery } from '../../utils/vnMarket'
import { FormattedAgentMarkdown } from '../SumiAgentDrawer'

export const HelpAndGuideModal: React.FC = () => {
  const open = useWorkspaceStore((s) => s.helpGuideModalOpen)
  const activeGuideId = useWorkspaceStore((s) => s.activeGuideId)
  const setHelpGuideModalOpen = useWorkspaceStore((s) => s.setHelpGuideModalOpen)
  const setUiMode = useWorkspaceStore((s) => s.setUiMode)
  const setCompanionCard = useWorkspaceStore((s) => s.setCompanionCard)
  const openSumiAgentOnboarding = useWorkspaceStore((s) => s.openSumiAgentOnboarding)

  const dialogRef = useRef<HTMLDialogElement | null>(null)
  const backdropPointerDownOutsideRef = useRef<boolean>(false)
  const [chapters, setChapters] = useState<CompanionGuideChapterDto[]>([])
  const [searchQuery, setSearchQuery] = useState<string>('')

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    if (open) {
      if (!dlg.open && typeof dlg.showModal === 'function') {
        dlg.showModal()
      }
      if (chapters.length === 0) {
        void api
          .companionListGuides()
          .then(setChapters)
          .catch(() => {})
      }
    } else if (dlg.open && typeof dlg.close === 'function') {
      dlg.close()
    }
  }, [open, chapters.length])

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    const onClose = () => setHelpGuideModalOpen(false)
    dlg.addEventListener('close', onClose)
    return () => dlg.removeEventListener('close', onClose)
  }, [setHelpGuideModalOpen])

  const filteredChapters = useMemo(() => {
    const q = searchQuery.trim()
    if (!q) return chapters
    return chapters.filter((c) => matchesViQuery(q, c.title, c.markdown))
  }, [chapters, searchQuery])

  const currentChapter =
    filteredChapters.find((c) => c.guideId === activeGuideId) ??
    filteredChapters[0] ??
    chapters[0] ??
    null

    const isPointOutsideDialogBox = (dlg: HTMLDialogElement, clientX: number, clientY: number) => {
      if (clientX === 0 && clientY === 0) return false
      const rect = dlg.getBoundingClientRect()
      return (
        clientX < rect.left ||
        clientX > rect.right ||
        clientY < rect.top ||
        clientY > rect.bottom
      )
    }

  return (
    <dialog
      ref={dialogRef}
      className="tv-dialog"
      style={{ maxWidth: 'min(94vw, 860px)', maxHeight: 'min(86vh, 720px)' }}
      aria-labelledby="sumi-help-guide-title"
      onCancel={(e) => {
        e.preventDefault()
        setHelpGuideModalOpen(false)
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && !e.defaultPrevented) {
          e.preventDefault()
          e.stopPropagation()
          setHelpGuideModalOpen(false)
        }
      }}
      onPointerDown={(e) => {
        const dlg = dialogRef.current
        backdropPointerDownOutsideRef.current = Boolean(
          dlg && e.target === dlg && isPointOutsideDialogBox(dlg, e.clientX, e.clientY),
        )
      }}
      onPointerUp={(e) => {
        const dlg = dialogRef.current
        if (
          backdropPointerDownOutsideRef.current &&
          dlg &&
          e.target === dlg &&
          isPointOutsideDialogBox(dlg, e.clientX, e.clientY)
        ) {
          setHelpGuideModalOpen(false)
        }
        backdropPointerDownOutsideRef.current = false
      }}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div className="flex flex-col h-[78vh] max-h-[84vh]">
        {/* Header */}
        <div
          className="flex items-center justify-between px-4 py-3 shrink-0"
          style={{ borderBottom: '1px solid var(--tv-border)' }}
        >
          <div className="flex items-center gap-2">
            <HelpCircle className="w-4 h-4" style={{ color: 'var(--tv-accent-text)' }} />
            <h2 id="sumi-help-guide-title" className="text-[14px] font-bold m-0">
              Cẩm Nang Sử Dụng Sumi {SUMI_WORKSTATION_VERSION} — Người Bạn Đồng Hành 15 Phút/Ngày (F1)
            </h2>
          </div>
          <div className="flex items-center gap-2">
            <div className="relative flex items-center">
              <Search className="w-3.5 h-3.5 absolute left-2 top-1/2 -translate-y-1/2 opacity-60 pointer-events-none" />
              <input
                type="text"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.preventDefault()
                    e.stopPropagation()
                    setHelpGuideModalOpen(false)
                  }
                }}
                placeholder="Tìm không dấu (VD: ke hoach, Keylevel, M02)..."
                aria-label="Tìm trong cẩm nang"
                className="pl-7 pr-6 py-1 rounded text-[11.5px] w-64"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              />
              {searchQuery && (
                <button
                  type="button"
                  aria-label="Xóa từ khóa tìm cẩm nang"
                  onClick={() => setSearchQuery('')}
                  className="absolute right-1.5 top-1/2 -translate-y-1/2 w-4 h-4 flex items-center justify-center rounded bg-transparent border-0 cursor-pointer opacity-70 hover:opacity-100"
                  style={{ color: 'var(--tv-text-secondary)' }}
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </div>
            <button
              type="button"
              onClick={() => setHelpGuideModalOpen(false)}
              className="tv-icon-btn"
              aria-label="Đóng cẩm nang"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Body: Chapter Tablist Left + Reader Right */}
        <div className="flex flex-1 min-h-0 overflow-hidden">
          <div
            role="tablist"
            aria-label="Danh sách 5 tập Cẩm nang tiếng Việt"
            aria-orientation="vertical"
            className="w-64 shrink-0 p-2.5 space-y-1 overflow-y-auto"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderRight: '1px solid var(--tv-border)',
            }}
          >
            {filteredChapters.map((ch, idx) => {
              const selected = currentChapter?.guideId === ch.guideId
              return (
                <button
                  key={ch.guideId}
                  type="button"
                  role="tab"
                  id={`guide-tab-${ch.guideId}`}
                  tabIndex={selected ? 0 : -1}
                  aria-selected={selected}
                  aria-controls={`guide-panel-${ch.guideId}`}
                  onClick={() => setHelpGuideModalOpen(true, ch.guideId)}
                  onKeyDown={(e) => {
                    if (filteredChapters.length === 0) return
                    let nextIdx: number | null = null
                    if (e.key === 'ArrowDown') nextIdx = (idx + 1) % filteredChapters.length
                    else if (e.key === 'ArrowUp')
                      nextIdx = (idx - 1 + filteredChapters.length) % filteredChapters.length
                    else if (e.key === 'Home') nextIdx = 0
                    else if (e.key === 'End') nextIdx = filteredChapters.length - 1
                    if (nextIdx !== null) {
                      e.preventDefault()
                      const target = filteredChapters[nextIdx]
                      setHelpGuideModalOpen(true, target.guideId)
                      document.getElementById(`guide-tab-${target.guideId}`)?.focus()
                    }
                  }}
                  className="w-full text-left px-3 py-2 rounded text-[11.5px] font-semibold border-0 cursor-pointer flex items-start gap-2"
                  style={{
                    backgroundColor: selected ? '#2962FF' : 'transparent',
                    color: selected ? '#FFFFFF' : 'var(--tv-text-primary)',
                  }}
                >
                  <BookOpen className="w-3.5 h-3.5 mt-0.5 shrink-0" />
                  <span className="leading-snug">{ch.title}</span>
                </button>
              )
            })}
          </div>

          <div
            role="tabpanel"
            id={currentChapter ? `guide-panel-${currentChapter.guideId}` : 'guide-panel-empty'}
            aria-labelledby={currentChapter ? `guide-tab-${currentChapter.guideId}` : undefined}
            className="flex-1 p-5 overflow-y-auto tv-scroll"
          >
            {currentChapter ? (
              <div className="max-w-2xl space-y-3">
                <FormattedAgentMarkdown text={currentChapter.markdown} />
              </div>
            ) : (
              <div className="text-[12px] opacity-75">
                Không tìm thấy mục nào khớp với từ khóa &ldquo;{searchQuery}&rdquo;.
              </div>
            )}
          </div>
        </div>

        {/* Footer Quick Actions */}
        <div
          className="flex items-center justify-between gap-2 px-4 py-2.5 text-[11px] shrink-0 flex-wrap"
          style={{
            backgroundColor: 'var(--tv-bg-panel)',
            borderTop: '1px solid var(--tv-border)',
          }}
        >
          <span style={{ color: 'var(--tv-text-secondary)' }}>
            Mẹo: Mở Sumi AI Toàn màn hình (⌘⇧J / Alt+C) để hỏi đáp từng bước và giữ trọn lịch sử các phiên cũ!
          </span>
          <div className="flex items-center gap-2 flex-wrap">
            <button
              type="button"
              data-testid="help-guide-goto-today-btn"
              onClick={() => {
                setUiMode('companion')
                setCompanionCard('plan')
                setHelpGuideModalOpen(false)
              }}
              className="min-h-[26px] flex items-center gap-1 px-2.5 py-1 rounded font-semibold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer"
            >
              <Compass className="w-3.5 h-3.5 shrink-0" />
              <span>Về Hôm Nay</span>
            </button>
            <button
              type="button"
              data-testid="help-guide-goto-pro-btn"
              onClick={() => {
                setUiMode('pro')
                setHelpGuideModalOpen(false)
              }}
              className="min-h-[26px] flex items-center gap-1 px-2.5 py-1 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
            >
              <LineChart className="w-3.5 h-3.5 shrink-0" />
              <span>Mở Phân Tích &amp; Lọc Mã</span>
            </button>
            <button
              type="button"
              data-testid="help-guide-ask-ai-mentor-btn"
              onClick={() => {
                setHelpGuideModalOpen(false)
                openSumiAgentOnboarding()
              }}
              className="flex items-center gap-1 px-2.5 py-1 rounded font-semibold border cursor-pointer"
              style={{
                backgroundColor: 'rgba(41, 98, 255, 0.14)',
                borderColor: 'rgba(41, 98, 255, 0.45)',
                color: 'var(--tv-accent-text)',
              }}
            >
              <Bot className="w-3.5 h-3.5 shrink-0" />
              <span>Nhờ Sumi AI Hướng Dẫn Từng Bước</span>
            </button>
          </div>
        </div>
      </div>
    </dialog>
  )
}
