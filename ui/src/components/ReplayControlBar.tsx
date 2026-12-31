import React, { useEffect, useRef, useState } from 'react'
import {
  Award,
  Bookmark,
  Calendar,
  Dices,
  Eye,
  EyeOff,
  FolderOpen,
  Pause,
  Play,
  Scissors,
  SkipBack,
  SkipForward,
  Trash2,
  X,
} from 'lucide-react'
import * as api from '../api/tauri'
import { useWorkspaceStore } from '../store/workspaceStore'

const SPEED_OPTIONS = [0.5, 1, 2, 3, 5, 10, 20]

const DOJO_THEME_OPTIONS = [
  { value: 'all_random', label: 'Đề ngẫu nhiên' },
  { value: 'qmv_vpa_spring_accumulation', label: 'S1/S8: Cạn cung & Spring' },
  { value: 'qmv_bb15_trend_pullback', label: 'S3/S7: BB(15,2) & Mây V7' },
  { value: 'pa_medio_pullback_choch', label: 'S9: Medio Keylevel CHoCH' },
  { value: 'unified_tam_hop_123bo', label: 'Sumi v4 · S10: Tam Hợp 123BO' },
  { value: 'distribution_trap_defense', label: 'Phòng thủ Đỉnh / Upthrust' },
] as const

export const ReplayControlBar: React.FC<{
  dockPosition?: 'bottom-strip' | 'top-strip' | 'bottom-overlay' | 'top-float'
}> = ({ dockPosition = 'top-strip' }) => {
  const replay = useWorkspaceStore((s) => s.replay)
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const replayBlindMode = useWorkspaceStore((s) => s.replayBlindMode)
  const replaySessions = useWorkspaceStore((s) => s.replaySessions)

  const setReplaySelectingCut = useWorkspaceStore((s) => s.setReplaySelectingCut)
  const setReplayBlindMode = useWorkspaceStore((s) => s.setReplayBlindMode)
  const startReplay = useWorkspaceStore((s) => s.startReplay)
  const startRandomBlindDrill = useWorkspaceStore((s) => s.startRandomBlindDrill)
  const revealBlindDrill = useWorkspaceStore((s) => s.revealBlindDrill)
  const stepReplay = useWorkspaceStore((s) => s.stepReplay)
  const jumpReplay = useWorkspaceStore((s) => s.jumpReplay)
  const setReplaySpeed = useWorkspaceStore((s) => s.setReplaySpeed)
  const setReplayPlaying = useWorkspaceStore((s) => s.setReplayPlaying)
  const stopReplay = useWorkspaceStore((s) => s.stopReplay)
  const saveCurrentReplaySession = useWorkspaceStore((s) => s.saveCurrentReplaySession)
  const resumeSavedReplaySession = useWorkspaceStore((s) => s.resumeSavedReplaySession)
  const deleteSavedReplaySession = useWorkspaceStore((s) => s.deleteSavedReplaySession)
  const setDebriefModalOpen = useWorkspaceStore((s) => s.setDebriefModalOpen)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const [sessionsMenuOpen, setSessionsMenuOpen] = useState(false)
  const [sessionNameDraft, setSessionNameDraft] = useState('')
  const [jumpDateVal, setJumpDateVal] = useState('')
  const [dojoTheme, setDojoTheme] = useState<string>('all_random')
  const menuRef = useRef<HTMLDivElement | null>(null)
  const floatingMenuRef = useRef<HTMLDivElement | null>(null)

  const handleQuickTagStaticSample = async () => {
    if (!replay?.active) return
    try {
      const saved = await api.saveDojoStaticSample({
        aliasOrTicker: replay.ticker,
        cursorBarIndex: replay.cursorIndex,
        patternTag: dojoTheme === 'all_random' ? 'Nukida_123BO' : dojoTheme,
        entryMode: 'market_close',
        estimatedRr: 2.5,
        note: `Mẫu tĩnh Dojo tại phiên #${replay.cursorIndex + 1}`,
      })
      useWorkspaceStore.getState().scheduleCloudAutoPush()
      pushToast('success', `Đã lưu mẫu thống kê tĩnh Dojo (${saved.aliasOrTicker} · nến #${saved.cursorBarIndex + 1})`)
    } catch (err) {
      pushToast('error', String(err))
    }
  }

  useEffect(() => {
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node
      if (
        menuRef.current &&
        !menuRef.current.contains(target) &&
        (!floatingMenuRef.current || !floatingMenuRef.current.contains(target))
      ) {
        setSessionsMenuOpen(false)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setSessionsMenuOpen(false)
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [])

  // Pause playback automatically whenever `ReplayControlBar` unmounts (e.g. switching to WFO / 16y / Scorecard in Lab, `[P2-08]`)
  // so remounting the chart never resumes a surprise zombie timer.
  useEffect(() => {
    return () => {
      if (useWorkspaceStore.getState().replayPlaying) {
        useWorkspaceStore.getState().setReplayPlaying(false)
      }
    }
  }, [])

  // Deterministic playback timer driven by ReplaySpeed (0.5x..20x bars/sec, fixes `BUG-028`)
  useEffect(() => {
    if (!replay?.active || !replayPlaying) return
    const speed = Math.max(0.5, Math.min(20, replay.speedMultiplier || 1))
    const intervalMs = Math.max(50, Math.round(1000 / speed))
    let busy = false
    const timer = window.setInterval(() => {
      if (busy) return
      busy = true
      void stepReplay(1).finally(() => {
        busy = false
      })
    }, intervalMs)
    return () => window.clearInterval(timer)
  }, [replay?.active, replay?.speedMultiplier, replayPlaying, stepReplay])

  const isBottomStrip =
    dockPosition === 'bottom-strip' || dockPosition === 'bottom-overlay'
  const stripOuterClass =
    '@container relative z-40 h-[32px] min-h-[32px] w-full shrink-0 flex items-center select-none px-[6px] overflow-visible'
  const popoverPositionClass = isBottomStrip
    ? 'bottom-[calc(100%+6px)]'
    : 'top-[calc(100%+6px)]'

  const renderSavedSessionsTrigger = (allowSave: boolean) => (
    <div ref={menuRef} className="relative shrink-0">
      <button
        type="button"
        data-testid="replay-saved-sessions-btn"
        className="tv-btn min-w-[26px] min-h-[26px] h-[26px] px-[6px] text-[11px] rounded shrink-0"
        data-active={sessionsMenuOpen}
        aria-expanded={sessionsMenuOpen}
        onClick={() => setSessionsMenuOpen((v) => !v)}
        title="Lưu hoặc mở lại phiên luyện tập Bar Replay (bảo toàn vị trí nến & sổ lệnh giấy)"
      >
        {allowSave ? <Bookmark className="w-3.5 h-3.5 shrink-0" aria-hidden="true" /> : <FolderOpen className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />}
        <span>
          <span className="hidden @[1360px]:inline min-[1760px]:inline">{allowSave ? 'Lưu ' : 'Phiên '}</span>({replaySessions.length})
        </span>
      </button>
    </div>
  )

  // Rendered as a direct child of `stripOuterClass` (OUTSIDE the inner `overflow-x-auto` div!)
  // so CSS Overflow Level 3 never forces `overflow-y: auto` clipping on upward/downward popovers (`[NEW-P1-REPLAY-POPOVER-CLIP-02]`).
  const renderSavedSessionsFloatingPopover = (allowSave: boolean) =>
    sessionsMenuOpen ? (
      <div
        ref={floatingMenuRef}
        data-testid="replay-saved-sessions-popover"
        className={`absolute right-[52px] max-w-[calc(100vw-24px)] ${popoverPositionClass} w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2`}
        style={{
          backgroundColor: 'var(--tv-bg-elevated)',
          border: '1px solid var(--tv-border)',
        }}
      >
        <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
          Phiên Bar Replay đã lưu ({replaySessions.length})
        </div>
        {allowSave && (
          <div className="flex gap-1">
            <input
              type="text"
              aria-label="Tên phiên luyện tập Bar Replay"
              value={sessionNameDraft}
              onChange={(e) => setSessionNameDraft(e.target.value)}
              placeholder={`${replay?.ticker ?? 'FPT'} (${(replay?.trackedIntervals ?? [replay?.interval ?? '1D']).join('+')})...`}
              className="flex-1 min-h-[26px] px-2 py-1 rounded text-[11.5px]"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                border: '1px solid var(--tv-border)',
                color: 'var(--tv-text-primary)',
              }}
            />
            <button
              type="button"
              className="min-w-[26px] min-h-[26px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              onClick={() => {
                const defaultLabel = `${replay?.ticker ?? 'Replay'} (${(replay?.trackedIntervals ?? [replay?.interval ?? '1D']).join('+')})`
                void saveCurrentReplaySession(sessionNameDraft.trim() || defaultLabel)
                setSessionNameDraft('')
              }}
            >
              Lưu
            </button>
          </div>
        )}
        <div className="max-h-56 overflow-y-auto tv-scroll space-y-1">
          {replaySessions.length === 0 ? (
            <div className="text-[11px] py-3 text-center" style={{ color: 'var(--tv-text-secondary)' }}>
              Chưa có phiên luyện tập nào được lưu.
            </div>
          ) : (
            replaySessions.map((sess) => {
              const dt = new Date(sess.cursorTimestampMs).toLocaleString('vi-VN', {
                day: '2-digit',
                month: '2-digit',
                year: 'numeric',
                hour: '2-digit',
                minute: '2-digit',
                timeZone: 'Asia/Ho_Chi_Minh',
              })
              return (
                <div
                  key={sess.id}
                  className="flex items-center justify-between gap-1.5 px-2 py-1.5 rounded hover:bg-[var(--tv-hover)]"
                >
                  <button
                    type="button"
                    className="flex-1 min-w-0 min-h-[26px] text-left border-0 bg-transparent p-0 cursor-pointer"
                    onClick={() => {
                      void resumeSavedReplaySession(sess.id)
                      setSessionsMenuOpen(false)
                    }}
                  >
                    <div className="text-[11.5px] font-semibold truncate text-[var(--tv-text-primary)]">
                      {sess.name}
                    </div>
                    <div className="text-[11px] truncate tabular-nums" style={{ color: 'var(--tv-text-secondary)' }}>
                      {sess.ticker} · {sess.trackedIntervals.join(' + ')} · {dt}
                    </div>
                  </button>
                  <button
                    type="button"
                    aria-label={`Xóa phiên ${sess.name}`}
                    className="min-w-[26px] min-h-[26px] inline-flex items-center justify-center border-0 bg-transparent p-1 cursor-pointer text-[var(--tv-text-secondary)] hover:text-[var(--tv-down-text)]"
                    onClick={() => void deleteSavedReplaySession(sess.id)}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              )
            })
          )}
        </div>
      </div>
    ) : null

  // Pre-cut interactive scissor selection strip (dedicated 32px row — zero canvas overlap)
  if (!replay?.active && replaySelectingCut) {
    return (
      <div
        className={stripOuterClass}
        style={{
          backgroundColor: 'var(--tv-bg-toolbar)',
          borderTop: isBottomStrip ? '1px solid var(--tv-accent)' : undefined,
          borderBottom: !isBottomStrip ? '1px solid var(--tv-accent)' : '1px solid var(--tv-border)',
        }}
      >
        <div
          data-testid="replay-selecting-cut-bar"
          className="w-full h-full flex items-center justify-between gap-[5px] relative"
        >
          <div className="flex items-center gap-[5px] text-[11px] shrink-0 whitespace-nowrap">
            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] font-bold tracking-wide bg-[#2962FF] text-white shrink-0">
              <Scissors className="w-3 h-3 shrink-0" />
              <span>CHỌN ĐIỂM CẮT</span>
              <span className="hidden @[1120px]:inline min-[1760px]:inline">REPLAY</span>
            </span>
            <span className="hidden @[1040px]:inline min-[1760px]:inline truncate max-w-[300px]" style={{ color: 'var(--tv-text-secondary)' }}>
              Di chuyển rèm xanh trên biểu đồ và nhấp vào vị trí quá khứ muốn cắt nến.
            </span>
          </div>
          <div className="flex items-center gap-[4px] shrink-0 whitespace-nowrap">
            {renderSavedSessionsTrigger(false)}
            <select
              aria-label="Chủ đề đề thi Dojo lịch sử mù"
              value={dojoTheme}
              onChange={(e) => setDojoTheme(e.target.value)}
              className="min-h-[26px] h-[26px] px-1.5 rounded text-[11px] max-w-[144px] shrink-0"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              {DOJO_THEME_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] font-semibold px-[7px] shrink-0"
              style={{
                backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 14%, transparent)',
                color: 'var(--tv-warn-text)',
                border: '1px solid var(--tv-warn-text)',
              }}
              onClick={() => void startRandomBlindDrill(dojoTheme)}
              title="Chọn đề thi lịch sử theo chủ đề QMV/PA, chuẩn hóa giá về 100.00 và ẩn danh tính + ngày tháng!"
            >
              <Dices className="w-3.5 h-3.5 shrink-0" />
              <span>
                Vào <span className="hidden @[960px]:inline min-[1760px]:inline">Phòng Thi </span>Dojo
              </span>
            </button>
            <button
              type="button"
              className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] bg-[#2962FF] text-white hover:bg-[#1E53E5] px-2 shrink-0"
              onClick={() => void startReplay(null)}
              title="Cắt nhanh lùi 60 cây nến từ hiện tại"
            >
              Cắt nhanh (-60)
            </button>
            <button
              type="button"
              className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-1.5 shrink-0"
              style={{ color: 'var(--tv-down-text)' }}
              onClick={() => setReplaySelectingCut(false)}
            >
              <X className="w-3.5 h-3.5 shrink-0" />
              <span>Hủy</span>
            </button>
          </div>
        </div>
        {renderSavedSessionsFloatingPopover(false)}
      </div>
    )
  }

  if (!replay?.active) return null

  const isBlindDrillUnrevealed = Boolean(replay.blindDrill?.enabled && !replay.blindDrill.revealed)
  const isBlindDrillRevealed = Boolean(replay.blindDrill?.enabled && replay.blindDrill.revealed)
  const shortReplayTicker = isBlindDrillUnrevealed
    ? replay.ticker
    : replay.ticker.includes(':')
      ? replay.ticker.split(':')[1] || replay.ticker
      : replay.ticker
  const intervalsLabel = (
    replay.trackedIntervals && replay.trackedIntervals.length > 0
      ? replay.trackedIntervals
      : [replay.interval]
  ).join('+')

  const cutoffLabel = isBlindDrillUnrevealed
    ? `Phiên #${replay.cursorIndex + 1} (100.00)`
    : replay.cutoffTimestampMs
      ? new Date(replay.cutoffTimestampMs).toLocaleDateString('vi-VN', {
          year: 'numeric',
          month: '2-digit',
          day: '2-digit',
          timeZone: 'Asia/Ho_Chi_Minh',
        })
      : '—'

  return (
    <div
      className={stripOuterClass}
      style={{
        backgroundColor: 'var(--tv-bg-toolbar)',
        borderTop: isBottomStrip
          ? `1px solid ${isBlindDrillUnrevealed ? 'var(--tv-warn-text)' : 'var(--tv-border)'}`
          : undefined,
        borderBottom: !isBottomStrip
          ? `1px solid ${isBlindDrillUnrevealed ? 'var(--tv-warn-text)' : 'var(--tv-border)'}`
          : '1px solid var(--tv-border)',
      }}
    >
      <div
        data-testid="replay-active-control-bar"
        className="w-full h-full flex items-center justify-between gap-[5px] relative overflow-x-auto no-scrollbar"
      >
        <div
          className="flex items-center gap-[5px] shrink-0 whitespace-nowrap"
          title={`${replay.ticker} (${intervalsLabel}) · Nến ${replay.cursorIndex + 1}/${replay.totalBars} · ${cutoffLabel}`}
        >
          <span
            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] font-bold tracking-wide shrink-0"
            style={{
              backgroundColor: isBlindDrillUnrevealed ? '#FBC02D' : '#2962FF',
              color: isBlindDrillUnrevealed ? '#111827' : '#FFFFFF',
            }}
          >
            <span aria-hidden="true">{isBlindDrillUnrevealed ? '🔒' : '⏪'}</span>
            {isBlindDrillUnrevealed ? (
              <span>
                <span className="hidden @[1120px]:inline min-[1760px]:inline">LUYỆN MÙ </span>DOJO
              </span>
            ) : (
              <span className="hidden @[1180px]:inline min-[1760px]:inline">BAR REPLAY</span>
            )}
          </span>
          <span className="inline-flex items-center gap-1 text-[11px] tabular-nums shrink-0 whitespace-nowrap">
            <strong className="font-semibold text-[var(--tv-text-primary)]">{shortReplayTicker}</strong>
            <span style={{ color: 'var(--tv-text-muted)' }}>·</span>
            <span style={{ color: 'var(--tv-text-secondary)' }}>{intervalsLabel}</span>
            <span style={{ color: 'var(--tv-text-muted)' }}>·</span>
            <span style={{ color: 'var(--tv-text-secondary)' }}>
              {replay.cursorIndex + 1}/{replay.totalBars}
            </span>
            <span style={{ color: 'var(--tv-text-muted)' }}>·</span>
            <span
              data-testid="replay-cutoff-date-label"
              className="inline-block whitespace-nowrap font-semibold tabular-nums shrink-0"
              style={{ color: 'var(--tv-text-primary)' }}
            >
              {cutoffLabel}
            </span>
          </span>
          {isBlindDrillRevealed && replay.blindDrill?.cutDate && (
            <span
              className="px-1.5 py-0.5 rounded text-[11px] font-semibold shrink-0 whitespace-nowrap"
              style={{ backgroundColor: 'rgba(8, 153, 129, 0.16)', color: 'var(--tv-up-badge-text, var(--tv-up-text))' }}
            >
              Mã gốc: {replay.blindDrill.realTicker} ({replay.blindDrill.cutDate})
            </span>
          )}
        </div>

        <div className="flex items-center gap-[4px] shrink-0 whitespace-nowrap">
          {isBlindDrillUnrevealed ? (
            <button
              type="button"
              className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] font-semibold px-2 shrink-0 bg-[#047857] hover:bg-[#065F46] text-white"
              onClick={() => void revealBlindDrill()}
              title="Kết thúc phần ẩn danh: lật mở đề, hiện mã gốc, ngày lịch sử và chấm điểm Debrief"
            >
              <Eye className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span>Lật Mở Đề</span>
            </button>
          ) : (
            <>
              <button
                type="button"
                className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-[6px] shrink-0"
                style={{ color: 'var(--tv-warn-text)' }}
                onClick={() => void startRandomBlindDrill()}
                title="Bắt đầu ván Luyện Mù Ngẫu Nhiên mới (ẩn tên mã + chuẩn hóa 100.00)"
              >
                <Dices className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                <span className="hidden @[1380px]:inline min-[1820px]:inline">Mù ngẫu nhiên</span>
              </button>
              <button
                type="button"
                className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-[6px] shrink-0"
                data-active={replayBlindMode}
                aria-pressed={replayBlindMode}
                onClick={() => setReplayBlindMode(!replayBlindMode)}
                title="Chế độ Luyện tập mù (Blind Mode): ẩn giá Live ở Watchlist, Chi tiết mã và hình vẽ tương lai"
              >
                {replayBlindMode ? <EyeOff className="w-3.5 h-3.5 shrink-0" aria-hidden="true" /> : <Eye className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />}
                <span className="hidden @[1380px]:inline min-[1820px]:inline">{replayBlindMode ? 'Luyện mù: BẬT' : 'Luyện mù: TẮT'}</span>
              </button>

              {/* Jump-to-Date picker (shown when bar container >= 1120px / viewport >= 1760px so 1536–1640px with RightWidgetBar open has 0.0px overflow) */}
              <label
                className="hidden @[1120px]:inline-flex min-[1760px]:inline-flex items-center gap-1 min-h-[26px] h-[26px] px-[5px] rounded text-[11px] shrink-0 whitespace-nowrap"
                style={{ backgroundColor: 'var(--tv-bg-input)', border: '1px solid var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                title="Nhảy thẳng đến ngày giao dịch bất kỳ trong quá khứ"
              >
                <Calendar className="w-3 h-3 shrink-0" />
                <input
                  type="date"
                  aria-label="Nhảy tới ngày Bar Replay"
                  value={jumpDateVal}
                  onChange={(e) => {
                    const v = e.target.value
                    setJumpDateVal(v)
                    const ms = Date.parse(`${v}T15:00:00Z`)
                    if (Number.isFinite(ms)) {
                      setReplayPlaying(false)
                      void jumpReplay(ms)
                    }
                  }}
                  className="bg-transparent border-0 text-[11px] tabular-nums min-w-[110px] w-[110px] whitespace-nowrap shrink-0"
                  style={{ color: 'var(--tv-text-primary)' }}
                />
              </label>
            </>
          )}

          {renderSavedSessionsTrigger(!isBlindDrillUnrevealed)}

          <div className="tv-divider-v shrink-0" />
          <button
            type="button"
            className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-[6px] shrink-0"
            data-active={replaySelectingCut}
            onClick={() => {
              setReplayPlaying(false)
              setReplaySelectingCut(!replaySelectingCut)
            }}
            title="Chọn cây nến bất kỳ trên biểu đồ để cắt điểm phát lại (Jump to Bar)"
          >
            <Scissors className="w-3.5 h-3.5 shrink-0" />
            <span className="hidden @[1380px]:inline min-[1820px]:inline">Chọn điểm cắt</span>
          </button>

          <button
            type="button"
            className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px] rounded shrink-0"
            onClick={() => {
              setReplayPlaying(false)
              void stepReplay(-1)
            }}
            title="Lùi 1 nến (Rewind nhân quả — khôi phục sổ lệnh)"
          >
            <SkipBack className="w-3.5 h-3.5" />
          </button>

          <button
            type="button"
            className="tv-btn min-w-[26px] min-h-[26px] h-[26px] px-2 rounded text-[11px] font-semibold bg-[#2962FF] text-white hover:bg-[#1E53E5] shrink-0"
            onClick={() => setReplayPlaying(!replayPlaying)}
            disabled={replay.status === 'Completed'}
            title={replayPlaying ? 'Tạm dừng (Space)' : 'Phát tự động (Space)'}
          >
            {replayPlaying ? <Pause className="w-3.5 h-3.5 shrink-0" /> : <Play className="w-3.5 h-3.5 shrink-0" />}
            <span>{replayPlaying ? 'Dừng' : 'Phát'}</span>
          </button>

          <button
            type="button"
            className="tv-icon-btn min-w-[26px] min-h-[26px] !w-[26px] !h-[26px] rounded shrink-0"
            onClick={() => {
              setReplayPlaying(false)
              void stepReplay(1)
            }}
            disabled={replay.status === 'Completed'}
            title="Tiến +1 nến (Step Forward)"
          >
            <SkipForward className="w-3.5 h-3.5" />
          </button>

          <label className="flex items-center gap-1 text-[11px] shrink-0" style={{ color: 'var(--tv-text-secondary)' }}>
            <select
              aria-label="Tốc độ Bar Replay"
              value={replay.speedMultiplier}
              onChange={(e) => {
                void setReplaySpeed(Number(e.currentTarget.value))
                e.currentTarget.blur()
              }}
              className="min-w-[26px] min-h-[26px] h-[26px] rounded px-1 text-[11px] tabular-nums cursor-pointer"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            >
              {SPEED_OPTIONS.map((sp) => (
                <option key={sp} value={sp}>
                  {sp}x
                </option>
              ))}
            </select>
          </label>

          <button
            type="button"
            className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-[6px] shrink-0"
            onClick={() => void handleQuickTagStaticSample()}
            title="Chế độ Thống kê Tĩnh Nukida: gắn nhãn nhanh mẫu hình tại nến hiện tại vào kho 100 biểu đồ"
          >
            <Bookmark className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
            <span className="hidden @[1380px]:inline min-[1820px]:inline">+Mẫu tĩnh</span>
          </button>
          <button
            type="button"
            className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-[6px] shrink-0"
            style={{ color: 'var(--tv-warn-text)' }}
            onClick={() => setDebriefModalOpen(true)}
            title="Xem báo cáo Tổng kết & Giám khảo Chấm điểm Kỷ luật QMV/PA (0–100đ)"
          >
            <Award className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
            <span className="hidden @[1380px]:inline min-[1820px]:inline">Chấm điểm</span>
          </button>

          <button
            type="button"
            className="tv-btn min-w-[26px] min-h-[26px] h-[26px] rounded text-[11px] px-[6px] shrink-0"
            style={{ color: 'var(--tv-down-text)' }}
            onClick={() => void stopReplay()}
            title="Thoát chế độ Bar Replay và khôi phục dữ liệu đầy đủ"
          >
            <X className="w-3.5 h-3.5 shrink-0" />
            <span>Thoát</span>
          </button>
        </div>
      </div>
      {renderSavedSessionsFloatingPopover(!isBlindDrillUnrevealed)}
    </div>
  )
}
