import React, { useEffect, useRef, useState } from 'react'
import { Award, CheckCircle2, AlertTriangle, Info, ShieldAlert, X } from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type { DojoDisciplineScorecardDto, SessionDebriefReport } from '../../types/market'
import { formatWorkstationSignedMoney, isBlindDrillMoneyContext } from '../../utils/vnMarket'

export const SessionDebriefModal: React.FC = () => {
  const open = useWorkspaceStore((s) => s.debriefModalOpen)
  const setOpen = useWorkspaceStore((s) => s.setDebriefModalOpen)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replay = useWorkspaceStore((s) => s.replay)
  const completeDojoPracticeSession = useWorkspaceStore((s) => s.completeDojoPracticeSession)

  const activePane = panes.find((p) => p.slotId === activeSlotId) ?? panes[0]
  const dialogRef = useRef<HTMLDialogElement | null>(null)
  const backdropPointerDownOutsideRef = useRef<boolean>(false)

  const [report, setReport] = useState<SessionDebriefReport | null>(null)
  const [dojoCard, setDojoCard] = useState<DojoDisciplineScorecardDto | null>(null)
  const [loading, setLoading] = useState(false)

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    if (open) {
      if (!dlg.open) dlg.showModal()
      setLoading(true)
      const targetTicker = replay?.ticker || activePane.ticker
      const targetIv = (replay?.interval as typeof activePane.interval) || activePane.interval
      void Promise.all([
        api.computeReplayDebrief(targetTicker, targetIv).catch(() => null),
        api.evaluateDojoScorecard(targetTicker, targetIv).catch(() => null),
      ])
        .then(([rep, sc]) => {
          setReport(rep)
          setDojoCard(sc)
          const nonBlindFinishedOrTraded =
            Boolean(replay?.active) &&
            !replay?.blindDrill?.enabled &&
            (replay?.status === 'Completed' || (sc?.evaluatedTrades ?? rep?.closed_trades ?? 0) > 0)
          if (sc && nonBlindFinishedOrTraded) {
            void completeDojoPracticeSession()
          }
        })
        .finally(() => setLoading(false))
    } else if (dlg.open) {
      dlg.close()
    }
  }, [
    open,
    replay?.active,
    replay?.status,
    replay?.blindDrill?.enabled,
    replay?.ticker,
    replay?.interval,
    activePane.ticker,
    activePane.interval,
    completeDojoPracticeSession,
  ])

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    const onClose = () => setOpen(false)
    dlg.addEventListener('close', onClose)
    return () => dlg.removeEventListener('close', onClose)
  }, [setOpen])

  const symForCurrency = report?.symbol ?? activePane.ticker
  const isBlindMoney = isBlindDrillMoneyContext(
    Boolean(replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed),
    symForCurrency,
  )
  const isVnd =
    !isBlindMoney &&
    (symForCurrency.startsWith('HOSE:') ||
      symForCurrency.startsWith('HNX:') ||
      symForCurrency.startsWith('UPCOM:'))

  const fmtPnl = (v: number) =>
    formatWorkstationSignedMoney(v, { isVnd, isBlind: isBlindMoney })

  return (
    <dialog
      ref={dialogRef}
      className="tv-dialog"
      style={{ maxWidth: 'min(94vw, 700px)' }}
      aria-labelledby="debrief-modal-title"
      onCancel={(e) => {
        e.preventDefault()
        setOpen(false)
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && !e.defaultPrevented) {
          e.preventDefault()
          e.stopPropagation()
          setOpen(false)
        }
      }}
      onPointerDown={(e) => {
        const dlg = dialogRef.current
        if (!dlg || e.target !== dlg || (e.clientX === 0 && e.clientY === 0)) {
          backdropPointerDownOutsideRef.current = false
          return
        }
        const rect = dlg.getBoundingClientRect()
        backdropPointerDownOutsideRef.current =
          e.clientX < rect.left ||
          e.clientX > rect.right ||
          e.clientY < rect.top ||
          e.clientY > rect.bottom
      }}
      onPointerUp={(e) => {
        const dlg = dialogRef.current
        if (
          backdropPointerDownOutsideRef.current &&
          dlg &&
          e.target === dlg &&
          !(e.clientX === 0 && e.clientY === 0)
        ) {
          const rect = dlg.getBoundingClientRect()
          if (
            e.clientX < rect.left ||
            e.clientX > rect.right ||
            e.clientY < rect.top ||
            e.clientY > rect.bottom
          ) {
            setOpen(false)
          }
        }
        backdropPointerDownOutsideRef.current = false
      }}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div
        className="flex items-center justify-between px-4 py-3 shrink-0"
        style={{ borderBottom: '1px solid var(--tv-border)' }}
      >
        <div className="flex items-center gap-2">
          <Award className="w-4 h-4 text-[#FBC02D]" />
          <div>
            <h2 id="debrief-modal-title" className="m-0 text-[14.5px] font-semibold">
              Tổng Kết Phiên Luyện Tập & Kỷ Luật Thực Thi — {report?.symbol ?? activePane.ticker}
            </h2>
            <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
              Báo cáo huấn luyện nhân quả (Tuân thủ Cắt lỗ SL, Chi phí Sai lầm & Hiệu suất Setup)
            </div>
          </div>
        </div>
        <button type="button" className="tv-icon-btn w-7 h-7" onClick={() => setOpen(false)} aria-label="Đóng Tổng kết">
          <X className="w-4 h-4" />
        </button>
      </div>

      <div className="p-4 space-y-3 overflow-y-auto tv-scroll max-h-[75vh]">
        {loading ? (
          <div className="text-center py-8 text-[12px]" style={{ color: 'var(--tv-text-secondary)' }}>
            Đang tổng hợp báo cáo kỷ luật phiên luyện tập...
          </div>
        ) : !report ? (
          <div className="text-center py-8 text-[12px]" style={{ color: 'var(--tv-text-secondary)' }}>
            Không thể tải dữ liệu tổng kết phiên.
          </div>
        ) : (
          <>
            {/* KPI Grid */}
            {dojoCard && (
              <div
                className="p-3 rounded space-y-2 tabular-nums"
                style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span
                      className="px-2.5 py-0.5 rounded text-[14px] font-extrabold"
                      style={{
                        backgroundColor: dojoCard.totalScore100 >= 80 ? 'rgba(8, 153, 129, 0.2)' : 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                        color: dojoCard.totalScore100 >= 80 ? 'var(--tv-up-text)' : 'var(--tv-warn-text)',
                      }}
                    >
                      Hạng {dojoCard.grade} · {dojoCard.totalScore100}/100đ
                    </span>
                    <span className="text-[12px] font-semibold">
                      Giám Khảo Kỷ Luật QMV × Medio × Nukida Dojo
                    </span>
                  </div>
                  <span className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                    5 trụ cột × 20đ ({dojoCard.evaluatedTrades} vị thế)
                  </span>
                </div>
                <div className="grid grid-cols-2 sm:grid-cols-5 gap-1.5 text-[10.5px]">
                  <div className="p-1.5 rounded" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>SL & RR&gt;1</div>
                    <strong>{dojoCard.slAndRrGateScore20}/20</strong>
                  </div>
                  <div className="p-1.5 rounded" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Cấu trúc Medio</div>
                    <strong>{dojoCard.structureKeylevelScore20}/20</strong>
                  </div>
                  <div className="p-1.5 rounded" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>VPA / Hộp đen</div>
                    <strong>{dojoCard.vpaFlowTimingScore20}/20</strong>
                  </div>
                  <div className="p-1.5 rounded" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Đi vốn & T+2</div>
                    <strong>{dojoCard.lotAndT2SizingScore20}/20</strong>
                  </div>
                  <div className="p-1.5 rounded" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Quản trị thoát</div>
                    <strong>{dojoCard.exitExecutionScore20}/20</strong>
                  </div>
                </div>
                {dojoCard.violationsVi.length > 0 && (
                  <div className="text-[11px] space-y-0.5 text-[var(--tv-down-text)]">
                    {dojoCard.violationsVi.map((v, i) => (
                      <div key={i}>• {v}</div>
                    ))}
                  </div>
                )}
              </div>
            )}
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 tabular-nums">
              <div className="p-2.5 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                <div className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>Net PnL ({report.closed_trades} lệnh)</div>
                <div className="text-[14px] font-bold" style={{ color: report.total_net_pnl >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                  {fmtPnl(report.total_net_pnl)}
                </div>
                <div className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  {report.total_return_pct >= 0 ? '+' : ''}{report.total_return_pct.toFixed(2)}%
                </div>
              </div>
              <div className="p-2.5 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                <div className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>Tỷ lệ thắng / PF</div>
                <div className="text-[14px] font-bold">
                  {report.win_rate_pct.toFixed(0)}%{' '}
                  <span className="text-[11px] font-normal" style={{ color: 'var(--tv-text-secondary)' }}>
                    ({report.win_count}W/{report.loss_count}L)
                  </span>
                </div>
                <div className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  PF: {report.profit_factor != null ? report.profit_factor.toFixed(2) : '—'}
                </div>
              </div>
              <div className="p-2.5 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                <div className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>Tuân thủ Cắt lỗ (SL)</div>
                <div
                  className="text-[14px] font-bold"
                  style={{
                    color:
                      report.sl_adherence_pct == null
                        ? 'var(--tv-text-secondary)'
                        : report.sl_adherence_pct >= 80
                          ? 'var(--tv-up-text)'
                          : 'var(--tv-warn-text)',
                  }}
                >
                  {report.sl_adherence_pct != null ? `${report.sl_adherence_pct.toFixed(0)}%` : '—'}
                </div>
                <div className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  {report.sl_adherent_positions}/{report.total_opened_positions} vị thế có SL ban đầu
                </div>
              </div>
              <div className="p-2.5 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                <div className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>Tổng R / Max DD</div>
                <div className="text-[14px] font-bold">
                  {report.net_r_multiple >= 0 ? '+' : ''}{report.net_r_multiple.toFixed(2)}R
                </div>
                <div className="text-[10px] text-[var(--tv-down-text)]">
                  DD: -{report.max_drawdown_pct.toFixed(2)}%
                </div>
              </div>
            </div>

            {/* Coaching Callouts */}
            {report.callouts.length > 0 && (
              <div className="space-y-1.5">
                <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                  Nhận xét Huấn luyện (Coaching Callouts)
                </div>
                {report.callouts.map((c, idx) => {
                  const tone =
                    c.severity === 'Positive'
                      ? { color: 'var(--tv-up-text)', border: 'rgba(8, 153, 129, 0.45)', bg: 'rgba(8, 153, 129, 0.12)', Icon: CheckCircle2 }
                      : c.severity === 'Critical'
                        ? { color: 'var(--tv-down-text)', border: 'rgba(242, 54, 69, 0.45)', bg: 'rgba(242, 54, 69, 0.12)', Icon: ShieldAlert }
                        : c.severity === 'Caution'
                          ? { color: 'var(--tv-warn-text)', border: 'rgba(180, 83, 9, 0.45)', bg: 'color-mix(in srgb, var(--tv-warn-text) 12%, transparent)', Icon: AlertTriangle }
                          : { color: 'var(--tv-accent-text)', border: 'rgba(41, 98, 255, 0.45)', bg: 'rgba(41, 98, 255, 0.12)', Icon: Info }
                  const Icon = tone.Icon
                  return (
                    <div
                      key={idx}
                      className="flex items-start gap-2 p-2.5 rounded text-[11.5px]"
                      style={{ backgroundColor: tone.bg, border: `1px solid ${tone.border}` }}
                    >
                      <Icon className="w-4 h-4 shrink-0 mt-0.5" style={{ color: tone.color }} />
                      <div>
                        <div className="font-semibold" style={{ color: tone.color }}>{c.title}</div>
                        <div style={{ color: 'var(--tv-text-primary)' }}>{c.detail}</div>
                      </div>
                    </div>
                  )
                })}
              </div>
            )}

            {/* Setup Edge & Cost of Mistakes side-by-side */}
            <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
              <div className="rounded overflow-hidden" style={{ border: '1px solid var(--tv-border)' }}>
                <div className="px-2.5 py-1.5 text-[11px] font-semibold" style={{ backgroundColor: 'var(--tv-bg-elevated)', borderBottom: '1px solid var(--tv-border)' }}>
                  Hiệu suất theo Setup ({report.setup_breakdown.length})
                </div>
                {report.setup_breakdown.length === 0 ? (
                  <div className="p-3 text-[11px] text-center" style={{ color: 'var(--tv-text-secondary)' }}>
                    Chưa gắn thẻ Setup cho lệnh trong Nhật ký.
                  </div>
                ) : (
                  <table className="tv-table tabular-nums">
                    <thead>
                      <tr>
                        <th scope="col">Setup</th>
                        <th scope="col" className="text-right">Lệnh</th>
                        <th scope="col" className="text-right">Win%</th>
                        <th scope="col" className="text-right">Net PnL</th>
                      </tr>
                    </thead>
                    <tbody>
                      {report.setup_breakdown.map((s) => (
                        <tr key={s.setup}>
                          <td className="font-medium">{s.setup}</td>
                          <td className="text-right">{s.trade_count}</td>
                          <td className="text-right">{s.win_rate_pct.toFixed(0)}%</td>
                          <td className="text-right font-semibold" style={{ color: s.net_pnl >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                            {fmtPnl(s.net_pnl)}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>

              <div className="rounded overflow-hidden" style={{ border: '1px solid var(--tv-border)' }}>
                <div className="px-2.5 py-1.5 text-[11px] font-semibold" style={{ backgroundColor: 'var(--tv-bg-elevated)', borderBottom: '1px solid var(--tv-border)' }}>
                  Chi phí Sai lầm Tâm lý ({report.mistake_breakdown.length})
                </div>
                {report.mistake_breakdown.length === 0 ? (
                  <div className="p-3 text-[11px] text-center" style={{ color: 'var(--tv-text-secondary)' }}>
                    Không phát hiện lỗi kỷ luật được gắn thẻ.
                  </div>
                ) : (
                  <table className="tv-table tabular-nums">
                    <thead>
                      <tr>
                        <th scope="col">Lỗi hành vi</th>
                        <th scope="col" className="text-right">Số lần</th>
                        <th scope="col" className="text-right">Thiệt hại</th>
                      </tr>
                    </thead>
                    <tbody>
                      {report.mistake_breakdown.map((m) => (
                        <tr key={m.mistake}>
                          <td className="font-medium">{m.mistake}</td>
                          <td className="text-right">{m.trade_count}</td>
                          <td className="text-right font-semibold text-[var(--tv-down-text)]">
                            -{fmtPnl(m.adverse_cost_abs).replace(/^[+-]/, '')}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            </div>
          </>
        )}
      </div>

      <div className="flex items-center justify-end px-4 py-2.5 shrink-0" style={{ borderTop: '1px solid var(--tv-border)' }}>
        <button
          type="button"
          className="px-3.5 py-1.5 rounded text-[12px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
          onClick={() => setOpen(false)}
        >
          Đã hiểu & Tiếp tục
        </button>
      </div>
    </dialog>
  )
}
