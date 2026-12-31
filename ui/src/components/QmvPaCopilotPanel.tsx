import React, { useCallback, useEffect, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import {
  Activity,
  AlertTriangle,
  Ban,
  Compass,
  Crosshair,
  Dna,
  EyeOff,
  Layers,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  TrendingUp,
} from 'lucide-react'
import * as api from '../api/tauri'
import { LEGACY_FRAGMENTED_V4_OVERLAY_NAMES } from '../chart/indicators/sumiV4SignatureIndicators'
import { subscribeLiveBarPulse } from '../chart/liveBarPulseBus'
import { useWorkspaceStore } from '../store/workspaceStore'
import type {
  MatchedSymbolPastLossDto,
  PreTradeDejaVuGuardVerdictDto,
  QmvPaCopilotResponseDto,
} from '../types/market'
import {
  formatMatchedPastLossOpenSummaryVi,
  formatMistakeChipVi,
  isSyntheticFormulaTicker,
} from '../utils/vnMarket'
import {
  formatVietnameseEnumBadge,
  sanitizeAgentMarkdownForDisplay,
} from '../utils/vietnameseDisplaySanitizer'
import { FormattedAgentMarkdown } from './SumiAgentDrawer'

function fmtMillionShort(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd)) return '—'
  const m = vnd / 1_000_000
  if (Math.abs(m) >= 1_000) return `${(m / 1_000).toFixed(2)} tỷ`
  return `${m.toFixed(1)}tr`
}

function fmtPrice(v: number | null | undefined, isBlind: boolean): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—'
  if (isBlind || Math.abs(v) < 2000) {
    return v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
  }
  return Math.round(v).toLocaleString('en-US')
}

function localizeVpaStateVi(raw: string | null | undefined): string {
  if (!raw || !raw.trim()) return 'Trung tính'
  return formatVietnameseEnumBadge(raw)
}

function localizeCopilotSeverityVi(severity: string): string {
  switch (severity) {
    case 'HARD_VETO':
      return 'Chặn mua'
    case 'HIGH_RISK_DEJA_VU':
      return 'Rủi ro cao'
    case 'WARN':
    case 'CAUTION':
      return 'Lưu ý'
    case 'CLEAN':
    case 'PASS':
      return 'An toàn'
    default:
      return formatVietnameseEnumBadge(severity)
  }
}

export const QmvPaCopilotPanel: React.FC = () => {
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replay = useWorkspaceStore((s) => s.replay)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const addIndicatorToActivePane = useWorkspaceStore((s) => s.addIndicatorToActivePane)
  const removeIndicatorFromActivePane = useWorkspaceStore((s) => s.removeIndicatorFromActivePane)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const personalForensics = useWorkspaceStore((s) => s.personalForensics)
  const companionRoutineStatus = useWorkspaceStore((s) => s.companionRoutineStatus)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const activePane = panes.find((p) => p.slotId === activeSlotId) ?? panes[0]
  const [data, setData] = useState<QmvPaCopilotResponseDto | null>(null)
  const [pretradeGuard, setPretradeGuard] = useState<PreTradeDejaVuGuardVerdictDto | null>(null)
  const [dejaVuExpanded, setDejaVuExpanded] = useState(false)
  const [loading, setLoading] = useState(false)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [sealing, setSealing] = useState(false)
  const [unadjSyncedNonce, setUnadjSyncedNonce] = useState(0)
  const requestSeqRef = useRef(0)
  const hasDataRef = useRef(false)
  const lastEvalCloseRef = useRef<number | null>(null)
  const lastLiveRefreshAtRef = useRef<number>(0)

  const refresh = useCallback(
    async (opts?: { silent?: boolean }) => {
      const tk = activePane?.ticker
      if (!tk) return
      if (isSyntheticFormulaTicker(tk)) {
        ++requestSeqRef.current
        hasDataRef.current = false
        setData(null)
        setLoading(false)
        return
      }
      if (tk.startsWith('MÃ ẨN') && !replay?.active) return
      const seq = ++requestSeqRef.current
      if (!opts?.silent || !hasDataRef.current) {
        setLoading(true)
        setLoadError(null)
      }
      try {
        const res = await api.computeQmvPaCopilot(tk, activePane.interval, yumekoAsOf)
        if (seq !== requestSeqRef.current) return
        hasDataRef.current = res !== null
        if (typeof res?.diagnosis?.lastClose === 'number' && Number.isFinite(res.diagnosis.lastClose)) {
          lastEvalCloseRef.current = res.diagnosis.lastClose
        }
        setData(res)
        setLoadError(null)
      } catch (err) {
        if (seq !== requestSeqRef.current) return
        setLoadError(String(err))
        if (!opts?.silent) {
          pushToast('error', `Không thể tính QMV/PA Co-Pilot: ${String(err)}`)
        }
      } finally {
        if (seq === requestSeqRef.current) {
          setLoading(false)
        }
      }
    },
    [activePane?.ticker, activePane?.interval, yumekoAsOf, replay?.active, pushToast],
  )

  useEffect(() => {
    if (!api.isTauriRuntime() || !activePane?.ticker) return
    let disposed = false
    let unlisten: (() => void) | null = null
    const expectedTicker = activePane.ticker.trim().toUpperCase()
    void listen<{ ticker?: string; healedSplitsBars?: number }>(
      'sumi://unadjusted-synced',
      (ev) => {
        if (disposed) return
        const evTicker = ev.payload?.ticker?.trim().toUpperCase()
        if (evTicker && evTicker === expectedTicker) {
          setUnadjSyncedNonce((v) => v + 1)
        }
      },
    ).then((fn) => {
      if (disposed) {
        fn()
      } else {
        unlisten = fn
      }
    }).catch(() => {})
    return () => {
      disposed = true
      if (unlisten) unlisten()
    }
  }, [activePane?.ticker])

  useEffect(() => {
    hasDataRef.current = false
    lastEvalCloseRef.current = null
    lastLiveRefreshAtRef.current = 0
  }, [activePane?.ticker, activePane?.interval])

  useEffect(() => {
    if (replay?.active && replayPlaying) return
    void refresh()
  }, [refresh, replay?.cursorIndex, replayPlaying, replay?.blindDrill?.revealed, eodSyncCompletedNonce, unadjSyncedNonce])

  useEffect(() => {
    if (replay?.active || !activePane?.ticker) return
    const expectedSlotId = activePane.slotId
    const expectedTicker = activePane.ticker.trim().toUpperCase()
    const expectedInterval = activePane.interval
    return subscribeLiveBarPulse((pulse) => {
      if (
        (expectedSlotId && pulse.slotId && pulse.slotId !== expectedSlotId) ||
        pulse.ticker.trim().toUpperCase() !== expectedTicker ||
        pulse.interval !== expectedInterval
      ) {
        return
      }
      const now = Date.now()
      if (pulse.isNewBar) {
        lastEvalCloseRef.current = pulse.close
        lastLiveRefreshAtRef.current = now
        void refresh({ silent: true })
        return
      }
      const prevClose = lastEvalCloseRef.current
      const relDelta =
        prevClose === null || !Number.isFinite(prevClose)
          ? Number.POSITIVE_INFINITY
          : Math.abs(pulse.close - prevClose) / Math.max(1, Math.abs(prevClose))
      if (relDelta >= 0.0015 && now - lastLiveRefreshAtRef.current >= 4_000) {
        lastEvalCloseRef.current = pulse.close
        lastLiveRefreshAtRef.current = now
        void refresh({ silent: true })
      }
    })
  }, [activePane?.slotId, activePane?.ticker, activePane?.interval, replay?.active, refresh])

  const diag = data?.diagnosis ?? null
  const isBlind = Boolean(
    data?.blindMasked || (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed),
  )

  const isFormulaTicker = Boolean(activePane?.ticker && isSyntheticFormulaTicker(activePane.ticker))

  useEffect(() => {
    setDejaVuExpanded(false)
  }, [activePane?.ticker])

  useEffect(() => {
    const tk = activePane?.ticker?.trim()
    if (
      !tk ||
      isBlind ||
      isSyntheticFormulaTicker(tk) ||
      tk.startsWith('MÃ ẨN') ||
      tk.toUpperCase().includes('VNINDEX') ||
      tk.toUpperCase().includes('VN30F')
    ) {
      setPretradeGuard(null)
      return
    }
    if (replay?.active && replayPlaying) {
      return
    }
    const effAsOf = api.resolveReplayClampedCompanionAsOf(yumekoAsOf, replay)
    const macroOverrides = api.resolvePretradeRoutineMacroOverrides(companionRoutineStatus, effAsOf)
    let cancelled = false
    void api
      .companionEvaluatePretradeGuard({
        symbol: tk,
        side: 'BUY',
        nineBallCeiling: macroOverrides.nineBallCeiling,
        guardChangeAlert: macroOverrides.guardChangeAlert,
        asOf: effAsOf,
      })
      .then((res) => {
        if (!cancelled) setPretradeGuard(res)
      })
      .catch(() => {
        if (!cancelled) setPretradeGuard(null)
      })
    return () => {
      cancelled = true
    }
  }, [
    activePane?.ticker,
    isBlind,
    yumekoAsOf,
    replay?.active,
    replayPlaying,
    replay?.cutoffTimestampMs,
    companionRoutineStatus,
    eodSyncCompletedNonce,
  ])

  const handleInspectPastLossOnChart = async (loss: MatchedSymbolPastLossDto) => {
    const existing = personalForensics?.campaigns.find((c) => c.campaignId === loss.campaignId)
    if (existing) {
      inspectRealCampaignOnChart(existing)
      return
    }
    try {
      if (replay?.active && replayPlaying) {
      return
    }
    const effAsOf = api.resolveReplayClampedCompanionAsOf(yumekoAsOf, replay)
      const rep = await api.companionGetForensicsReport({ asOf: effAsOf })
      const found = rep.campaigns.find((c) => c.campaignId === loss.campaignId)
      if (found) {
        inspectRealCampaignOnChart(found)
      }
    } catch {
      // non-fatal
    }
  }
  const isHardVeto =
    diag?.actionStance === 'STAND_ASIDE_OR_REDUCE' || diag?.actionStance === 'AVOID'
  const isShortS11 = Boolean(diag?.actionStance?.includes('SHORT'))

  const hasSumiV4PaStructure = activePane?.indicators.some(
    (i) => i.name === 'SUMI_V4_PA_STRUCTURE',
  )
  const hasSumiV4FlowPulse = activePane?.indicators.some(
    (i) => i.name === 'SUMI_V4_FLOW_PULSE',
  )
  const sumiV4DualActive = Boolean(hasSumiV4PaStructure && hasSumiV4FlowPulse)

  const handleEnableSumiV4Overlays = () => {
    if (!activePane) return
    if (sumiV4DualActive) {
      for (const ind of activePane.indicators) {
        if (ind.name === 'SUMI_V4_PA_STRUCTURE' || ind.name === 'SUMI_V4_FLOW_PULSE') {
          removeIndicatorFromActivePane(ind.id)
        }
      }
      pushToast('info', 'Đã tắt bộ đôi Lớp Phủ Đặc Trưng Sumi v4 (PA × VP60 + Flow Pulse)')
      return
    }

    const legacySet = new Set<string>(LEGACY_FRAGMENTED_V4_OVERLAY_NAMES)
    let removedLegacy = 0
    for (const ind of activePane.indicators) {
      if (legacySet.has(ind.name)) {
        removeIndicatorFromActivePane(ind.id)
        removedLegacy++
      }
    }

    const specs = [
      {
        name: 'SUMI_V4_PA_STRUCTURE',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [] as number[],
        visible: true,
      },
      {
        name: 'SUMI_V4_FLOW_PULSE',
        paneId: 'pane_sumi_v4_flow',
        isMain: false,
        calcParams: [] as number[],
        visible: true,
      },
    ]
    for (const sp of specs) {
      if (!activePane.indicators.some((i) => i.name === sp.name)) {
        addIndicatorToActivePane(sp)
      }
    }
    pushToast(
      'success',
      removedLegacy > 0
        ? `Đã bật 2 Lớp Phủ Đặc Trưng Sumi v4 (PA × VP60 + Flow Pulse) & thu gọn ${removedLegacy} chỉ báo rời cũ`
        : 'Đã bật 2 Lớp Phủ Đặc Trưng Sumi v4 (PA × VP60 + Flow Pulse · Zero-Config)',
    )
  }

  const handleSendToTradePlanner = () => {
    if (!diag || isHardVeto) return
    const bo = diag.paNukida.active123bo
    const isDeriv = activePane.ticker.toUpperCase().includes('VN30F')
    if (isShortS11 || (isDeriv && bo?.direction === 'short')) {
      const entry = bo?.direction === 'short' ? bo.touchLine : diag.lastClose
      const rawSl =
        bo?.direction === 'short'
          ? bo.stopLoss
          : (diag.paMedio.borrowedTightSl ??
            diag.paMedio.impKeylevel ??
            diag.qmvZones.resistanceZoneMid ??
            entry * 1.02)
      const sl = rawSl > entry ? rawSl : entry * 1.015
      const oneR = Math.max(Math.abs(sl - entry), entry * 0.01)
      const tp =
        diag.qmvZones.supportZoneMid && diag.qmvZones.supportZoneMid < entry - oneR
          ? diag.qmvZones.supportZoneMid
          : Math.max(0.1, entry - diag.foxDna.optimalFixedR * oneR)
      openTradePlanner({
        ticker: activePane.ticker,
        side: 'SHORT',
        entryPrice: entry,
        stopLoss: sl,
        targetPrice: tp,
      })
      return
    }

    const v4Sig = !isDeriv ? diag.sumiV4Signature : null
    const entry = v4Sig
      ? v4Sig.recommendedEntry
      : isDeriv && bo
        ? bo.touchLine
        : diag.lastClose
    const rawSl =
      v4Sig?.recommendedStopLoss ??
      (isDeriv ? bo?.stopLoss : undefined) ??
      diag.paMedio.borrowedTightSl ??
      diag.paMedio.impKeylevel ??
      diag.qmvZones.supportZoneMid ??
      diag.lastClose * 0.95
    // Sumi v4.3.1 Calibration: cap 1D swing structural SL <= 6.0% & realistic TP1 1.5..2.2R
    const cappedSl = Math.max(rawSl < entry ? rawSl : entry * 0.96, entry * 0.94)
    const sl = Math.min(cappedSl, entry * 0.985)
    const oneR = Math.max(Math.abs(entry - sl), entry * 0.015)
    const swingR = Math.min(2.2, Math.max(1.5, diag.foxDna.optimalFixedR))
    const tp =
      v4Sig?.recommendedTargetHvn && v4Sig.recommendedTargetHvn >= entry + 1.2 * oneR
        ? v4Sig.recommendedTargetHvn
        : diag.qmvZones.resistanceZoneMid &&
            diag.qmvZones.resistanceZoneMid > entry + 1.2 * oneR &&
            diag.qmvZones.resistanceZoneMid <= entry + 3.0 * oneR
          ? diag.qmvZones.resistanceZoneMid
          : entry + swingR * oneR
    openTradePlanner({
      ticker: activePane.ticker,
      side: 'LONG',
      entryPrice: entry,
      stopLoss: sl,
      targetPrice: tp,
    })
  }

  const handleSealScorecardSingle = async () => {
    if (!diag || isBlind) return
    setSealing(true)
    try {
      const entry = await api.forwardScorecardSealSingle({
        ticker: activePane.ticker,
        sourceActor: 'copilot_manual',
        asOfDate: yumekoAsOf,
      })
      pushToast(
        'success',
        `Đã niêm phong ${entry.ticker} (${entry.verdictKind}) vào Sổ Tiền Kiểm · SHA-256 ${entry.payloadSha256.slice(0, 10)}…`,
      )
      openLabTool('scorecard')
    } catch (err) {
      pushToast('error', `Không thể niêm phong Sổ Tiền Kiểm: ${String(err)}`)
    } finally {
      setSealing(false)
    }
  }

  return (
    <div
      role="tabpanel"
      aria-labelledby="rw-tab-copilot"
      className="flex flex-col flex-1 min-h-0 overflow-y-auto overflow-x-hidden tv-scroll p-2 space-y-2.5 text-[11px] tabular-nums"
    >
      {/* Header + Blind Isolation Banner */}
      <div
        className="p-2 rounded space-y-1.5"
        style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
      >
        <div className="flex items-center justify-between gap-1">
          <div className="flex items-center gap-1.5 min-w-0">
            <Compass className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-cyan-text)' }} />
            <span className="font-semibold text-[11.5px] truncate">
              Sumi v4 Co-Pilot · Phễu 2 Bước ({isBlind ? replay?.blindDrill?.aliasCode ?? 'MÃ ẨN' : data?.ticker ?? activePane.ticker})
            </span>
          </div>
          <button
            type="button"
            className="tv-icon-btn w-6 h-6 shrink-0"
            onClick={() => void refresh()}
            title="Cập nhật chẩn đoán QMV × Medio × Nukida"
          >
            <RefreshCw className={`w-3 h-3 ${loading ? 'animate-spin' : ''}`} />
          </button>
        </div>

        {isFormulaTicker && (
          <div
            data-testid="copilot-formula-banner"
            className="p-2 rounded text-[11px] leading-relaxed"
            style={{
              backgroundColor: 'var(--tv-accent-soft)',
              border: '1px solid var(--tv-accent)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <strong>📐 Biểu đồ Công thức Tỷ số / Spread ({activePane.ticker}):</strong> Đã tự động ẩn thông số chẩn đoán của mã cũ. Chọn một cổ phiếu hoặc hợp đồng đơn lẻ để chạy Phễu Co-Pilot QMV × Medio × Nukida.
          </div>
        )}

        {isBlind && (
          <div
            className="flex items-start gap-1.5 p-1.5 rounded text-[11px]"
            style={{
              backgroundColor: 'rgba(41, 98, 255, 0.14)',
              border: '1px solid rgba(41, 98, 255, 0.35)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <EyeOff className="w-3.5 h-3.5 text-[var(--tv-accent-text)] shrink-0 mt-0.5" />
            <span>
              <strong>Khóa Cách Ly Luyện Mù:</strong> Chỉ tính toán nhân quả <code>≤ nến hiện tại</code> trên giá quy chuẩn <code>100.00</code>. Ẩn 100% mã gốc, năm lịch sử &amp; BCTC Yumeko.
            </span>
          </div>
        )}

        {!isBlind && !replay?.active && (data?.staleSessionsBehindVnindex ?? 0) >= 1 && (
          <div
            className="flex items-center justify-between gap-2 p-1.5 rounded text-[11px]"
            style={{
              backgroundColor:
                (data?.staleSessionsBehindVnindex ?? 0) >= 2
                  ? 'rgba(242, 54, 69, 0.14)'
                  : 'color-mix(in srgb, var(--tv-warn-text) 14%, transparent)',
              border: `1px solid ${
                (data?.staleSessionsBehindVnindex ?? 0) >= 2
                  ? 'rgba(242, 54, 69, 0.5)'
                  : 'color-mix(in srgb, var(--tv-warn-text) 45%, transparent)'
              }`,
              color:
                (data?.staleSessionsBehindVnindex ?? 0) >= 2
                  ? 'var(--tv-down-text)'
                  : 'var(--tv-warn-text)',
            }}
          >
            <span className="flex items-start gap-1.5 min-w-0">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span>
                <strong>⚠ Nến 1D trễ {data?.staleSessionsBehindVnindex} phiên</strong> so với{' '}
                <code>HOSE:VNINDEX</code>.
              </span>
            </span>
            <button
              type="button"
              disabled={syncingEod}
              onClick={() => void syncUniverseEod()}
              className="inline-flex items-center justify-center min-h-[24px] px-2 py-0.5 rounded text-[11px] font-semibold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer shrink-0 disabled:opacity-50"
            >
              {syncingEod ? 'Đang tải...' : 'Sync EOD'}
            </button>
          </div>
        )}

        {!isBlind && data?.blackboxProvenance && (
          <div className="flex items-center justify-between gap-1 text-[11px]">
            <span style={{ color: 'var(--tv-text-secondary)' }}>Nguồn Hộp Đen:</span>
            <span
              className="px-1.5 py-0.5 rounded font-semibold"
              style={{
                backgroundColor:
                  data.blackboxProvenance === 'qmv_real'
                    ? 'rgba(8, 153, 129, 0.18)'
                    : data.blackboxProvenance === 'sumi_native_bb_v41'
                      ? 'rgba(41, 98, 255, 0.16)'
                      : data.blackboxProvenance === 'local_proxy_haircut50'
                        ? 'rgba(251, 192, 45, 0.18)'
                        : 'rgba(41, 98, 255, 0.14)',
                color:
                  data.blackboxProvenance === 'qmv_real'
                    ? 'var(--tv-up-text)'
                    : data.blackboxProvenance === 'sumi_native_bb_v41'
                      ? 'var(--tv-accent-text)'
                      : data.blackboxProvenance === 'local_proxy_haircut50'
                        ? 'var(--tv-warn-text)'
                        : 'var(--tv-cyan-text)',
              }}
              title={data.blackboxWarningVi ?? 'Nguồn dữ liệu dòng tiền Hộp đen QMV / Sumi Native BB v4.1'}
            >
              {data.blackboxProvenance === 'qmv_real'
                ? '🟢 QMV Gốc (Yumeko)'
                : data.blackboxProvenance === 'sumi_native_bb_v41'
                  ? '⚡ Sumi Native BB v4.1 (Physical T+2)'
                  : data.blackboxProvenance === 'local_proxy_haircut50'
                    ? '🟠 Proxy Giảm 50% (UPCOM / Trụ ATC)'
                    : '🔵 Proxy Chuẩn Hóa Ngành'}
            </span>
          </div>
        )}

        {!isBlind && data?.tacticalPhase && (
          <div
            className="px-1.5 py-1 rounded text-[11px] space-y-0.5"
            style={{
              backgroundColor:
                data.tacticalPhase.phaseNumber === 5
                  ? 'rgba(242, 54, 69, 0.14)'
                  : data.tacticalPhase.phaseNumber === 4
                    ? 'rgba(251, 192, 45, 0.14)'
                    : data.tacticalPhase.phaseNumber === 3
                      ? 'rgba(8, 153, 129, 0.14)'
                      : 'rgba(41, 98, 255, 0.12)',
              border: `1px solid ${
                data.tacticalPhase.phaseNumber === 5
                  ? 'rgba(242, 54, 69, 0.45)'
                  : data.tacticalPhase.phaseNumber === 4
                    ? 'rgba(180, 83, 9, 0.45)'
                    : data.tacticalPhase.phaseNumber === 3
                      ? 'rgba(8, 153, 129, 0.45)'
                      : 'rgba(41, 98, 255, 0.4)'
              }`,
            }}
            title={data.tacticalPhase.tacticalGuardrailsVi.join(' · ')}
          >
            <div className="font-bold">
              {sanitizeAgentMarkdownForDisplay(data.tacticalPhase.phaseLabelVi)}
            </div>
            <div style={{ color: 'var(--tv-text-secondary)' }}>
              {sanitizeAgentMarkdownForDisplay(data.tacticalPhase.tacticalGuidanceVi)}
            </div>
          </div>
        )}

        {!isBlind &&
          pretradeGuard &&
          ((pretradeGuard.matchedSymbolPastLosses?.length ?? 0) > 0 ||
            !pretradeGuard.passedClean) &&
          (() => {
            const loss0 = pretradeGuard.matchedSymbolPastLosses?.[0]
            const warn0 = pretradeGuard.triggeredWarnings[0]
            const quickTag = loss0
              ? loss0.status === 'open' && typeof loss0.openUnrealizedReturnPct === 'number'
                ? `Đang ${loss0.openUnrealizedReturnPct >= 0 ? '+' : ''}${loss0.openUnrealizedReturnPct.toFixed(1)}%`
                : `${loss0.realizedReturnPct >= 0 ? '+' : ''}${loss0.realizedReturnPct.toFixed(1)}%`
              : warn0
                ? `[${warn0.shortCode}]`
                : ''
            return (
              <div
                data-testid="copilot-pretrade-dejavu-banner"
                className="rounded text-[11px] overflow-hidden"
                style={{
                  backgroundColor:
                    pretradeGuard.severity === 'HARD_VETO'
                      ? 'rgba(242, 54, 69, 0.14)'
                      : 'rgba(251, 192, 45, 0.12)',
                  border: `1px solid ${
                    pretradeGuard.severity === 'HARD_VETO'
                      ? 'rgba(242, 54, 69, 0.5)'
                      : 'rgba(180, 83, 9, 0.45)'
                  }`,
                }}
              >
                <div className="h-[28px] px-2 flex items-center justify-between gap-1 whitespace-nowrap">
                  <span className="min-w-0 flex-1 flex items-center gap-1 font-bold truncate">
                    <ShieldAlert
                      className="w-3.5 h-3.5 shrink-0"
                      style={{
                        color:
                          pretradeGuard.severity === 'HARD_VETO'
                            ? 'var(--tv-down-text)'
                            : 'var(--tv-warn-text)',
                      }}
                    />
                    <span className="truncate">
                      Deja-Vu {pretradeGuard.symbol} · {localizeCopilotSeverityVi(pretradeGuard.severity)}
                      {quickTag ? ` · ${quickTag}` : ''}
                    </span>
                  </span>
                  <div className="flex items-center gap-1 shrink-0">
                    {loss0 && (
                      <button
                        type="button"
                        onClick={() => void handleInspectPastLossOnChart(loss0)}
                        title="Xem vết xe đổ 2021–2026 trên biểu đồ"
                        className="inline-flex items-center justify-center min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF]/15 border-0 cursor-pointer shrink-0 whitespace-nowrap"
                        style={{ color: 'var(--tv-accent-text)' }}
                      >
                        🥋 Vết xe đổ
                      </button>
                    )}
                    <button
                      type="button"
                      data-testid="copilot-dejavu-toggle"
                      aria-expanded={dejaVuExpanded}
                      onClick={() => setDejaVuExpanded((v) => !v)}
                      className="inline-flex items-center justify-center min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold border bg-transparent cursor-pointer shrink-0"
                      style={{
                        borderColor: 'var(--tv-border)',
                        color: 'var(--tv-text-primary)',
                      }}
                    >
                      {dejaVuExpanded ? '▴' : '▾ Chi tiết'}
                    </button>
                  </div>
                </div>
                {dejaVuExpanded && (
                  <div
                    className="px-2 pb-2 pt-1 space-y-1.5 max-h-48 overflow-y-auto tv-scroll"
                    style={{ borderTop: '1px dashed var(--tv-border)' }}
                  >
                    {(pretradeGuard.matchedSymbolPastLosses ?? []).slice(0, 2).map((loss) => {
                      const openSummary = formatMatchedPastLossOpenSummaryVi(loss, fmtMillionShort)
                      return (
                        <div
                          key={loss.campaignId}
                          className="text-[11px] leading-snug"
                          style={{ color: 'var(--tv-text-primary)' }}
                        >
                          {openSummary ? (
                            <span>{openSummary}</span>
                          ) : (
                            <>
                              <strong>
                                Tiền sử {loss.entryDate} → {loss.exitDate ?? 'Đang cầm'}:
                              </strong>{' '}
                              <span className="font-semibold" style={{ color: 'var(--tv-down-text)' }}>
                                {fmtMillionShort(loss.realizedNetPnlVnd)} (
                                {loss.realizedReturnPct.toFixed(1)}%)
                              </span>
                            </>
                          )}
                          {loss.isRoundTripGiveback && (
                            <span>
                              {' '}
                              · 🎢 Tàu lượn (bỏ lỡ đỉnh +
                              {fmtMillionShort(loss.peakUnrealizedPnlVnd)} / +
                              {loss.mfePct.toFixed(1)}%)
                            </span>
                          )}
                          {loss.mistakeCodes.length > 0 && (
                            <span style={{ color: 'var(--tv-text-secondary)' }}>
                              {' '}
                              [{loss.mistakeCodes.map(formatMistakeChipVi).join(', ')}]
                            </span>
                          )}
                        </div>
                      )
                    })}
                    {pretradeGuard.triggeredWarnings.slice(0, 2).map((w) => (
                      <div
                        key={`${w.shortCode}-${w.titleVi}`}
                        className="text-[11px] leading-snug"
                        style={{ color: 'var(--tv-text-secondary)' }}
                      >
                        <FormattedAgentMarkdown
                          text={`**[${w.shortCode}]** ${w.warningMessageVi}`}
                        />
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )
          })()}

        {!isBlind &&
          (data?.corporateSafety ||
            (data?.minorityLeakagePct != null && data.minorityLeakagePct >= 30)) && (
            <div
              className="px-1.5 py-1 rounded text-[11px] space-y-0.5 tabular-nums"
              style={{
                backgroundColor:
                  data?.corporateSafety?.forensicTier === 'severe' ||
                  data?.corporateSafety?.antiDelisting?.passed === false ||
                  (data?.minorityLeakagePct ?? 0) >= 50
                    ? 'rgba(242, 54, 69, 0.14)'
                    : data?.corporateSafety?.forensicTier === 'watch' ||
                        (data?.minorityLeakagePct ?? 0) >= 30
                      ? 'rgba(251, 192, 45, 0.14)'
                      : 'rgba(8, 153, 129, 0.1)',
                border: '1px solid var(--tv-border)',
              }}
              title={
                data?.corporateSafety?.antiDelisting?.failedReasons?.join(' · ') ||
                'Gác cổng Pháp y BCTC Point-in-Time (Dechow F-Score · Altman Z″ · Rò rỉ CĐTS TTM)'
              }
            >
              <div className="flex items-center justify-between gap-1 font-bold">
                <span>Pháp y BCTC PIT:</span>
                <span>
                  {data?.corporateSafety?.forensicTier === 'exempt_financial'
                    ? 'Miễn trừ TC (ICB 83/85/87)'
                    : data?.corporateSafety?.forensicTier === 'severe'
                      ? '🚨 Rủi ro Pháp y cao'
                      : data?.corporateSafety?.forensicTier === 'watch' ||
                          (data?.minorityLeakagePct ?? 0) >= 30
                        ? '⚠ Theo dõi Pháp y'
                        : '✓ Sạch Pháp y'}
                </span>
              </div>
              <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5" style={{ color: 'var(--tv-text-secondary)' }}>
                {data?.corporateSafety?.dechowFScore != null && (
                  <span>Dechow F: <b>{data.corporateSafety.dechowFScore.toFixed(2)}</b></span>
                )}
                {data?.corporateSafety?.altmanZDoublePrime != null && (
                  <span>Altman Z″: <b>{data.corporateSafety.altmanZDoublePrime.toFixed(2)}</b></span>
                )}
                {(data?.minorityLeakagePct ?? data?.corporateSafety?.minorityLeakagePct) != null && (
                  <span>
                    Rò rỉ CĐTS:{' '}
                    <b
                      style={{
                        color:
                          ((data?.minorityLeakagePct ?? data?.corporateSafety?.minorityLeakagePct) ?? 0) >= 30
                            ? 'var(--tv-amber-text)'
                            : undefined,
                      }}
                    >
                      {(data?.minorityLeakagePct ?? data?.corporateSafety?.minorityLeakagePct)?.toFixed(1)}%
                    </b>
                  </span>
                )}
              </div>
            </div>
          )}

        <div className="space-y-1 pt-0.5">
          <button
            type="button"
            onClick={handleEnableSumiV4Overlays}
            title="Lớp Phủ Sumi v4 (Flip-Zone + VP60 + VPA + BB v4.1) — Bật/tắt bộ đôi chỉ báo đặc trưng Zero-Config Sumi v4: SUMI_V4_PA_STRUCTURE (khung giá) + SUMI_V4_FLOW_PULSE (cửa sổ dòng tiền & Hộp số Slot)"
            className="w-full min-h-[26px] flex items-center justify-center gap-1 py-1 px-1.5 rounded text-[11px] font-semibold text-white border-0 cursor-pointer min-w-0"
            style={{
              backgroundColor: sumiV4DualActive ? '#047857' : '#2962FF',
            }}
          >
            <Layers className="w-3 h-3 shrink-0" />
            <span className="truncate">
              {sumiV4DualActive
                ? '✓ Đang Bật Lớp Phủ Sumi v4'
                : 'Lớp Phủ Sumi v4 (Flip-Zone · VP60)'}
            </span>
          </button>
          <button
            type="button"
            disabled={!diag || isHardVeto}
            onClick={handleSendToTradePlanner}
            title={
              isHardVeto
                ? 'Cổng Chặn Cứng (Hard Structural Veto) đang kích hoạt — cấm mở vị thế Mua mới!'
                : isShortS11
                  ? 'Mở phiếu tính vị thế SHORT phái sinh S11 (SL trên Entry, TP dưới Entry)'
                  : 'Mở Kế Hoạch Đi Vốn 1 Full Slot (12.5% NAV) chuẩn QMV'
            }
            className="w-full min-h-[26px] flex items-center justify-center gap-1 py-1 px-1.5 rounded text-[11px] font-semibold cursor-pointer disabled:cursor-not-allowed min-w-0"
            style={
              isHardVeto
                ? {
                    backgroundColor: 'rgba(242, 54, 69, 0.14)',
                    border: '1px solid rgba(242, 54, 69, 0.6)',
                    color: 'var(--tv-down-text)',
                  }
                : isShortS11
                  ? {
                      backgroundColor: '#B91C1C',
                      border: '1px solid #B91C1C',
                      color: '#FFFFFF',
                    }
                  : {
                      backgroundColor: '#047857',
                      border: '1px solid #047857',
                      color: '#FFFFFF',
                      opacity: !diag ? 0.5 : 1,
                    }
            }
          >
            {isHardVeto ? <Ban className="w-3 h-3 shrink-0" /> : <Crosshair className="w-3 h-3 shrink-0" />}
            <span className="truncate">
              {isHardVeto
                ? 'Cấm Mua (Hard Veto)'
                : isShortS11
                  ? 'Phiếu SHORT S11'
                  : '🎯 Lập Lệnh 1 Slot (12.5%)'}
            </span>
          </button>
        </div>

        {!isBlind && diag && (
          <button
            type="button"
            disabled={sealing}
            onClick={() => void handleSealScorecardSingle()}
            className="w-full min-h-[26px] flex items-center justify-center gap-1 py-1 px-2 rounded text-[11px] font-semibold border cursor-pointer disabled:opacity-50"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
            title="Niêm phong phán quyết hiện tại (kể cả Chặn mua làm đối chứng) bằng chữ ký SHA-256 vào Sổ Tiền Kiểm Hàng Ngày"
          >
            <ShieldCheck className="w-3 h-3 text-[var(--tv-up-text)] shrink-0" />
            <span>{sealing ? 'Đang niêm phong SHA-256...' : 'Niêm Phong Sổ Tiền Kiểm SHA-256'}</span>
          </button>
        )}
      </div>

      {!isFormulaTicker && loading && !diag && (
        <div
          data-testid="copilot-loading-skeleton"
          role="status"
          aria-live="polite"
          className="space-y-2"
        >
          <div
            className="p-2.5 rounded space-y-2"
            style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
          >
            <div className="flex items-center gap-1.5 font-semibold text-[11px]" style={{ color: 'var(--tv-accent-text)' }}>
              <RefreshCw className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
              <span>Đang tính Phễu 2 Bước QMV × Medio × Nukida...</span>
            </div>
            <div className="space-y-1.5">
              <div className="h-3 rounded w-4/5" style={{ backgroundColor: 'var(--tv-hover)' }} />
              <div className="h-3 rounded w-3/5" style={{ backgroundColor: 'var(--tv-hover)' }} />
            </div>
          </div>
          {[
            'Câu 1 · Tầng 1 — Dòng tiền Hộp Đen & Ưu tiên Slot',
            'Câu 2 · Tầng 2 — Cấu trúc Flip-Zone × VP60 × VPA',
            'Hồ sơ Tính nết Cáo (Fox DNA) & Cổng CAND_K',
          ].map((label) => (
            <div
              key={label}
              className="p-2.5 rounded space-y-2"
              style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
            >
              <div className="text-[11px] font-semibold" style={{ color: 'var(--tv-text-secondary)' }}>
                {label}
              </div>
              <div className="grid grid-cols-2 gap-1.5">
                <div className="h-2.5 rounded" style={{ backgroundColor: 'var(--tv-hover)' }} />
                <div className="h-2.5 rounded" style={{ backgroundColor: 'var(--tv-hover)' }} />
                <div className="h-2.5 rounded w-3/4" style={{ backgroundColor: 'var(--tv-hover)' }} />
                <div className="h-2.5 rounded w-2/3 justify-self-end" style={{ backgroundColor: 'var(--tv-hover)' }} />
              </div>
            </div>
          ))}
        </div>
      )}

      {!isFormulaTicker && !loading && !diag && loadError && (
        <div
          data-testid="copilot-error-retry-card"
          className="p-3 rounded space-y-2 text-[11px]"
          style={{
            backgroundColor: 'rgba(242, 54, 69, 0.1)',
            border: '1px solid rgba(242, 54, 69, 0.45)',
          }}
        >
          <div className="flex items-start gap-1.5 font-semibold" style={{ color: 'var(--tv-down-text)' }}>
            <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>Chưa tải được dữ liệu chẩn đoán Co-Pilot cho {activePane.ticker}</span>
          </div>
          <div className="leading-snug" style={{ color: 'var(--tv-text-secondary)' }}>
            {loadError}
          </div>
          <button
            type="button"
            onClick={() => void refresh()}
            className="px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1"
          >
            <RefreshCw className="w-3 h-3" />
            <span>Thử lại ngay</span>
          </button>
        </div>
      )}

      {diag && (
        <>
          {/* 0. Sumi v4 3-Second Two-Question QMV Diagnosis (`Câu 1: Có Tiền Vào Không?` + `Câu 2: Bất Thường Giá & KL Ở Đâu?`) */}
          {diag.sumiV4TwoStep && (
            <div
              className="p-2 rounded space-y-2"
              style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
            >
              {/* Câu 1 */}
              <div className="space-y-1">
                <div className="flex items-center justify-between gap-1">
                  <span className="text-[11px] font-bold uppercase tracking-wide" style={{ color: 'var(--tv-accent-text)' }}>
                    Câu 1 · Tầng 1 — Có Tiền Vào Không?
                  </span>
                  <span
                    className="px-1.5 py-0.5 rounded text-[11px] font-bold"
                    style={{
                      backgroundColor: diag.sumiV4TwoStep.tier1OverallPass
                        ? 'rgba(8, 153, 129, 0.2)'
                        : 'rgba(242, 54, 69, 0.18)',
                      color: diag.sumiV4TwoStep.tier1OverallPass ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                    }}
                  >
                    {diag.sumiV4TwoStep.tier1OverallPass ? '✓ ĐẠT TẦNG 1' : '✕ CHƯA ĐẠT TẦNG 1'}
                  </span>
                </div>
                <div className="grid grid-cols-2 gap-x-2 gap-y-0.5 text-[11px]">
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Native BB v4.1:</span>
                  <span
                    className="text-right font-bold"
                    style={{
                      color:
                        diag.sumiV4TwoStep.nativeBbStatus === 'TienKhoe'
                          ? 'var(--tv-up-text)'
                          : diag.sumiV4TwoStep.nativeBbStatus === 'TienDuyTri'
                            ? 'var(--tv-accent-text)'
                            : diag.sumiV4TwoStep.nativeBbStatus === 'TienBaoHoa'
                              ? 'var(--tv-warn-text)'
                              : 'var(--tv-down-text)',
                    }}
                  >
                    {diag.sumiV4TwoStep.nativeBbStatusLabelVi}
                  </span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>EM03 / RS20 vs VNI:</span>
                  <span className="text-right font-semibold">
                    {diag.sumiV4TwoStep.em03 >= 0 ? '+' : ''}
                    {diag.sumiV4TwoStep.em03.toFixed(2)} ·{' '}
                    {diag.sumiV4TwoStep.rs20VsVnindexPct >= 0 ? '+' : ''}
                    {diag.sumiV4TwoStep.rs20VsVnindexPct.toFixed(1)}%
                  </span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Điểm Ưu Tiên Slot:</span>
                  <span className="text-right font-bold" style={{ color: 'var(--tv-cyan-text)' }}>
                    {diag.sumiV4TwoStep.tieBreakerPriorityScore.toFixed(0)} / 100
                  </span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Chu kỳ &amp; SMA50:</span>
                  <span className="text-right font-medium">
                    Nút {diag.qmvCycle.nodeNumber}/8 ({diag.sumiV4TwoStep.cycleNode0To3 ? '0..3 ✓' : '4..8 ⚠'}) ·{' '}
                    {diag.sumiV4TwoStep.aboveSma50 ? 'Trên SMA50 ✓' : 'Dưới SMA50 ✕'}
                  </span>
                </div>
                <div className="flex flex-wrap gap-1 pt-0.5">
                  {diag.sumiV4TwoStep.retailFomoVeto ? (
                    <span className="px-1.5 py-0 rounded text-[11px] font-bold bg-[#B91C1C] text-white">
                      ⚠ Khóa FOMO Nhỏ Lẻ (MPICP {diag.sumiV4TwoStep.mpicpV4.toFixed(0)} ≥ 82)
                    </span>
                  ) : (
                    <span
                      className="px-1.5 py-0 rounded text-[11px] font-semibold"
                      style={{ backgroundColor: 'rgba(8, 153, 129, 0.14)', color: 'var(--tv-up-text)' }}
                    >
                      MPICP {diag.sumiV4TwoStep.mpicpV4.toFixed(0)} &lt; 82 (An toàn FOMO)
                    </span>
                  )}
                  {diag.sumiV4TwoStep.stealthAccumulation && (
                    <span
                      className="px-1.5 py-0 rounded text-[11px] font-bold"
                      style={{ backgroundColor: 'rgba(59, 130, 246, 0.18)', color: 'var(--tv-accent-text)' }}
                    >
                      Gom Ngầm Nền Hẹp
                    </span>
                  )}
                </div>
              </div>

              {/* Câu 2 */}
              <div className="space-y-1 pt-1.5 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                <div className="flex items-center justify-between gap-1">
                  <span className="text-[11px] font-bold uppercase tracking-wide" style={{ color: 'var(--tv-up-text)' }}>
                    Câu 2 · Tầng 2 — Bất Thường Giá &amp; KL Ở Đâu?
                  </span>
                  <span
                    className="px-1.5 py-0.5 rounded text-[11px] font-bold"
                    style={{
                      backgroundColor:
                        diag.sumiV4TwoStep.legARetestReady || diag.sumiV4TwoStep.legBBreakoutReady
                          ? 'rgba(8, 153, 129, 0.2)'
                          : diag.sumiV4TwoStep.vpaClimaxWarning || diag.sumiV4TwoStep.veto3dayOrRr
                            ? 'rgba(242, 54, 69, 0.18)'
                            : 'rgba(251, 192, 45, 0.16)',
                      color:
                        diag.sumiV4TwoStep.legARetestReady || diag.sumiV4TwoStep.legBBreakoutReady
                          ? 'var(--tv-up-text)'
                          : diag.sumiV4TwoStep.vpaClimaxWarning || diag.sumiV4TwoStep.veto3dayOrRr
                            ? 'var(--tv-down-text)'
                            : 'var(--tv-warn-text)',
                    }}
                  >
                    {diag.sumiV4Signature?.buySignal === 'trigger_m2_breakout_lvn' ||
                    diag.sumiV4TwoStep.legBBreakoutReady
                      ? '★ M2 · VƯỢT CẢN LVN (↔ QMV SIG 4)'
                      : diag.sumiV4Signature?.buySignal === 'trigger_m3_flip_retest' ||
                          diag.sumiV4TwoStep.legARetestReady
                        ? '★ M3 · RETEST TIẾT CUNG (↔ QMV SIG 3)'
                        : diag.sumiV4Signature?.buySignal === 'watch_m1_support'
                          ? '◇ NỀN M1 · QUAN SÁT (↔ QMV SIG 1–2)'
                          : diag.sumiV4TwoStep.veto3dayOrRr
                            ? '⚠ KHÓA R:R / KÉO NÓNG 3P'
                            : '◇ QUAN SÁT VÙNG GIÁ'}
                  </span>
                </div>
                <div className="grid grid-cols-2 gap-x-2 gap-y-0.5 text-[11px]">
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Flip-Zone / Hỗ trợ:</span>
                  <span className="text-right font-semibold">
                    {fmtPrice(diag.sumiV4TwoStep.flipZoneLevel, isBlind)} · Chạm{' '}
                    <span
                      style={{
                        color: diag.sumiV4TwoStep.thirdTouchWeakened
                          ? 'var(--tv-down-text)'
                          : 'var(--tv-up-text)',
                      }}
                    >
                      {diag.sumiV4TwoStep.flipZoneTouches} lần
                      {diag.sumiV4TwoStep.thirdTouchWeakened ? ' (≥3 suy yếu!)' : ' (≤2 tươi)'}
                    </span>
                  </span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>VP 60d (POC / VAH):</span>
                  <span className="text-right">
                    {diag.sumiV4TwoStep.vp60Valid
                      ? `${fmtPrice(diag.sumiV4TwoStep.vp60Poc, isBlind)} / ${fmtPrice(diag.sumiV4TwoStep.vp60Vah, isBlind)}`
                      : '—'}
                  </span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>HVN Cản Trên &amp; R:R:</span>
                  <span
                    className="text-right font-semibold"
                    style={{
                      color:
                        diag.sumiV4TwoStep.vp60NextHvnAbove === null ||
                        (diag.sumiV4TwoStep.vp60CausalRr ?? 0) >= 1.2
                          ? 'var(--tv-up-text)'
                          : 'var(--tv-down-text)',
                    }}
                  >
                    {diag.sumiV4TwoStep.vp60NextHvnAbove !== null
                      ? `${fmtPrice(diag.sumiV4TwoStep.vp60NextHvnAbove, isBlind)} (${diag.sumiV4TwoStep.vp60CausalRr !== null ? `${diag.sumiV4TwoStep.vp60CausalRr.toFixed(2)}R` : '—'})`
                      : 'Thoáng cản (Open Air)'}
                  </span>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>VPA &amp; Vùng VP60:</span>
                  <span className="text-right font-medium">
                    {diag.sumiV4TwoStep.vpaTietCung2a2
                      ? 'Tiết cung 2A-2 ✓'
                      : diag.sumiV4TwoStep.vpaBreakout23
                        ? 'Breakout 2/3 ✓'
                        : diag.sumiV4TwoStep.vpaClimaxWarning
                          ? '⚠ Climax / Đỉnh'
                          : localizeVpaStateVi(diag.qmvVpa.vpaState)}{' '}
                    · {diag.sumiV4TwoStep.vp60InLvnOrOpenAir ? 'LVN/OpenAir' : 'Trong VA'}
                  </span>
                </div>
              </div>
            </div>
          )}

          {/* 1. Unified Stance & Fox Advocate Warnings */}
          <div
            className="p-2 rounded space-y-1.5"
            style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
          >
            <div className="flex items-center justify-between gap-1">
              <span className="text-[11px] font-bold uppercase tracking-wide" style={{ color: 'var(--tv-cyan-text)' }}>
                Phán Quyết Tam Hợp 6 Bước
              </span>
              <span
                className="px-1.5 py-0.5 rounded text-[11px] font-bold"
                style={{
                  backgroundColor:
                    diag.actionStance === 'AVOID' || diag.actionStance === 'STAND_ASIDE_OR_REDUCE'
                      ? 'rgba(242, 54, 69, 0.2)'
                      : diag.actionStance.includes('STRONG') || diag.actionStance.includes('DIAMOND')
                        ? 'rgba(8, 153, 129, 0.2)'
                        : 'rgba(251, 192, 45, 0.18)',
                  color:
                    diag.actionStance === 'AVOID' || diag.actionStance === 'STAND_ASIDE_OR_REDUCE'
                      ? 'var(--tv-down-text)'
                      : diag.actionStance.includes('STRONG') || diag.actionStance.includes('DIAMOND')
                        ? 'var(--tv-up-text)'
                        : 'var(--tv-warn-text)',
                }}
              >
                {diag.qmvBlackbox.stars}★ · {diag.qmvBlackbox.starMomentum === 'tot_hon' ? 'Tốt hơn ↑' : diag.qmvBlackbox.starMomentum === 'kem_hon' ? 'Kém hơn ↓' : 'Ổn định'}
              </span>
            </div>
            <div className="font-semibold text-[11.5px]">
              {sanitizeAgentMarkdownForDisplay(diag.actionLabelVi)}
            </div>

            {diag.foxAdvocateWarnings.length > 0 && (
              <div className="space-y-1 pt-1 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                {diag.foxAdvocateWarnings.map((w, idx) => (
                  <div key={idx} className="flex items-start gap-1 text-[11px]" style={{ color: 'var(--tv-warn-text)' }}>
                    <AlertTriangle className="w-3 h-3 shrink-0 mt-0.5" />
                    <span>{sanitizeAgentMarkdownForDisplay(w)}</span>
                  </div>
                ))}
              </div>
            )}
          </div>

          {/* 2. Medio Structure & Important Keylevel */}
          <div
            className="p-2 rounded space-y-1"
            style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
          >
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1 text-[11px] font-bold text-[var(--tv-up-text)]">
                <TrendingUp className="w-3 h-3" />
                <span>Cấu Trúc Medio (48 Bài)</span>
              </span>
              <span className="text-[11px] font-semibold">
                {diag.paMedio.trend === 'uptrend'
                  ? 'Uptrend ↑'
                  : diag.paMedio.trend === 'downtrend'
                    ? 'Downtrend ↓'
                    : 'Sideways'}
              </span>
            </div>
            <div className="grid grid-cols-2 gap-x-2 gap-y-0.5 text-[11px]">
              <span style={{ color: 'var(--tv-text-secondary)' }}>Keylevel QT:</span>
              <span className="text-right font-semibold">
                {fmtPrice(diag.paMedio.impKeylevel, isBlind)}
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>KL Sóng Hồi:</span>
              <span className="text-right">
                {fmtPrice(diag.paMedio.pullbackImpKeylevel, isBlind)}
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>Fibo 0.50 – 0.618:</span>
              <span className="text-right">
                {fmtPrice(diag.paMedio.fibo50Level, isBlind)} – {fmtPrice(diag.paMedio.fibo618Level, isBlind)}
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>Số nhịp đẩy:</span>
              <span className="text-right font-medium">
                {diag.paMedio.impulseLegCount} {diag.paMedio.lateTrendParadoxWarning ? '⚠ Già sóng' : ''}
              </span>
            </div>
            <div className="flex flex-wrap gap-1 pt-1">
              {diag.paMedio.diamondConfluence && (
                <span className="px-1.5 py-0 rounded text-[11px] font-bold bg-[#FBC02D] text-black">
                  💎 Hợp Lưu Kim Cương
                </span>
              )}
              {diag.paMedio.pullbackEndedTrigger && (
                <span className="px-1.5 py-0 rounded text-[11px] font-semibold bg-[#047857] text-white">
                  CHoCH Kết Thúc Hồi
                </span>
              )}
              {diag.paMedio.falseBreakTrap && (
                <span className="px-1.5 py-0 rounded text-[11px] font-semibold bg-[#FF9800] text-black">
                  Bẫy Phá Vỡ Giả 2 Nến
                </span>
              )}
              {diag.paMedio.filledGapNoise && (
                <span className="px-1.5 py-0 rounded text-[11px] font-semibold bg-[#7E22CE] text-white">
                  Lọc Nhiễu GAP Lấp Ngay
                </span>
              )}
            </div>
          </div>

          {/* 3. Nukida 123BO & QMV VPA SMA5 */}
          <div
            className="p-2 rounded space-y-1"
            style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
          >
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1 text-[11px] font-bold" style={{ color: 'var(--tv-cyan-text)' }}>
                <Activity className="w-3 h-3" />
                <span>Nukida 123BO × QMV VPA</span>
              </span>
              <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Nút {diag.qmvCycle.nodeNumber}/8 · R:R {(diag.qmvZones.causalRrRatio ?? 0).toFixed(2)}
              </span>
            </div>
            <div className="grid grid-cols-2 gap-x-2 gap-y-0.5 text-[11px]">
              <span style={{ color: 'var(--tv-text-secondary)' }}>123BO Hiện tại:</span>
              <span className="text-right font-semibold">
                {diag.paNukida.active123bo
                  ? `${diag.paNukida.active123bo.direction.toUpperCase()} @ ${fmtPrice(diag.paNukida.active123bo.touchLine, isBlind)}`
                  : diag.paNukida.pendingRetestTouchLine != null
                    ? `Chờ Retest @ ${fmtPrice(diag.paNukida.pendingRetestTouchLine, isBlind)} (SL ${fmtPrice(diag.paNukida.pendingRetestStopLoss, isBlind)})`
                    : 'Đang chờ mẫu hình'}
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>RVol / SMA(Vol,5):</span>
              <span className="text-right font-medium">
                {diag.qmvVpa.rvolSma5 != null ? `${diag.qmvVpa.rvolSma5.toFixed(2)}x` : '—'}{' '}
                {diag.paNukida.vpaSma5Confirmed ? '✓' : ''}
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>Trạng thái VPA:</span>
              <span className="text-right truncate">{localizeVpaStateVi(diag.qmvVpa.vpaState)}</span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>Z50_Safe (T+ / Sóng):</span>
              <span className="text-right">
                {diag.qmvBlackbox.z50SafeT05.toFixed(1)} / {diag.qmvBlackbox.z50SafeT20.toFixed(1)}
              </span>
            </div>
            {(diag.paNukida.isFingerPattern || diag.paNukida.wickSweepPenalty) && (
              <div className="flex flex-wrap gap-1 pt-1">
                {diag.paNukida.isFingerPattern && (
                  <span className="px-1.5 py-0 rounded text-[11px] font-bold bg-[#00BCD4] text-black">
                    🖐 Mô Hình Ngón Tay (+ · Room {diag.paNukida.roomToOppR.toFixed(1)}R)
                  </span>
                )}
                {diag.paNukida.wickSweepPenalty && (
                  <span className="px-1.5 py-0 rounded text-[11px] font-semibold bg-[#B91C1C] text-white">
                    ⚠ Quét Râu Đường Chạm (-Điểm)
                  </span>
                )}
              </div>
            )}
          </div>

          {/* 4. Fox DNA Behavioral Profile */}
          <div
            className="p-2 rounded space-y-1.5"
            style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
          >
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1 text-[11px] font-bold" style={{ color: 'var(--tv-purple-text)' }}>
                <Dna className="w-3 h-3" />
                <span>Hồ Sơ Tính Nết Cáo (Fox DNA)</span>
              </span>
              {diag.foxDna.isBoCungManipulated && (
                <span className="inline-flex items-center gap-0.5 px-1 rounded text-[11px] font-bold bg-[#B91C1C] text-white">
                  <ShieldAlert className="w-2.5 h-2.5" />
                  <span>BO CUNG</span>
                </span>
              )}
            </div>
            <div className="text-[11px] font-medium">
              {sanitizeAgentMarkdownForDisplay(diag.foxDna.behavioralLabelVi)}
            </div>
            <div className="grid grid-cols-2 gap-x-2 gap-y-0.5 text-[11px]">
              {!isBlind && (
                <>
                  <span style={{ color: 'var(--tv-text-secondary)' }}>Beta Tăng / Giảm:</span>
                  <span className="text-right">
                    {diag.foxDna.upsideBeta.toFixed(2)} / {diag.foxDna.downsideBeta.toFixed(2)}
                  </span>
                </>
              )}
              <span style={{ color: 'var(--tv-text-secondary)' }}>Breakout Thật T+3:</span>
              <span
                className="text-right font-semibold"
                style={{
                  color:
                    diag.foxDna.trueBreakoutT3RatePct >= 50
                      ? 'var(--tv-up-text)'
                      : 'var(--tv-down-text)',
                }}
              >
                {diag.foxDna.trueBreakoutT3RatePct.toFixed(0)}% (Xịt {diag.foxDna.bullTrapT3RatePct.toFixed(0)}%)
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>Fixed R Tối Ưu (MFE):</span>
              <span className="text-right font-bold" style={{ color: 'var(--tv-cyan-text)' }}>
                {diag.foxDna.optimalFixedR.toFixed(1)}R
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>MA &amp; Dao động hợp vía:</span>
              <span className="text-right font-medium">
                MA{diag.foxDna.bestRespectingMa} · {diag.foxDna.bestOscillator}
              </span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>Playbook sở trường:</span>
              <span className="text-right font-semibold" style={{ color: 'var(--tv-accent-text)' }}>
                {diag.foxDna.recommendedPlaybooks.map(formatVietnameseEnumBadge).join(', ')}
              </span>
            </div>
          </div>

          {!isBlind && (diag.pitBctcGate || diag.u3TechnicalGate) && (
            <div
              className="p-2 rounded space-y-1.5"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="flex items-center justify-between gap-1">
                <span className="text-[11px] font-bold" style={{ color: 'var(--tv-up-text)' }}>
                  Cổng Định Lượng CAND_K (U6 BCTC PIT &amp; U3 RS)
                </span>
                <div className="inline-flex items-center gap-1">
                  {diag.pitBctcGate && (
                    <span
                      className="px-1 py-0.5 rounded text-[11px] font-bold"
                      style={{
                        backgroundColor: diag.pitBctcGate.u6Passed
                          ? 'rgba(16, 185, 129, 0.18)'
                          : 'rgba(242, 54, 69, 0.22)',
                        color: diag.pitBctcGate.u6Passed ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                      }}
                    >
                      {diag.pitBctcGate.u6Passed ? 'ĐẠT U6' : 'CHẶN U6'}
                    </span>
                  )}
                  {diag.u3TechnicalGate && (
                    <span
                      className="px-1 py-0.5 rounded text-[11px] font-bold"
                      style={{
                        backgroundColor: diag.u3TechnicalGate.u3Passed
                          ? 'rgba(59, 130, 246, 0.18)'
                          : 'rgba(245, 158, 11, 0.22)',
                        color: diag.u3TechnicalGate.u3Passed ? 'var(--tv-accent-text)' : 'var(--tv-warn-text)',
                      }}
                    >
                      {diag.u3TechnicalGate.u3Passed ? 'ĐẠT U3' : 'CHỜ U3'}
                    </span>
                  )}
                </div>
              </div>

              <div className="grid grid-cols-2 gap-x-2 gap-y-0.5 text-[11px] tabular-nums">
                {diag.pitBctcGate?.hasPitBctc ? (
                  <>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>
                      Kỳ BCTC PIT ({diag.pitBctcGate.quarterLabel ?? '—'}):
                    </span>
                    <span className="text-right font-semibold">
                      ROE{' '}
                      {diag.pitBctcGate.roePct !== null
                        ? `${diag.pitBctcGate.roePct.toFixed(1)}%`
                        : '—'}{' '}
                      · EPS YoY{' '}
                      {diag.pitBctcGate.epsYoyPct !== null
                        ? `${diag.pitBctcGate.epsYoyPct >= 0 ? '+' : ''}${diag.pitBctcGate.epsYoyPct.toFixed(1)}%`
                        : '—'}
                    </span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>
                      Pha loãng giấy IAS-33:
                    </span>
                    <span
                      className="text-right font-semibold"
                      style={{
                        color:
                          (diag.pitBctcGate.dilutionPct ?? 0) >= 20 ? 'var(--tv-down-text)' : 'var(--tv-up-text)',
                      }}
                    >
                      {diag.pitBctcGate.dilutionPct !== null
                        ? `${diag.pitBctcGate.dilutionPct >= 0 ? '+' : ''}${diag.pitBctcGate.dilutionPct.toFixed(1)}%`
                        : '0.0%'}
                    </span>
                  </>
                ) : (
                  <>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>BCTC PIT:</span>
                    <span className="text-right" style={{ color: 'var(--tv-text-muted)' }}>
                      Chưa có kỳ BCTC công bố
                    </span>
                  </>
                )}

                {diag.u3TechnicalGate && (
                  <>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>
                      RS20 / RS60 vs VNI:
                    </span>
                    <span
                      className="text-right font-semibold"
                      style={{
                        color:
                          (diag.u3TechnicalGate.rs20VsVnindexPct ?? 0) >= 0
                            ? 'var(--tv-up-text)'
                            : 'var(--tv-down-text)',
                      }}
                    >
                      {diag.u3TechnicalGate.rs20VsVnindexPct !== null
                        ? `${diag.u3TechnicalGate.rs20VsVnindexPct >= 0 ? '+' : ''}${diag.u3TechnicalGate.rs20VsVnindexPct.toFixed(1)}%`
                        : '—'}{' '}
                      /{' '}
                      {diag.u3TechnicalGate.rs60VsVnindexPct !== null
                        ? `${diag.u3TechnicalGate.rs60VsVnindexPct >= 0 ? '+' : ''}${diag.u3TechnicalGate.rs60VsVnindexPct.toFixed(1)}%`
                        : '—'}
                    </span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>Độ giãn trên SMA50:</span>
                    <span
                      className="text-right font-semibold"
                      style={{
                        color:
                          (diag.u3TechnicalGate.extSma50Pct ?? 0) >= 15
                            ? 'var(--tv-warn-text)'
                            : 'var(--tv-text-primary)',
                      }}
                    >
                      {diag.u3TechnicalGate.extSma50Pct !== null
                        ? `${diag.u3TechnicalGate.extSma50Pct >= 0 ? '+' : ''}${diag.u3TechnicalGate.extSma50Pct.toFixed(1)}%`
                        : '—'}
                    </span>
                  </>
                )}
              </div>
            </div>
          )}
        </>
      )}
    </div>
  )
}
