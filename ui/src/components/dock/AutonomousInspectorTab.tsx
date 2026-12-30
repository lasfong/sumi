import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import {
  Activity,
  Award,
  BarChart3,
  ClipboardList,
  Crosshair,
  FilterX,
  Layers,
  Play,
  RefreshCw,
  Search,
  Send,
  Swords,
  Zap,
} from 'lucide-react'
import * as api from '../../api/tauri'
import {
  scaleArmedOrderForUserCapital,
  useWorkspaceStore,
} from '../../store/workspaceStore'
import {
  isTacticalPhase4,
  reconcilePhase4WeakRs20Override,
  resolveEffectivePhase4WeakRs20Lock,
} from './StockScreenerTab'
import type {
  AutonomousArmedOrderDto,
  AutonomousCampaignDto,
  AutonomousCurvePointDto,
  AutonomousInspectorBundleDto,
  AutonomousJournalRowDto,
} from '../../types/market'

const ROW_HEIGHT = 30
const OVERSCAN_ROWS = 14

const CYCLE_SHORT_LABELS: Record<string, string> = {
  C1_2010_2012: 'C1 10–12',
  C2_2013_2015: 'C2 13–15',
  C3_2016_2019: 'C3 16–19',
  C4_2020_2022: 'C4 20–22',
  C5_2023_2026: 'C5 23–26',
}

function fmtBillions(vnd: number): string {
  if (!Number.isFinite(vnd)) return '—'
  return `${(vnd / 1_000_000_000).toFixed(2)} tỷ`
}

function fmtMillions(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd)) return '—'
  const m = vnd / 1_000_000
  return `${m >= 0 ? '+' : ''}${m.toFixed(1)}tr`
}

function fmtSignedPct(pct: number | null | undefined, digits = 2): string {
  if (pct === null || pct === undefined || !Number.isFinite(pct)) return '—'
  return `${pct >= 0 ? '+' : ''}${pct.toFixed(digits)}%`
}

function fmtVndPrice(px: number | null | undefined): string {
  if (px === null || px === undefined || !Number.isFinite(px) || px <= 0) return '—'
  if (px < 1000) return px.toFixed(2)
  return `${Math.round(px).toLocaleString('en-US')}đ`
}

function actionBadgeStyle(actionKind: string, pnlVnd?: number | null): {
  bg: string
  fg: string
  label: string
} {
  switch (actionKind) {
    case 'BUY_LO_1':
      return { bg: 'color-mix(in srgb, var(--tv-up) 16%, transparent)', fg: 'var(--tv-up-text)', label: 'MUA LÔ 1/3' }
    case 'ADD_LO_2':
      return { bg: 'color-mix(in srgb, var(--tv-cyan-text) 16%, transparent)', fg: 'var(--tv-cyan-text)', label: 'BỒI LÔ 2/3' }
    case 'ADD_LO_3':
      return { bg: 'color-mix(in srgb, var(--tv-cyan-text) 22%, transparent)', fg: 'var(--tv-cyan-text)', label: 'BỒI LÔ 3/3' }
    case 'PARTIAL_TP_50':
      return { bg: 'color-mix(in srgb, var(--tv-accent) 18%, transparent)', fg: 'var(--tv-accent-text)', label: 'CHỐT SÓNG' }
    case 'RESCUE_CUT_SETTLED':
      return { bg: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)', fg: 'var(--tv-warn-text)', label: 'CỨU HỘ 1/2' }
    case 'FLOOR_LOCK_BLOCKED':
      return { bg: 'color-mix(in srgb, var(--tv-purple-text) 18%, transparent)', fg: 'var(--tv-purple-text)', label: 'TẮC SÀN' }
    case 'HOLD_SL_RATCHET':
      return { bg: 'color-mix(in srgb, var(--tv-accent) 15%, transparent)', fg: 'var(--tv-accent-text)', label: 'GIỮ & DỜI SL' }
    case 'T_PLUS_LOCKED_EXIT_ALERT':
      return { bg: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)', fg: 'var(--tv-warn-text)', label: 'CHỜ HÀNG T+' }
    case 'EXIT_ALL': {
      const win = (pnlVnd ?? 0) >= 0
      return {
        bg: win
          ? 'color-mix(in srgb, var(--tv-up) 18%, transparent)'
          : 'color-mix(in srgb, var(--tv-down) 18%, transparent)',
        fg: win ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
        label: 'THOÁT HẾT',
      }
    }
    default:
      return { bg: 'color-mix(in srgb, var(--tv-muted-badge-text) 14%, transparent)', fg: 'var(--tv-muted-badge-text)', label: actionKind }
  }
}

interface EquityCanvasProps {
  curve: AutonomousCurvePointDto[]
  scaleMode: 'vnd' | 'log'
  selectedCycle: string
  theme: 'dark' | 'light'
  onSelectCycle: (cycle: string) => void
}

const AutonomousEquityCanvas: React.FC<EquityCanvasProps> = ({
  curve,
  scaleMode,
  selectedCycle,
  theme,
  onSelectCycle,
}) => {
  const wrapRef = useRef<HTMLDivElement | null>(null)
  const canvasRef = useRef<HTMLCanvasElement | null>(null)
  const [size, setSize] = useState<{ w: number; h: number }>({ w: 460, h: 220 })
  const [hoverIdx, setHoverIdx] = useState<number | null>(null)

  useEffect(() => {
    const el = wrapRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver((entries) => {
      const r = entries[0]?.contentRect
      if (r && r.width > 40 && r.height > 28) {
        setSize({ w: Math.floor(r.width), h: Math.floor(r.height) })
      }
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const cycleSpans = useMemo(() => {
    if (curve.length === 0) return []
    const spans: Array<{ cycleCode: string; startIdx: number; endIdx: number }> = []
    let curCode = curve[0].cycleCode
    let startIdx = 0
    for (let i = 1; i < curve.length; i++) {
      if (curve[i].cycleCode !== curCode) {
        spans.push({ cycleCode: curCode, startIdx, endIdx: i - 1 })
        curCode = curve[i].cycleCode
        startIdx = i
      }
    }
    spans.push({ cycleCode: curCode, startIdx, endIdx: curve.length - 1 })
    return spans
  }, [curve])

  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas || curve.length < 2) return
    const dpr = typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1
    canvas.width = Math.max(1, Math.floor(size.w * dpr))
    canvas.height = Math.max(1, Math.floor(size.h * dpr))
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    ctx.save()
    ctx.scale(dpr, dpr)
    ctx.clearRect(0, 0, size.w, size.h)

    const isLight = theme === 'light'
    const compactH = size.h < 125
    const padL = 8
    const padR = 52
    const padT = compactH ? 14 : 20
    const padB = compactH ? 8 : 14
    const plotW = Math.max(20, size.w - padL - padR)
    const totalPlotH = Math.max(28, size.h - padT - padB)
    const navH = Math.max(20, Math.floor(totalPlotH * 0.72))
    const ddTop = padT + navH + 3
    const ddH = Math.max(10, totalPlotH - navH - 3)

    const n = curve.length
    const xAt = (i: number) => padL + (i / Math.max(1, n - 1)) * plotW

    // 1. Cycle background bands
    cycleSpans.forEach((sp, idx) => {
      const x1 = xAt(sp.startIdx)
      const x2 = xAt(sp.endIdx)
      const isSel = selectedCycle === sp.cycleCode
      ctx.fillStyle = isSel
        ? isLight
          ? 'rgba(29, 78, 216, 0.10)'
          : 'rgba(41, 98, 255, 0.14)'
        : isLight
          ? idx % 2 === 0
            ? 'rgba(100, 116, 139, 0.04)'
            : 'rgba(100, 116, 139, 0.09)'
          : idx % 2 === 0
            ? 'rgba(148, 163, 184, 0.03)'
            : 'rgba(148, 163, 184, 0.07)'
      ctx.fillRect(x1, padT, Math.max(1, x2 - x1), totalPlotH)
      ctx.fillStyle = isSel
        ? isLight
          ? '#1D4ED8'
          : '#60A5FA'
        : isLight
          ? '#475569'
          : '#CBD5E1'
      ctx.font = '600 11px ui-sans-serif, system-ui, sans-serif'
      ctx.fillText(CYCLE_SHORT_LABELS[sp.cycleCode] ?? sp.cycleCode, x1 + 4, padT + 12)
    })

    // 2. Transform NAV values (`VND` linear or `Log`)
    const valFn = (v: number) =>
      scaleMode === 'log' ? Math.log(Math.max(1, v / 1_000_000_000)) : v / 1_000_000_000
    let minV = Infinity
    let maxV = -Infinity
    let minDd = 0
    for (const pt of curve) {
      const sv = valFn(pt.sumiNavVnd)
      const vv = valFn(pt.vnindexNavVnd)
      if (sv < minV) minV = sv
      if (vv < minV) minV = vv
      if (sv > maxV) maxV = sv
      if (vv > maxV) maxV = vv
      if (pt.drawdownPct < minDd) minDd = pt.drawdownPct
    }
    const spanV = Math.max(1e-6, maxV - minV)
    const yNav = (rawVnd: number) =>
      padT + navH - ((valFn(rawVnd) - minV) / spanV) * Math.max(8, navH - 16)

    // Gridlines & right axis labels (adaptive tick density so compact 1280×760 sparklines never stack labels)
    ctx.strokeStyle = isLight ? 'rgba(100, 116, 139, 0.24)' : 'rgba(148, 163, 184, 0.16)'
    ctx.lineWidth = 1
    const usableGridH = Math.max(8, navH - 16)
    const gridSteps = usableGridH < 30 ? 1 : usableGridH < 48 ? 2 : 3
    for (let g = 0; g <= gridSteps; g++) {
      const gy = padT + 16 + (usableGridH * g) / gridSteps
      ctx.beginPath()
      ctx.moveTo(padL, gy)
      ctx.lineTo(padL + plotW, gy)
      ctx.stroke()
      if (usableGridH < 16 && g > 0) {
        continue
      }
      const lv = maxV - (spanV * g) / gridSteps
      const vndBil = scaleMode === 'log' ? Math.exp(lv) : lv
      ctx.fillStyle = isLight ? '#334155' : '#CBD5E1'
      ctx.font = '500 10.5px ui-monospace, SFMono-Regular, monospace'
      ctx.fillText(`${vndBil.toFixed(1)}B`, padL + plotW + 4, gy + 3)
    }

    // 3. VNINDEX benchmark curve
    ctx.beginPath()
    for (let i = 0; i < n; i++) {
      const x = xAt(i)
      const y = yNav(curve[i].vnindexNavVnd)
      if (i === 0) ctx.moveTo(x, y)
      else ctx.lineTo(x, y)
    }
    ctx.strokeStyle = isLight ? '#1D4ED8' : '#60A5FA'
    ctx.lineWidth = 1.35
    ctx.stroke()

    // 4. Sumi NAV curve + subtle area gradient
    const grad = ctx.createLinearGradient(0, padT, 0, padT + navH)
    grad.addColorStop(0, isLight ? 'rgba(4, 120, 87, 0.22)' : 'rgba(16, 185, 129, 0.26)')
    grad.addColorStop(1, isLight ? 'rgba(4, 120, 87, 0.01)' : 'rgba(16, 185, 129, 0.01)')
    ctx.beginPath()
    ctx.moveTo(xAt(0), padT + navH)
    for (let i = 0; i < n; i++) {
      ctx.lineTo(xAt(i), yNav(curve[i].sumiNavVnd))
    }
    ctx.lineTo(xAt(n - 1), padT + navH)
    ctx.closePath()
    ctx.fillStyle = grad
    ctx.fill()

    ctx.beginPath()
    for (let i = 0; i < n; i++) {
      const x = xAt(i)
      const y = yNav(curve[i].sumiNavVnd)
      if (i === 0) ctx.moveTo(x, y)
      else ctx.lineTo(x, y)
    }
    ctx.strokeStyle = isLight ? '#047857' : '#10B981'
    ctx.lineWidth = 1.9
    ctx.stroke()

    // 5. Underwater Drawdown % + Invested % sub-strip
    const ddFloor = Math.min(-25, minDd * 1.05)
    const yDd = (ddPct: number) => ddTop + (Math.min(0, ddPct) / ddFloor) * ddH
    ctx.beginPath()
    ctx.moveTo(xAt(0), ddTop)
    for (let i = 0; i < n; i++) {
      ctx.lineTo(xAt(i), yDd(curve[i].drawdownPct))
    }
    ctx.lineTo(xAt(n - 1), ddTop)
    ctx.closePath()
    ctx.fillStyle = isLight ? 'rgba(185, 28, 28, 0.20)' : 'rgba(242, 54, 69, 0.25)'
    ctx.fill()

    // Subtle Invested % exposure trace inside the sub-strip (`0%` bottom -> `100%` top)
    ctx.beginPath()
    for (let i = 0; i < n; i++) {
      const x = xAt(i)
      const invRatio = Math.max(0, Math.min(1, curve[i].investedPct / 100))
      const y = ddTop + ddH - invRatio * ddH
      if (i === 0) ctx.moveTo(x, y)
      else ctx.lineTo(x, y)
    }
    ctx.strokeStyle = isLight ? 'rgba(180, 83, 9, 0.55)' : 'rgba(251, 191, 36, 0.45)'
    ctx.lineWidth = 1
    ctx.stroke()

    ctx.fillStyle = isLight ? '#B91C1C' : '#F87171'
    ctx.font = '500 11px ui-monospace, SFMono-Regular, monospace'
    ctx.fillText(`${minDd.toFixed(1)}%`, padL + plotW + 4, ddTop + ddH - 1)

    // 6. Hover crosshair
    if (hoverIdx !== null && curve[hoverIdx]) {
      const hx = xAt(hoverIdx)
      const hy = yNav(curve[hoverIdx].sumiNavVnd)
      ctx.strokeStyle = isLight ? 'rgba(180, 83, 9, 0.65)' : 'rgba(251, 191, 36, 0.55)'
      ctx.setLineDash([3, 3])
      ctx.beginPath()
      ctx.moveTo(hx, padT)
      ctx.lineTo(hx, ddTop + ddH)
      ctx.stroke()
      ctx.setLineDash([])
      ctx.beginPath()
      ctx.arc(hx, hy, 3.5, 0, Math.PI * 2)
      ctx.fillStyle = isLight ? '#B45309' : '#FBBF24'
      ctx.fill()
    }

    ctx.restore()
  }, [curve, cycleSpans, hoverIdx, scaleMode, selectedCycle, size.h, size.w, theme])

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (curve.length < 2) return
    const rect = e.currentTarget.getBoundingClientRect()
    const padL = 8
    const padR = 52
    const plotW = Math.max(20, rect.width - padL - padR)
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left - padL) / plotW))
    setHoverIdx(Math.round(ratio * (curve.length - 1)))
  }

  const handleClick = () => {
    if (hoverIdx === null || !curve[hoverIdx]) return
    const clickedCycle = curve[hoverIdx].cycleCode
    onSelectCycle(selectedCycle === clickedCycle ? 'ALL' : clickedCycle)
  }

  const activePoint = hoverIdx !== null ? curve[hoverIdx] : curve[curve.length - 1]

  return (
    <div className="flex flex-col w-full h-full min-h-[82px] select-none">
      {activePoint && (
        <div
          data-testid="inspector-equity-kpi-header"
          className="min-h-[22px] shrink-0 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 px-2 py-0.5 text-[11px] tabular-nums"
          style={{
            backgroundColor: 'var(--tv-bg-panel)',
            borderBottom: '1px solid var(--tv-border)',
          }}
        >
          <span className="font-semibold">{activePoint.date}</span>
          <span style={{ color: 'var(--tv-up-text)' }}>
            Sumi: <b>{fmtBillions(activePoint.sumiNavVnd)}</b>
          </span>
          <span style={{ color: 'var(--tv-accent-text)' }}>
            VNI: <b>{fmtBillions(activePoint.vnindexNavVnd)}</b>
          </span>
          <span style={{ color: 'var(--tv-down-text)' }}>
            DD: <b>{activePoint.drawdownPct.toFixed(2)}%</b>
          </span>
          <span style={{ color: 'var(--tv-text-secondary)' }}>
            Tỷ trọng CP: <b>{activePoint.investedPct.toFixed(0)}%</b> ({activePoint.activePositions} mã)
          </span>
        </div>
      )}
      <div
        ref={wrapRef}
        role="img"
        aria-label="Biểu đồ đường cong NAV 16 năm, VNINDEX, sụt giảm và tỷ trọng cổ phiếu qua 5 chu kỳ"
        className="relative flex-1 min-h-[60px] w-full"
      >
        <canvas
          ref={canvasRef}
          onMouseMove={handleMouseMove}
          onMouseLeave={() => setHoverIdx(null)}
          onClick={handleClick}
          className="block w-full h-full cursor-crosshair"
        />
      </div>
    </div>
  )
}

export const AutonomousInspectorTab: React.FC = () => {
  const theme = useWorkspaceStore((s) => s.theme)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const inspectedCampaign = useWorkspaceStore((s) => s.inspectedAutonomousCampaign)
  const inspectAutonomousJournalEntry = useWorkspaceStore((s) => s.inspectAutonomousJournalEntry)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setActiveInterval = useWorkspaceStore((s) => s.setActiveInterval)
  const scrollActiveChartToTimestamp = useWorkspaceStore((s) => s.scrollActiveChartToTimestamp)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const handoffArmedOrderToPaperBroker = useWorkspaceStore(
    (s) => s.handoffArmedOrderToPaperBroker,
  )
  const startCampaignDojoBlindDrill = useWorkspaceStore((s) => s.startCampaignDojoBlindDrill)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const eodSyncIncludePitBctc = useWorkspaceStore((s) => s.eodSyncIncludePitBctc)
  const setEodSyncIncludePitBctc = useWorkspaceStore((s) => s.setEodSyncIncludePitBctc)
  const inspectorUseYumekoQmvReal = useWorkspaceStore((s) => s.inspectorUseYumekoQmvReal)
  const setInspectorUseYumekoQmvReal = useWorkspaceStore((s) => s.setInspectorUseYumekoQmvReal)
  const userActualCapitalVnd = useWorkspaceStore((s) => s.userActualCapitalVnd)
  const setUserActualCapitalVnd = useWorkspaceStore((s) => s.setUserActualCapitalVnd)
  const setLastInspectorSimNavVnd = useWorkspaceStore((s) => s.setLastInspectorSimNavVnd)
  const offlineMode = useWorkspaceStore((s) => Boolean(s.dataStatus?.offlineMode))

  const [bundle, setBundle] = useState<AutonomousInspectorBundleDto | null>(null)
  const [profileId, setProfileId] = useState<string>('winning_unified')
  const profileIdRef = useRef<string>('winning_unified')
  profileIdRef.current = profileId
  const qmvRealPrefRef = useRef<boolean | null>(inspectorUseYumekoQmvReal)
  qmvRealPrefRef.current = inspectorUseYumekoQmvReal
  const loadReqSeqRef = useRef<number>(0)
  const [loading, setLoading] = useState<boolean>(false)
  const [runningLive, setRunningLive] = useState<boolean>(false)
  const [capitalInputText, setCapitalInputText] = useState<string>(() =>
    userActualCapitalVnd ? userActualCapitalVnd.toLocaleString('en-US') : '',
  )

  useEffect(() => {
    setCapitalInputText(userActualCapitalVnd ? userActualCapitalVnd.toLocaleString('en-US') : '')
  }, [userActualCapitalVnd])

  // Filters & view modes
  const [ledgerView, setLedgerView] = useState<
    'order_sheet_t1' | 'journal' | 'campaigns' | 'wfo_ablation'
  >('journal')
  const [scaleMode, setScaleMode] = useState<'vnd' | 'log'>('log')
  const [cycleFilter, setCycleFilter] = useState<string>('ALL')
  const [playbookFilter, setPlaybookFilter] = useState<string>('ALL')
  const [actionFilter, setActionFilter] = useState<string>('ALL')
  const [tierFilter, setTierFilter] = useState<string>('ALL')
  const [outcomeFilter, setOutcomeFilter] = useState<'ALL' | 'WIN' | 'LOSS' | 'OPEN'>('ALL')
  const [tickerQuery, setTickerQuery] = useState<string>('')

  // Virtualized scroll state
  const scrollRef = useRef<HTMLDivElement | null>(null)
  const [scrollTop, setScrollTop] = useState<number>(0)
  const [viewportH, setViewportH] = useState<number>(240)

  const loadBundle = useCallback(
    async (targetProfile: string, useQmvRealOverride?: boolean) => {
      const seq = ++loadReqSeqRef.current
      setLoading(true)
      try {
        const effQmv =
          useQmvRealOverride !== undefined ? useQmvRealOverride : inspectorUseYumekoQmvReal
        const res = await api.autonomousInspectorLoad(targetProfile, effQmv)
        if (seq !== loadReqSeqRef.current) return
        setBundle(res)
        setProfileId(res.profileId)
        setLastInspectorSimNavVnd(res.finalNavVnd)
      } catch (err) {
        if (seq !== loadReqSeqRef.current) return
        pushToast('error', `Không tải được Đài Khảo Nghiệm 16 Năm: ${String(err)}`)
      } finally {
        if (seq === loadReqSeqRef.current) {
          setLoading(false)
        }
      }
    },
    [inspectorUseYumekoQmvReal, pushToast, setLastInspectorSimNavVnd],
  )

  useEffect(() => {
    void loadBundle(profileId)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // Subscribe to background SWR live revalidation events (`< 20ms` initial preview -> live EOD update)
  useEffect(() => {
    if (!api.isTauriRuntime()) return
    let disposed = false
    let unlisten: (() => void) | null = null
    void listen<AutonomousInspectorBundleDto>('sumi://autonomous-inspector-updated', (ev) => {
      if (disposed || !ev.payload) return
      if (ev.payload.profileId !== profileIdRef.current) return
      if (qmvRealPrefRef.current === false && ev.payload.qmvRealEnabled === true) return
      setBundle(ev.payload)
      setLastInspectorSimNavVnd(ev.payload.finalNavVnd)
    })
      .then((fn) => {
        if (disposed) fn()
        else unlisten = fn
      })
      .catch(() => {})
    return () => {
      disposed = true
      if (unlisten) unlisten()
    }
  }, [setLastInspectorSimNavVnd])

  const prevEodNonceRef = useRef<number>(eodSyncCompletedNonce)
  useEffect(() => {
    if (eodSyncCompletedNonce !== prevEodNonceRef.current) {
      prevEodNonceRef.current = eodSyncCompletedNonce
      void loadBundle(profileId)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [eodSyncCompletedNonce])

  useEffect(() => {
    const el = scrollRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver((entries) => {
      const h = entries[0]?.contentRect.height
      if (h && h > 40) setViewportH(h)
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [ledgerView])

  const resetScrollPosition = useCallback(() => {
    setScrollTop(0)
    if (scrollRef.current) scrollRef.current.scrollTop = 0
  }, [])

  const handleSwitchProfile = (nextProfile: string) => {
    setProfileId(nextProfile)
    resetScrollPosition()
    void loadBundle(nextProfile)
  }

  const handleRunLive = async () => {
    setRunningLive(true)
    try {
      const res = await api.autonomousInspectorRunLive(profileId, inspectorUseYumekoQmvReal)
      setBundle(res)
      setProfileId(res.profileId)
      setLastInspectorSimNavVnd(res.finalNavVnd)
      resetScrollPosition()
      pushToast(
        'success',
        `Đã tái chạy trực tiếp 16 năm (${res.startDate} → ${res.endDate}): NAV ${fmtBillions(res.finalNavVnd)} (${fmtSignedPct(res.totalReturnPct)})`,
      )
    } catch (err) {
      pushToast('error', `Chạy mô phỏng 16 năm thất bại: ${String(err)}`)
    } finally {
      setRunningLive(false)
    }
  }

  // O(1) campaign & campaign-events lookup maps
  const { campaignById, eventsByCampaignId } = useMemo(() => {
    const cMap = new Map<number, AutonomousCampaignDto>()
    const eMap = new Map<number, AutonomousJournalRowDto[]>()
    if (!bundle) return { campaignById: cMap, eventsByCampaignId: eMap }
    for (const c of bundle.campaigns) {
      cMap.set(c.campaignId, c)
    }
    for (const j of bundle.journal) {
      const arr = eMap.get(j.campaignId)
      if (arr) arr.push(j)
      else eMap.set(j.campaignId, [j])
    }
    return { campaignById: cMap, eventsByCampaignId: eMap }
  }, [bundle])

  const normalizedQuery = tickerQuery.trim().toUpperCase()

  const filteredJournal = useMemo(() => {
    if (!bundle) return []
    return bundle.journal.filter((row) => {
      if (cycleFilter !== 'ALL' && row.cycleCode !== cycleFilter) return false
      if (playbookFilter !== 'ALL' && row.playbook !== playbookFilter) return false
      if (actionFilter !== 'ALL' && row.actionKind !== actionFilter) return false
      if (tierFilter !== 'ALL' && row.pitMoneyTier !== tierFilter) return false
      if (normalizedQuery && !row.ticker.toUpperCase().includes(normalizedQuery)) return false
      if (outcomeFilter !== 'ALL') {
        const camp = campaignById.get(row.campaignId)
        if (!camp) return false
        if (outcomeFilter === 'OPEN' && !camp.isOpen) return false
        if (outcomeFilter === 'WIN' && (camp.isOpen || camp.netPnlVnd <= 0)) return false
        if (outcomeFilter === 'LOSS' && (camp.isOpen || camp.netPnlVnd > 0)) return false
      }
      return true
    })
  }, [
    actionFilter,
    bundle,
    campaignById,
    cycleFilter,
    normalizedQuery,
    outcomeFilter,
    playbookFilter,
    tierFilter,
  ])

  const filteredCampaigns = useMemo(() => {
    if (!bundle) return []
    return bundle.campaigns.filter((camp) => {
      if (cycleFilter !== 'ALL' && camp.cycleCode !== cycleFilter) return false
      if (playbookFilter !== 'ALL' && camp.playbook !== playbookFilter) return false
      if (tierFilter !== 'ALL' && camp.pitMoneyTier !== tierFilter) return false
      if (normalizedQuery && !camp.ticker.toUpperCase().includes(normalizedQuery)) return false
      if (actionFilter !== 'ALL') {
        const evs = eventsByCampaignId.get(camp.campaignId) ?? []
        if (!evs.some((e) => e.actionKind === actionFilter)) return false
      }
      if (outcomeFilter === 'OPEN' && !camp.isOpen) return false
      if (outcomeFilter === 'WIN' && (camp.isOpen || camp.netPnlVnd <= 0)) return false
      if (outcomeFilter === 'LOSS' && (camp.isOpen || camp.netPnlVnd > 0)) return false
      return true
    })
  }, [
    actionFilter,
    bundle,
    cycleFilter,
    eventsByCampaignId,
    normalizedQuery,
    outcomeFilter,
    playbookFilter,
    tierFilter,
  ])

  const handleInspectJournalRow = (row: AutonomousJournalRowDto) => {
    const camp = campaignById.get(row.campaignId)
    const evs = eventsByCampaignId.get(row.campaignId) ?? [row]
    if (!camp) return
    inspectAutonomousJournalEntry(row, camp, evs, bundle?.profileId ?? 'winning_unified')
  }

  const handleInspectCampaignRow = (camp: AutonomousCampaignDto) => {
    const evs = eventsByCampaignId.get(camp.campaignId) ?? []
    const entryEv = evs[0]
    if (!entryEv) return
    inspectAutonomousJournalEntry(entryEv, camp, evs, bundle?.profileId ?? 'winning_unified')
  }

  const handleStartDojoReplayForCampaign = useCallback(
    (camp: AutonomousCampaignDto) => {
      const evs = eventsByCampaignId.get(camp.campaignId) ?? []
      const buyEv = evs.find((e) => e.actionKind === 'BUY_LO_1') ?? evs[0]
      const sigTs =
        buyEv?.signalBarTsMs && buyEv.signalBarTsMs < camp.entryTimestampMs
          ? buyEv.signalBarTsMs
          : null
      openLabTool('dojo_t2')
      void startCampaignDojoBlindDrill(camp, sigTs)
    },
    [eventsByCampaignId, openLabTool, startCampaignDojoBlindDrill],
  )

  const dojoTargetCampaign = useMemo<AutonomousCampaignDto | null>(() => {
    if (inspectedCampaign?.campaign) return inspectedCampaign.campaign
    return filteredCampaigns[0] ?? null
  }, [filteredCampaigns, inspectedCampaign])

  const armedOrders = useMemo<AutonomousArmedOrderDto[]>(
    () => bundle?.armedNextSessionOrders ?? [],
    [bundle],
  )
  const [phase4WeakRs20Override, setPhase4WeakRs20Override] = useState<boolean | null>(null)
  useEffect(() => {
    if (
      bundle?.tacticalPhase &&
      !isTacticalPhase4(bundle.tacticalPhase) &&
      phase4WeakRs20Override !== null
    ) {
      setPhase4WeakRs20Override(null)
    }
  }, [bundle?.tacticalPhase, phase4WeakRs20Override])
  const effectivePhase4Override = reconcilePhase4WeakRs20Override(
    phase4WeakRs20Override,
    bundle?.tacticalPhase,
  )
  const effLockPhase4WeakRs20 = resolveEffectivePhase4WeakRs20Lock(
    phase4WeakRs20Override,
    bundle?.tacticalPhase,
  )

  const filteredArmedOrders = useMemo(() => {
    return armedOrders.filter((ord) => {
      if (playbookFilter !== 'ALL' && ord.playbook !== playbookFilter) return false
      if (actionFilter !== 'ALL' && ord.actionKind !== actionFilter) return false
      if (tierFilter !== 'ALL' && ord.pitMoneyTier !== tierFilter) return false
      if (normalizedQuery && !ord.ticker.toUpperCase().includes(normalizedQuery)) return false
      if (
        effLockPhase4WeakRs20 &&
        ord.side === 'BUY' &&
        ord.actionKind === 'BUY_LO_1' &&
        ord.rs20VsVnindexPct != null &&
        ord.rs20VsVnindexPct < 0
      ) {
        return false
      }
      return true
    })
  }, [
    actionFilter,
    armedOrders,
    effLockPhase4WeakRs20,
    normalizedQuery,
    playbookFilter,
    tierFilter,
  ])

  const handleInspectArmedOrder = (ord: AutonomousArmedOrderDto) => {
    if (ord.campaignId !== null) {
      const camp = campaignById.get(ord.campaignId)
      if (camp) {
        const evs = eventsByCampaignId.get(camp.campaignId) ?? []
        const latestEv = evs[evs.length - 1]
        if (latestEv) {
          inspectAutonomousJournalEntry(latestEv, camp, evs, bundle?.profileId ?? 'winning_unified')
          return
        }
      }
    }
    setActiveTicker(ord.ticker)
    setActiveInterval('1D')
    if (ord.signalTimestampMs > 0) {
      scrollActiveChartToTimestamp(ord.signalTimestampMs, 220)
    }
  }

  const handleOpenTradePlannerForOrder = (ord: AutonomousArmedOrderDto) => {
    setActiveTicker(ord.ticker)
    setActiveInterval('1D')
    openTradePlanner({
      ticker: ord.ticker,
      side: 'LONG',
      entryPrice: ord.rawOrderPriceVnd,
      stopLoss: ord.rawStopLossVnd,
      targetPrice: ord.rawTargetPriceVnd,
      accountEquity: userActualCapitalVnd ?? undefined,
    })
  }

  const handleSendOrderToPaperBroker = async (ord: AutonomousArmedOrderDto) => {
    await handoffArmedOrderToPaperBroker(ord, bundle?.finalNavVnd)
  }

  const handleCapitalInputChange = (rawText: string) => {
    const digitsOnly = rawText.replace(/[^\d]/g, '')
    if (!digitsOnly) {
      setCapitalInputText('')
      setUserActualCapitalVnd(null)
      return
    }
    const parsed = Number.parseInt(digitsOnly, 10)
    if (!Number.isFinite(parsed) || parsed <= 0) {
      setCapitalInputText('')
      setUserActualCapitalVnd(null)
      return
    }
    const clamped = Math.min(parsed, 1_000_000_000_000)
    setCapitalInputText(clamped.toLocaleString('en-US'))
    setUserActualCapitalVnd(clamped)
  }

  const resetFilters = () => {
    setCycleFilter('ALL')
    setPlaybookFilter('ALL')
    setActionFilter('ALL')
    setTierFilter('ALL')
    setOutcomeFilter('ALL')
    setTickerQuery('')
    setPhase4WeakRs20Override(isTacticalPhase4(bundle?.tacticalPhase) ? false : null)
    resetScrollPosition()
  }

  const playbookOptions = useMemo(() => {
    const canonical: Array<{ code: string; label: string }> = [
      { code: 'S1', label: 'S1 Hộp Chạm Đáy 3 Lần' },
      { code: 'S2', label: 'S2 Đáy Hoảng Loạn' },
      { code: 'S3', label: 'S3 Vượt Mây Ichimoku V7' },
      { code: 'S4', label: 'S4 Nền Chồng Nền Stage-D' },
      { code: 'S5', label: 'S5 Bùng Nổ Nén Chặt' },
      { code: 'S7', label: 'S7 Phân Kỳ Ẩn BB(15, 1.5)' },
      { code: 'S8', label: 'S8 Test Lại Tiết Cung 2A-2' },
      { code: 'S9', label: 'S9 Medio CHoCH Thuận Xu Hướng' },
      { code: 'S10', label: 'S10 Tam Hợp 123BO' },
    ]
    const seen = new Set(canonical.map((p) => p.code))
    for (const k of Object.keys(bundle?.playbookTradeCounts ?? {})) {
      if (!seen.has(k)) {
        seen.add(k)
        canonical.push({ code: k, label: k })
      }
    }
    return canonical
  }, [bundle])

  const activeRowsCount = ledgerView === 'campaigns' ? filteredCampaigns.length : filteredJournal.length
  const startIdx = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS)
  const endIdx = Math.min(
    activeRowsCount,
    Math.ceil((scrollTop + viewportH) / ROW_HEIGHT) + OVERSCAN_ROWS,
  )
  const topPadPx = startIdx * ROW_HEIGHT
  const bottomPadPx = Math.max(0, (activeRowsCount - endIdx) * ROW_HEIGHT)

  return (
    <div className="flex flex-col w-full h-full min-h-0 overflow-hidden text-[11.5px] select-none">
      {/* 1. Top Control Strip: Profile + 5-Cycle Pills + Multi-Dimensional Filters */}
      <div
        className="flex flex-wrap items-center justify-between gap-1.5 px-2.5 py-1.5 shrink-0"
        style={{
          backgroundColor: 'var(--tv-bg-toolbar)',
          borderBottom: '1px solid var(--tv-border)',
        }}
      >
        {/* Left: Profile Switcher & Cycle Pills */}
        <div className="flex flex-wrap items-center gap-1 min-w-0">
          <select
            aria-label="Chọn hồ sơ kiểm định 16 năm"
            value={profileId}
            onChange={(e) => handleSwitchProfile(e.target.value)}
            className="h-6 px-1.5 rounded text-[11px] font-semibold border cursor-pointer"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            {(bundle?.availableProfiles ?? [
              {
                profileId: 'winning_unified',
                labelVi: 'Chiến thắng WFO v3.3 (CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)',
              },
              { profileId: 'u5_price_vol', labelVi: 'Thuần Giá–KL U5 (CAND_A)' },
              { profileId: 'cand_c_v321', labelVi: 'Unified CAND_C (Max 10 CP)' },
              { profileId: 'baseline_v321', labelVi: 'Baseline v3.2.1 (Legacy)' },
            ]).map((opt) => (
              <option key={opt.profileId} value={opt.profileId}>
                {opt.labelVi}
              </option>
            ))}
          </select>

          <button
            type="button"
            onClick={() => {
              setCycleFilter('ALL')
              resetScrollPosition()
            }}
            className="h-6 px-2 rounded text-[11px] font-semibold border cursor-pointer tabular-nums"
            style={{
              backgroundColor: cycleFilter === 'ALL' ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
              borderColor: cycleFilter === 'ALL' ? 'var(--tv-accent)' : 'var(--tv-border)',
              color: cycleFilter === 'ALL' ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
            }}
          >
            16Y {bundle ? fmtSignedPct(bundle.totalReturnPct, 1) : ''}
          </button>

          {(bundle?.cycleScores ?? []).map((cs) => {
            const active = cycleFilter === cs.cycleCode
            const pos = cs.cycleReturnPct >= 0
            return (
              <button
                key={cs.cycleCode}
                type="button"
                onClick={() => {
                  setCycleFilter(active ? 'ALL' : cs.cycleCode)
                  resetScrollPosition()
                }}
                title={`${cs.cycleLabelVi}\nSumi: ${fmtSignedPct(cs.cycleReturnPct)} (DD ${cs.maxDrawdownPct.toFixed(1)}%) vs VNI ${fmtSignedPct(cs.vnindexReturnPct)} | Alpha ${fmtSignedPct(cs.alphaVsVnindexPct)}`}
                className="h-6 px-1.5 rounded text-[11px] border cursor-pointer tabular-nums flex items-center gap-1"
                style={{
                  backgroundColor: active ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                  borderColor: active ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: active ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                }}
              >
                <span className="font-semibold">{CYCLE_SHORT_LABELS[cs.cycleCode] ?? cs.cycleCode}</span>
                <span style={{ color: pos ? 'var(--tv-up-text)' : 'var(--tv-down-text)', fontWeight: 700 }}>
                  {fmtSignedPct(cs.cycleReturnPct, 1)}
                </span>
              </button>
            )
          })}

          {(loading || runningLive || bundle?.isRevalidatingLive) && (
            <span
              data-testid="inspector-swr-revalidating-badge"
              role="status"
              aria-live="polite"
              className="inline-flex items-center gap-1 h-6 px-2 rounded text-[11px] font-semibold"
              style={{
                backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 14%, transparent)',
                border: '1px solid color-mix(in srgb, var(--tv-warn-text) 45%, transparent)',
                color: 'var(--tv-warn-text)',
              }}
              title={
                bundle?.latestStoreVnindexDate
                  ? `Đang tính toán nền từ ${bundle.endDate} lên phiên EOD ${bundle.latestStoreVnindexDate}`
                  : 'Đang tính toán dữ liệu khảo nghiệm 16 năm theo nến EOD mới nhất'
              }
            >
              <RefreshCw className="w-3 h-3 animate-spin" />
              <span>
                {runningLive
                  ? '⚡ Đang tái chạy mô phỏng 16 năm...'
                  : loading && !bundle?.isRevalidatingLive
                    ? '⚡ Đang tính toán hồ sơ khảo nghiệm 16 năm...'
                    : '⚡ Đang cập nhật nền Tờ Lệnh Sáng T+1 theo nến EOD mới nhất...'}
              </span>
            </span>
          )}
        </div>

        {/* Right: Filters & View Mode Switcher */}
        <div className="flex flex-wrap items-center gap-1">
          <div className="relative flex items-center">
            <Search
              className="w-3 h-3 absolute left-1.5 pointer-events-none"
              style={{ color: 'var(--tv-text-muted)' }}
            />
            <input
              type="text"
              value={tickerQuery}
              onChange={(e) => {
                setTickerQuery(e.target.value)
                resetScrollPosition()
              }}
              placeholder="Mã CP (FPT...)"
              aria-label="Tìm mã cổ phiếu trong nhật ký 16 năm"
              className="h-6 w-32 pl-5 pr-1.5 rounded text-[11px] border"
              style={{
                backgroundColor: 'var(--tv-bg-panel)',
                borderColor: 'var(--tv-border)',
                color: 'var(--tv-text-primary)',
              }}
            />
          </div>

          <select
            aria-label="Lọc theo Playbook"
            value={playbookFilter}
            onChange={(e) => {
              setPlaybookFilter(e.target.value)
              resetScrollPosition()
            }}
            className="h-6 px-1 rounded text-[10.5px] border cursor-pointer"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <option value="ALL">Chiến thuật: Tất cả</option>
            {playbookOptions.map((pb) => (
              <option key={pb.code} value={pb.code}>
                {pb.label}
              </option>
            ))}
          </select>

          <select
            aria-label="Lọc theo hành động"
            value={actionFilter}
            onChange={(e) => {
              setActionFilter(e.target.value)
              resetScrollPosition()
            }}
            className="h-6 px-1 rounded text-[10.5px] border cursor-pointer"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <option value="ALL">Lệnh: Tất cả</option>
            <option value="BUY_LO_1">BUY_LO_1 (Thăm dò 1/3)</option>
            <option value="ADD_LO_2">ADD_LO_2 (Bồi 2/3)</option>
            <option value="ADD_LO_3">ADD_LO_3 (Bồi 3/3)</option>
            <option value="HOLD_SL_RATCHET">HOLD_SL_RATCHET (Gồng SL động)</option>
            <option value="PARTIAL_TP_50">PARTIAL_TP (Chốt sóng)</option>
            <option value="RESCUE_CUT_SETTLED">RESCUE_CUT (Cứu hộ)</option>
            <option value="T_PLUS_LOCKED_EXIT_ALERT">T_PLUS_LOCKED (Chờ hàng T+)</option>
            <option value="FLOOR_LOCK_BLOCKED">FLOOR_LOCK (Tắc sàn)</option>
            <option value="EXIT_ALL">EXIT_ALL (Thoát hết)</option>
          </select>

          <select
            aria-label="Lọc theo tầng thanh khoản PIT"
            value={tierFilter}
            onChange={(e) => {
              setTierFilter(e.target.value)
              resetScrollPosition()
            }}
            className="h-6 px-1 rounded text-[10.5px] border cursor-pointer"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <option value="ALL">Tầng: DT1+DT2</option>
            <option value="DT1">DT1 (Trụ & Top 30)</option>
            <option value="DT2">DT2 (Midcap thanh khoản)</option>
          </select>

          <select
            aria-label="Lọc theo kết quả chiến dịch"
            value={outcomeFilter}
            onChange={(e) => {
              setOutcomeFilter(e.target.value as 'ALL' | 'WIN' | 'LOSS' | 'OPEN')
              resetScrollPosition()
            }}
            className="h-6 px-1 rounded text-[10.5px] border cursor-pointer"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <option value="ALL">KQ: Tất cả</option>
            <option value="WIN">Thắng (PnL &gt; 0)</option>
            <option value="LOSS">Thua (PnL ≤ 0)</option>
            <option value="OPEN">Đang nắm giữ</option>
          </select>

          <button
            type="button"
            onClick={resetFilters}
            title="Xóa bộ lọc"
            className="h-6 px-1.5 rounded border cursor-pointer flex items-center gap-0.5 text-[10.5px]"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-secondary)',
            }}
          >
            <FilterX className="w-3 h-3" />
          </button>

          <div
            role="group"
            aria-label="Chế độ xem sổ kiểm định 16 năm"
            className="flex items-center rounded border overflow-hidden"
            style={{ borderColor: 'var(--tv-border)' }}
          >
            <button
              type="button"
              aria-pressed={ledgerView === 'order_sheet_t1'}
              onClick={() => {
                setLedgerView('order_sheet_t1')
                resetScrollPosition()
              }}
              className="h-6 px-2 text-[10.5px] font-semibold border-0 cursor-pointer flex items-center gap-1"
              style={{
                backgroundColor:
                  ledgerView === 'order_sheet_t1' ? '#047857' : 'var(--tv-bg-panel)',
                color: ledgerView === 'order_sheet_t1' ? '#FFFFFF' : 'var(--tv-up-text)',
                borderBottom:
                  ledgerView === 'order_sheet_t1' ? '2px solid #A7F3D0' : '2px solid transparent',
              }}
              title="Tờ Lệnh Sáng T+1: Lệnh chờ khớp ATO/LO, chốt sóng & dời SL đầu phiên kế tiếp"
            >
              <Zap className="w-3 h-3" />
              Tờ Lệnh T+1 ({armedOrders.length})
            </button>
            <button
              type="button"
              aria-pressed={ledgerView === 'journal'}
              onClick={() => {
                setLedgerView('journal')
                resetScrollPosition()
              }}
              className="h-6 px-2 text-[10.5px] font-semibold border-0 cursor-pointer flex items-center gap-1"
              style={{
                backgroundColor: ledgerView === 'journal' ? 'var(--tv-accent)' : 'var(--tv-bg-panel)',
                color: ledgerView === 'journal' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                borderBottom:
                  ledgerView === 'journal' ? '2px solid #93C5FD' : '2px solid transparent',
              }}
            >
              <Activity className="w-3 h-3" />
              Bút toán ({filteredJournal.length})
            </button>
            <button
              type="button"
              aria-pressed={ledgerView === 'campaigns'}
              onClick={() => {
                setLedgerView('campaigns')
                resetScrollPosition()
              }}
              className="h-6 px-2 text-[10.5px] font-semibold border-0 cursor-pointer flex items-center gap-1"
              style={{
                backgroundColor: ledgerView === 'campaigns' ? 'var(--tv-accent)' : 'var(--tv-bg-panel)',
                color: ledgerView === 'campaigns' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                borderBottom:
                  ledgerView === 'campaigns' ? '2px solid #93C5FD' : '2px solid transparent',
              }}
            >
              <Layers className="w-3 h-3" />
              Chiến dịch ({filteredCampaigns.length})
            </button>
            <button
              type="button"
              aria-pressed={ledgerView === 'wfo_ablation'}
              onClick={() => setLedgerView('wfo_ablation')}
              className="h-6 px-2 text-[10.5px] font-semibold border-0 cursor-pointer flex items-center gap-1"
              style={{
                backgroundColor: ledgerView === 'wfo_ablation' ? 'var(--tv-accent)' : 'var(--tv-bg-panel)',
                color: ledgerView === 'wfo_ablation' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                borderBottom:
                  ledgerView === 'wfo_ablation' ? '2px solid #93C5FD' : '2px solid transparent',
              }}
            >
              <Award className="w-3 h-3" />
              WFO & Ablation
            </button>
          </div>

          <button
            type="button"
            disabled={!dojoTargetCampaign}
            onClick={() => {
              if (dojoTargetCampaign) {
                handleStartDojoReplayForCampaign(dojoTargetCampaign)
              }
            }}
            title={
              dojoTargetCampaign
                ? `Mở phòng tập mù ngay tại cây nến tín hiệu EOD trước BUY_LO_1 của chiến dịch #${dojoTargetCampaign.campaignId} (ẩn tên mã dưới MÃ ẨN & chuẩn hóa giá 100.00)`
                : 'Chọn một chiến dịch để luyện tập mù Dojo Replay'
            }
            className="h-6 px-2 rounded text-[10.5px] font-semibold border cursor-pointer flex items-center gap-1 disabled:opacity-45 active:scale-[0.98] transition-transform"
            style={{
              backgroundColor: 'color-mix(in srgb, var(--tv-purple-text) 14%, transparent)',
              borderColor: 'color-mix(in srgb, var(--tv-purple-text) 42%, var(--tv-border))',
              color: 'var(--tv-purple-text)',
            }}
          >
            <Swords className="w-3 h-3 shrink-0" aria-hidden="true" />
            <span>Luyện Tập Mù Chiến Dịch Này (Dojo Replay)</span>
          </button>

          <label
            className="h-6 px-1.5 rounded text-[10px] font-medium border cursor-pointer flex items-center gap-1 select-none"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-secondary)',
            }}
            title="Bật cập nhật BCTC Quý mới an toàn khi chốt phiên 15:10 (append-only, tự nối tối thiểu 8 quý lịch sử liền trước từ SQLite để tính chuẩn EPS YoY / ROE TTM / pha loãng, không ghi đè kỳ cũ)"
          >
            <input
              type="checkbox"
              name="eodSyncIncludePitBctc"
              checked={eodSyncIncludePitBctc}
              disabled={syncingEod || offlineMode}
              onChange={(e) => setEodSyncIncludePitBctc(e.target.checked)}
              className="w-3 h-3 accent-[#089981] cursor-pointer shrink-0"
            />
            <span>Kèm BCTC Quý mới</span>
          </label>

          <button
            type="button"
            disabled={syncingEod || offlineMode}
            onClick={() => void syncUniverseEod('ALL_VN', 1500, eodSyncIncludePitBctc)}
            title="Đồng Bộ Chốt Phiên 15:10: HOSE:VNINDEX (Master Clock) + toàn bộ cổ phiếu cơ sở VN (Splits + Raw VND) & tự động làm mới Tờ Lệnh Sáng T+1"
            className="h-6 px-2 rounded text-[10.5px] font-semibold bg-[#047857] hover:bg-[#065f46] text-white border-0 cursor-pointer flex items-center gap-1 disabled:opacity-50"
          >
            <RefreshCw className={`w-3 h-3 ${syncingEod ? 'animate-spin' : ''}`} />
            {syncingEod ? 'Đang chốt 15:10...' : 'Đồng Bộ Chốt Phiên 15:10'}
          </button>

          <label
            className="h-6 px-1.5 rounded text-[11px] font-medium border cursor-pointer flex items-center gap-1 select-none"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-secondary)',
            }}
            title="Tường minh cờ sử dụng chuỗi Hộp đen gốc qmv_real từ Yumeko SQLite (tắt cờ để tái lập 100% thuần local_proxy OHLCV độc lập giữa mọi máy)"
          >
            <input
              type="checkbox"
              name="inspectorUseYumekoQmvReal"
              checked={inspectorUseYumekoQmvReal}
              disabled={runningLive || loading}
              onChange={(e) => {
                const next = e.target.checked
                setInspectorUseYumekoQmvReal(next)
                void loadBundle(profileId, next)
              }}
              className="w-3 h-3 accent-[#3B82F6] cursor-pointer shrink-0"
            />
            <span>Yumeko qmv_real</span>
          </label>

          <button
            type="button"
            disabled={runningLive || loading}
            onClick={() => void handleRunLive()}
            title="Chạy lại trực tiếp mô phỏng 16 năm trên sumi_market.db cục bộ"
            className="h-6 px-2 rounded text-[10.5px] font-semibold border cursor-pointer flex items-center gap-1 disabled:opacity-50"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            {runningLive ? <RefreshCw className="w-3 h-3 animate-spin" /> : <Play className="w-3 h-3" />}
            Tái chạy
          </button>
        </div>
      </div>

      {/* 2. Split Body: Left 16-Year NAV Curve + Summary KPIs | Right Virtualized Ledger or WFO/Ablation Audit */}
      <div className="flex flex-1 min-h-0 overflow-hidden">
        {/* Left Pane: 16-Year Equity Curve & Headline Metrics */}
        <div
          className="flex flex-col shrink-0 min-h-0 overflow-hidden"
          style={{
            width: '36%',
            minWidth: 320,
            maxWidth: 540,
            borderRight: '1px solid var(--tv-border)',
          }}
        >
          {/* Headline KPI Strip */}
          {bundle && (
            <div
              className="grid grid-cols-4 gap-1 px-2.5 py-1.5 shrink-0 tabular-nums text-[10.5px]"
              style={{ borderBottom: '1px solid var(--tv-border)' }}
            >
              <div>
                <div style={{ color: 'var(--tv-text-muted)' }}>NAV Cuối (Vốn gốc 1.00 tỷ →)</div>
                <div className="font-bold text-[11.5px]" style={{ color: 'var(--tv-up-text)' }}>
                  {fmtBillions(bundle.finalNavVnd)} ({fmtSignedPct(bundle.totalReturnPct, 1)})
                </div>
              </div>
              <div>
                <div style={{ color: 'var(--tv-text-muted)' }}>CAGR / VNI</div>
                <div className="font-bold text-[11.5px]">
                  <span style={{ color: 'var(--tv-up-text)' }}>{bundle.cagrPct.toFixed(2)}%</span>
                  <span style={{ color: 'var(--tv-text-muted)' }}> vs </span>
                  <span style={{ color: 'var(--tv-accent-text)' }}>{bundle.vnindexCagrPct.toFixed(2)}%</span>
                </div>
              </div>
              <div>
                <div style={{ color: 'var(--tv-text-muted)' }}>MaxDD / VNI DD</div>
                <div className="font-bold text-[11.5px]">
                  <span style={{ color: 'var(--tv-warn-text)' }}>{bundle.maxDrawdownPct.toFixed(2)}%</span>
                  <span style={{ color: 'var(--tv-text-muted)' }}> / </span>
                  <span style={{ color: 'var(--tv-down-text)' }}>{bundle.vnindexMaxDrawdownPct.toFixed(1)}%</span>
                </div>
              </div>
              <div>
                <div style={{ color: 'var(--tv-text-muted)' }}>PF · Sharpe · Calmar</div>
                <div className="font-bold text-[11.5px]">
                  {bundle.profitFactor.toFixed(2)} · {bundle.sharpeRatio.toFixed(2)} ·{' '}
                  {bundle.calmarRatio.toFixed(2)}
                </div>
              </div>
            </div>
          )}

          {/* Curve Scale Switcher */}
          <div className="flex items-center justify-between px-2.5 py-1 shrink-0 text-[11px]">
            <span className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <BarChart3 className="w-3 h-3" />
              Đường cong NAV 16 năm &amp; Sụt giảm (bấm vùng chu kỳ để lọc)
            </span>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => setScaleMode('log')}
                className="min-h-[24px] px-1.5 py-0.5 rounded border cursor-pointer text-[11px] font-semibold"
                style={{
                  backgroundColor: scaleMode === 'log' ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: scaleMode === 'log' ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: scaleMode === 'log' ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                Thang Log
              </button>
              <button
                type="button"
                onClick={() => setScaleMode('vnd')}
                className="min-h-[24px] px-1.5 py-0.5 rounded border cursor-pointer text-[11px] font-semibold"
                style={{
                  backgroundColor: scaleMode === 'vnd' ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: scaleMode === 'vnd' ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: scaleMode === 'vnd' ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                VND Tuyến tính
              </button>
            </div>
          </div>

          {/* Interactive Canvas */}
          <div className="flex-1 min-h-0 px-1 pb-1">
            {bundle && bundle.equityCurve.length > 1 ? (
              <AutonomousEquityCanvas
                curve={bundle.equityCurve}
                scaleMode={scaleMode}
                selectedCycle={cycleFilter}
                theme={theme}
                onSelectCycle={(c) => {
                  setCycleFilter(c)
                  resetScrollPosition()
                }}
              />
            ) : (
              <div
                className="w-full h-full flex items-center justify-center gap-1.5 text-[11px]"
                style={{ color: 'var(--tv-text-muted)' }}
              >
                {(loading || bundle?.isRevalidatingLive) && (
                  <RefreshCw className="w-3.5 h-3.5 animate-spin" />
                )}
                <span>
                  {loading || bundle?.isRevalidatingLive
                    ? 'Đang tải & tính toán hồ sơ khảo nghiệm 16 năm...'
                    : 'Chưa có dữ liệu đường cong vốn'}
                </span>
              </div>
            )}
          </div>
        </div>

        {/* Right Pane: Tờ Lệnh Sáng T+1 | Virtualized Journal / Campaigns Table | 4-Fold WFO & Ablation */}
        <div className="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden">
          {ledgerView === 'order_sheet_t1' ? (
            <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
              {/* T+1 Morning Order Sheet Status Banner */}
              <div
                role="status"
                aria-live="polite"
                className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 shrink-0 text-[10.5px] tabular-nums"
                style={{
                  backgroundColor: 'rgba(8, 153, 129, 0.08)',
                  borderBottom: '1px solid var(--tv-border)',
                }}
              >
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                  <span className="font-bold text-[11.5px]" style={{ color: 'var(--tv-up-text)' }}>
                    ⚡ Tờ Lệnh Sáng T+1 (Sau phiên {bundle?.endDate ?? '—'})
                  </span>
                  {bundle?.isLiveAutoRefreshed ? (
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                      style={{
                        backgroundColor: 'color-mix(in srgb, var(--tv-up) 16%, transparent)',
                        color: 'var(--tv-up-text)',
                      }}
                    >
                      LIVE EOD TỰ LÀM MỚI
                    </span>
                  ) : bundle?.vnindexLatestDate &&
                    bundle.vnindexLatestDate > bundle.endDate ? (
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                      style={{
                        backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)',
                        color: 'var(--tv-warn-text)',
                      }}
                    >
                      VNINDEX ĐÃ QUA {bundle.vnindexLatestDate} · BẤM TÁI CHẠY
                    </span>
                  ) : (
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-semibold"
                      style={{
                        backgroundColor: 'color-mix(in srgb, var(--tv-accent) 15%, transparent)',
                        color: 'var(--tv-accent-text)',
                      }}
                    >
                      KHỚP VNINDEX {bundle?.vnindexLatestDate ?? bundle?.endDate ?? '—'}
                    </span>
                  )}
                  <span>
                    Trần 9 Bóng:{' '}
                    <b style={{ color: 'var(--tv-accent-text)' }}>{bundle?.latestNineBallCeiling ?? '2/3'}</b>
                    {bundle?.latestBbs20Pct !== undefined && (
                      <span style={{ color: 'var(--tv-text-secondary)' }}>
                        {' '}
                        (BBS20 {bundle.latestBbs20Pct.toFixed(1)}% · Dẫn sóng{' '}
                        {bundle.latestLeadingBall ?? '—'})
                      </span>
                    )}
                  </span>
                  {bundle?.latestGuardChangeAlert && (
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                      style={{
                        backgroundColor: 'color-mix(in srgb, var(--tv-down) 18%, transparent)',
                        color: 'var(--tv-down-text)',
                      }}
                      title="Báo động Đỏ 0/3 Đổi gác: Dòng tiền đầu cơ DT3 sụp đổ sau nhịp nóng trong khi trụ DT1 suy yếu dưới SMA20"
                    >
                      🚨 0/3 ĐỔI GÁC
                    </span>
                  )}
                  {bundle?.latestIndexBreadthDivergence && (
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                      style={{
                        backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)',
                        color: 'var(--tv-warn-text)',
                      }}
                      title="U7 Phòng thủ kéo trụ xanh vỏ đỏ lòng: VNINDEX tăng trên SMA50 nhưng đa số CP DT1+DT2 tụt lại sau chỉ số"
                    >
                      ⚠️ U7 KÉO TRỤ PHÂN KỲ
                    </span>
                  )}
                  {bundle?.tacticalPhase && (
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                      style={{
                        backgroundColor:
                          bundle.tacticalPhase.phaseNumber === 5
                            ? 'color-mix(in srgb, var(--tv-down) 18%, transparent)'
                            : bundle.tacticalPhase.phaseNumber === 4
                              ? 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)'
                              : 'color-mix(in srgb, var(--tv-accent) 16%, transparent)',
                        color:
                          bundle.tacticalPhase.phaseNumber === 5
                            ? 'var(--tv-down-text)'
                            : bundle.tacticalPhase.phaseNumber === 4
                              ? 'var(--tv-warn-text)'
                              : 'var(--tv-accent-text)',
                      }}
                      title={bundle.tacticalPhase.tacticalGuidanceVi}
                    >
                      {bundle.tacticalPhase.phaseLabelVi}
                    </span>
                  )}
                  {(bundle?.tacticalPhase?.lockWeakRs20Default ||
                    effectivePhase4Override !== null) && (
                    <button
                      type="button"
                      onClick={() => setPhase4WeakRs20Override(!effLockPhase4WeakRs20)}
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-bold border cursor-pointer"
                      style={{
                        backgroundColor: effLockPhase4WeakRs20
                          ? 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)'
                          : 'var(--tv-bg-panel)',
                        borderColor: effLockPhase4WeakRs20
                          ? 'color-mix(in srgb, var(--tv-warn-text) 48%, var(--tv-border))'
                          : 'var(--tv-border)',
                        color: effLockPhase4WeakRs20 ? 'var(--tv-warn-text)' : 'var(--tv-text-secondary)',
                      }}
                      title="Bật/tắt minh bạch khóa chiến thuật Pha 4: Ẩn các lệnh mở mua mới BUY_LO_1 có RS20 < 0% tụt lại sau VNINDEX"
                    >
                      {effLockPhase4WeakRs20 ? '🔒 Khóa BUY RS20 < 0' : '🔓 Mở BUY RS20 < 0'}
                    </button>
                  )}
                  <span
                    className="px-1.5 py-0.5 rounded text-[9.5px] font-semibold"
                    style={{
                      backgroundColor: bundle?.qmvRealEnabled
                        ? 'color-mix(in srgb, var(--tv-up) 15%, transparent)'
                        : 'rgba(148, 163, 184, 0.14)',
                      color: bundle?.qmvRealEnabled ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
                    }}
                    title="Nguồn tín hiệu Hộp đen QMV đang áp dụng trên hồ sơ này"
                  >
                    {bundle?.qmvRealEnabled
                      ? `qmv_real (${bundle.qmvRealSymbolCount ?? 0} mã)`
                      : 'local_proxy 100%'}
                  </span>
                  <span>
                    Sức mua T+1:{' '}
                    <b style={{ color: 'var(--tv-up-text)' }}>
                      {fmtBillions(
                        userActualCapitalVnd && bundle && bundle.finalNavVnd > 0
                          ? (bundle.availableCashT1Vnd ?? bundle.finalCashVnd) *
                              (userActualCapitalVnd / bundle.finalNavVnd)
                          : (bundle?.availableCashT1Vnd ?? bundle?.finalCashVnd ?? 0),
                      )}
                    </b>
                  </span>
                </div>
                <span style={{ color: 'var(--tv-text-muted)' }}>
                  Quy tắc VN: Lô chẵn 100 CP · Khóa T+2 · Cấm đua gap ATO &gt; +1.5%
                </span>
              </div>

              {/* v3.3.1 User Actual Capital Sizing Bar ("Vốn Thực Tế Của Tôi (VND)") */}
              <div
                className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 shrink-0 text-[10.5px] tabular-nums"
                style={{
                  backgroundColor: 'var(--tv-bg-toolbar)',
                  borderBottom: '1px solid var(--tv-border)',
                }}
              >
                <div className="flex flex-wrap items-center gap-1.5">
                  <label
                    htmlFor="sumi-user-actual-capital-vnd"
                    className="font-semibold"
                    style={{ color: 'var(--tv-text-primary)' }}
                  >
                    Vốn Thực Tế Của Tôi (VND):
                  </label>
                  <input
                    id="sumi-user-actual-capital-vnd"
                    name="userActualCapitalVnd"
                    type="text"
                    inputMode="numeric"
                    autoComplete="off"
                    spellCheck={false}
                    value={capitalInputText}
                    onChange={(e) => handleCapitalInputChange(e.target.value)}
                    placeholder={`Theo NAV mẫu (${Math.round(bundle?.finalNavVnd ?? 8_245_778_217).toLocaleString('en-US')})`}
                    className="h-6 w-44 px-2 rounded text-[11px] font-semibold border focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--tv-up)] focus-visible:outline-offset-1 tabular-nums"
                    style={{
                      backgroundColor: 'var(--tv-bg-panel)',
                      borderColor: userActualCapitalVnd ? 'var(--tv-up)' : 'var(--tv-border)',
                      color: 'var(--tv-text-primary)',
                    }}
                  />
                  {[
                    { label: '200tr', vnd: 200_000_000 },
                    { label: '500tr', vnd: 500_000_000 },
                    { label: '1.00 tỷ', vnd: 1_000_000_000 },
                    { label: '2.00 tỷ', vnd: 2_000_000_000 },
                  ].map((preset) => {
                    const active = userActualCapitalVnd === preset.vnd
                    return (
                      <button
                        key={preset.vnd}
                        type="button"
                        onClick={() => setUserActualCapitalVnd(preset.vnd)}
                        className="h-6 px-1.5 rounded text-[10px] font-semibold border cursor-pointer"
                        style={{
                          backgroundColor: active
                            ? 'color-mix(in srgb, var(--tv-up) 16%, transparent)'
                            : 'var(--tv-bg-panel)',
                          borderColor: active ? 'var(--tv-up)' : 'var(--tv-border)',
                          color: active ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
                        }}
                      >
                        {preset.label}
                      </button>
                    )
                  })}
                  {userActualCapitalVnd !== null && (
                    <button
                      type="button"
                      onClick={() => setUserActualCapitalVnd(null)}
                      className="h-6 px-1.5 rounded text-[10px] border cursor-pointer"
                      style={{
                        backgroundColor: 'var(--tv-bg-panel)',
                        borderColor: 'var(--tv-border)',
                        color: 'var(--tv-text-muted)',
                      }}
                      title="Quay về khối lượng theo NAV mô phỏng 16 năm"
                    >
                      Mặc định NAV mẫu
                    </button>
                  )}
                </div>
                <div style={{ color: 'var(--tv-text-secondary)' }}>
                  {userActualCapitalVnd && bundle && bundle.finalNavVnd > 0 ? (
                    <span>
                      Đang quy đổi chuẩn bội số <b>100 CP</b> theo vốn{' '}
                      <b style={{ color: 'var(--tv-up-text)' }}>{fmtBillions(userActualCapitalVnd)}</b> (
                      {((userActualCapitalVnd / bundle.finalNavVnd) * 100).toFixed(2)}% NAV mẫu{' '}
                      {fmtBillions(bundle.finalNavVnd)})
                    </span>
                  ) : (
                    <span>
                      Đang hiển thị theo NAV mô phỏng{' '}
                      <b>{fmtBillions(bundle?.finalNavVnd ?? 8_245_778_217)}</b> (Vốn gốc 1.00 tỷ
                      VND)
                    </span>
                  )}
                </div>
              </div>

              <div
                role="region"
                aria-label="Bảng Tờ Lệnh Sáng T+1"
                tabIndex={0}
                className="flex-1 min-h-0 overflow-auto select-text"
              >
                {filteredArmedOrders.length === 0 ? (
                  <div
                    className="w-full h-full min-h-[120px] flex flex-col items-center justify-center gap-1.5 p-4 text-center"
                    style={{ color: 'var(--tv-text-secondary)' }}
                  >
                    <div className="font-semibold text-[12px]">
                      Không có lệnh chờ khớp hay vị thế mở cho sáng T+1
                    </div>
                    <div className="text-[10.5px]" style={{ color: 'var(--tv-text-muted)' }}>
                      Hệ thống đang cầm tiền mặt quan sát hoặc bộ lọc hiện tại đã ẩn hết các dòng lệnh.
                    </div>
                  </div>
                ) : (
                  <table
                    className="w-full text-[10.5px] tabular-nums"
                    style={{ borderCollapse: 'separate', borderSpacing: 0 }}
                  >
                    <thead className="sticky top-0 z-10">
                      <tr
                        style={{
                          backgroundColor: 'var(--tv-bg-toolbar)',
                        }}
                      >
                        <th
                          scope="col"
                          className="text-left py-1.5 px-2 w-8"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          #
                        </th>
                        <th
                          scope="col"
                          className="text-left py-1.5 px-1.5"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          Lệnh T+1
                        </th>
                        <th
                          scope="col"
                          className="sticky left-0 z-[2] text-left py-1.5 px-1.5"
                          style={{
                            backgroundColor: 'var(--tv-bg-toolbar)',
                            borderBottom: '1px solid var(--tv-border)',
                          }}
                        >
                          Mã · Tầng · PB
                        </th>
                        <th
                          scope="col"
                          className="text-right py-1.5 px-1.5"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          Khối lượng
                        </th>
                        <th
                          scope="col"
                          className="text-right py-1.5 px-1.5"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          Giá Đặt / Trần ATO
                        </th>
                        <th
                          scope="col"
                          className="text-right py-1.5 px-1.5"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          SL / TP (RAW VND)
                        </th>
                        <th
                          scope="col"
                          className="text-right py-1.5 px-1.5"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          R:R · Đệm Lãi
                        </th>
                        <th
                          scope="col"
                          className="text-left py-1.5 px-1.5"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          BCTC PIT (IAS-33) &amp; Luận điểm
                        </th>
                        <th
                          scope="col"
                          className="text-right py-1.5 px-2"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          Thao tác
                        </th>
                      </tr>
                    </thead>
                    <tbody>
                      {filteredArmedOrders.map((ord) => {
                        const badge = actionBadgeStyle(ord.actionKind, ord.currentReturnPct)
                        const scaled = scaleArmedOrderForUserCapital(
                          ord,
                          bundle?.finalNavVnd ?? 8_245_778_217,
                          userActualCapitalVnd,
                        )
                        return (
                          <tr
                            key={`${ord.priorityRank}_${ord.ticker}_${ord.actionKind}`}
                            className="hover:bg-white/[0.03]"
                          >
                            <td
                              className="py-1.5 px-2 font-semibold"
                              style={{
                                color: 'var(--tv-text-muted)',
                                borderBottom: '1px solid var(--tv-border)',
                              }}
                            >
                              {ord.priorityRank}
                            </td>
                            <td
                              className="py-1.5 px-1.5 whitespace-nowrap"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              <span
                                className="px-1.5 py-0.5 rounded font-bold text-[9.5px]"
                                style={{ backgroundColor: badge.bg, color: badge.fg }}
                              >
                                {badge.label}
                              </span>
                            </td>
                            <th
                              scope="row"
                              className="sticky left-0 z-[1] py-1.5 px-1.5 text-left font-normal whitespace-nowrap"
                              style={{
                                backgroundColor: 'var(--tv-bg-panel)',
                                borderBottom: '1px solid var(--tv-border)',
                              }}
                            >
                              <button
                                type="button"
                                onClick={() => handleInspectArmedOrder(ord)}
                                className="font-bold hover:underline cursor-pointer bg-transparent border-0 p-0 text-left"
                                style={{ color: 'var(--tv-text-primary)' }}
                                title="Bấm để soi biểu đồ nến KLineChart của mã này"
                              >
                                {ord.ticker}
                              </button>
                              <span
                                className="ml-1 text-[9.5px] px-1 py-0.5 rounded"
                                style={{
                                  backgroundColor: 'rgba(148, 163, 184, 0.14)',
                                  color: 'var(--tv-text-secondary)',
                                }}
                              >
                                {ord.pitMoneyTier} · {ord.playbook}
                              </span>
                            </th>
                            <td
                              className="py-1.5 px-1.5 text-right whitespace-nowrap"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              {scaled.isCustomCapital && scaled.belowMinBoardLot ? (
                                <div className="font-semibold" style={{ color: 'var(--tv-warn-text)' }}>
                                  &lt; 100 CP
                                </div>
                              ) : (
                                <div className="font-semibold">
                                  {scaled.lotShares.toLocaleString('en-US')} CP
                                </div>
                              )}
                              <div className="text-[9.5px]" style={{ color: 'var(--tv-text-muted)' }}>
                                {scaled.isCustomCapital
                                  ? scaled.belowMinBoardLot
                                    ? `Thiếu vốn 1 lô (Mẫu: ${Math.round(ord.nominalShares).toLocaleString('en-US')})`
                                    : ord.side === 'HOLD'
                                      ? `KD: ${scaled.settledSharesT1.toLocaleString('en-US')} · ${(scaled.estimatedGrossVnd / 1_000_000).toFixed(1)}tr`
                                      : `${(scaled.estimatedGrossVnd / 1_000_000).toFixed(1)}tr · Mẫu ${Math.round(ord.nominalShares).toLocaleString('en-US')}`
                                  : ord.estimatedGrossVnd > 0
                                    ? `${(ord.estimatedGrossVnd / 1_000_000).toFixed(1)}tr`
                                    : `KD: ${Math.round(ord.settledSharesT1).toLocaleString('en-US')}`}
                              </div>
                            </td>
                            <td
                              className="py-1.5 px-1.5 text-right whitespace-nowrap"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              <div className="font-bold" style={{ color: 'var(--tv-accent-text)' }}>
                                {fmtVndPrice(ord.rawOrderPriceVnd)}
                              </div>
                              {ord.rawMaxAtoChaseVnd !== null ? (
                                <div className="text-[9.5px]" style={{ color: 'var(--tv-warn-text)' }}>
                                  ATO ≤ {fmtVndPrice(ord.rawMaxAtoChaseVnd)}
                                </div>
                              ) : (
                                <div className="text-[9.5px]" style={{ color: 'var(--tv-text-muted)' }}>
                                  {ord.rawAvgEntryVnd
                                    ? `Vốn TB ${fmtVndPrice(ord.rawAvgEntryVnd)}`
                                    : 'Khớp thị trường'}
                                </div>
                              )}
                            </td>
                            <td
                              className="py-1.5 px-1.5 text-right whitespace-nowrap"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              <div style={{ color: 'var(--tv-down-text)' }}>
                                SL {fmtVndPrice(ord.rawStopLossVnd)} (-{ord.riskPct.toFixed(1)}%)
                              </div>
                              <div style={{ color: 'var(--tv-up-text)' }}>
                                TP {fmtVndPrice(ord.rawTargetPriceVnd)}
                              </div>
                            </td>
                            <td
                              className="py-1.5 px-1.5 text-right whitespace-nowrap"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              <div className="font-semibold">{ord.netRrRatio.toFixed(2)}R</div>
                              {ord.currentReturnPct !== null ? (
                                <div
                                  className="text-[9.5px] font-semibold"
                                  style={{
                                    color: ord.currentReturnPct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                                  }}
                                >
                                  {fmtSignedPct(ord.currentReturnPct, 1)}
                                </div>
                              ) : (
                                <div className="text-[9.5px]" style={{ color: 'var(--tv-text-muted)' }}>
                                  Mở mới
                                </div>
                              )}
                            </td>
                            <td
                              className="py-1.5 px-1.5 max-w-[340px]"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              {ord.pitQuarterLabel && (
                                <div className="text-[9.5px] font-semibold" style={{ color: 'var(--tv-up-text)' }}>
                                  PIT {ord.pitQuarterLabel}
                                  {ord.pitRoePct !== null ? ` · ROE ${ord.pitRoePct.toFixed(1)}%` : ''}
                                  {ord.pitEpsYoyPct !== null
                                    ? ` · EPS YoY ${fmtSignedPct(ord.pitEpsYoyPct, 1)}`
                                    : ''}
                                  {ord.pitDilutionPct !== null
                                    ? ` · Pha loãng ${fmtSignedPct(ord.pitDilutionPct, 1)}`
                                    : ''}
                                </div>
                              )}
                              <div
                                className="truncate text-[10px]"
                                style={{ color: 'var(--tv-text-secondary)' }}
                                title={ord.rationaleVi}
                              >
                                {ord.rationaleVi}
                              </div>
                            </td>
                            <td
                              className="py-1.5 px-2 text-right whitespace-nowrap"
                              style={{ borderBottom: '1px solid var(--tv-border)' }}
                            >
                              <div className="inline-flex items-center gap-1">
                                <button
                                  type="button"
                                  onClick={() => handleInspectArmedOrder(ord)}
                                  title="Soi biểu đồ nến KLineChart"
                                  className="px-1.5 py-0.5 rounded border text-[9.5px] font-semibold cursor-pointer inline-flex items-center gap-0.5"
                                  style={{
                                    backgroundColor: 'var(--tv-bg-panel)',
                                    borderColor: 'var(--tv-border)',
                                    color: 'var(--tv-text-primary)',
                                  }}
                                >
                                  <Crosshair className="w-2.5 h-2.5" />
                                  Chart
                                </button>
                                <button
                                  type="button"
                                  onClick={() => handleOpenTradePlannerForOrder(ord)}
                                  title="Đẩy giá vào Lập Kế Hoạch Lệnh (Trade Planner)"
                                  className="px-1.5 py-0.5 rounded border text-[9.5px] font-semibold cursor-pointer inline-flex items-center gap-0.5"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-accent) 12%, transparent)',
                                    borderColor: 'color-mix(in srgb, var(--tv-accent) 38%, var(--tv-border))',
                                    color: 'var(--tv-accent-text)',
                                  }}
                                >
                                  <ClipboardList className="w-2.5 h-2.5" />
                                  Kế hoạch
                                </button>
                                <button
                                  type="button"
                                  onClick={() => void handleSendOrderToPaperBroker(ord)}
                                  title={
                                    ord.side === 'BUY' || ord.side === 'SELL'
                                      ? 'Chuyển sang Sổ Lệnh Nháp (Paper Broker T+2) & đặt lệnh giới hạn LO'
                                      : 'Mở Sổ Lệnh Nháp (Paper Broker T+2) để giám sát vị thế'
                                  }
                                  className="px-1.5 py-0.5 rounded border text-[9.5px] font-semibold cursor-pointer inline-flex items-center gap-0.5"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-up) 12%, transparent)',
                                    borderColor: 'color-mix(in srgb, var(--tv-up) 38%, var(--tv-border))',
                                    color: 'var(--tv-up-text)',
                                  }}
                                >
                                  <Send className="w-2.5 h-2.5" />
                                  Paper
                                </button>
                              </div>
                            </td>
                          </tr>
                        )
                      })}
                    </tbody>
                  </table>
                )}
              </div>
            </div>
          ) : ledgerView === 'wfo_ablation' ? (
            <div
              role="region"
              aria-label="Bảng Kiểm Định Walk-Forward 4 Gấp và Ablation Luỹ Tiến"
              tabIndex={0}
              className="flex-1 min-h-0 overflow-auto p-2.5 space-y-3 select-text"
            >
              {/* Stitched Continuous Single-Account OOS Banner */}
              {bundle?.wfoReport && (
                <div
                  className="p-2 rounded border text-[11px] tabular-nums"
                  style={{
                    backgroundColor: 'rgba(16, 185, 129, 0.08)',
                    borderColor: 'rgba(16, 185, 129, 0.35)',
                  }}
                >
                  <div className="font-bold text-[11.5px] mb-0.5" style={{ color: 'var(--tv-up-text)' }}>
                    Kiểm Định Nối Chuỗi Độc Lập Ngoài Mẫu (Stitched Single-Account OOS:{' '}
                    {bundle.wfoReport.stitchedOosSummary.startDate} →{' '}
                    {bundle.wfoReport.stitchedOosSummary.endDate})
                  </div>
                  <div className="flex flex-wrap gap-x-4 gap-y-1">
                    <span>
                      Tỷ suất OOS: <b>{fmtSignedPct(bundle.wfoReport.stitchedOosSummary.totalReturnPct)}</b>{' '}
                      (CAGR <b>{bundle.wfoReport.stitchedOosSummary.cagrPct.toFixed(2)}%</b>)
                    </span>
                    <span>
                      VNINDEX cùng kỳ:{' '}
                      <b>{fmtSignedPct(bundle.wfoReport.stitchedOosSummary.vnindexReturnPct)}</b> (MaxDD{' '}
                      {bundle.wfoReport.stitchedOosSummary.vnindexMaxDrawdownPct.toFixed(2)}%)
                    </span>
                    <span style={{ color: 'var(--tv-up-text)' }}>
                      Alpha ròng OOS:{' '}
                      <b>{fmtSignedPct(bundle.wfoReport.stitchedOosSummary.alphaVsVnindexPct)}</b>
                    </span>
                    <span>
                      MaxDD OOS: <b>{bundle.wfoReport.stitchedOosSummary.maxDrawdownPct.toFixed(2)}%</b> · PF:{' '}
                      <b>{bundle.wfoReport.stitchedOosSummary.profitFactor.toFixed(2)}</b> · Sharpe:{' '}
                      <b>{bundle.wfoReport.stitchedOosSummary.sharpeRatio.toFixed(2)}</b>
                    </span>
                  </div>
                </div>
              )}

              {/* Progressive Ablation Table */}
              {bundle?.ablationLadder && (
                <div>
                  <div className="font-bold mb-1 text-[11.5px]">
                    1. Bảng Giải Phẫu Đóng Góp Biên {bundle.ablationLadder.steps.length} Bước (Progressive
                    Ablation Ladder 2010 → 2026)
                  </div>
                  <table className="w-full border-collapse text-[10.5px] tabular-nums">
                    <thead>
                      <tr
                        style={{
                          backgroundColor: 'var(--tv-bg-toolbar)',
                          borderBottom: '1px solid var(--tv-border)',
                        }}
                      >
                        <th className="text-left py-1 px-1.5">Bước nâng cấp</th>
                        <th className="text-right py-1 px-1.5">NAV Cuối</th>
                        <th className="text-right py-1 px-1.5">Tổng Lãi</th>
                        <th className="text-right py-1 px-1.5">Δ Biên</th>
                        <th className="text-right py-1 px-1.5">CAGR</th>
                        <th className="text-right py-1 px-1.5">MaxDD</th>
                        <th className="text-right py-1 px-1.5">PF</th>
                        <th className="text-right py-1 px-1.5">C5 (23–26)</th>
                        <th className="text-right py-1 px-1.5">DIG 2022</th>
                      </tr>
                    </thead>
                    <tbody>
                      {bundle.ablationLadder.steps.map((st) => (
                        <tr
                          key={st.stepId}
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          <td className="py-1 px-1.5 font-medium">{st.labelVi}</td>
                          <td className="py-1 px-1.5 text-right font-semibold">
                            {fmtBillions(st.finalNavVnd)}
                          </td>
                          <td className="py-1 px-1.5 text-right font-bold" style={{ color: 'var(--tv-up-text)' }}>
                            {fmtSignedPct(st.totalReturnPct)}
                          </td>
                          <td
                            className="py-1 px-1.5 text-right font-semibold"
                            style={{
                              color:
                                st.deltaReturnVsPrevPct > 0
                                  ? 'var(--tv-up-text)'
                                  : st.deltaReturnVsPrevPct < 0
                                    ? 'var(--tv-down-text)'
                                    : 'var(--tv-text-muted)',
                            }}
                          >
                            {fmtSignedPct(st.deltaReturnVsPrevPct)}
                          </td>
                          <td className="py-1 px-1.5 text-right">{st.cagrPct.toFixed(2)}%</td>
                          <td className="py-1 px-1.5 text-right">{st.maxDrawdownPct.toFixed(2)}%</td>
                          <td className="py-1 px-1.5 text-right">{st.profitFactor.toFixed(2)}</td>
                          <td
                            className="py-1 px-1.5 text-right font-semibold"
                            style={{ color: st.c5ReturnPct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {fmtSignedPct(st.c5ReturnPct)}
                          </td>
                          <td className="py-1 px-1.5 text-right font-semibold" style={{ color: 'var(--tv-up-text)' }}>
                            {st.dig2022Buys} lệnh
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}

              {/* 4-Fold WFO Table */}
              {bundle?.wfoReport && (
                <div>
                  <div className="font-bold mb-1 text-[11.5px]">
                    2. Walk-Forward 4 Gấp Zero-Snooping (Chọn trên In-Sample → Kiểm định mù trên OOS)
                  </div>
                  <table className="w-full border-collapse text-[10.5px] tabular-nums">
                    <thead>
                      <tr
                        style={{
                          backgroundColor: 'var(--tv-bg-toolbar)',
                          borderBottom: '1px solid var(--tv-border)',
                        }}
                      >
                        <th className="text-left py-1 px-1.5">Gấp</th>
                        <th className="text-left py-1 px-1.5">In-Sample (IS)</th>
                        <th className="text-left py-1 px-1.5">Out-of-Sample (OOS)</th>
                        <th className="text-left py-1 px-1.5">Ứng viên thắng IS</th>
                        <th className="text-right py-1 px-1.5">Lãi IS</th>
                        <th className="text-right py-1 px-1.5">Lãi OOS</th>
                        <th className="text-right py-1 px-1.5">VNI OOS</th>
                        <th className="text-right py-1 px-1.5">Alpha OOS</th>
                        <th className="text-right py-1 px-1.5">MaxDD OOS</th>
                        <th className="text-right py-1 px-1.5">PF OOS</th>
                      </tr>
                    </thead>
                    <tbody>
                      {bundle.wfoReport.folds.map((f) => (
                        <tr key={f.foldIndex} style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          <td className="py-1 px-1.5 font-semibold">#{f.foldIndex}</td>
                          <td className="py-1 px-1.5">{f.isPeriod}</td>
                          <td className="py-1 px-1.5 font-semibold">{f.oosPeriod}</td>
                          <td className="py-1 px-1.5 font-mono text-[10px]">{f.selectedCandidateId}</td>
                          <td className="py-1 px-1.5 text-right">{fmtSignedPct(f.isReturnPct)}</td>
                          <td
                            className="py-1 px-1.5 text-right font-bold"
                            style={{ color: f.oosReturnPct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {fmtSignedPct(f.oosReturnPct)}
                          </td>
                          <td className="py-1 px-1.5 text-right">{fmtSignedPct(f.oosVnindexReturnPct)}</td>
                          <td
                            className="py-1 px-1.5 text-right font-semibold"
                            style={{ color: f.oosAlphaPct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {fmtSignedPct(f.oosAlphaPct)}
                          </td>
                          <td className="py-1 px-1.5 text-right">{f.oosMaxDdPct.toFixed(2)}%</td>
                          <td className="py-1 px-1.5 text-right">{f.oosProfitFactor.toFixed(2)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}

              {/* Candidate Rankings Table */}
              {bundle?.wfoReport?.candidateRankings && bundle.wfoReport.candidateRankings.length > 0 && (
                <div>
                  <div className="font-bold mb-1 text-[11.5px]">
                    3. Bảng Xếp Hạng Ứng Viên Walk-Forward (IS Zero-Snooping + OOS Độc Lập + Toàn Kỳ 16Y)
                  </div>
                  <table className="w-full border-collapse text-[10.5px] tabular-nums">
                    <thead>
                      <tr
                        style={{
                          backgroundColor: 'var(--tv-bg-toolbar)',
                          borderBottom: '1px solid var(--tv-border)',
                        }}
                      >
                        <th className="text-left py-1 px-1.5">Ứng viên cấu hình</th>
                        <th className="text-center py-1 px-1.5">Thắng IS</th>
                        <th className="text-right py-1 px-1.5">Điểm IS WFO</th>
                        <th className="text-right py-1 px-1.5">Điểm OOS TB</th>
                        <th className="text-right py-1 px-1.5">Alpha OOS TB</th>
                        <th className="text-right py-1 px-1.5">Lãi 16Y</th>
                        <th className="text-right py-1 px-1.5">CAGR</th>
                        <th className="text-right py-1 px-1.5">MaxDD 16Y</th>
                        <th className="text-right py-1 px-1.5">PF 16Y</th>
                      </tr>
                    </thead>
                    <tbody>
                      {bundle.wfoReport.candidateRankings.map((rk, idx) => (
                        <tr
                          key={rk.candidateId}
                          style={{
                            borderBottom: '1px solid var(--tv-border)',
                            backgroundColor:
                              idx === 0 && !rk.isAblationControl
                                ? 'rgba(16, 185, 129, 0.08)'
                                : 'transparent',
                          }}
                        >
                          <td className="py-1 px-1.5 font-medium" title={rk.labelVi}>
                            <span className="font-mono text-[10px] font-semibold">
                              {rk.candidateId}
                            </span>
                            {rk.isAblationControl && (
                              <span
                                className="ml-1.5 px-1 py-0.5 rounded text-[9px]"
                                style={{
                                  backgroundColor: 'rgba(148, 163, 184, 0.16)',
                                  color: 'var(--tv-text-secondary)',
                                }}
                              >
                                ABLATION
                              </span>
                            )}
                          </td>
                          <td className="py-1 px-1.5 text-center font-semibold">
                            {rk.foldsWonInSample} / 4
                          </td>
                          <td className="py-1 px-1.5 text-right font-semibold">
                            {rk.compositeWfoScore.toFixed(3)}
                          </td>
                          <td className="py-1 px-1.5 text-right">
                            {rk.meanOosObjectiveScore.toFixed(3)}
                          </td>
                          <td
                            className="py-1 px-1.5 text-right font-semibold"
                            style={{ color: rk.meanOosAlphaPct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {fmtSignedPct(rk.meanOosAlphaPct)}
                          </td>
                          <td className="py-1 px-1.5 text-right font-bold" style={{ color: 'var(--tv-up-text)' }}>
                            {fmtSignedPct(rk.full16yReturnPct)}
                          </td>
                          <td className="py-1 px-1.5 text-right">{rk.full16yCagrPct.toFixed(2)}%</td>
                          <td className="py-1 px-1.5 text-right">{rk.full16yMaxDdPct.toFixed(2)}%</td>
                          <td className="py-1 px-1.5 text-right">{rk.full16yProfitFactor.toFixed(2)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          ) : (
            <div
              ref={scrollRef}
              role="region"
              aria-label="Sổ nhật ký giải trình giao dịch tự hành 16 năm"
              tabIndex={0}
              onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
              className="flex-1 min-h-0 overflow-auto focus:outline-none focus-visible:ring-1 focus-visible:ring-[#2962FF]/70"
            >
              {ledgerView === 'journal' ? (
                <table className="w-full border-collapse text-[11px] tabular-nums">
                  <thead
                    className="sticky top-0 z-10"
                    style={{
                      backgroundColor: 'var(--tv-bg-toolbar)',
                      borderBottom: '1px solid var(--tv-border)',
                    }}
                  >
                    <tr>
                      <th className="text-left py-1 px-2 w-12">#</th>
                      <th className="text-left py-1 px-1.5 w-24">Ngày</th>
                      <th className="text-left py-1 px-1.5 w-24">Mã CP</th>
                      <th className="text-left py-1 px-1.5 w-28">Hành động</th>
                      <th className="text-left py-1 px-1.5 w-20">Bài · Tầng</th>
                      <th className="text-left py-1 px-1.5 w-14">9 Bóng</th>
                      <th className="text-right py-1 px-1.5 w-20">Giá gốc</th>
                      <th className="text-right py-1 px-1.5 w-20">SL gốc</th>
                      <th className="text-right py-1 px-1.5 w-28 whitespace-nowrap">Lãi/Lỗ chốt</th>
                      <th className="text-left py-1 px-2">Giải trình lý do vào / ra lệnh (bấm để nhảy biểu đồ)</th>
                    </tr>
                  </thead>
                  <tbody>
                    {topPadPx > 0 && (
                      <tr aria-hidden="true">
                        <td colSpan={10} style={{ height: topPadPx, padding: 0, border: 0 }} />
                      </tr>
                    )}
                    {filteredJournal.slice(startIdx, endIdx).map((row) => {
                      const badge = actionBadgeStyle(row.actionKind, row.realizedPnlVnd)
                      const isSelected = inspectedCampaign?.focusedSeq === row.seq
                      return (
                        /* unslop-anything-ignore clickable-div */
                        <tr
                          key={row.seq}
                          onClick={() => handleInspectJournalRow(row)}
                          className="cursor-pointer transition-colors"
                          style={{
                            height: ROW_HEIGHT,
                            contain: 'layout style paint',
                            backgroundColor: isSelected
                              ? 'color-mix(in srgb, var(--tv-accent) 18%, var(--tv-bg-panel))'
                              : 'transparent',
                            borderBottom: '1px solid var(--tv-border)',
                          }}
                        >
                          <td className="px-2 font-mono text-[10px]" style={{ color: 'var(--tv-text-muted)' }}>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                handleInspectJournalRow(row)
                              }}
                              className="inline-flex items-center gap-1 bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                            >
                              {isSelected && <Crosshair className="w-3 h-3 text-amber-400" />}
                              {row.seq}
                            </button>
                          </td>
                          <td className="px-1.5 font-medium">{row.date}</td>
                          <td className="px-1.5 font-bold">{row.ticker.replace('HOSE:', '')}</td>
                          <td className="px-1.5">
                            <span
                              className="px-1.5 py-0.5 rounded text-[9.5px] font-bold"
                              style={{ backgroundColor: badge.bg, color: badge.fg }}
                            >
                              {badge.label}
                            </span>
                          </td>
                          <td className="px-1.5 font-semibold">
                            {row.playbook} ·{' '}
                            <span style={{ color: 'var(--tv-text-secondary)' }}>{row.pitMoneyTier}</span>
                          </td>
                          <td className="px-1.5 font-semibold">{row.nineBallCeiling}</td>
                          <td className="px-1.5 text-right">{fmtVndPrice(row.rawExecPriceVnd)}</td>
                          <td className="px-1.5 text-right" style={{ color: 'var(--tv-down-text)' }}>
                            {fmtVndPrice(row.rawStopLossVnd)}
                          </td>
                          <td
                            className="px-1.5 text-right font-semibold whitespace-nowrap"
                            style={{
                              color:
                                row.realizedPnlVnd === null
                                  ? 'var(--tv-text-muted)'
                                  : row.realizedPnlVnd >= 0
                                    ? 'var(--tv-up-text)'
                                    : 'var(--tv-down-text)',
                            }}
                          >
                            {row.realizedPnlVnd !== null
                              ? `${fmtMillions(row.realizedPnlVnd)} (${fmtSignedPct(row.realizedReturnPct, 1)})`
                              : '—'}
                          </td>
                          <td
                            className="px-2 truncate max-w-[420px]"
                            style={{ color: 'var(--tv-text-secondary)' }}
                            title={row.rationaleVi}
                          >
                            {row.rationaleVi}
                          </td>
                        </tr>
                      )
                    })}
                    {bottomPadPx > 0 && (
                      <tr aria-hidden="true">
                        <td colSpan={10} style={{ height: bottomPadPx, padding: 0, border: 0 }} />
                      </tr>
                    )}
                  </tbody>
                </table>
              ) : (
                <table className="w-full border-collapse text-[11px] tabular-nums">
                  <thead
                    className="sticky top-0 z-10"
                    style={{
                      backgroundColor: 'var(--tv-bg-toolbar)',
                      borderBottom: '1px solid var(--tv-border)',
                    }}
                  >
                    <tr>
                      <th className="text-left py-1 px-2 w-12">CD#</th>
                      <th className="text-left py-1 px-1.5 w-24">Mã CP</th>
                      <th className="text-left py-1 px-1.5 w-24">Ngày Mua</th>
                      <th className="text-left py-1 px-1.5 w-24">Ngày Bán</th>
                      <th className="text-left py-1 px-1.5 w-20">Bài · Tầng</th>
                      <th className="text-center py-1 px-1.5 w-16">Lô tối đa</th>
                      <th className="text-right py-1 px-1.5 w-20">Giá vốn gốc</th>
                      <th className="text-right py-1 px-1.5 w-24">PnL ròng</th>
                      <th scope="col" className="text-right py-1 px-1.5 w-20">% / R</th>
                      <th scope="col" className="text-left py-1 px-2">Kết cục &amp; Lý do thoát chiến dịch</th>
                      <th scope="col" className="text-right py-1 px-2 w-24">Dojo</th>
                    </tr>
                  </thead>
                  <tbody>
                    {topPadPx > 0 && (
                      <tr aria-hidden="true">
                        <td colSpan={11} style={{ height: topPadPx, padding: 0, border: 0 }} />
                      </tr>
                    )}
                    {filteredCampaigns.slice(startIdx, endIdx).map((camp) => {
                      const isSelected = inspectedCampaign?.campaign.campaignId === camp.campaignId
                      const isWin = camp.netPnlVnd >= 0
                      return (
                        /* unslop-anything-ignore clickable-div */
                        <tr
                          key={camp.campaignId}
                          onClick={() => handleInspectCampaignRow(camp)}
                          className="cursor-pointer transition-colors"
                          style={{
                            height: ROW_HEIGHT,
                            contain: 'layout style paint',
                            backgroundColor: isSelected
                              ? 'color-mix(in srgb, var(--tv-accent) 18%, var(--tv-bg-panel))'
                              : 'transparent',
                            borderBottom: '1px solid var(--tv-border)',
                          }}
                        >
                          <td className="px-2 font-mono text-[10px]" style={{ color: 'var(--tv-text-muted)' }}>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                handleInspectCampaignRow(camp)
                              }}
                              className="bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                            >
                              #{camp.campaignId}
                            </button>
                          </td>
                          <td className="px-1.5 font-bold">{camp.ticker.replace('HOSE:', '')}</td>
                          <td className="px-1.5">{camp.entryDate}</td>
                          <td className="px-1.5">{camp.exitDate ?? 'ĐANG MỞ'}</td>
                          <td className="px-1.5 font-semibold">
                            {camp.playbook} ·{' '}
                            <span style={{ color: 'var(--tv-text-secondary)' }}>{camp.pitMoneyTier}</span>
                          </td>
                          <td className="px-1.5 text-center">
                            {camp.maxTrancheReached}/3 {camp.scaledOutPartial ? '· TP' : ''}
                          </td>
                          <td className="px-1.5 text-right">{fmtVndPrice(camp.rawAvgEntryVnd)}</td>
                          <td
                            className="px-1.5 text-right font-bold"
                            style={{ color: isWin ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {fmtMillions(camp.netPnlVnd)}
                          </td>
                          <td
                            className="px-1.5 text-right font-semibold"
                            style={{ color: isWin ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {fmtSignedPct(camp.returnPct, 1)}
                            {camp.rMultiple !== null ? ` (${camp.rMultiple.toFixed(1)}R)` : ''}
                          </td>
                          <td
                            className="px-2 truncate max-w-[340px]"
                            style={{ color: 'var(--tv-text-secondary)' }}
                            title={camp.exitRationaleVi ?? camp.entryRationaleVi}
                          >
                            [{camp.exitReasonLabel}] {camp.exitRationaleVi ?? camp.entryRationaleVi}
                          </td>
                          <td className="px-2 text-right whitespace-nowrap">
                            <button
                              type="button"
                              aria-label={`Dojo Replay chiến dịch #${camp.campaignId}`}
                              onClick={(e) => {
                                e.stopPropagation()
                                handleStartDojoReplayForCampaign(camp)
                              }}
                              title="Luyện Tập Mù Chiến Dịch Này (Dojo Replay): Ẩn mã & chuẩn hóa giá 100.00 ngay trước nến BUY_LO_1"
                              className="px-1.5 py-0.5 rounded border text-[9.5px] font-semibold cursor-pointer inline-flex items-center gap-0.5 active:scale-[0.97]"
                              style={{
                                backgroundColor: 'color-mix(in srgb, var(--tv-purple-text) 14%, transparent)',
                                borderColor: 'color-mix(in srgb, var(--tv-purple-text) 38%, var(--tv-border))',
                                color: 'var(--tv-purple-text)',
                              }}
                            >
                              <Swords className="w-2.5 h-2.5 shrink-0" aria-hidden="true" />
                              <span>Dojo Replay</span>
                            </button>
                          </td>
                        </tr>
                      )
                    })}
                    {bottomPadPx > 0 && (
                      <tr aria-hidden="true">
                        <td colSpan={11} style={{ height: bottomPadPx, padding: 0, border: 0 }} />
                      </tr>
                    )}
                  </tbody>
                </table>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}
