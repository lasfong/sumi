import React, { useCallback, useEffect, useRef, useState } from 'react'
import {
  CheckCircle2,
  Clock,
  Lock,
  Pin,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
} from 'lucide-react'
import * as api from '../../api/tauri'
import { resolveEffectiveActiveSlotId, useWorkspaceStore } from '../../store/workspaceStore'
import type { ForwardScorecardDashboardDto, ForwardShadowEntryDto } from '../../types/market'

function fmtPrice(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—'
  if (Math.abs(v) < 2000) {
    return v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
  }
  return Math.round(v).toLocaleString('en-US')
}

function fmtPct(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—'
  return `${v >= 0 ? '+' : ''}${v.toFixed(2)}%`
}

function pctColor(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return 'var(--tv-text-muted)'
  if (v > 0.001) return 'var(--tv-up-text)'
  if (v < -0.001) return 'var(--tv-down-text)'
  return 'var(--tv-text-secondary)'
}

export const ForwardScorecardTab: React.FC = () => {
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replay = useWorkspaceStore((s) => s.replay)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const effectiveSlotId = resolveEffectiveActiveSlotId({ uiMode, activeSlotId, replay })
  const activePane = panes.find((p) => p.slotId === effectiveSlotId) ?? panes[0]
  const activeTicker = activePane?.ticker ?? 'HOSE:FPT'

  const [sealMode, setSealMode] = useState<'live_eod' | 'replay_60d_audit'>('live_eod')
  const [verdictFilter, setVerdictFilter] = useState<'ALL' | 'ACTIONABLE_LONG' | 'WAIT_LIMIT' | 'HARD_VETO'>('ALL')
  const [dashboard, setDashboard] = useState<ForwardScorecardDashboardDto | null>(null)
  const [busyAction, setBusyAction] = useState<string | null>(null)
  const loadSeqRef = useRef(0)
  const skipNextModeEffectRef = useRef(false)

  const loadDashboard = useCallback(
    async (mode: 'live_eod' | 'replay_60d_audit') => {
      const seq = ++loadSeqRef.current
      setBusyAction('load')
      try {
        const res = await api.forwardScorecardGetDashboard(mode)
        if (seq !== loadSeqRef.current) return
        setDashboard(res)
      } catch (err) {
        if (seq !== loadSeqRef.current) return
        pushToast('error', `Không tải được Sổ Tiền Kiểm SHA-256: ${String(err)}`)
      } finally {
        if (seq === loadSeqRef.current) {
          setBusyAction((cur) => (cur === 'load' ? null : cur))
        }
      }
    },
    [pushToast],
  )

  useEffect(() => {
    if (skipNextModeEffectRef.current) {
      skipNextModeEffectRef.current = false
      return
    }
    void loadDashboard(sealMode)
  }, [sealMode, loadDashboard])

  const handleSealDailyBatch = async () => {
    const seq = ++loadSeqRef.current
    setBusyAction('seal_batch')
    try {
      const receipt = await api.forwardScorecardSealBatch({ sealMode: 'live_eod' })
      const fresh = await api.forwardScorecardGetDashboard('live_eod')
      if (seq !== loadSeqRef.current) return
      if (sealMode !== 'live_eod') {
        skipNextModeEffectRef.current = true
        setSealMode('live_eod')
      }
      setDashboard(fresh)
      pushToast(
        'success',
        `Đã đóng dấu SHA-256 ngày ${receipt.asOfDate} (9-Ball ${receipt.nineBallCeiling} · PIT ${receipt.pitUniverseScanned ?? 80} mã): ${receipt.sealedActionable} Mua (${receipt.candKArmedSealed ?? 0} lệnh T+1) · ${receipt.sealedWaitLimit} Chờ Limit · ${receipt.sealedHardVeto} Hard Veto`,
      )
    } catch (err) {
      if (seq !== loadSeqRef.current) return
      pushToast('error', `Đóng dấu lô EOD thất bại: ${String(err)}`)
    } finally {
      if (seq === loadSeqRef.current) {
        setBusyAction(null)
      }
    }
  }

  const handleSealSingleActive = async () => {
    const seq = ++loadSeqRef.current
    setBusyAction('seal_single')
    try {
      const entry = await api.forwardScorecardSealSingle({
        ticker: activeTicker,
        sourceActor: 'dock_manual',
      })
      const fresh = await api.forwardScorecardGetDashboard('live_eod')
      if (seq !== loadSeqRef.current) return
      if (sealMode !== 'live_eod') {
        skipNextModeEffectRef.current = true
        setSealMode('live_eod')
      }
      setDashboard(fresh)
      pushToast(
        'success',
        `Đã niêm phong ${entry.ticker} (${entry.verdictKind}) · SHA-256 ${entry.payloadSha256.slice(0, 10)}…`,
      )
    } catch (err) {
      if (seq !== loadSeqRef.current) return
      pushToast('error', `Không thể niêm phong mã ${activeTicker}: ${String(err)}`)
    } finally {
      if (seq === loadSeqRef.current) {
        setBusyAction(null)
      }
    }
  }

  const handleSettleNow = async () => {
    const seq = ++loadSeqRef.current
    const targetMode = sealMode
    setBusyAction('settle')
    try {
      const count = await api.forwardScorecardSettleNow(targetMode)
      const fresh = await api.forwardScorecardGetDashboard(targetMode)
      if (seq !== loadSeqRef.current) return
      setDashboard(fresh)
      pushToast(
        'info',
        count > 0
          ? `Đã chấm điểm tự động ${count} bản ghi theo nến mới T+3 / T+10 / T+20 (trừ phí+thuế 0.25%)`
          : 'Tất cả bản ghi hiện tại đã cập nhật tới phiên mới nhất trong sumi_market.db',
      )
    } catch (err) {
      if (seq !== loadSeqRef.current) return
      pushToast('error', `Lỗi đối soát kết quả T+n: ${String(err)}`)
    } finally {
      if (seq === loadSeqRef.current) {
        setBusyAction(null)
      }
    }
  }

  const handleRun60dAudit = async () => {
    const seq = ++loadSeqRef.current
    setBusyAction('audit60')
    try {
      const res = await api.forwardScorecardRun60dAudit()
      if (seq !== loadSeqRef.current) return
      if (sealMode !== 'replay_60d_audit') {
        skipNextModeEffectRef.current = true
        setSealMode('replay_60d_audit')
      }
      setDashboard(res)
      pushToast(
        'success',
        `Hoàn tất đối soát lùi 60 phiên (${res.totalSealedEntries} bản ghi niêm phong · ${res.settledT20TradesCount} lệnh T+20 hoàn tất)`,
      )
    } catch (err) {
      if (seq !== loadSeqRef.current) return
      pushToast('error', `Lỗi chạy đối soát lùi 60 phiên: ${String(err)}`)
    } finally {
      if (seq === loadSeqRef.current) {
        setBusyAction(null)
      }
    }
  }

  const visibleEntries: ForwardShadowEntryDto[] = (dashboard?.entries ?? []).filter((e) =>
    verdictFilter === 'ALL' ? true : e.verdictKind === verdictFilter,
  )

  const verdictBannerStyle = () => {
    switch (dashboard?.promotionVerdict) {
      case 'READY_LIVE_CAPITAL':
        return {
          bg: 'rgba(8, 153, 129, 0.14)',
          border: 'rgba(8, 153, 129, 0.55)',
          color: 'var(--tv-up-text)',
        }
      case 'GATE_FAILED':
        return {
          bg: 'rgba(242, 54, 69, 0.14)',
          border: 'rgba(242, 54, 69, 0.55)',
          color: 'var(--tv-down-text)',
        }
      case 'DEFENSIVE_HALF_SIZE':
        return {
          bg: 'rgba(251, 192, 45, 0.14)',
          border: 'rgba(251, 192, 45, 0.55)',
          color: 'var(--tv-warn-text)',
        }
      default:
        return {
          bg: 'rgba(41, 98, 255, 0.12)',
          border: 'rgba(41, 98, 255, 0.45)',
          color: 'var(--tv-cyan-text)',
        }
    }
  }

  const banner = verdictBannerStyle()

  return (
    <div className="flex flex-col h-full min-h-0 text-[11px] tabular-nums">
      {/* Row 1: Sub-mode Tabs + Action Buttons */}
      <div
        className="flex items-center justify-between gap-2 px-2.5 h-[32px] shrink-0 overflow-x-auto no-scrollbar"
        style={{ borderBottom: '1px solid var(--tv-border)' }}
      >
        <div
          role="tablist"
          aria-label="Chế độ Sổ Tiền Kiểm SHA-256"
          className="flex items-center h-full gap-1 shrink-0"
        >
          <button
            type="button"
            role="tab"
            id="fsc-tab-live_eod"
            aria-selected={sealMode === 'live_eod'}
            className="tv-tab text-[11px] px-2 h-full whitespace-nowrap"
            onClick={() => setSealMode('live_eod')}
          >
            <Lock className="w-3 h-3" />
            <span>Sổ Tiền Kiểm Sống (Live EOD · 60 Phiên)</span>
          </button>
          <button
            type="button"
            role="tab"
            id="fsc-tab-replay_60d_audit"
            aria-selected={sealMode === 'replay_60d_audit'}
            className="tv-tab text-[11px] px-2 h-full whitespace-nowrap"
            onClick={() => setSealMode('replay_60d_audit')}
          >
            <ShieldCheck className="w-3 h-3" />
            <span>Đối Soát Thử Lửa 60 Phiên Qua (Walk-Forward)</span>
          </button>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void handleSealDailyBatch()}
            className="min-h-[24px] h-[24px] inline-flex items-center gap-1 px-2 rounded text-[10.5px] font-semibold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer disabled:opacity-50 whitespace-nowrap"
            title="Niêm phong trực tiếp vũ trụ PIT DT1 + DT2 (U1..U7 + Tờ Lệnh Sáng T+1) cuối phiên hôm nay bằng SHA-256 bất biến & đồng bộ Doraemi đa máy"
          >
            <ShieldCheck className="w-3 h-3 shrink-0" />
            <span>{busyAction === 'seal_batch' ? 'Đang niêm phong...' : 'Đóng Dấu PIT & Lệnh T+1 Hôm Nay'}</span>
          </button>

          <button
            type="button"
            disabled={busyAction !== null || activeTicker.startsWith('MÃ ẨN')}
            onClick={() => void handleSealSingleActive()}
            className="min-h-[24px] h-[24px] inline-flex items-center gap-1 px-2 rounded text-[10.5px] font-medium border cursor-pointer disabled:opacity-50 whitespace-nowrap"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
            title="Niêm phong phán quyết EOD của mã đang mở trên biểu đồ vào Sổ Tiền Kiểm"
          >
            <Pin className="w-3 h-3 shrink-0" />
            <span>Ghim Mã ({activeTicker})</span>
          </button>

          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void handleSettleNow()}
            className="min-h-[24px] h-[24px] inline-flex items-center gap-1 px-2 rounded text-[10.5px] font-medium border cursor-pointer disabled:opacity-50 whitespace-nowrap"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
            title="Đối soát các phán quyết đã đóng dấu với dữ liệu nến thực tế phát sinh sau ngày đóng dấu (T+3, T+10, T+20 ròng sau phí+thuế 0.25%)"
          >
            <RefreshCw className={`w-3 h-3 shrink-0 ${busyAction === 'settle' ? 'animate-spin' : ''}`} />
            <span>Chấm Điểm T+n</span>
          </button>

          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void handleRun60dAudit()}
            className="min-h-[24px] h-[24px] inline-flex items-center gap-1 px-2 rounded text-[10.5px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer disabled:opacity-50 whitespace-nowrap"
            title="Chạy kiểm toán nhân quả 60 phiên lịch sử gần nhất (tách biệt hoàn toàn khỏi sổ Live EOD) để kiểm chứng ngay lập tức T+3/T+10/T+20"
          >
            <ShieldCheck className="w-3 h-3 shrink-0" />
            <span>{busyAction === 'audit60' ? 'Đang chạy 60 phiên...' : 'Chạy Thử Lửa 60 Phiên'}</span>
          </button>
        </div>
      </div>

      {/* Active Tabpanel Content */}
      <div
        role="tabpanel"
        aria-labelledby={`fsc-tab-${sealMode}`}
        className="flex flex-col flex-1 min-h-0 p-2 gap-2 overflow-hidden"
      >
        {dashboard && (
          <>
            {/* Promotion Verdict + Summary KPI Strip */}
            <div
              className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 rounded shrink-0"
              style={{ backgroundColor: banner.bg, border: `1px solid ${banner.border}` }}
            >
              <div className="flex items-center gap-1.5 font-semibold text-[11px]" style={{ color: banner.color }}>
                {dashboard.sha256AllVerified ? (
                  <ShieldCheck className="w-4 h-4 shrink-0" />
                ) : (
                  <ShieldAlert className="w-4 h-4 shrink-0" />
                )}
                <span>{dashboard.promotionVerdictVi}</span>
              </div>

              <div className="flex flex-wrap items-center gap-3 text-[10.5px]">
                <span className="inline-flex items-center gap-1.5">
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Thử lửa 60 phiên: </span>
                  <strong>
                    {dashboard.distinctSealedDays}/{dashboard.burnInTargetSessions ?? 60}
                  </strong>
                  <span
                    className="inline-block w-14 h-1.5 rounded overflow-hidden"
                    style={{ backgroundColor: 'rgba(148, 163, 184, 0.25)' }}
                    title={`Tiến độ thử lửa: ${(dashboard.burnInProgressPct ?? 0).toFixed(0)}%`}
                  >
                    <span
                      className="block h-full bg-[#089981]"
                      style={{
                        width: `${Math.min(100, Math.max(0, dashboard.burnInProgressPct ?? (dashboard.distinctSealedDays / 60) * 100))}%`,
                      }}
                    />
                  </span>
                  <span style={{ color: 'var(--tv-text-muted)' }}>
                    ({dashboard.totalSealedEntries} lệnh · ⚡T+1: {dashboard.candKArmedEntriesCount ?? 0})
                  </span>
                </span>
                <span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Nến trễ: </span>
                  <strong style={{ color: (dashboard.staleBarsCount ?? 0) === 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                    {dashboard.staleBarsCount ?? 0}
                  </strong>
                </span>
                <span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Hit T+3/10/20: </span>
                  <strong>
                    {dashboard.hitRateT3Pct != null ? `${dashboard.hitRateT3Pct.toFixed(0)}%` : '—'} /{' '}
                    {dashboard.hitRateT10Pct != null ? `${dashboard.hitRateT10Pct.toFixed(0)}%` : '—'} /{' '}
                    {dashboard.hitRateT20Pct != null ? `${dashboard.hitRateT20Pct.toFixed(0)}%` : '—'}
                  </strong>
                </span>
                <span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>PF / E[R]: </span>
                  <strong style={{ color: (dashboard.expectancyR ?? 0) >= 0.2 ? 'var(--tv-up-text)' : undefined }}>
                    {dashboard.profitFactor != null ? dashboard.profitFactor.toFixed(2) : '—'} /{' '}
                    {dashboard.expectancyR != null
                      ? `${dashboard.expectancyR >= 0 ? '+' : ''}${dashboard.expectancyR.toFixed(2)}R`
                      : '—'}
                  </strong>
                </span>
                <span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Hủy Gap ATO &gt;1.5%: </span>
                  <strong style={{ color: 'var(--tv-cyan-text)' }}>{dashboard.cancelledAtoGapCount}</strong>
                </span>
                <span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Hard Veto đúng: </span>
                  <strong style={{ color: 'var(--tv-up-text)' }}>
                    {dashboard.hardVetoSettledCount > 0
                      ? `${dashboard.hardVetoTruePositivePct.toFixed(0)}% (${dashboard.hardVetoSettledCount})`
                      : `${dashboard.hardVetoCount} chờ chấm`}
                  </strong>
                </span>
              </div>
            </div>

            {/* 5 Live Capital Promotion Gates */}
            <div className="grid grid-cols-5 gap-1.5 shrink-0">
              {dashboard.gates.map((g) => (
                <div
                  key={g.gateId}
                  className="p-1.5 rounded flex flex-col justify-between gap-0.5 min-w-0"
                  style={{
                    backgroundColor: 'var(--tv-bg-elevated)',
                    border: `1px solid ${g.passed ? 'rgba(8, 153, 129, 0.45)' : 'var(--tv-border)'}`,
                  }}
                >
                  <div className="flex items-start justify-between gap-1">
                    <span className="font-semibold text-[11px] line-clamp-2 leading-tight" title={g.titleVi}>
                      {g.titleVi}
                    </span>
                    {g.passed ? (
                      <CheckCircle2 className="w-3.5 h-3.5 text-[var(--tv-up-text)] shrink-0 mt-0.5" />
                    ) : (
                      <Clock className="w-3.5 h-3.5 shrink-0 mt-0.5" style={{ color: 'var(--tv-warn-text)' }} />
                    )}
                  </div>
                  <div className="text-[11px] font-bold truncate" style={{ color: g.passed ? 'var(--tv-up-text)' : 'var(--tv-text-primary)' }}>
                    {g.metricLabel}
                  </div>
                  <div className="text-[11px] truncate" style={{ color: 'var(--tv-text-muted)' }} title={`Chuẩn: ${g.targetLabel}`}>
                    Chuẩn: {g.targetLabel}
                  </div>
                </div>
              ))}
            </div>

            {/* Mũi C1: Strategy Health Strip (Kill-Line 2x OOS MaxDD & Frequency Drift · Advisory-Only) */}
            {(dashboard.strategyHealth ?? []).length > 0 && (
              <div
                className="p-2 rounded shrink-0 space-y-1.5"
                style={{
                  backgroundColor: 'var(--tv-bg-elevated)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="font-bold flex items-center gap-1">
                    <ShieldCheck className="w-3.5 h-3.5 text-[var(--tv-up-text)] shrink-0" />
                    <span>Giám Sát Sức Khỏe Chiến Lược (Kill-Line 2.0× OOS MaxDD · Cố vấn Advisory-Only)</span>
                  </span>
                  <span style={{ color: 'var(--tv-text-muted)' }}>
                    Không tự động khóa tín hiệu biểu đồ
                  </span>
                </div>
                <div className="space-y-1">
                  {(dashboard.strategyHealth ?? []).map((row) => {
                    const statusColor =
                      row.healthStatus === 'KILL_LINE_ALERT'
                        ? 'var(--tv-down-text)'
                        : row.healthStatus === 'FREQ_DRIFT'
                          ? 'var(--tv-amber-text)'
                          : row.healthStatus === 'WATCH'
                            ? 'var(--tv-warn-text)'
                            : 'var(--tv-up-text)'
                    const statusBarBg =
                      row.healthStatus === 'KILL_LINE_ALERT'
                        ? '#F23645'
                        : row.healthStatus === 'FREQ_DRIFT'
                          ? '#FF9800'
                          : row.healthStatus === 'WATCH'
                            ? '#B45309'
                            : '#089981'
                    const statusLabel =
                      row.healthStatus === 'KILL_LINE_ALERT'
                        ? 'CẢNH BÁO KILL-LINE'
                        : row.healthStatus === 'FREQ_DRIFT'
                          ? 'LỆCH TẦN SUẤT'
                          : row.healthStatus === 'WATCH'
                            ? 'THEO DÕI (WATCH)'
                            : 'KHỎE (KEEP)'
                    const barWidthPct = Math.max(2, Math.min(100, row.distanceToKillLinePct))
                    return (
                      <div
                        key={row.strategyId}
                        className="px-2 py-1 rounded flex flex-col gap-0.5 text-[11px] tabular-nums"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          border: `1px solid ${row.healthStatus === 'KILL_LINE_ALERT' ? 'rgba(242, 54, 69, 0.45)' : 'var(--tv-border)'}`,
                        }}
                      >
                        <div className="flex items-center justify-between gap-2 flex-wrap">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span
                              className="px-1.5 py-0.2 rounded font-bold text-[11px] shrink-0"
                              style={{
                                backgroundColor: `${statusBarBg}22`,
                                color: statusColor,
                                border: `1px solid ${statusBarBg}66`,
                              }}
                            >
                              {statusLabel}
                            </span>
                            <span className="font-semibold truncate">{row.strategyLabelVi}</span>
                            <span style={{ color: 'var(--tv-text-muted)' }}>
                              ({row.filledTradesCount} lệnh · {row.distinctSealedSessions}p)
                            </span>
                          </div>
                          <div className="flex items-center gap-3 shrink-0">
                            <span>
                              Lãi ròng:{' '}
                              <strong style={{ color: pctColor(row.liveReturnPct) }}>
                                {fmtPct(row.liveReturnPct)}
                              </strong>
                            </span>
                            <span>
                              DD thực tế:{' '}
                              <strong style={{ color: statusColor }}>
                                -{row.liveDdPct.toFixed(2)}%
                              </strong>{' '}
                              / Kill -{row.killLineDdPct.toFixed(1)}% ({row.distanceToKillLinePct.toFixed(0)}%)
                            </span>
                            <span>
                              Mật độ:{' '}
                              <strong>{row.tradesPer20Sessions.toFixed(1)}/20p</strong>{' '}
                              <span style={{ color: row.frequencyDriftFlagged ? 'var(--tv-warn-text)' : 'var(--tv-text-muted)' }}>
                                {row.frequencyRatio !== null
                                  ? `(${row.frequencyRatio.toFixed(2)}× chuẩn OOS)`
                                  : '(<15p mẫu nhỏ)'}
                              </span>
                            </span>
                          </div>
                        </div>
                        <div className="flex items-center gap-2">
                          <div
                            className="w-28 h-1.5 rounded overflow-hidden shrink-0"
                            style={{ backgroundColor: 'var(--tv-bg-elevated)' }}
                            title={`Quãng đường tới Kill-Line: ${row.distanceToKillLinePct.toFixed(1)}%`}
                          >
                            <div
                              className="h-full rounded"
                              style={{ width: `${barWidthPct}%`, backgroundColor: statusBarBg }}
                            />
                          </div>
                          <span
                            className="text-[11px] line-clamp-2 leading-tight"
                            style={{
                              color:
                                row.healthStatus === 'KILL_LINE_ALERT'
                                  ? 'var(--tv-down-text)'
                                  : 'var(--tv-text-secondary)',
                            }}
                            title={row.advisoryNoteVi}
                          >
                            {row.advisoryNoteVi}
                          </span>
                        </div>
                      </div>
                    )
                  })}
                </div>
              </div>
            )}

            {/* Filter Bar + SHA-256 Badge */}
            <div className="flex items-center justify-between gap-2 shrink-0 text-[11px]">
              <div className="flex items-center gap-1">
                {(
                  [
                    { id: 'ALL', label: `Tất cả (${dashboard.entries.length})` },
                    {
                      id: 'ACTIONABLE_LONG',
                      label: `Mua Hành Động (${dashboard.entries.filter((e) => e.verdictKind === 'ACTIONABLE_LONG').length})`,
                    },
                    {
                      id: 'WAIT_LIMIT',
                      label: `Chờ Limit KL (${dashboard.entries.filter((e) => e.verdictKind === 'WAIT_LIMIT').length})`,
                    },
                    {
                      id: 'HARD_VETO',
                      label: `Cấm Mua / Veto (${dashboard.entries.filter((e) => e.verdictKind === 'HARD_VETO').length})`,
                    },
                  ] as const
                ).map((f) => (
                  <button
                    key={f.id}
                    type="button"
                    onClick={() => setVerdictFilter(f.id)}
                    className="min-h-[24px] px-2 py-0.5 rounded text-[11px] font-medium border cursor-pointer"
                    style={{
                      backgroundColor: verdictFilter === f.id ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                      borderColor: verdictFilter === f.id ? 'var(--tv-accent)' : 'var(--tv-border)',
                      color: verdictFilter === f.id ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                    }}
                  >
                    {f.label}
                  </button>
                ))}
              </div>

              <span style={{ color: 'var(--tv-text-muted)' }}>
                Nguồn BB Gốc Yumeko: <strong>{dashboard.qmvRealProvenancePct.toFixed(0)}%</strong> · Toàn vẹn SHA-256:{' '}
                <strong style={{ color: dashboard.sha256AllVerified ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                  {dashboard.sha256AllVerified ? '100% Hợp lệ' : `CẢNH BÁO SỬA ĐỔI (${dashboard.tamperedEntriesCount})`}
                </strong>
              </span>
            </div>

            {/* Accessible Responsive Sticky Table (modern-web-guidance: responsive-table) */}
            <div
              tabIndex={0}
              role="region"
              aria-labelledby="fsc-table-caption"
              className="flex-1 min-h-0 overflow-auto rounded tv-scroll"
              style={{
                border: '1px solid var(--tv-border)',
                containerType: 'inline-size',
              }}
            >
              <table
                className="w-full text-[10.5px] whitespace-nowrap"
                style={{ borderCollapse: 'separate', borderSpacing: 0 }}
              >
                <caption id="fsc-table-caption" className="sr-only">
                  Nhật ký Sổ Tiền Kiểm Hàng Ngày bất biến SHA-256 và đối soát lợi nhuận ròng T+3, T+10, T+20
                </caption>
                <thead
                  style={{
                    position: 'sticky',
                    insetBlockStart: 0,
                    zIndex: 2,
                    backgroundColor: 'var(--tv-bg-elevated)',
                  }}
                >
                  <tr style={{ color: 'var(--tv-text-secondary)' }}>
                    <th
                      scope="col"
                      className="text-left px-2 py-1 font-semibold"
                      style={{
                        position: 'sticky',
                        insetInlineStart: 0,
                        zIndex: 3,
                        backgroundColor: 'var(--tv-bg-elevated)',
                        borderBottom: '1px solid var(--tv-border)',
                      }}
                    >
                      Mã · Tier
                    </th>
                    <th scope="col" className="text-left px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Ngày đóng dấu
                    </th>
                    <th scope="col" className="text-left px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Phán quyết · 9-Ball
                    </th>
                    <th scope="col" className="text-right px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Giá Limit / SL / TP1
                    </th>
                    <th scope="col" className="text-left px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Khớp lệnh (Chống FOMO ATO)
                    </th>
                    <th scope="col" className="text-right px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Ròng T+3
                    </th>
                    <th scope="col" className="text-right px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Ròng T+10
                    </th>
                    <th scope="col" className="text-right px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Ròng T+20 (R)
                    </th>
                    <th scope="col" className="text-right px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      MAE / MFE 20d
                    </th>
                    <th scope="col" className="text-left px-2 py-1 font-semibold" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      Nguồn BB · SHA-256
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {visibleEntries.length === 0 ? (
                    <tr>
                      <td
                        colSpan={10}
                        className="text-center py-6"
                        style={{ color: 'var(--tv-text-secondary)' }}
                      >
                        {sealMode === 'live_eod'
                          ? 'Chưa có bản ghi Live EOD nào. Nhấn "Đóng Dấu PIT & Lệnh T+1 Hôm Nay" để bắt đầu tích lũy 60 phiên tiền kiểm, hoặc nhấn "Chạy Thử Lửa 60 Phiên" để xem ngay đối soát lịch sử.'
                          : 'Nhấn nút "Chạy Thử Lửa 60 Phiên" ở góc phải để kiểm toán nhân quả 60 phiên gần nhất trên sumi_market.db.'}
                      </td>
                    </tr>
                  ) : (
                    visibleEntries.map((row) => (
                      /* unslop-anything-ignore clickable-div */
                      <tr
                        key={row.entryId}
                        onClick={() => setActiveTicker(row.ticker)}
                        className="cursor-pointer hover:opacity-95"
                      >
                        <th
                          scope="row"
                          className="text-left px-2 py-1 font-semibold"
                          style={{
                            position: 'sticky',
                            insetInlineStart: 0,
                            zIndex: 1,
                            backgroundColor: 'var(--tv-bg-panel)',
                            borderBottom: '1px solid var(--tv-border)',
                            color: 'var(--tv-accent-text)',
                          }}
                        >
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation()
                              setActiveTicker(row.ticker)
                            }}
                            className="bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                          >
                            {row.ticker}
                          </button>{' '}
                          <span className="text-[9.5px] font-normal" style={{ color: 'var(--tv-text-secondary)' }}>
                            ({row.moneyTier})
                          </span>
                        </th>
                        <td className="px-2 py-1" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {row.sealDate}{' '}
                          {!row.vnindexMatchedDate && (
                            <span className="text-[var(--tv-down-text)] font-semibold" title="Lệch ngày so với VNINDEX">
                              ⚠ Trễ
                            </span>
                          )}
                        </td>
                        <td className="px-2 py-1" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          <span
                            className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                            style={{
                              backgroundColor:
                                row.verdictKind === 'HARD_VETO'
                                  ? 'rgba(242, 54, 69, 0.16)'
                                  : row.verdictKind === 'ACTIONABLE_LONG'
                                    ? 'rgba(8, 153, 129, 0.18)'
                                    : 'rgba(41, 98, 255, 0.16)',
                              color:
                                row.verdictKind === 'HARD_VETO'
                                  ? 'var(--tv-down-text)'
                                  : row.verdictKind === 'ACTIONABLE_LONG'
                                    ? 'var(--tv-up-text)'
                                    : 'var(--tv-cyan-text)',
                            }}
                          >
                            {row.verdictKind === 'HARD_VETO'
                              ? 'CẤM MUA'
                              : row.verdictKind === 'WAIT_LIMIT'
                                ? 'CHỜ LIMIT'
                                : `MUA ${row.strategyId}`}
                          </span>{' '}
                          <span className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                            · {row.nineBallCeiling} · {row.blackboxStars}★
                          </span>
                        </td>
                        <td className="px-2 py-1 text-right" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {row.verdictKind === 'HARD_VETO' ? (
                            <span style={{ color: 'var(--tv-text-muted)' }}>Đóng {fmtPrice(row.signalClosePrice)}</span>
                          ) : (
                            <span>
                              {fmtPrice(row.plannedEntryPrice)} /{' '}
                              <span style={{ color: 'var(--tv-down-text)' }}>{fmtPrice(row.stopLossPrice)}</span> /{' '}
                              <span style={{ color: 'var(--tv-up-text)' }}>{fmtPrice(row.targetTp1Price)}</span>
                            </span>
                          )}
                        </td>
                        <td className="px-2 py-1" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {row.fillStatus === 'FILLED_LIMIT' ? (
                            <span className="text-[var(--tv-up-text)] font-medium">
                              ✓ Khớp {fmtPrice(row.filledPrice)} ({row.filledDate})
                            </span>
                          ) : row.fillStatus === 'CANCELLED_GAP_ATO' ? (
                            <span style={{ color: 'var(--tv-cyan-text)' }}>
                              🛡 Hủy Gap ATO &gt;+1.5%
                            </span>
                          ) : row.fillStatus === 'VETO_BENCHMARK' ? (
                            <span style={{ color: row.vetoSavedLoss ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)' }}>
                              {row.vetoSavedLoss ? '✓ Né sụt giảm thành công' : 'Đối chứng đứng ngoài'}
                            </span>
                          ) : (
                            <span style={{ color: 'var(--tv-text-muted)' }}>{row.fillStatus}</span>
                          )}
                        </td>
                        <td
                          className="px-2 py-1 text-right font-medium"
                          style={{ borderBottom: '1px solid var(--tv-border)', color: pctColor(row.retT3NetPct) }}
                        >
                          {fmtPct(row.retT3NetPct)}
                        </td>
                        <td
                          className="px-2 py-1 text-right font-medium"
                          style={{ borderBottom: '1px solid var(--tv-border)', color: pctColor(row.retT10NetPct) }}
                        >
                          {fmtPct(row.retT10NetPct)}
                        </td>
                        <td
                          className="px-2 py-1 text-right font-semibold"
                          style={{ borderBottom: '1px solid var(--tv-border)', color: pctColor(row.retT20NetPct) }}
                        >
                          {fmtPct(row.retT20NetPct)}
                          {row.realizedRT20 != null && (
                            <span className="text-[9.5px] font-normal ml-1" style={{ color: 'var(--tv-text-secondary)' }}>
                              ({row.realizedRT20 >= 0 ? '+' : ''}
                              {row.realizedRT20.toFixed(2)}R)
                            </span>
                          )}
                        </td>
                        <td className="px-2 py-1 text-right" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {row.mae20dPct != null && row.mfe20dPct != null ? (
                            <>
                              <span style={{ color: 'var(--tv-down-text)' }}>{row.mae20dPct.toFixed(1)}%</span> /{' '}
                              <span style={{ color: 'var(--tv-up-text)' }}>+{row.mfe20dPct.toFixed(1)}%</span>
                            </>
                          ) : (
                            '—'
                          )}
                        </td>
                        <td
                          className="px-2 py-1 text-[10px]"
                          style={{ borderBottom: '1px solid var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                        >
                          <span>
                            {row.blackboxProvenance === 'qmv_real'
                              ? '🟢 QMV Gốc'
                              : row.blackboxProvenance === 'local_proxy_haircut50'
                                ? '🟠 Proxy -50%'
                                : '🔵 Proxy Chuẩn'}
                          </span>{' '}
                          ·{' '}
                          <code style={{ color: row.sha256Valid ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                            {row.payloadSha256.slice(0, 8)}
                          </code>
                        </td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>
          </>
        )}
      </div>
    </div>
  )
}
