import React, { useEffect, useMemo, useRef, useState } from 'react'
import {
  AlertTriangle,
  BarChart3,
  Briefcase,
  Calendar,
  Dice5,
  Download,
  Eye,
  EyeOff,
  Play,
  Plus,
  Scissors,
  ShieldCheck,
  SlidersHorizontal,
  Swords,
  Trash2,
  TrendingUp,
} from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type {
  AblationStudyReport,
  CustomClauseInput,
  MonteCarloResponse,
  MonthlyReturnCellDto,
  ParameterSweepResponseDto,
  PortfolioBacktestResponse,
  PresetsBattleResponseDto,
  QuantileEnvelope5,
  RuleGroupInput,
  SignalCatalogItemDto,
  SixPartInventoryReport,
  StrategyBacktestInput,
  StrategyBacktestResponse,
  StrategyEquityPointDto,
  StrategyPresetSlug,
  TwoWayDerivativesReport,
  WalkForwardResponse,
} from '../../types/market'

type TesterView =
  | 'overview'
  | 'trades'
  | 'mfe'
  | 'ablation'
  | 'six_part'
  | 'derivatives'
  | 'portfolio'
  | 'wfo'
  | 'mc'
  | 'sweep'
  | 'battle'

function MonteCarloFanChart({ envelopes, initialCash }: { envelopes: QuantileEnvelope5[]; initialCash: number }) {
  if (envelopes.length < 2) return null
  const w = 720
  const h = 132
  const padX = 12
  const padY = 10
  let lo = initialCash
  let hi = initialCash
  for (const e of envelopes) {
    lo = Math.min(lo, e.p5)
    hi = Math.max(hi, e.p95)
  }
  const span = Math.max(1e-6, hi - lo)
  const toX = (i: number) => padX + (i / (envelopes.length - 1)) * (w - padX * 2)
  const toY = (v: number) => padY + (1 - (v - lo) / span) * (h - padY * 2)

  const bandPath = (topKey: keyof QuantileEnvelope5, botKey: keyof QuantileEnvelope5) => {
    const fwd = envelopes.map((e, i) => `${i === 0 ? 'M' : 'L'}${toX(i).toFixed(1)},${toY(e[topKey]).toFixed(1)}`).join(' ')
    const rev = envelopes
      .slice()
      .reverse()
      .map((e, ri) => `L${toX(envelopes.length - 1 - ri).toFixed(1)},${toY(e[botKey]).toFixed(1)}`)
      .join(' ')
    return `${fwd} ${rev} Z`
  }
  const p50Path = envelopes.map((e, i) => `${i === 0 ? 'M' : 'L'}${toX(i).toFixed(1)},${toY(e.p50).toFixed(1)}`).join(' ')
  const baseLineY = toY(initialCash)

  return (
    <svg viewBox={`0 0 ${w} ${h}`} className="w-full h-[132px]" preserveAspectRatio="none">
      <path d={bandPath('p95', 'p5')} fill="rgba(41, 98, 255, 0.14)" />
      <path d={bandPath('p75', 'p25')} fill="rgba(8, 153, 129, 0.24)" />
      <line x1={padX} y1={baseLineY} x2={w - padX} y2={baseLineY} stroke="rgba(148, 163, 184, 0.55)" strokeDasharray="4 4" />
      <path d={p50Path} fill="none" stroke="#089981" strokeWidth="2" />
    </svg>
  )
}

const SUMI_V4_PRIMARY_PRESETS: Array<{ key: StrategyPresetSlug; label: string }> = [
  {
    key: 'sumi_v4_pa_vp_vpa',
    label: '★ Sumi v4 Chủ Lực (1D · PA × VP60 × VPA)',
  },
  {
    key: 'qmv_s8',
    label: '★ QMV S8 Chuẩn (1D) — Vượt Nền & Retest Đổi Vai Kháng Cự → Hỗ Trợ (2A-2)',
  },
  {
    key: 'pa_s11_two_way',
    label: '◆ S11 Phái Sinh (VN30F1! T+0) — Đa Khung 2 Chiều',
  },
]

const SUMI_V4_REFERENCE_PRESETS: Array<{ key: StrategyPresetSlug; label: string }> = [
  {
    key: 'qmv_s3',
    label:
      '◇ Tham chiếu Ichimoku — Kumo & Vá Bẫy Gấu Kijun (Đạt 2010–24 PF 2.03 | Trễ sóng Holdout 25–26)',
  },
  {
    key: 'custom',
    label: '✦ Tự thiết kế Quy tắc Phễu 2 Tầng (136 Tín hiệu)',
  },
]

const ARCHIVED_LEGACY_PRESETS: Array<{ key: StrategyPresetSlug; label: string }> = [
  { key: 'qmv_s1', label: 'Lưu trữ S1 QMV — Hỗ Trợ Cứng + Cạn Cung & Nổ Vol (KT01)' },
  {
    key: 'qmv_s2',
    label: '⛔ Lưu trữ đối chứng S2 — Bắt Đáy Phân Kỳ (15y PIT CAGR -2.28% · Ngừng sử dụng thực chiến)',
  },
  { key: 'qmv_s4', label: 'Lưu trữ S4 QMV — Đồng Pha Chu Kỳ Dòng Tiền T+ & Sóng (Proxy)' },
  { key: 'qmv_s5', label: 'Lưu trữ S5 QMV — Vượt Vùng Tắc Nghẽn & Đỉnh 50 Phiên' },
  { key: 'qmv_s6', label: 'Lưu trữ S6 QMV — Hợp Lưu Đa Trụ Cột QMV (Multi-Gate)' },
  { key: 'qmv_s7', label: 'Lưu trữ S7 QMV — Mua Chỉnh Sóng Đẹp Tụt Dải BB(15, 2) Lần 2' },
  { key: 'pa_s9_medio', label: 'Lưu trữ S9 Medio PA — Đón Kết Thúc Sóng Hồi (CHoCH) Tại Keylevel' },
  { key: 'pa_s10_tam_hop', label: 'Lưu trữ S10 Tam Hợp — Medio Keylevel × VPA × Nukida 123BO' },
  { key: 'sma_ema', label: 'Đối chứng cơ sở: SMA/EMA Trend Cross' },
  { key: 'rsi_mean_rev', label: 'Đối chứng cơ sở: RSI Mean Reversion' },
  { key: 'macd', label: 'Đối chứng cơ sở: MACD Momentum' },
  { key: 'bb_squeeze', label: 'Đối chứng cơ sở: Bollinger Squeeze Breakout' },
  { key: 'donchian_atr', label: 'Đối chứng cơ sở: Donchian ATR Breakout' },
  { key: 'rsi_bb', label: 'Đối chứng cơ sở: RSI + BB Confluence' },
]

const QMV_PORTFOLIO_GROUPS: Array<{ value: string; label: string }> = [
  { value: 'QMV:QMV30', label: '★ Rổ QMV30 — 30 Cổ phiếu Trụ cột' },
  { value: 'QMV:QMV60', label: '★ Rổ QMV60 — 60 Cổ phiếu Trọng điểm' },
  { value: 'QMV:CORE10', label: '★ Danh mục Yumeko Core 10' },
  { value: 'QMV:DT1', label: 'Dòng tiền Loại 1 (DT1 · Tạo lập / Large-cap)' },
  { value: 'QMV:DT2', label: 'Dòng tiền Loại 2 (DT2 · Mid-cap)' },
  { value: 'QMV:DT3', label: 'Dòng tiền Loại 3 (DT3 · Small-cap / Đầu cơ)' },
  { value: 'QMV:GROUP:GROUP_1', label: 'Nhóm ngành 1: Tài chính & Đòn bẩy' },
  { value: 'QMV:GROUP:GROUP_2', label: 'Nhóm ngành 2: Chu kỳ & Tăng trưởng' },
  { value: 'QMV:GROUP:GROUP_3', label: 'Nhóm ngành 3: Phòng thủ & Tiện ích' },
  { value: 'QMV:SECTOR:BANKING', label: 'Ngành: Ngân hàng' },
  { value: 'QMV:SECTOR:BROKERAGE', label: 'Ngành: Chứng khoán' },
  { value: 'QMV:SECTOR:REAL_ESTATE', label: 'Ngành: BĐS Dân cư' },
  { value: 'QMV:SECTOR:CONSTRUCTION_STEEL', label: 'Ngành: XD & VLXD / Thép' },
  { value: 'QMV:SECTOR:RETAIL', label: 'Ngành: Bán lẻ' },
  { value: 'QMV:SECTOR:TECH_TELECOM', label: 'Ngành: Công nghệ & Viễn thông' },
  { value: 'QMV:SECTOR:INDUSTRIAL_LOGISTICS', label: 'Ngành: KCN & Cảng / Logistics' },
  { value: 'QMV:SECTOR:OIL_GAS_CHEM', label: 'Ngành: Dầu khí & Hóa chất' },
  { value: 'QMV:SECTOR:CONSUMER_FNB', label: 'Ngành: Thực phẩm & Thủy sản (F&B)' },
  { value: 'QMV:SECTOR:UTILITIES_DEFENSIVE', label: 'Ngành: Điện / Nước / Bảo hiểm / Dược' },
]

function EquityAndDrawdownChart({
  points,
  referencePoints,
}: {
  points: StrategyEquityPointDto[]
  referencePoints?: StrategyEquityPointDto[]
}) {
  if (points.length < 2) {
    return (
      <div className="flex items-center justify-center h-full text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
        Nhấn "Backtest" để kiểm định nhân quả (HOSE ±7%, lô 100, T+2/T+3, phí 0.15% + thuế bán 0.10%) trên dữ liệu lịch sử sàn VN
      </div>
    )
  }

  const w = 720
  const eqH = 92
  const ddH = 42
  const padX = 8

  const hasRef = Boolean(referencePoints && referencePoints.length >= 2)
  const eqs = hasRef
    ? [...points.map((p) => p.equity), ...referencePoints!.map((p) => p.equity)]
    : points.map((p) => p.equity)
  const minEq = Math.min(...eqs)
  const maxEq = Math.max(...eqs)
  const eqSpan = Math.max(1e-6, maxEq - minEq)
  const minDd = Math.min(...points.map((p) => p.underwaterPct), -1)

  const toX = (i: number, len = points.length) => padX + (i / Math.max(1, len - 1)) * (w - padX * 2)
  const toEqY = (v: number) => 6 + (1 - (v - minEq) / eqSpan) * (eqH - 12)
  const toDdY = (pct: number) => eqH + 8 + (Math.min(0, pct) / minDd) * (ddH - 6)

  const eqLine = points.map((p, i) => `${i === 0 ? 'M' : 'L'}${toX(i).toFixed(1)},${toEqY(p.equity).toFixed(1)}`).join(' ')
  const eqArea = `${eqLine} L${toX(points.length - 1).toFixed(1)},${eqH} L${toX(0).toFixed(1)},${eqH} Z`
  const refLine = hasRef
    ? referencePoints!
        .map((p, i) => `${i === 0 ? 'M' : 'L'}${toX(i, referencePoints!.length).toFixed(1)},${toEqY(p.equity).toFixed(1)}`)
        .join(' ')
    : null

  const ddLine = points.map((p, i) => `${i === 0 ? 'M' : 'L'}${toX(i).toFixed(1)},${toDdY(p.underwaterPct).toFixed(1)}`).join(' ')
  const ddArea = `M${toX(0).toFixed(1)},${eqH + 8} ${ddLine.slice(1)} L${toX(points.length - 1).toFixed(1)},${eqH + 8} Z`

  const profitable = points[points.length - 1].equity >= points[0].equity
  const strokeColor = profitable ? '#089981' : '#F23645'

  return (
    <svg viewBox={`0 0 ${w} ${eqH + ddH + 12}`} className="w-full h-full max-h-[146px]" preserveAspectRatio="none">
      <defs>
        <linearGradient id="sumiEqGrad" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={strokeColor} stopOpacity="0.28" />
          <stop offset="100%" stopColor={strokeColor} stopOpacity="0.02" />
        </linearGradient>
      </defs>
      <path d={eqArea} fill="url(#sumiEqGrad)" />
      {refLine && (
        <path
          d={refLine}
          fill="none"
          stroke="#F59E0B"
          strokeWidth="1.35"
          strokeDasharray="4 3"
          opacity="0.9"
        />
      )}
      <path d={eqLine} fill="none" stroke={strokeColor} strokeWidth="1.8" />
      <line x1={padX} y1={eqH + 8} x2={w - padX} y2={eqH + 8} stroke="var(--tv-border)" strokeWidth="1" />
      <path d={ddArea} fill="rgba(242, 54, 69, 0.28)" />
      <path d={ddLine} fill="none" stroke="#F23645" strokeWidth="1.2" />
    </svg>
  )
}

function MonthlyReturnsHeatmap({ cells }: { cells: MonthlyReturnCellDto[] }) {
  if (!cells || cells.length === 0) return null
  const years = Array.from(new Set(cells.map((c) => c.year))).sort((a, b) => b - a)
  const cellMap = new Map<string, MonthlyReturnCellDto>()
  for (const c of cells) {
    cellMap.set(`${c.year}-${c.month}`, c)
  }
  const bgFor = (ret: number) => {
    if (ret > 0.01) {
      const alpha = Math.min(0.65, 0.14 + Math.abs(ret) * 0.03)
      return `rgba(8, 153, 129, ${alpha.toFixed(2)})`
    }
    if (ret < -0.01) {
      const alpha = Math.min(0.65, 0.14 + Math.abs(ret) * 0.03)
      return `rgba(242, 54, 69, ${alpha.toFixed(2)})`
    }
    return 'var(--tv-bg-panel)'
  }

  return (
    <div
      className="rounded p-2 space-y-1.5"
      style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
    >
      <div className="flex items-center justify-between text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
        <span className="font-semibold">Ma trận Hiệu suất Theo Tháng × Năm (Monthly Heatmap %)</span>
        <span>{years.length} năm</span>
      </div>
      <div className="overflow-x-auto">
        <table className="w-full text-[10px] tabular-nums border-collapse">
          <thead>
            <tr style={{ color: 'var(--tv-text-secondary)' }}>
              <th className="text-left px-1 py-0.5 font-semibold">Năm</th>
              {Array.from({ length: 12 }, (_, i) => (
                <th key={i + 1} className="text-center px-1 py-0.5 font-semibold">
                  T{i + 1}
                </th>
              ))}
              <th className="text-right px-1.5 py-0.5 font-semibold">Cả năm</th>
            </tr>
          </thead>
          <tbody>
            {years.map((yr) => {
              let compounded = 1.0
              for (let m = 1; m <= 12; m++) {
                const c = cellMap.get(`${yr}-${m}`)
                if (c) compounded *= 1 + c.returnPct / 100
              }
              const yrPct = (compounded - 1) * 100
              return (
                <tr key={yr}>
                  <td className="font-semibold px-1 py-0.5">{yr}</td>
                  {Array.from({ length: 12 }, (_, idx) => {
                    const m = idx + 1
                    const c = cellMap.get(`${yr}-${m}`)
                    if (!c) {
                      return (
                        <td key={m} className="text-center px-0.5 py-0.5" style={{ color: 'var(--tv-text-muted)' }}>
                          ·
                        </td>
                      )
                    }
                    return (
                      <td key={m} className="p-0.5">
                        <div
                          className="rounded px-1 py-0.5 text-center font-medium"
                          style={{
                            backgroundColor: bgFor(c.returnPct),
                            color: 'var(--tv-text-primary)',
                          }}
                          title={`Tháng ${m}/${yr}: ${c.returnPct >= 0 ? '+' : ''}${c.returnPct.toFixed(2)}% (${c.tradesCount} lệnh đóng)`}
                        >
                          {c.returnPct >= 0 ? '+' : ''}
                          {c.returnPct.toFixed(1)}
                        </div>
                      </td>
                    )
                  })}
                  <td
                    className="text-right px-1.5 py-0.5 font-bold"
                    style={{ color: yrPct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                  >
                    {yrPct >= 0 ? '+' : ''}
                    {yrPct.toFixed(1)}%
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </div>
  )
}

export const StrategyTesterTab: React.FC = () => {
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const watchlists = useWorkspaceStore((s) => s.watchlists)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const replay = useWorkspaceStore((s) => s.replay)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const backtestOverlay = useWorkspaceStore((s) => s.backtestOverlay)
  const agentBacktestSync = useWorkspaceStore((s) => s.agentBacktestSync)
  const scrollActiveChartToTimestamp = useWorkspaceStore((s) => s.scrollActiveChartToTimestamp)
  const setBacktestOverlay = useWorkspaceStore((s) => s.setBacktestOverlay)
  const toggleBacktestOverlayVisible = useWorkspaceStore((s) => s.toggleBacktestOverlayVisible)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const activePane = panes.find((p) => p.slotId === activeSlotId) ?? panes[0]

  const [preset, setPreset] = useState<StrategyPresetSlug>(
    () => agentBacktestSync?.preset ?? 'sumi_v4_pa_vp_vpa',
  )
  const [direction, setDirection] = useState<'long' | 'short' | 'both'>('long')
  const [signalCatalog, setSignalCatalog] = useState<SignalCatalogItemDto[]>([])

  // QMV Strategy Playbook Parameters (`S1..S6` + QMV Risk Rules)
  const [qmvSupportWindow, setQmvSupportWindow] = useState('20')
  const [qmvRvolConfirm, setQmvRvolConfirm] = useState('1.3')
  const [qmvTrailMode, setQmvTrailMode] = useState('0')
  const [qmvDivOsc, setQmvDivOsc] = useState('3')
  const [qmvConfirmMode, setQmvConfirmMode] = useState('0')
  const [qmvIchiVariant, setQmvIchiVariant] = useState('0')
  const [qmvFlowHorizonPair, setQmvFlowHorizonPair] = useState('0')
  const [qmvFlowLowZone, setQmvFlowLowZone] = useState('35')
  const [qmvFlowHighZone, setQmvFlowHighZone] = useState('75')
  const [qmvMinPillars, setQmvMinPillars] = useState('3')
  const [qmvUseVnindexGate, setQmvUseVnindexGate] = useState(true)
  const [useSupportStop, setUseSupportStop] = useState(true)
  const [qmvWaveTrailing23, setQmvWaveTrailing23] = useState(true)

  // Custom QMV Signal Rule Builder state — Wave 5 Full 2-tier AND/OR 4-Leg Engine
  const [customRuleName, setCustomRuleName] = useState('QMV Vượt Mây V7 + Dòng Tiền T+')
  const [activeRuleLeg, setActiveRuleLeg] = useState<'long_entry' | 'long_exit' | 'short_entry' | 'short_exit'>('long_entry')
  const [ruleLegs, setRuleLegs] = useState<
    Record<'long_entry' | 'long_exit' | 'short_entry' | 'short_exit', { interOp: 'and' | 'or'; groups: RuleGroupInput[] }>
  >({
    long_entry: {
      interOp: 'and',
      groups: [
        {
          combinator: 'and',
          clauses: [
            { catalogId: 'qmv.ichimoku_v7_bullish', boolExpected: true },
            { catalogId: 'qmv.flow_turn_up_t_plus', boolExpected: true },
          ],
        },
      ],
    },
    long_exit: {
      interOp: 'or',
      groups: [
        {
          combinator: 'or',
          clauses: [{ catalogId: 'qmv.flow_turn_down_70_80', boolExpected: true }],
        },
      ],
    },
    short_entry: { interOp: 'and', groups: [] },
    short_exit: { interOp: 'or', groups: [] },
  })
  const [minHealthScore, setMinHealthScore] = useState('')

  // Wave 5 — Strategy Tester 2.0 Risk & Bar Magnifier Controls
  const [maxPyramiding, setMaxPyramiding] = useState('1')
  const [scaleOutEnabled, setScaleOutEnabled] = useState(false)
  const [tp1Pct, setTp1Pct] = useState('10')
  const [scaleOutPct, setScaleOutPct] = useState('50')
  const [trailingStopMode, setTrailingStopMode] = useState<'none' | 'atr' | 'ma20' | 'kijun18'>('none')
  const [useBarMagnifier, setUseBarMagnifier] = useState(false)
  // Milestone M4 Unified Risk Discipline & Simulators
  const [enforceMinRrGate, setEnforceMinRrGate] = useState(true)
  const [setupTimeStopEnabled, setSetupTimeStopEnabled] = useState(true)
  const [cutHalfRescueEnabled, setCutHalfRescueEnabled] = useState(true)
  const [medioKeylevelTrail, setMedioKeylevelTrail] = useState(true)
  const [autoBreakeven1R, setAutoBreakeven1R] = useState(false)
  const [sixPartShares, setSixPartShares] = useState('6000')
  const [sixPartCore, setSixPartCore] = useState<'4' | '5'>('4')
  const [s11Pair, setS11Pair] = useState<'15m_1H' | '5m_15m' | '1H_1D' | '1D_1W'>('15m_1H')
  const [showConfigPopover, setShowConfigPopover] = useState(false)
  const configPopoverRef = useRef<HTMLDivElement | null>(null)
  const configBtnRef = useRef<HTMLButtonElement | null>(null)
  const [ablationResult, setAblationResult] = useState<AblationStudyReport | null>(null)
  const [sixPartResult, setSixPartResult] = useState<SixPartInventoryReport | null>(null)
  const [derivResult, setDerivResult] = useState<TwoWayDerivativesReport | null>(null)

  // Portfolio Multi-Symbol Backtest state (supports QMV Groups & Watchlists)
  const [portfolioTarget, setPortfolioTarget] = useState<string>('QMV:QMV30')
  const [portfolioWeighting, setPortfolioWeighting] = useState<'equal' | 'inverse_vol' | 'active_leaders'>('active_leaders')
  const [portfolioResult, setPortfolioResult] = useState<PortfolioBacktestResponse | null>(null)
  const [vn30f1M15BarCount, setVn30f1M15BarCount] = useState<number | null>(null)

  useEffect(() => {
    if (preset !== 'pa_s11_two_way') return
    let cancelled = false
    void api
      .getBars({ ticker: 'HNX:VN30F1!', interval: '15m', mode: 'init', limit: 520 })
      .then((res) => {
        if (!cancelled) {
          setVn30f1M15BarCount(Array.isArray(res?.bars) ? res.bars.length : 0)
        }
      })
      .catch(() => {
        if (!cancelled) {
          setVn30f1M15BarCount(api.isTauriRuntime() ? 0 : null)
        }
      })
    return () => {
      cancelled = true
    }
  }, [preset])

  useEffect(() => {
    void api.getSignalCatalog().then(setSignalCatalog).catch(() => {})
  }, [])

  useEffect(() => {
    if (!agentBacktestSync) return
    setPreset(agentBacktestSync.preset)
    setBtResult(agentBacktestSync.result)
    setBtResultPreset(agentBacktestSync.preset)
    setView('overview')
  }, [agentBacktestSync])

  useEffect(() => {
    if (!showConfigPopover) return
    const onPointerDown = (e: PointerEvent) => {
      const t = e.target as Node
      if (
        configPopoverRef.current &&
        !configPopoverRef.current.contains(t) &&
        configBtnRef.current &&
        !configBtnRef.current.contains(t)
      ) {
        setShowConfigPopover(false)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setShowConfigPopover(false)
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [showConfigPopover])

  const qmvCatalogSignals = useMemo(
    () => signalCatalog.filter((s) => s.isQmvCore !== false),
    [signalCatalog],
  )

  const isFloatSignal = (catalogId: string): boolean => {
    const found = signalCatalog.find((c) => c.id === catalogId)
    return found ? found.outputType.toLowerCase() === 'float' : catalogId.includes('relative_volume')
  }

  // Baseline strategy parameters
  const [fastSma, setFastSma] = useState('20')
  const [slowEma, setSlowEma] = useState('50')
  const [rsiPeriod, setRsiPeriod] = useState('14')
  const [rsiOversold, setRsiOversold] = useState('30')
  const [rsiOverbought, setRsiOverbought] = useState('70')
  const [macdFast, setMacdFast] = useState('12')
  const [macdSlow, setMacdSlow] = useState('26')
  const [macdSignal, setMacdSignal] = useState('9')
  const [macdTrendEma, setMacdTrendEma] = useState('200')
  const [bbPeriod, setBbPeriod] = useState('20')
  const [bbStdMult, setBbStdMult] = useState('2.0')
  const [maxSqueezeBwPct, setMaxSqueezeBwPct] = useState('10')
  const [donchianEntry, setDonchianEntry] = useState('20')
  const [donchianExit, setDonchianExit] = useState('10')

  const [fromDate, setFromDate] = useState('')
  const [toDate, setToDate] = useState('')

  const [stopLossPct, setStopLossPct] = useState('6.0')
  const [takeProfitPct, setTakeProfitPct] = useState('')
  const [initialCash, setInitialCash] = useState('500000000')
  const [minHold, setMinHold] = useState('2')

  const [view, setView] = useState<TesterView>('overview')
  const [running, setRunning] = useState<
    'bt' | 'wfo' | 'mc' | 'pf' | 'sweep' | 'battle' | 'export' | 'ablation' | 'six_part' | 'deriv' | null
  >(null)
  const [btResult, setBtResult] = useState<StrategyBacktestResponse | null>(() => agentBacktestSync?.result ?? null)
  const [btResultPreset, setBtResultPreset] = useState<StrategyPresetSlug | null>(
    () => agentBacktestSync?.preset ?? null,
  )
  const [wfoResult, setWfoResult] = useState<WalkForwardResponse | null>(null)
  const [mcResult, setMcResult] = useState<MonteCarloResponse | null>(null)
  const [sweepResult, setSweepResult] = useState<ParameterSweepResponseDto | null>(null)
  const [battleResult, setBattleResult] = useState<PresetsBattleResponseDto | null>(null)
  const [rankMetric, setRankMetric] = useState<'sharpe' | 'return' | 'calmar' | 'profit_factor'>('sharpe')
  const [wfoFolds, setWfoFolds] = useState('5')
  const [wfoIsRatio, setWfoIsRatio] = useState('70')
  const [wfoAnchored, setWfoAnchored] = useState(false)
  const [ablationMode, setAblationMode] = useState<'stack' | 'leave_one_out'>('stack')
  // Mũi A Opt-In Experimental Dials (strictly default false until owner approval)
  const [enforceMax2ZoneTouches, setEnforceMax2ZoneTouches] = useState(false)
  const [skipAfter3BarDirectionalRun, setSkipAfter3BarDirectionalRun] = useState(false)
  const [s11RelaxHtfBiasOnSweep, setS11RelaxHtfBiasOnSweep] = useState(false)

  const upperTicker = activePane.ticker.toUpperCase()
  const isVn30f = upperTicker.includes('VN30F') || upperTicker.includes('VN301!')
  const isVnStock =
    !isVn30f &&
    (upperTicker.startsWith('HOSE:') || upperTicker.startsWith('HNX:') || upperTicker.startsWith('UPCOM:'))
  const isVn = isVnStock || isVn30f
  const isSumiV4Primary = preset === 'sumi_v4_pa_vp_vpa'
  const isQmvPreset = isSumiV4Primary || preset.startsWith('qmv_') || preset.startsWith('pa_')

  useEffect(() => {
    if (isVn30f) {
      setDirection('both')
      setMinHold('0')
      setInitialCash('500000000')
    } else if (isVnStock) {
      setDirection('long')
      setMinHold('2')
      setInitialCash('500000000')
    } else {
      setDirection('both')
      setMinHold('0')
      setInitialCash('100000')
    }
  }, [isVn30f, isVnStock, activePane.ticker])

  const parseDateStartMs = (val: string): number | null => {
    if (!val) return null
    const ms = Date.parse(`${val}T00:00:00Z`)
    return Number.isFinite(ms) ? ms : null
  }
  const parseDateEndMs = (val: string): number | null => {
    if (!val) return null
    const ms = Date.parse(`${val}T23:59:59.999Z`)
    return Number.isFinite(ms) ? ms : null
  }

  const handleUseReplayRange = () => {
    if (!replay?.active || !replay.cutoffTimestampMs) return
    const endDate = new Date(replay.cutoffTimestampMs)
    const startDate = new Date(replay.cutoffTimestampMs - 365 * 86_400_000)
    setFromDate(startDate.toISOString().slice(0, 10))
    setToDate(endDate.toISOString().slice(0, 10))
    pushToast(
      'info',
      `Đã lấy khoảng thời gian Backtest theo mốc Replay đến ${endDate.toLocaleDateString('vi-VN', {
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
        timeZone: 'Asia/Ho_Chi_Minh',
      })}`,
    )
  }

  const buildInput = (): StrategyBacktestInput => {
    const parsedMinHealth =
      minHealthScore.trim() !== '' && Number.isFinite(Number(minHealthScore))
        ? Number(minHealthScore)
        : null
    const supWin = Number(qmvSupportWindow) || 20
    return {
      ticker: activePane.ticker,
      interval: activePane.interval,
      preset,
      direction,
      initialCash: Number(initialCash) || (isVn ? 500_000_000 : 100_000),
      commissionBps: isVn30f ? 2 : isVnStock ? 15 : 5,
      taxSellBps: isVnStock ? 10 : 0,
      slippageBps: isVn30f ? 1 : 5,
      lotStep: isVn30f ? 1 : isVnStock ? 100 : 0,
      positionSizePct: 95,
      stopLossPct: Number(stopLossPct) > 0 ? Number(stopLossPct) : null,
      takeProfitPct: Number(takeProfitPct) > 0 ? Number(takeProfitPct) : null,
      minHoldingBars: Number(minHold) || 0,
      fastSma: Number(fastSma) || 20,
      slowEma: Number(slowEma) || 50,
      rsiPeriod: Number(rsiPeriod) || 14,
      rsiOversold: Number(rsiOversold) || 30,
      rsiOverbought: Number(rsiOverbought) || 70,
      rsiConfluenceBuy: Number(rsiOversold) || 35,
      rsiConfluenceSell: Number(rsiOverbought) || 65,
      macdFast: Number(macdFast) || 12,
      macdSlow: Number(macdSlow) || 26,
      macdSignal: Number(macdSignal) || 9,
      macdTrendEma: Number(macdTrendEma) || 200,
      bbPeriod: Number(bbPeriod) || 20,
      bbStdMult: Number(bbStdMult) || 2.0,
      maxSqueezeBwPct: Number(maxSqueezeBwPct) || 10,
      donchianEntry: Number(donchianEntry) || 20,
      donchianExit: Number(donchianExit) || 10,
      inSampleSplitPct: 0.7,
      maxBars: 2500,
      fromTimestampMs: parseDateStartMs(fromDate),
      toTimestampMs: parseDateEndMs(toDate),
      maxLeverage: isVn30f ? 5.88 : 1.0,
      qmvSupportWindow: supWin,
      qmvRvolConfirm: Number(qmvRvolConfirm) || 1.3,
      qmvTrailMode: Number(qmvTrailMode) || 0,
      qmvDivOsc: Number(qmvDivOsc) || 3,
      qmvConfirmMode: Number(qmvConfirmMode) || 0,
      qmvIchiVariant: Number(qmvIchiVariant) || 0,
      qmvFlowHorizonPair: Number(qmvFlowHorizonPair) || 0,
      qmvFlowLowZone: Number(qmvFlowLowZone) || 35,
      qmvFlowHighZone: Number(qmvFlowHighZone) || 75,
      qmvMinPillars: Number(qmvMinPillars) || 3,
      qmvUseVnindexGate: isQmvPreset ? qmvUseVnindexGate : false,
      supportStopLookback: !isSumiV4Primary && isQmvPreset && useSupportStop ? supWin : null,
      qmvWaveTrailing23: isQmvPreset ? qmvWaveTrailing23 : false,
      maxPyramiding: isSumiV4Primary ? 1 : Math.max(1, Math.min(5, Number(maxPyramiding) || 1)),
      scaleOutPct: scaleOutEnabled ? Math.max(10, Math.min(90, Number(scaleOutPct) || 50)) : null,
      tp1Pct: scaleOutEnabled ? Math.max(0.5, Number(tp1Pct) || 10) : null,
      trailingStopAtrMult: trailingStopMode === 'atr' ? 2.0 : null,
      trailingMaPeriod: trailingStopMode === 'ma20' ? 20 : null,
      trailingKijunPeriod: trailingStopMode === 'kijun18' ? 18 : null,
      useBarMagnifier,
      minPretradeRr: !isSumiV4Primary && isQmvPreset && enforceMinRrGate ? 1.0 : null,
      setupTimeStopBars: isQmvPreset && setupTimeStopEnabled ? (isSumiV4Primary ? 5 : 4) : null,
      cutHalfRescueOnSupportBreak: !isSumiV4Primary && isQmvPreset && cutHalfRescueEnabled,
      medioKeylevelTrailing: !isSumiV4Primary && isQmvPreset && medioKeylevelTrail,
      autoBreakevenAt1r: autoBreakeven1R || isVn30f,
      enforceMax2ZoneTouches,
      skipAfter3barDirectionalRun: skipAfter3BarDirectionalRun,
      s11RelaxHtfBiasOnSweep,
      customRules:
        preset === 'custom'
          ? {
              name: customRuleName.trim() || 'Chiến lược QMV tự thiết kế (123 tín hiệu)',
              entryCombinator: ruleLegs.long_entry.groups[0]?.combinator ?? 'and',
              entryClauses: ruleLegs.long_entry.groups[0]?.clauses ?? [],
              longEntryInterOp: ruleLegs.long_entry.interOp,
              longEntryGroups: ruleLegs.long_entry.groups,
              longExitInterOp: ruleLegs.long_exit.interOp,
              longExitGroups: ruleLegs.long_exit.groups,
              shortEntryInterOp: ruleLegs.short_entry.interOp,
              shortEntryGroups: direction === 'long' ? [] : ruleLegs.short_entry.groups,
              shortExitInterOp: ruleLegs.short_exit.interOp,
              shortExitGroups: direction === 'long' ? [] : ruleLegs.short_exit.groups,
              minHealthScore: parsedMinHealth,
            }
          : null,
    }
  }

  const handleRunBacktest = async () => {
    setRunning('bt')
    try {
      const input = buildInput()
      const res = await api.runStrategyBacktest(input)
      setBtResult(res)
      setBtResultPreset(input.preset)
      setBacktestOverlay({
        ticker: res.ticker,
        interval: res.interval,
        presetLabel: res.presetLabel,
        trades: res.trades,
        visible: true,
      })
      setView('overview')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunPortfolio = async () => {
    const isQmvGroup = portfolioTarget.startsWith('QMV:')
    const qmvGroup = isQmvGroup ? portfolioTarget.slice(4) : null
    const wl = !isQmvGroup ? watchlists.find((w) => w.id === portfolioTarget) : undefined
    const tickers = isQmvGroup ? [] : (wl?.tickers ?? [activePane.ticker])
    if (!isQmvGroup && tickers.length === 0) {
      pushToast('error', 'Danh mục chưa có mã nào để chạy Portfolio Backtest')
      return
    }
    setRunning('pf')
    try {
      const res = await api.runStrategyPortfolio({
        backtest: buildInput(),
        tickers,
        qmvGroup,
        weighting: portfolioWeighting,
      })
      setPortfolioResult(res)
      setView('portfolio')
      pushToast(
        'success',
        `Hoàn tất Backtest nhóm (${res.constituentCount} mã): ${res.tearsheet.total_return_pct >= 0 ? '+' : ''}${res.tearsheet.total_return_pct.toFixed(2)}%`,
      )
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunWfo = async () => {
    setRunning('wfo')
    try {
      const folds = Math.max(2, Math.min(8, Number(wfoFolds) || 5))
      const isRatio = Math.max(50, Math.min(85, Number(wfoIsRatio) || 70)) / 100
      const res = await api.runStrategyWfo(buildInput(), folds, isRatio, wfoAnchored)
      setWfoResult(res)
      setView('wfo')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunMc = async () => {
    setRunning('mc')
    try {
      const res = await api.runStrategyMonteCarlo(buildInput(), 2000, 50)
      setMcResult(res)
      setView('mc')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunSweep = async () => {
    setRunning('sweep')
    try {
      const res = await api.runStrategyParameterSweep(buildInput(), rankMetric)
      setSweepResult(res)
      setView('sweep')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunBattle = async () => {
    setRunning('battle')
    try {
      const res = await api.runStrategyPresetsBattle(buildInput(), rankMetric)
      setBattleResult(res)
      setView('battle')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunAblation = async () => {
    setRunning('ablation')
    try {
      const res = await api.runStrategyAblation(buildInput())
      setAblationResult(res)
      setView('ablation')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunSixPart = async () => {
    setRunning('six_part')
    try {
      const res = await api.runSixPartInventory({
        ticker: activePane.ticker,
        interval: activePane.interval,
        initialShares: Math.max(600, Number(sixPartShares) || 6000),
        corePartsOf6: Number(sixPartCore) || 4,
        fromTimestampMs: parseDateStartMs(fromDate),
        toTimestampMs: parseDateEndMs(toDate),
      })
      setSixPartResult(res)
      setView('six_part')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleRunDerivatives = async () => {
    setRunning('deriv')
    const targetTk = isVnStock ? 'HNX:VN30F1!' : activePane.ticker
    const pairMap: Record<typeof s11Pair, { ltf: string; htf: string }> = {
      '15m_1H': { ltf: '15m', htf: '1H' },
      '5m_15m': { ltf: '5m', htf: '15m' },
      '1H_1D': { ltf: '1h', htf: '1D' },
      '1D_1W': { ltf: '1D', htf: '1W' },
    }
    const chosen = pairMap[s11Pair]
    // Auto-fallback to causal `1D + 1W` when offline and `VN30F1!` lacks intraday cache (`BUG-V32-019`)
    const useOfflineDailyFallback =
      Boolean(dataStatus?.offlineMode) &&
      targetTk.toUpperCase().includes('VN30F') &&
      (s11Pair === '15m_1H' || s11Pair === '5m_15m')
    const effectiveLtf = useOfflineDailyFallback ? '1D' : chosen.ltf
    const effectiveHtf = useOfflineDailyFallback ? '1W' : chosen.htf
    if (useOfflineDailyFallback) {
      setS11Pair('1D_1W')
    }
    try {
      const res = await api.runTwoWayDerivatives({
        ticker: targetTk,
        ltfInterval: effectiveLtf as '15m' | '5m' | '1h' | '1D',
        htfInterval: effectiveHtf as '1H' | '15m' | '1D' | '1W',
        initialNav: Number(initialCash) || 500_000_000,
        s11RelaxHtfBiasOnSweep,
        fromTimestampMs: parseDateStartMs(fromDate),
        toTimestampMs: parseDateEndMs(toDate),
      })
      setDerivResult(res)
      setView('derivatives')
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const handleExportHtml = async () => {
    setRunning('export')
    try {
      const res = await api.exportBacktestReportHtml(buildInput())
      const blob = new Blob([res.html], { type: 'text/html;charset=utf-8' })
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      a.download = res.filePath.split(/[\\/]/).pop() || 'sumi_backtest_report.html'
      a.click()
      window.setTimeout(() => URL.revokeObjectURL(url), 5_000)
      pushToast('success', `Đã xuất báo cáo HTML/PDF tại: ${res.filePath}`)
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setRunning(null)
    }
  }

  const ts = btResult?.tearsheet

  return (
    <div className="relative flex flex-col h-full min-h-0 overflow-hidden">
      {/* Row 1 (34px): Compact Strategy Selector + Run Backtest + Config & Playbook Popover + KPI Strip + HTML Export */}
      <div
        className="h-[34px] flex items-center gap-1 px-2 shrink-0 flex-nowrap overflow-x-auto no-scrollbar"
        style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-elevated)' }}
      >
        <select
          aria-label="Playbook Chiến lược Sumi v4 & QMV"
          value={preset}
          onChange={(e) => {
            const next = e.target.value as StrategyPresetSlug
            setPreset(next)
            if (next === 'sumi_v4_pa_vp_vpa') {
              setStopLossPct('6.0')
              setTakeProfitPct('')
            }
          }}
          className={`h-[24px] px-1.5 rounded text-[11px] font-semibold shrink-0 ${
            btResult
              ? 'max-w-[215px] xl:max-w-[260px] 2xl:max-w-[295px]'
              : 'max-w-[265px] xl:max-w-[320px] 2xl:max-w-[360px]'
          }`}
          style={{
            backgroundColor: 'var(--tv-bg-input)',
            color: 'var(--tv-text-primary)',
            border: '1px solid var(--tv-border)',
          }}
        >
          <optgroup label="Trụ cột Chủ lực Sumi v4 (Đã kiểm chứng 7/7 Cổng 2010–2026)">
            {SUMI_V4_PRIMARY_PRESETS.map((p) => (
              <option key={p.key} value={p.key}>
                {p.label}
              </option>
            ))}
          </optgroup>
          <optgroup label="Tham chiếu Chuyên biệt & Tự thiết kế">
            {SUMI_V4_REFERENCE_PRESETS.map((p) => (
              <option key={p.key} value={p.key}>
                {p.label}
              </option>
            ))}
          </optgroup>
          <optgroup label="Lưu trữ / Đối chứng Lịch sử (Không khuyến nghị giao dịch chính)">
            {ARCHIVED_LEGACY_PRESETS.map((p) => (
              <option key={p.key} value={p.key}>
                {p.label}
              </option>
            ))}
          </optgroup>
        </select>

        {!isVnStock && (
          <select
            aria-label="Chiều chiến lược"
            value={direction}
            onChange={(e) => setDirection(e.target.value as 'long' | 'short' | 'both')}
            className="h-[24px] px-1 rounded text-[11px] shrink-0"
            style={{
              backgroundColor: 'var(--tv-bg-input)',
              color: 'var(--tv-text-primary)',
              border: '1px solid var(--tv-border)',
            }}
          >
            <option value="long">Long Only</option>
            <option value="both">Long & Short</option>
            <option value="short">Short Only</option>
          </select>
        )}

        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleRunBacktest()}
          className="h-[24px] flex items-center gap-1 px-2 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
        >
          <Play className="w-3 h-3 shrink-0" />
          <span>{running === 'bt' ? 'Đang chạy...' : 'Backtest'}</span>
        </button>

        <button
          ref={configBtnRef}
          type="button"
          aria-expanded={showConfigPopover}
          onClick={() => setShowConfigPopover((v) => !v)}
          className="h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: showConfigPopover ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
            borderColor: showConfigPopover ? 'var(--tv-accent)' : 'var(--tv-border)',
            color: showConfigPopover ? 'var(--tv-accent)' : 'var(--tv-text-primary)',
          }}
          title="Mở bảng Cấu hình Tham số, Kỷ luật QMV, Pyramiding, Ngày kiểm định & Playbook WFO tối ưu"
        >
          <SlidersHorizontal className="w-3 h-3 shrink-0" />
          <span>
            Cấu hình<span className="hidden 2xl:inline"> &amp; Playbook</span>
          </span>
        </button>

        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleRunPortfolio()}
          className="h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-medium border cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
          title="Chạy Backtest phân nhóm trên Rổ QMV30 / QMV60 / DT1-3 / Ngành"
        >
          <Briefcase className="w-3 h-3 shrink-0" />
          <span>
            {running === 'pf' ? (
              'Nhóm...'
            ) : (
              <>
                <span className="2xl:hidden">Nhóm QMV</span>
                <span className="hidden 2xl:inline">Phân nhóm QMV</span>
              </>
            )}
          </span>
        </button>
        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleRunWfo()}
          className="h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-medium border cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
          title="Walk-Forward 5-Fold Out-of-Sample chống Overfitting"
        >
          <BarChart3 className="w-3 h-3 shrink-0" />
          <span>
            {running === 'wfo' ? (
              'WFO...'
            ) : (
              <>
                <span className="2xl:hidden">WFO</span>
                <span className="hidden 2xl:inline">WFO 5-Fold</span>
              </>
            )}
          </span>
        </button>
        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleRunMc()}
          className="h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-medium border cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
          title="Monte Carlo 2,000 kịch bản đánh giá VaR95 / CVaR95"
        >
          <Dice5 className="w-3 h-3 shrink-0" />
          <span>
            {running === 'mc' ? (
              'MC...'
            ) : (
              <>
                <span className="2xl:hidden">MC</span>
                <span className="hidden 2xl:inline">Monte Carlo</span>
              </>
            )}
          </span>
        </button>
        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleRunSweep()}
          className="h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-medium border cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
          title="Quét lưới tham số tối ưu cho chiến lược đang chọn"
        >
          <SlidersHorizontal className="w-3 h-3 shrink-0" />
          <span>{running === 'sweep' ? 'Quét...' : 'Tối ưu'}</span>
        </button>
        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleRunBattle()}
          className="h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-medium border cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
          title="Đấu trường xếp hạng toàn bộ chiến lược QMV & Tham chiếu"
        >
          <Swords className="w-3 h-3 shrink-0" />
          <span>
            {running === 'battle' ? (
              'Đấu...'
            ) : (
              <>
                <span className="2xl:hidden">Đấu</span>
                <span className="hidden 2xl:inline">Đấu trường</span>
              </>
            )}
          </span>
        </button>

        {ts && (
          <div className="flex items-center gap-1.5 text-[11px] tabular-nums shrink-0 whitespace-nowrap pl-1 ml-auto">
            {ts.low_sample_warning && (
              <span
                className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[11px] font-semibold"
                style={{ backgroundColor: 'rgba(251, 192, 45, 0.16)', color: 'var(--tv-warn-text)' }}
                title="Cỡ mẫu ít (< 30 lệnh) — rủi ro nhiễu thống kê cao, nên kiểm định trên Phân nhóm QMV (Portfolio)"
              >
                <AlertTriangle className="w-2.5 h-2.5 shrink-0" />
                <span>Ít ({ts.num_trades})</span>
              </span>
            )}
            {backtestOverlay && (
              <button
                type="button"
                onClick={toggleBacktestOverlayVisible}
                title={
                  backtestOverlay.visible
                    ? 'Ẩn điểm tín hiệu mua/bán trên biểu đồ nến'
                    : 'Hiện điểm tín hiệu mua/bán trên biểu đồ nến'
                }
                aria-label={
                  backtestOverlay.visible
                    ? 'Ẩn tín hiệu nến Backtest'
                    : 'Hiện tín hiệu nến Backtest'
                }
                className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] font-medium border cursor-pointer shrink-0"
                style={{
                  backgroundColor: backtestOverlay.visible ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: backtestOverlay.visible ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: backtestOverlay.visible ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
                }}
              >
                {backtestOverlay.visible ? <Eye className="w-2.5 h-2.5" /> : <EyeOff className="w-2.5 h-2.5" />}
                <span>
                  {backtestOverlay.visible ? (
                    <>
                      <span className="2xl:hidden">Nến</span>
                      <span className="hidden 2xl:inline">Tín hiệu nến</span>
                    </>
                  ) : (
                    'Đã ẩn'
                  )}
                </span>
              </button>
            )}
            <span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>LN: </span>
              <strong style={{ color: ts.total_return_pct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                {ts.total_return_pct >= 0 ? '+' : ''}
                {ts.total_return_pct.toFixed(1)}%
              </strong>
            </span>
            <span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>DD: </span>
              <strong style={{ color: 'var(--tv-down-text)' }}>-{ts.max_drawdown_pct.toFixed(1)}%</strong>
            </span>
            <span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>SR: </span>
              <strong>{ts.sharpe_ratio != null ? ts.sharpe_ratio.toFixed(2) : '—'}</strong>
            </span>
            <span>
              <span style={{ color: 'var(--tv-text-secondary)' }}>PF: </span>
              <strong>{ts.profit_factor != null ? ts.profit_factor.toFixed(2) : '—'}</strong>
            </span>
            {btResult?.robustness && (
              <span
                className="px-1.5 py-0.5 rounded text-[11px] font-bold"
                style={{ backgroundColor: 'var(--tv-accent-soft)', color: 'var(--tv-accent-text)' }}
              >
                {btResult.robustness}
              </span>
            )}
          </div>
        )}

        <button
          type="button"
          disabled={running !== null}
          onClick={() => void handleExportHtml()}
          className={`h-[24px] flex items-center gap-1 px-1.5 rounded text-[11px] font-semibold border cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap ${ts ? '' : 'ml-auto'}`}
          style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-up-text)' }}
          title="Xuất báo cáo định lượng chuẩn HTML / In PDF (kèm biểu đồ SVG & RunManifest)"
          aria-label="Xuất báo cáo Backtest ra HTML"
        >
          <Download className="w-3 h-3 shrink-0" />
          <span>{running === 'export' ? 'Xuất...' : 'HTML'}</span>
        </button>
      </div>

      {btResult &&
        (((btResult as { preset?: StrategyPresetSlug }).preset ?? btResultPreset) !== null) &&
        ((btResult as { preset?: StrategyPresetSlug }).preset ?? btResultPreset) !== preset && (
        <div
          role="status"
          aria-live="polite"
          data-testid="strategy-stale-preset-badge"
          className="flex items-center justify-between gap-2 px-2.5 py-1 text-[11px] font-semibold shrink-0"
          style={{
            backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 14%, transparent)',
            borderBottom: '1px solid color-mix(in srgb, var(--tv-warn-text) 45%, var(--tv-border))',
            color: 'var(--tv-warn-text)',
          }}
        >
          <span>⚠ Đã đổi cấu hình — Bấm Backtest để cập nhật</span>
          <button
            type="button"
            disabled={running !== null}
            onClick={() => void handleRunBacktest()}
            title="Chạy lại Backtest ngay cho chiến lược vừa chọn"
            aria-label="Chạy lại Backtest ngay cho chiến lược vừa chọn"
            className="px-2 py-0.5 rounded text-[11px] font-bold border cursor-pointer disabled:opacity-50 shrink-0"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'color-mix(in srgb, var(--tv-warn-text) 55%, var(--tv-border))',
              color: 'var(--tv-warn-text)',
            }}
          >
            Chạy Backtest ngay
          </button>
        </div>
      )}

      {preset === 'qmv_s2' && (
        <div
          role="alert"
          className="flex items-center gap-1.5 px-2.5 py-1 text-[11px] font-semibold shrink-0"
          style={{
            backgroundColor: 'rgba(242, 54, 69, 0.16)',
            borderBottom: '1px solid rgba(242, 54, 69, 0.5)',
            color: 'var(--tv-down-text)',
          }}
        >
          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
          <span>
            ⛔ PRESET LƯU TRỮ ĐỐI CHỨNG (NGỪNG SỬ DỤNG THỰC CHIẾN): Kiểm định PIT 15 năm (2010–2024) cho thấy S2 Bắt Đáy Phân Kỳ có CAGR -2.28% sau phí thuế. Chỉ giữ lại để đối chứng nghiên cứu lịch sử!
          </span>
        </div>
      )}

      {preset === 'pa_s11_two_way' && vn30f1M15BarCount !== null && vn30f1M15BarCount < 500 && (
        <div
          role="status"
          className="flex items-center gap-1.5 px-2.5 py-1 text-[10.5px] font-semibold shrink-0 tabular-nums"
          style={{
            backgroundColor: 'rgba(251, 192, 45, 0.14)',
            borderBottom: '1px solid rgba(180, 83, 9, 0.45)',
            color: 'var(--tv-warn-text)',
          }}
        >
          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
          <span>
            ⚠ Độ phủ HNX:VN30F1! (15m) hiện có {vn30f1M15BarCount} nến (&lt; 500 nến chuẩn kiểm định) — chạy <code>sumi sync-eod --with-derivatives-intraday</code> để tích lũy nối tiếp đủ mẫu thống kê.
          </span>
        </div>
      )}

      {/* Floating Popover: Cấu hình & Playbook WFO (0px layout impact when closed) */}
      {showConfigPopover && (
        <div
          ref={configPopoverRef}
          role="dialog"
          aria-label="Cấu hình & Playbook WFO"
          className="absolute left-2 right-2 top-[35px] z-30 max-h-[205px] overflow-y-auto tv-scroll rounded-md shadow-xl p-2.5 space-y-2 text-[10.5px]"
          style={{
            backgroundColor: 'var(--tv-bg-elevated)',
            border: '1px solid var(--tv-border)',
          }}
        >
          {/* Date Range + SL/TP % + Replay Range */}
          <div className="flex flex-wrap items-center gap-2 pb-1.5" style={{ borderBottom: '1px solid var(--tv-border)' }}>
            <div className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <Calendar className="w-3 h-3 shrink-0" />
              <span>Khoảng ngày:</span>
              <input
                type="date"
                aria-label="Từ ngày Backtest"
                value={fromDate}
                onChange={(e) => setFromDate(e.target.value)}
                title="Từ ngày (để trống = toàn bộ lịch sử)"
                className="px-1.5 py-0.5 rounded text-[10.5px] tabular-nums"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
              <span>→</span>
              <input
                type="date"
                aria-label="Đến ngày Backtest"
                value={toDate}
                onChange={(e) => setToDate(e.target.value)}
                title="Đến ngày (để trống = hiện tại)"
                className="px-1.5 py-0.5 rounded text-[10.5px] tabular-nums"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
              {replay?.active && (
                <button
                  type="button"
                  onClick={handleUseReplayRange}
                  className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] border cursor-pointer"
                  style={{
                    backgroundColor: 'var(--tv-accent-soft)',
                    borderColor: 'var(--tv-accent)',
                    color: 'var(--tv-accent)',
                  }}
                  title="Lấy khoảng thời gian theo mốc Bar Replay hiện tại"
                >
                  <Scissors className="w-2.5 h-2.5" />
                  <span>Theo Replay</span>
                </button>
              )}
            </div>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>SL / TP %:</span>
              <input
                type="number"
                step="0.5"
                value={stopLossPct}
                onChange={(e) => setStopLossPct(e.target.value)}
                className="w-12 px-1 py-0.5 rounded text-[10.5px] tabular-nums text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
              <input
                type="number"
                step="0.5"
                value={takeProfitPct}
                onChange={(e) => setTakeProfitPct(e.target.value)}
                className="w-12 px-1 py-0.5 rounded text-[10.5px] tabular-nums text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <button
              type="button"
              onClick={() => setShowConfigPopover(false)}
              className="ml-auto px-2 py-0.5 rounded text-[10px] font-semibold border cursor-pointer"
              style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
            >
              Đóng ✕
            </button>
          </div>

          {/* Playbook WFO Tối ưu */}
          <div className="flex flex-wrap items-center gap-1.5 pb-1.5" style={{ borderBottom: '1px solid var(--tv-border)' }}>
            <span className="font-semibold text-[#2962FF]">Playbook Đã Kiểm Chứng:</span>
            <button
              type="button"
              onClick={() => {
                setPreset('sumi_v4_pa_vp_vpa')
                setQmvUseVnindexGate(true)
                setQmvWaveTrailing23(true)
                setStopLossPct('6.0')
                setTakeProfitPct('')
                setPortfolioTarget('QMV:DT1')
                setPortfolioWeighting('active_leaders')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer font-semibold"
              style={{
                backgroundColor: 'rgba(8, 153, 129, 0.14)',
                borderColor: 'rgba(8, 153, 129, 0.45)',
                color: '#089981',
              }}
              title="Đạt 7/7 Cổng 2010–2026 (Holdout 2025–2026: PF 1.772 · MaxDD 6.62% · Receipt 5fe529d2...)"
            >
              ★ Sumi v4 Chủ Lực (7/7 Cổng · PF 1.77)
            </button>
            <button
              type="button"
              onClick={() => {
                setPreset('qmv_s3')
                setQmvIchiVariant('1')
                setQmvRvolConfirm('1.2')
                setQmvTrailMode('0')
                setQmvUseVnindexGate(true)
                setUseSupportStop(true)
                setQmvWaveTrailing23(true)
                setStopLossPct('8.5')
                setTakeProfitPct('')
                setPortfolioTarget('QMV:QMV30')
                setPortfolioWeighting('inverse_vol')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer"
              style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
              title="Tham chiếu Ichimoku: Pre-Holdout 2010–2024 PF 2.03 · Trễ sóng trong thị trường đi ngang Holdout 2025–2026 (PF 0.753)"
            >
              ◇ Tham chiếu Ichimoku (Đạt 2010–24 | Trễ sóng 25–26)
            </button>
            <button
              type="button"
              onClick={() => {
                setPreset('qmv_s2')
                setQmvDivOsc('3')
                setQmvConfirmMode('1')
                setQmvUseVnindexGate(true)
                setUseSupportStop(true)
                setQmvWaveTrailing23(true)
                setStopLossPct('7.0')
                setTakeProfitPct('18')
                setPortfolioTarget('QMV:CORE10')
                setPortfolioWeighting('inverse_vol')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer font-semibold"
              style={{
                backgroundColor: 'rgba(242, 54, 69, 0.14)',
                borderColor: 'rgba(242, 54, 69, 0.5)',
                color: '#F23645',
              }}
              title="ĐỐI CHỨNG LƯU TRỮ (NGỪNG SỬ DỤNG THỰC CHIẾN): 15y PIT CAGR -2.28% trên rổ không thiên lệch sống sót · Chỉ giữ đối chứng lịch sử"
            >
              ⛔ Đối chứng lưu trữ S2 (15y PIT CAGR -2.28%)
            </button>
            <button
              type="button"
              onClick={() => {
                setPreset('qmv_s5')
                setMaxSqueezeBwPct('12')
                setQmvRvolConfirm('1.6')
                setQmvUseVnindexGate(true)
                setUseSupportStop(true)
                setQmvWaveTrailing23(true)
                setStopLossPct('8.0')
                setTakeProfitPct('')
                setPortfolioTarget('QMV:CORE10')
                setPortfolioWeighting('inverse_vol')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer"
              style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
              title="WFO OOS Core10/QMV30: PF_IV +49.7% · MC ProbProfit 67.2% · PF 1.59"
            >
              Vượt Tắc Nghẽn (S5 · RVol≥1.6)
            </button>
            <button
              type="button"
              onClick={() => {
                setPreset('qmv_s6')
                setQmvMinPillars('3')
                setQmvIchiVariant('0')
                setQmvTrailMode('0')
                setQmvUseVnindexGate(true)
                setUseSupportStop(true)
                setQmvWaveTrailing23(true)
                setStopLossPct('8.0')
                setTakeProfitPct('')
                setPortfolioTarget('QMV:SECTOR:TECH_TELECOM')
                setPortfolioWeighting('inverse_vol')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer"
              style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
              title="WFO OOS Công nghệ & Bán lẻ: PF_IV +47.8%..+60.2% · Sharpe 0.57 · PF 1.48"
            >
              Công Nghệ &amp; Bán Lẻ (S6 · 3/4 Trụ)
            </button>
            <button
              type="button"
              onClick={() => {
                setPreset('bb_squeeze')
                setBbPeriod('30')
                setBbStdMult('1.8')
                setMaxSqueezeBwPct('10')
                setStopLossPct('7.0')
                setTakeProfitPct('')
                setPortfolioTarget('QMV:SECTOR:BANKING')
                setPortfolioWeighting('inverse_vol')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer"
              style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
              title="WFO OOS Ngân hàng: OOS Mean +21.1% (Med +14.9%) · PF_IV +25.7% · MC ProbProfit 60.6%"
            >
              Ngân Hàng Nén (BB 30, 1.8)
            </button>
            <button
              type="button"
              onClick={() => {
                setPreset('sma_ema')
                setFastSma('30')
                setSlowEma('50')
                setStopLossPct('8.0')
                setTakeProfitPct('')
                setPortfolioTarget('QMV:SECTOR:BROKERAGE')
                setPortfolioWeighting('inverse_vol')
              }}
              className="px-2 py-0.5 rounded border cursor-pointer"
              style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
              title="WFO OOS Chứng khoán / BĐS / Thép / KCN: PF_IV +56%..+178% · Bắt buộc phân bổ 1/σ (InverseVol20)"
            >
              Sóng Dài CK/Thép/KCN (SMA30/EMA50)
            </button>
          </div>

          {/* Pyramiding / TP1 Scale-out / Trailing / Bar Magnifier */}
          <div
            className="flex flex-wrap items-center gap-2.5 pb-1.5 tabular-nums"
            style={{ borderBottom: '1px solid var(--tv-border)', color: 'var(--tv-text-secondary)' }}
          >
            <label className="flex items-center gap-1" title="Chia lệnh mua thêm cùng chiều (tối đa 5 đợt, tuân thủ FIFO T+2 từng đợt)">
              <span>Pyramiding:</span>
              <select
                aria-label="Số đợt Pyramiding"
                value={maxPyramiding}
                onChange={(e) => setMaxPyramiding(e.target.value)}
                className="px-1.5 py-0.5 rounded text-[10.5px]"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              >
                <option value="1">1 lệnh (Tắt)</option>
                <option value="2">2 đợt</option>
                <option value="3">3 đợt</option>
                <option value="4">4 đợt</option>
                <option value="5">5 đợt</option>
              </select>
            </label>

            <label className="inline-flex items-center gap-1 cursor-pointer select-none" title="Chốt lời một phần vị thế tại mục tiêu TP1 và giữ phần còn lại chạy tiếp">
              <input
                type="checkbox"
                checked={scaleOutEnabled}
                onChange={(e) => setScaleOutEnabled(e.target.checked)}
                className="m-0"
              />
              <span>Chốt lời TP1:</span>
            </label>
            {scaleOutEnabled && (
              <div className="flex items-center gap-1">
                <input
                  type="number"
                  step="1"
                  min="1"
                  value={tp1Pct}
                  onChange={(e) => setTp1Pct(e.target.value)}
                  aria-label="Mục tiêu TP1 %"
                  className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                />
                <span>% chốt</span>
                <input
                  type="number"
                  step="5"
                  min="10"
                  max="90"
                  value={scaleOutPct}
                  onChange={(e) => setScaleOutPct(e.target.value)}
                  aria-label="Tỷ lệ khối lượng chốt TP1 %"
                  className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                />
                <span>% KL</span>
              </div>
            )}

            <label className="flex items-center gap-1" title="Chặn lãi tự động sau đóng nến (Zero-Lookahead Post-Close Trailing Stop)">
              <span>Trailing:</span>
              <select
                aria-label="Chế độ Trailing Stop"
                value={trailingStopMode}
                onChange={(e) => setTrailingStopMode(e.target.value as 'none' | 'atr' | 'ma20' | 'kijun18')}
                className="px-1.5 py-0.5 rounded text-[10.5px]"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              >
                <option value="none">Tắt</option>
                <option value="atr">ATR(14) × 2.0</option>
                <option value="ma20">MA20 Post-Close</option>
                <option value="kijun18">Kijun(18) Post-Close</option>
              </select>
            </label>

            <label
              className="inline-flex items-center gap-1 cursor-pointer select-none ml-auto"
              title="Bar Magnifier: dùng nến con 1H/15m trong bộ nhớ để xác định chính xác SL hay TP chạm trước trên cây nến ngày biên độ rộng"
            >
              <input
                type="checkbox"
                checked={useBarMagnifier}
                onChange={(e) => setUseBarMagnifier(e.target.checked)}
                className="m-0"
              />
              <span style={{ color: useBarMagnifier ? '#2962FF' : undefined, fontWeight: useBarMagnifier ? 600 : 400 }}>
                Bar Magnifier (1H)
              </span>
              {btResult && (btResult.barMagnifierBars ?? 0) > 0 && (
                <span className="px-1 rounded text-[9.5px] bg-[#2962FF]/20 text-[#2962FF]">
                  {btResult.barMagnifierBars} sub-bars
                </span>
              )}
            </label>
          </div>

          {/* QMV Playbook Dynamic Parameters & Risk Guards */}
          {isQmvPreset && (
            <div className="flex flex-wrap items-center gap-2">
              <span className="inline-flex items-center gap-1 font-semibold text-[#089981]">
                <ShieldCheck className="w-3.5 h-3.5" />
                <span>Kỷ luật QMV:</span>
              </span>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Khóa mua mới khi HOSE:VNINDEX rơi vào trạng thái Downtrend (Close < MA50 & MA20 < MA50)">
                <input type="checkbox" checked={qmvUseVnindexGate} onChange={(e) => setQmvUseVnindexGate(e.target.checked)} className="m-0" />
                <span>Cổng VNINDEX</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Đặt điểm cắt lỗ cứng ngay dưới đáy hỗ trợ gần nhất (kết hợp trần lỗ SL%)">
                <input type="checkbox" checked={useSupportStop} onChange={(e) => setUseSupportStop(e.target.checked)} className="m-0" />
                <span>SL Đáy hỗ trợ</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Quy tắc giữ 2/3 biên độ sóng QMV: khóa lợi nhuận tại Đáy + 2/3*(Đỉnh - Đáy) khi sóng >= 1.8 ATR">
                <input type="checkbox" checked={qmvWaveTrailing23} onChange={(e) => setQmvWaveTrailing23(e.target.checked)} className="m-0" />
                <span>Giữ 2/3 sóng</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Cổng tiền kiểm R:R > 1.0 bắt buộc trước khi vào lệnh">
                <input type="checkbox" checked={enforceMinRrGate} onChange={(e) => setEnforceMinRrGate(e.target.checked)} className="m-0" />
                <span>Cổng RR &gt; 1.0</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Cắt lỗ thời gian T+4 nếu điểm nổ ỳ ạch không sinh lãi">
                <input type="checkbox" checked={setupTimeStopEnabled} onChange={(e) => setSetupTimeStopEnabled(e.target.checked)} className="m-0" />
                <span>Time-Stop T+4</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Cứu hộ cắt 1/2 phần cổ phiếu đã khả dụng T+2 khi thủng hỗ trợ, không động vào lô T+1 đang kẹt">
                <input type="checkbox" checked={cutHalfRescueEnabled} onChange={(e) => setCutHalfRescueEnabled(e.target.checked)} className="m-0" />
                <span>Cut 1/2 T+2</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Chặn lãi lai max(Keylevel quan trọng Medio, 2/3 Sóng Parabolic)">
                <input type="checkbox" checked={medioKeylevelTrail} onChange={(e) => setMedioKeylevelTrail(e.target.checked)} className="m-0" />
                <span>Trail Medio KL</span>
              </label>

              <label className="inline-flex items-center gap-1 cursor-pointer select-none" style={{ color: 'var(--tv-text-secondary)' }} title="Tự dời cắt lỗ về Hòa vốn (Breakeven) khi đạt +1R">
                <input type="checkbox" checked={autoBreakeven1R} onChange={(e) => setAutoBreakeven1R(e.target.checked)} className="m-0" />
                <span>BE +1R</span>
              </label>

              <label
                className="inline-flex items-center gap-1 cursor-pointer select-none"
                style={{ color: enforceMax2ZoneTouches ? '#F59E0B' : 'var(--tv-text-secondary)' }}
                title="Dial Mũi A (Opt-in): Quá Tam Ba Bận — ưu tiên vùng hỗ trợ / Flip Zone chạm lần 1–2, từ chối vùng đã chạm >= 3 lần trên S1, S8, S9, S10"
              >
                <input
                  type="checkbox"
                  checked={enforceMax2ZoneTouches}
                  onChange={(e) => setEnforceMax2ZoneTouches(e.target.checked)}
                  className="m-0"
                />
                <span>Quá Tam Ba Bận (≤2 chạm)</span>
              </label>

              <label
                className="inline-flex items-center gap-1 cursor-pointer select-none"
                style={{ color: skipAfter3BarDirectionalRun ? '#F59E0B' : 'var(--tv-text-secondary)' }}
                title="Dial Mũi A (Opt-in): Bỏ qua tín hiệu mua đuổi cùng chiều khi giá đóng cửa tăng nóng 3 phiên liên tiếp (>= 2.2 ATR) sát vùng cản"
              >
                <input
                  type="checkbox"
                  checked={skipAfter3BarDirectionalRun}
                  onChange={(e) => setSkipAfter3BarDirectionalRun(e.target.checked)}
                  className="m-0"
                />
                <span>Chống đuổi 3 phiên (≥2.2 ATR)</span>
              </label>

              <label
                className="inline-flex items-center gap-1 cursor-pointer select-none"
                style={{ color: s11RelaxHtfBiasOnSweep ? '#F59E0B' : 'var(--tv-text-secondary)' }}
                title="Dial Mũi A (Opt-in): Trên S11 (VN30F1M / T+0), cho phép đảo chiều khi có Liquidity Sweep + 123BO (Room >= 1.5R) không cần chờ HTF Medio lật pha trễ"
              >
                <input
                  type="checkbox"
                  checked={s11RelaxHtfBiasOnSweep}
                  onChange={(e) => setS11RelaxHtfBiasOnSweep(e.target.checked)}
                  className="m-0"
                />
                <span>S11 Sweep + 123BO (≥1.5R)</span>
              </label>

              {(preset === 'qmv_s1' || useSupportStop) && (
                <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                  <span>Đáy (p):</span>
                  <select
                    value={qmvSupportWindow}
                    onChange={(e) => setQmvSupportWindow(e.target.value)}
                    className="px-1.5 py-0.5 rounded text-[10.5px]"
                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                  >
                    <option value="10">10 phiên</option>
                    <option value="20">20 phiên</option>
                    <option value="50">50 phiên</option>
                  </select>
                </label>
              )}

              {(preset === 'qmv_s1' || preset === 'qmv_s3' || preset === 'qmv_s5') && (
                <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                  <span>RVol ≥</span>
                  <input
                    type="number"
                    step="0.1"
                    value={qmvRvolConfirm}
                    onChange={(e) => setQmvRvolConfirm(e.target.value)}
                    className="w-12 px-1 py-0.5 rounded text-[10.5px] text-center tabular-nums no-spinner"
                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                  />
                </label>
              )}

              {preset === 'qmv_s2' && (
                <>
                  <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>Phân kỳ:</span>
                    <select
                      value={qmvDivOsc}
                      onChange={(e) => setQmvDivOsc(e.target.value)}
                      className="px-1.5 py-0.5 rounded text-[10.5px]"
                      style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                    >
                      <option value="3">Hợp lưu RSI / MACD / CCI</option>
                      <option value="0">RSI(14)</option>
                      <option value="1">MACD(12,26,9)</option>
                      <option value="2">CCI(14)</option>
                    </select>
                  </label>
                  <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>Xác nhận:</span>
                    <select
                      value={qmvConfirmMode}
                      onChange={(e) => setQmvConfirmMode(e.target.value)}
                      className="px-1.5 py-0.5 rounded text-[10.5px]"
                      style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                    >
                      <option value="0">Vượt High nến đảo chiều</option>
                      <option value="1">Lấy lại đường MA20</option>
                    </select>
                  </label>
                </>
              )}

              {(preset === 'qmv_s3' || preset === 'qmv_s6') && (
                <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                  <span>Ichimoku:</span>
                  <select
                    value={qmvIchiVariant}
                    onChange={(e) => setQmvIchiVariant(e.target.value)}
                    className="px-1.5 py-0.5 rounded text-[10.5px]"
                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                  >
                    <option value="0">Chuẩn QMV V7 (6-18-36)</option>
                    <option value="1">Ngắn hạn QMV (3-6-18)</option>
                    <option value="2">Cổ điển (9-26-52)</option>
                  </select>
                </label>
              )}

              {preset === 'qmv_s4' && (
                <>
                  <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>Cặp chu kỳ Proxy:</span>
                    <select
                      value={qmvFlowHorizonPair}
                      onChange={(e) => setQmvFlowHorizonPair(e.target.value)}
                      className="px-1.5 py-0.5 rounded text-[10.5px]"
                      style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                    >
                      <option value="0">T+2 (5p) &amp; Sóng (20p)</option>
                      <option value="1">T+ (3p) &amp; Ngắn (10p)</option>
                      <option value="2">Ngắn (10p) &amp; Trung (50p)</option>
                    </select>
                  </label>
                  <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>Duy trì / Bão hòa:</span>
                    <input
                      type="number"
                      value={qmvFlowLowZone}
                      onChange={(e) => setQmvFlowLowZone(e.target.value)}
                      className="w-11 px-1 py-0.5 rounded text-[10.5px] text-center tabular-nums no-spinner"
                      style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                    />
                    <input
                      type="number"
                      value={qmvFlowHighZone}
                      onChange={(e) => setQmvFlowHighZone(e.target.value)}
                      className="w-11 px-1 py-0.5 rounded text-[10.5px] text-center tabular-nums no-spinner"
                      style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                    />
                  </label>
                </>
              )}

              {preset === 'qmv_s6' && (
                <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                  <span>Hội tụ tối thiểu:</span>
                  <select
                    value={qmvMinPillars}
                    onChange={(e) => setQmvMinPillars(e.target.value)}
                    className="px-1.5 py-0.5 rounded text-[10.5px]"
                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                  >
                    <option value="3">≥ 3 / 4 trụ cột QMV</option>
                    <option value="4">Đủ 4 / 4 trụ cột QMV</option>
                  </select>
                </label>
              )}

              <label className="flex items-center gap-1 ml-auto" style={{ color: 'var(--tv-text-secondary)' }}>
                <span>Dời thoát:</span>
                <select
                  value={qmvTrailMode}
                  onChange={(e) => setQmvTrailMode(e.target.value)}
                  className="px-1.5 py-0.5 rounded text-[10.5px]"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                >
                  <option value="0">Gãy MA20 + Áp lực bán</option>
                  <option value="1">Gãy Kijun (18)</option>
                  <option value="2">Đảo chiều Dòng tiền 70–80</option>
                </select>
              </label>
            </div>
          )}

          {/* Baseline Strategy Parameters */}
          {!isQmvPreset && preset !== 'custom' && (
            <div className="flex flex-wrap items-center gap-2 tabular-nums" style={{ color: 'var(--tv-text-secondary)' }}>
              {preset === 'sma_ema' && (
                <label className="flex items-center gap-1">
                  <span>SMA / EMA:</span>
                  <input type="number" value={fastSma} onChange={(e) => setFastSma(e.target.value)} className="w-12 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={slowEma} onChange={(e) => setSlowEma(e.target.value)} className="w-12 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                </label>
              )}
              {preset === 'rsi_mean_rev' && (
                <label className="flex items-center gap-1">
                  <span>RSI / OS / OB:</span>
                  <input type="number" value={rsiPeriod} onChange={(e) => setRsiPeriod(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={rsiOversold} onChange={(e) => setRsiOversold(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={rsiOverbought} onChange={(e) => setRsiOverbought(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                </label>
              )}
              {preset === 'macd' && (
                <label className="flex items-center gap-1">
                  <span>MACD / EMA:</span>
                  <input type="number" value={macdFast} onChange={(e) => setMacdFast(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={macdSlow} onChange={(e) => setMacdSlow(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={macdSignal} onChange={(e) => setMacdSignal(e.target.value)} className="w-10 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={macdTrendEma} onChange={(e) => setMacdTrendEma(e.target.value)} className="w-12 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                </label>
              )}
              {preset === 'bb_squeeze' && (
                <label className="flex items-center gap-1">
                  <span>BB / Std / Sqz%:</span>
                  <input type="number" value={bbPeriod} onChange={(e) => setBbPeriod(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" step="0.1" value={bbStdMult} onChange={(e) => setBbStdMult(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" step="0.5" value={maxSqueezeBwPct} onChange={(e) => setMaxSqueezeBwPct(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                </label>
              )}
              {preset === 'donchian_atr' && (
                <label className="flex items-center gap-1">
                  <span>Donchian Vào / Ra:</span>
                  <input type="number" value={donchianEntry} onChange={(e) => setDonchianEntry(e.target.value)} className="w-12 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={donchianExit} onChange={(e) => setDonchianExit(e.target.value)} className="w-12 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                </label>
              )}
              {preset === 'rsi_bb' && (
                <label className="flex items-center gap-1">
                  <span>RSI / BB / Std:</span>
                  <input type="number" value={rsiPeriod} onChange={(e) => setRsiPeriod(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" value={bbPeriod} onChange={(e) => setBbPeriod(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                  <input type="number" step="0.1" value={bbStdMult} onChange={(e) => setBbStdMult(e.target.value)} className="w-11 px-1 py-0.5 rounded text-center no-spinner" style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }} />
                </label>
              )}
            </div>
          )}

          {/* Custom QMV Signal Rule Builder */}
          {preset === 'custom' && (() => {
            const legState = ruleLegs[activeRuleLeg]
            const updateLeg = (next: { interOp: 'and' | 'or'; groups: RuleGroupInput[] }) => {
              setRuleLegs((prev) => ({ ...prev, [activeRuleLeg]: next }))
            }
            const catalogList = signalCatalog.length > 0 ? signalCatalog : qmvCatalogSignals
            return (
              <div className="flex flex-col gap-1.5">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="inline-flex items-center gap-1 font-semibold text-[#2962FF]">
                    <SlidersHorizontal className="w-3 h-3" />
                    <span>Rule Engine ({catalogList.length || 142} tín hiệu):</span>
                  </span>
                  <input
                    aria-label="Tên chiến lược QMV tự thiết kế"
                    type="text"
                    value={customRuleName}
                    onChange={(e) => setCustomRuleName(e.target.value)}
                    className="w-40 px-1.5 py-0.5 rounded text-[10.5px]"
                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                  />
                  {(
                    [
                      { id: 'long_entry', label: 'Vào Long' },
                      { id: 'long_exit', label: 'Thoát Long' },
                      ...(direction !== 'long'
                        ? [
                            { id: 'short_entry' as const, label: 'Vào Short' },
                            { id: 'short_exit' as const, label: 'Thoát Short' },
                          ]
                        : []),
                    ] as const
                  ).map((leg) => (
                    <button
                      key={leg.id}
                      type="button"
                      onClick={() => setActiveRuleLeg(leg.id)}
                      className="px-2 py-0.5 rounded text-[10px] font-semibold border cursor-pointer"
                      style={{
                        backgroundColor: activeRuleLeg === leg.id ? 'var(--tv-accent)' : 'var(--tv-bg-panel)',
                        borderColor: activeRuleLeg === leg.id ? 'var(--tv-accent)' : 'var(--tv-border)',
                        color: activeRuleLeg === leg.id ? '#FFFFFF' : 'var(--tv-text-secondary)',
                      }}
                    >
                      {leg.label} ({ruleLegs[leg.id].groups.reduce((s, g) => s + g.clauses.length, 0)})
                    </button>
                  ))}

                  {legState.groups.length > 1 && (
                    <label className="flex items-center gap-1 text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      <span>Liên nhóm:</span>
                      <select
                        value={legState.interOp}
                        onChange={(e) => updateLeg({ ...legState, interOp: e.target.value as 'and' | 'or' })}
                        className="px-1.5 py-0.5 rounded text-[10px] font-semibold"
                        style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                      >
                        <option value="and">AND (Tất cả nhóm)</option>
                        <option value="or">OR (Bất kỳ nhóm)</option>
                      </select>
                    </label>
                  )}

                  {legState.groups.length < 4 && (
                    <button
                      type="button"
                      onClick={() =>
                        updateLeg({
                          ...legState,
                          groups: [
                            ...legState.groups,
                            { combinator: 'and', clauses: [{ catalogId: 'qmv.vsa_support_dry_up', boolExpected: true }] },
                          ],
                        })
                      }
                      className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[10px] border cursor-pointer"
                      style={{ backgroundColor: 'transparent', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                    >
                      <Plus className="w-3 h-3" />
                      <span>Nhóm ({legState.groups.length}/4)</span>
                    </button>
                  )}

                  <label className="flex items-center gap-1 ml-auto" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>Điểm SK ≥</span>
                    <input
                      type="number"
                      placeholder="Tắt"
                      value={minHealthScore}
                      onChange={(e) => setMinHealthScore(e.target.value)}
                      className="w-12 px-1 py-0.5 rounded text-[10px] text-center tabular-nums no-spinner"
                      style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                    />
                  </label>
                </div>

                {legState.groups.length === 0 ? (
                  <div className="text-[10px] italic" style={{ color: 'var(--tv-text-secondary)' }}>
                    Nhánh này chưa có nhóm điều kiện nào — nhấn &ldquo;+ Nhóm&rdquo; để thêm điều kiện tín hiệu.
                  </div>
                ) : (
                  <div className="flex flex-col gap-1">
                    {legState.groups.map((grp, gIdx) => (
                      <div
                        key={gIdx}
                        className="flex flex-wrap items-center gap-1.5 px-2 py-1 rounded"
                        style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
                      >
                        <span className="text-[10px] font-bold text-[#2962FF]">G{gIdx + 1}</span>
                        <select
                          aria-label={`Toán tử nhóm ${gIdx + 1}`}
                          value={grp.combinator ?? 'and'}
                          onChange={(e) =>
                            updateLeg({
                              ...legState,
                              groups: legState.groups.map((g, i) =>
                                i === gIdx ? { ...g, combinator: e.target.value as 'and' | 'or' } : g,
                              ),
                            })
                          }
                          className="px-1 py-0.5 rounded text-[10px] font-semibold"
                          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                        >
                          <option value="and">AND</option>
                          <option value="or">OR</option>
                        </select>

                        {grp.clauses.map((clause, cIdx) => {
                          const floatMode = isFloatSignal(clause.catalogId)
                          return (
                            <div
                              key={cIdx}
                              className="flex items-center gap-1 px-1.5 py-0.5 rounded"
                              style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
                            >
                              <select
                                aria-label={`Tín hiệu G${gIdx + 1}-${cIdx + 1}`}
                                value={clause.catalogId}
                                onChange={(e) => {
                                  const nextId = e.target.value
                                  const nextFloat = isFloatSignal(nextId)
                                  const nextClause: CustomClauseInput = nextFloat
                                    ? { catalogId: nextId, op: '>=', threshold: 1.3 }
                                    : { catalogId: nextId, boolExpected: true }
                                  updateLeg({
                                    ...legState,
                                    groups: legState.groups.map((g, gi) =>
                                      gi === gIdx
                                        ? { ...g, clauses: g.clauses.map((c, ci) => (ci === cIdx ? nextClause : c)) }
                                        : g,
                                    ),
                                  })
                                }}
                                className="max-w-[185px] bg-transparent text-[10px]"
                                style={{ color: 'var(--tv-text-primary)' }}
                              >
                                {catalogList.length === 0 ? (
                                  <option value={clause.catalogId}>{clause.catalogId}</option>
                                ) : (
                                  catalogList.map((s) => (
                                    <option key={s.id} value={s.id}>
                                      {s.labelVi} ({s.outputType})
                                    </option>
                                  ))
                                )}
                              </select>
                              {floatMode ? (
                                <>
                                  <select
                                    value={clause.op ?? '>='}
                                    onChange={(e) =>
                                      updateLeg({
                                        ...legState,
                                        groups: legState.groups.map((g, gi) =>
                                          gi === gIdx
                                            ? {
                                                ...g,
                                                clauses: g.clauses.map((c, ci) =>
                                                  ci === cIdx ? { ...c, op: e.target.value as CustomClauseInput['op'] } : c,
                                                ),
                                              }
                                            : g,
                                        ),
                                      })
                                    }
                                    className="px-1 py-0.2 rounded text-[10px]"
                                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                                  >
                                    <option value=">">&gt;</option>
                                    <option value=">=">&ge;</option>
                                    <option value="<">&lt;</option>
                                    <option value="<=">&le;</option>
                                    <option value="cross_above">Cắt lên</option>
                                    <option value="cross_below">Cắt xuống</option>
                                  </select>
                                  <input
                                    type="number"
                                    step="0.1"
                                    value={clause.threshold ?? 1.0}
                                    onChange={(e) =>
                                      updateLeg({
                                        ...legState,
                                        groups: legState.groups.map((g, gi) =>
                                          gi === gIdx
                                            ? {
                                                ...g,
                                                clauses: g.clauses.map((c, ci) =>
                                                  ci === cIdx ? { ...c, threshold: Number(e.target.value) } : c,
                                                ),
                                              }
                                            : g,
                                        ),
                                      })
                                    }
                                    className="w-11 px-1 py-0.2 rounded text-[10px] text-center tabular-nums no-spinner"
                                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                                  />
                                </>
                              ) : (
                                <button
                                  type="button"
                                  onClick={() =>
                                    updateLeg({
                                      ...legState,
                                      groups: legState.groups.map((g, gi) =>
                                        gi === gIdx
                                          ? {
                                              ...g,
                                              clauses: g.clauses.map((c, ci) =>
                                                ci === cIdx ? { ...c, boolExpected: !(c.boolExpected ?? true) } : c,
                                              ),
                                            }
                                          : g,
                                      ),
                                    })
                                  }
                                  className="px-1 py-0 rounded text-[9.5px] font-semibold border-0 cursor-pointer"
                                  style={{
                                    backgroundColor:
                                      (clause.boolExpected ?? true) ? 'rgba(8, 153, 129, 0.16)' : 'rgba(242, 54, 69, 0.16)',
                                    color: (clause.boolExpected ?? true) ? '#089981' : '#F23645',
                                  }}
                                  title="Nhấn để đảo TRUE / FALSE"
                                >
                                  {(clause.boolExpected ?? true) ? 'TRUE' : 'FALSE'}
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={() => {
                                  const nextGroups = legState.groups
                                    .map((g, gi) =>
                                      gi === gIdx ? { ...g, clauses: g.clauses.filter((_, ci) => ci !== cIdx) } : g,
                                    )
                                    .filter((g) => g.clauses.length > 0)
                                  updateLeg({ ...legState, groups: nextGroups })
                                }}
                                className="p-0.5 rounded bg-transparent border-0 cursor-pointer"
                                style={{ color: 'var(--tv-text-secondary)' }}
                                aria-label="Xóa điều kiện"
                              >
                                <Trash2 className="w-3 h-3" />
                              </button>
                            </div>
                          )
                        })}

                        {grp.clauses.length < 6 && (
                          <button
                            type="button"
                            onClick={() =>
                              updateLeg({
                                ...legState,
                                groups: legState.groups.map((g, gi) =>
                                  gi === gIdx
                                    ? { ...g, clauses: [...g.clauses, { catalogId: 'volume.relative_volume', op: '>=', threshold: 1.3 }] }
                                    : g,
                                ),
                              })
                            }
                            className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[10px] border cursor-pointer"
                            style={{ backgroundColor: 'transparent', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                          >
                            <Plus className="w-2.5 h-2.5" />
                            <span>+ Tín hiệu</span>
                          </button>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )
          })()}
        </div>
      )}

      {/* Row 2 (28px): Single-line Sub-view Switcher */}
      <div
        className="h-[28px] flex items-center px-2 shrink-0 flex-nowrap overflow-x-auto no-scrollbar"
        style={{ borderBottom: '1px solid var(--tv-border)' }}
      >
        <div role="tablist" aria-label="Chế độ xem Strategy Tester" className="flex items-center h-full gap-0.5 flex-nowrap">
          {(
            [
              { id: 'overview', label: 'Tổng quan & IS/OOS' },
              { id: 'trades', label: `Lệnh (${btResult?.trades.length ?? 0})` },
              { id: 'mfe', label: 'Max R (MFE)' },
              { id: 'ablation', label: 'Ablation' },
              { id: 'six_part', label: 'Đảo Kho 6 Phần' },
              { id: 'derivatives', label: 'Phái Sinh S11' },
              {
                id: 'portfolio',
                label: portfolioResult
                  ? `Phân nhóm (${portfolioResult.constituentCount})`
                  : 'Phân nhóm QMV',
              },
              { id: 'wfo', label: 'WFO 5-Fold' },
              { id: 'mc', label: 'Monte Carlo' },
              { id: 'sweep', label: 'Tối ưu' },
              { id: 'battle', label: 'Đấu trường' },
            ] as const
          ).map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={view === t.id}
              className="tv-tab text-[10.5px] px-2 h-full shrink-0 whitespace-nowrap"
              onClick={() => setView(t.id)}
            >
              {t.label}
            </button>
          ))}
        </div>
      </div>

      {/* Main Content */}
      <div className="flex-1 min-h-0 overflow-auto tv-scroll p-2.5">
        {view === 'overview' && (
          <div className="space-y-2.5">
            <div className="grid grid-cols-1 lg:grid-cols-[1fr_285px] gap-3 min-h-[150px]">
              <div
                className="rounded p-2 flex flex-col"
                style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
              >
                <div className="flex items-center justify-between text-[10.5px] mb-1" style={{ color: 'var(--tv-text-secondary)' }}>
                  <span className="flex items-center gap-1">
                    <TrendingUp className="w-3.5 h-3.5" />
                    Đường cong vốn & Sụt giảm (Underwater Drawdown) — {activePane.ticker} ({activePane.interval})
                  </span>
                  {btResult && <span>{btResult.barCount} nến · {btResult.presetLabel}</span>}
                </div>
                <div className="flex-1 min-h-0">
                  <EquityAndDrawdownChart points={btResult?.equityCurve ?? []} />
                </div>
              </div>

              <div
                className="rounded p-2.5 grid grid-cols-2 gap-2 content-start text-[11px] tabular-nums"
                style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
              >
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>CAGR</div>
                  <div className="font-bold text-[13px]">{ts?.cagr_pct != null ? `${ts.cagr_pct.toFixed(2)}%` : '—'}</div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Sortino / Calmar</div>
                  <div className="font-bold text-[13px]">
                    {ts?.sortino_ratio != null ? ts.sortino_ratio.toFixed(2) : '—'} /{' '}
                    {ts?.calmar_ratio != null ? ts.calmar_ratio.toFixed(2) : '—'}
                  </div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>In-Sample (70%)</div>
                  <div
                    className="font-bold text-[12.5px]"
                    style={{
                      color:
                        (btResult?.inSampleTearsheet?.total_return_pct ?? 0) >= 0 ? 'var(--tv-up)' : 'var(--tv-down)',
                    }}
                  >
                    {btResult?.inSampleTearsheet
                      ? `${btResult.inSampleTearsheet.total_return_pct >= 0 ? '+' : ''}${btResult.inSampleTearsheet.total_return_pct.toFixed(1)}%`
                      : '—'}
                  </div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Out-of-Sample (30%)</div>
                  <div
                    className="font-bold text-[12.5px]"
                    style={{
                      color:
                        (btResult?.outOfSampleTearsheet?.total_return_pct ?? 0) >= 0 ? 'var(--tv-up)' : 'var(--tv-down)',
                    }}
                  >
                    {btResult?.outOfSampleTearsheet
                      ? `${btResult.outOfSampleTearsheet.total_return_pct >= 0 ? '+' : ''}${btResult.outOfSampleTearsheet.total_return_pct.toFixed(1)}%`
                      : '—'}
                  </div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Thắng / Thua (Win%)</div>
                  <div className="font-bold text-[12px]">
                    <span style={{ color: 'var(--tv-up)' }}>{ts?.num_winners ?? 0}</span>/
                    <span style={{ color: 'var(--tv-down)' }}>{ts?.num_losers ?? 0}</span>
                    {ts ? ` (${ts.win_rate_pct.toFixed(0)}%)` : ''}
                  </div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Nến giữ TB · Phí/Thuế</div>
                  <div className="font-bold text-[11.5px]">
                    {ts ? `${ts.avg_bars_held.toFixed(1)}p · ${(ts.total_fees_and_tax / 1e6).toFixed(1)}tr` : '—'}
                  </div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Phí / Lợi thế gộp</div>
                  <div className="font-bold text-[11.5px]">
                    {!ts || ts.num_trades === 0 ? (
                      '—'
                    ) : ts.cost_to_gross_edge_pct == null || (ts.gross_profit_before_costs ?? 0) <= 1e-9 ? (
                      <span style={{ color: 'var(--tv-down)' }}>Âm trước phí</span>
                    ) : (
                      <span
                        style={{
                          color:
                            ts.cost_to_gross_edge_pct < 35
                              ? 'var(--tv-up)'
                              : ts.cost_to_gross_edge_pct <= 65
                                ? 'var(--tv-warn-text)'
                                : 'var(--tv-down)',
                        }}
                      >
                        {ts.cost_to_gross_edge_pct.toFixed(1)}%
                      </span>
                    )}
                  </div>
                </div>
                <div>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>DSR (Độ tin cậy Sharpe)</div>
                  <div className="font-bold text-[11.5px]">
                    {ts?.deflated_sharpe_prob_pct != null ? (
                      <span
                        style={{
                          color:
                            ts.deflated_sharpe_prob_pct >= 75
                              ? 'var(--tv-up)'
                              : ts.deflated_sharpe_prob_pct >= 50
                                ? 'var(--tv-warn-text)'
                                : 'var(--tv-down)',
                        }}
                      >
                        {ts.deflated_sharpe_prob_pct.toFixed(1)}%
                      </span>
                    ) : (
                      '—'
                    )}
                  </div>
                </div>
              </div>
            </div>
            {btResult?.openPosition?.tranches && btResult.openPosition.tranches.length > 0 && (
              <div
                className="rounded p-2 text-[10.5px] tabular-nums"
                style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
              >
                <div className="font-semibold mb-1 text-[#089981]">
                  Sổ Cái Đa Lô T+2/T+3 Đang Mở ({btResult.openPosition.tranches.length} lô · Tổng {btResult.openPosition.quantity.toLocaleString('en-US')} CP)
                </div>
                <div className="flex flex-wrap gap-2">
                  {btResult.openPosition.tranches.map((tr) => (
                    <span
                      key={tr.tranche_index}
                      className="px-2 py-0.5 rounded border"
                      style={{ borderColor: 'var(--tv-border)', backgroundColor: 'var(--tv-bg-panel)' }}
                    >
                      Lô #{tr.tranche_index}: <strong>{tr.qty.toLocaleString('en-US')}</strong> · Nến vào #{tr.entry_bar_abs} → Mở khóa T+ #{tr.unlock_bar_abs}
                    </span>
                  ))}
                </div>
              </div>
            )}
            {btResult?.monthlyReturns && btResult.monthlyReturns.length > 0 && (
              <MonthlyReturnsHeatmap cells={btResult.monthlyReturns} />
            )}
          </div>
        )}

        {view === 'mfe' && (
          <div className="space-y-2">
            {!btResult?.mfeOptimalR || btResult.mfeOptimalR.sampleSize === 0 ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Chạy Backtest trước để tính bảng phân phối thực nghiệm <strong>Max R (MFE)</strong> chuẩn Nukida và chọn đích chốt lời <strong>Optimal Fixed R</strong>.
              </div>
            ) : (
              <>
                <div className="flex flex-wrap items-center gap-4 p-2 rounded text-[11.5px] tabular-nums" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <span>Mẫu thống kê: <strong>{btResult.mfeOptimalR.sampleSize} lệnh</strong> (cắt trần 10R chống ngoại lai)</span>
                  <span>Đích Fixed R tối ưu: <strong className="text-[#089981]">{btResult.mfeOptimalR.optimalTargetR.toFixed(1)}R</strong></span>
                  <span>Kỳ vọng ròng tối đa: <strong style={{ color: btResult.mfeOptimalR.maxExpectedNetR >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>{btResult.mfeOptimalR.maxExpectedNetR >= 0 ? '+' : ''}{btResult.mfeOptimalR.maxExpectedNetR.toFixed(2)}R / lệnh</strong></span>
                  <span>Trung vị MFE: <strong>{btResult.mfeOptimalR.medianMfeR.toFixed(2)}R</strong></span>
                </div>
                <table className="tv-table tabular-nums">
                  <thead>
                    <tr>
                      <th scope="col">Mục tiêu chốt lời (Fixed R)</th>
                      <th scope="col" className="text-right">Số lệnh chạm đích</th>
                      <th scope="col" className="text-right">Xác suất chạm (%)</th>
                      <th scope="col" className="text-right">Kỳ vọng Toán học E[R]</th>
                    </tr>
                  </thead>
                  <tbody>
                    {btResult.mfeOptimalR.rows.map((r) => {
                      const isBest = Math.abs(r.targetR - btResult.mfeOptimalR!.optimalTargetR) < 1e-6
                      return (
                        <tr key={r.targetR} style={isBest ? { backgroundColor: 'rgba(8, 153, 129, 0.12)' } : undefined}>
                          <td className="font-bold">
                            {r.targetR.toFixed(1)}R {isBest && <span className="text-[#089981] ml-1">★ Tối ưu</span>}
                          </td>
                          <td className="text-right">{r.hitCount}</td>
                          <td className="text-right">{r.hitRatePct.toFixed(1)}%</td>
                          <td className="text-right font-semibold" style={{ color: r.expectedNetR >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                            {r.expectedNetR >= 0 ? '+' : ''}{r.expectedNetR.toFixed(2)}R
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              </>
            )}
          </div>
        )}

        {view === 'ablation' && (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2 p-2 rounded text-[11px]" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
              <div className="flex flex-wrap items-center gap-1.5">
                <span style={{ color: 'var(--tv-text-secondary)' }}>Chế độ giải phẫu:</span>
                <button
                  type="button"
                  onClick={() => setAblationMode('stack')}
                  className="px-2 py-0.5 rounded text-[10.5px] font-semibold border cursor-pointer"
                  style={{
                    backgroundColor: ablationMode === 'stack' ? '#2962FF' : 'var(--tv-bg-panel)',
                    borderColor: ablationMode === 'stack' ? '#2962FF' : 'var(--tv-border)',
                    color: ablationMode === 'stack' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                  }}
                >
                  Cộng dần từng lớp (Rule Stack)
                </button>
                <button
                  type="button"
                  onClick={() => setAblationMode('leave_one_out')}
                  className="px-2 py-0.5 rounded text-[10.5px] font-semibold border cursor-pointer"
                  style={{
                    backgroundColor: ablationMode === 'leave_one_out' ? '#2962FF' : 'var(--tv-bg-panel)',
                    borderColor: ablationMode === 'leave_one_out' ? '#2962FF' : 'var(--tv-border)',
                    color: ablationMode === 'leave_one_out' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                  }}
                >
                  Tắt thử từng cổng (Leave-One-Out)
                </button>
              </div>
              <button
                type="button"
                disabled={running !== null}
                onClick={() => void handleRunAblation()}
                className="px-2.5 py-1 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              >
                {running === 'ablation' ? 'Đang tách lớp...' : 'Chạy Giải Phẫu Quy Tắc (Ablation)'}
              </button>
            </div>
            {!ablationResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Nhấn &quot;Chạy Giải Phẫu Quy Tắc (Ablation)&quot; để xem bậc thang cộng dần 6 lớp (Naked Trigger → Cấu trúc → VPA → Cổng VNINDEX → Thoát lệnh → Dial mới) hoặc tắt thử từng cổng.
              </div>
            ) : (
              (() => {
                const useStack =
                  ablationMode === 'stack' &&
                  Array.isArray(ablationResult.stackSteps) &&
                  ablationResult.stackSteps.length > 0
                const rows = useStack ? ablationResult.stackSteps! : ablationResult.variants
                const maxPf = Math.max(
                  1.5,
                  ...rows.map((r) => (r.profitFactor != null && Number.isFinite(r.profitFactor) ? r.profitFactor : 0)),
                )
                return (
                  <table className="tv-table tabular-nums">
                    <thead>
                      <tr>
                        <th scope="col">{useStack ? 'Bậc thang Cộng dần Quy tắc (Rule Stack)' : 'Cấu hình Tắt thử (Leave-One-Out)'}</th>
                        <th scope="col" className="text-right">LN Ròng %</th>
                        <th scope="col" className="text-right">{useStack ? 'Δ LN vs Bậc trước' : 'Δ LN vs Đầy đủ'}</th>
                        <th scope="col" className="text-right">Δ PF / Δ Sharpe</th>
                        <th scope="col" className="text-right">Max DD</th>
                        <th scope="col" className="text-right">Số lệnh (Win%)</th>
                        <th scope="col" className="min-w-[140px]">Thanh PF / Sharpe</th>
                      </tr>
                    </thead>
                    <tbody>
                      {rows.map((v, idx) => {
                        const dRet = useStack ? (v.deltaReturnVsPrevPct ?? 0) : v.deltaReturnVsFullPct
                        const dPf = v.deltaPfVsPrev ?? null
                        const dSh = v.deltaSharpeVsPrev ?? null
                        const pfVal = v.profitFactor != null && Number.isFinite(v.profitFactor) ? v.profitFactor : 0
                        const barWidthPct = Math.max(4, Math.min(100, (pfVal / maxPf) * 100))
                        const isFirstStep = useStack && idx === 0
                        return (
                          <tr key={v.variantId}>
                            <td className="font-semibold">{v.labelVi}</td>
                            <td className="text-right font-bold" style={{ color: v.totalReturnPct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                              {v.totalReturnPct >= 0 ? '+' : ''}{v.totalReturnPct.toFixed(2)}%
                            </td>
                            <td
                              className="text-right font-semibold"
                              style={{
                                color: isFirstStep
                                  ? 'var(--tv-text-secondary)'
                                  : dRet >= 0
                                    ? 'var(--tv-up)'
                                    : 'var(--tv-down)',
                              }}
                            >
                              {isFirstStep ? 'Gốc' : `${dRet >= 0 ? '+' : ''}${dRet.toFixed(2)}%`}
                            </td>
                            <td className="text-right text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                              {isFirstStep ? (
                                '—'
                              ) : (
                                <>
                                  <span style={{ color: dPf == null ? undefined : dPf >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                                    {dPf != null ? `${dPf >= 0 ? '+' : ''}${dPf.toFixed(2)}` : '—'}
                                  </span>
                                  {' / '}
                                  <span style={{ color: dSh == null ? undefined : dSh >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                                    {dSh != null ? `${dSh >= 0 ? '+' : ''}${dSh.toFixed(2)}` : '—'}
                                  </span>
                                </>
                              )}
                            </td>
                            <td className="text-right text-[#F23645]">-{v.maxDrawdownPct.toFixed(2)}%</td>
                            <td className="text-right">
                              <strong>{v.numTrades}</strong> lệnh ({v.winRatePct.toFixed(1)}%)
                            </td>
                            <td>
                              <div className="flex items-center gap-1.5">
                                <div className="flex-1 h-2 rounded overflow-hidden" style={{ backgroundColor: 'var(--tv-hover)' }}>
                                  <div
                                    className="h-full rounded"
                                    style={{
                                      width: `${barWidthPct.toFixed(1)}%`,
                                      backgroundColor: pfVal >= 1.25 ? '#089981' : pfVal >= 1.0 ? '#F59E0B' : '#F23645',
                                    }}
                                  />
                                </div>
                                <span className="text-[10.5px] whitespace-nowrap">
                                  PF {v.profitFactor != null ? v.profitFactor.toFixed(2) : '—'} · SR{' '}
                                  {v.sharpeRatio != null ? v.sharpeRatio.toFixed(2) : '—'}
                                </span>
                              </div>
                            </td>
                          </tr>
                        )
                      })}
                    </tbody>
                  </table>
                )
              })()
            )}
          </div>
        )}

        {view === 'six_part' && (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-2.5 p-2 rounded text-[11px]" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
              <label className="flex items-center gap-1">
                <span>Kho cổ phiếu gốc:</span>
                <input
                  type="number"
                  step={600}
                  value={sixPartShares}
                  onChange={(e) => setSixPartShares(e.target.value)}
                  className="w-20 px-1.5 py-0.5 rounded text-center tabular-nums no-spinner"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                />
              </label>
              <label className="flex items-center gap-1">
                <span>Tỷ lệ Giữ kho / Xoay vòng:</span>
                <select
                  value={sixPartCore}
                  onChange={(e) => setSixPartCore(e.target.value as '4' | '5')}
                  className="px-2 py-0.5 rounded"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                >
                  <option value="4">4/6 Kho Lõi + 2/6 Đảo kho</option>
                  <option value="5">5/6 Kho Lõi + 1/6 Đảo kho</option>
                </select>
              </label>
              <button
                type="button"
                disabled={running !== null}
                onClick={() => void handleRunSixPart()}
                className="px-2.5 py-1 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              >
                {running === 'six_part' ? 'Đang mô phỏng...' : 'Mô Phỏng Đảo Kho 6 Phần vs Buy & Hold'}
              </button>
            </div>
            {!sixPartResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Mô phỏng phương pháp <strong>Đảo Kho 6 Phần QMV</strong>: giữ nguyên 4–5/6 cổ phiếu dài hạn, lướt 1–2/6 hạ giá vốn và cover bắt buộc khi vượt cản.
              </div>
            ) : (
              <div className="space-y-2 tabular-nums text-[11px]">
                <div className="grid grid-cols-2 md:grid-cols-5 gap-2">
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Kho Lõi / Đảo</div>
                    <div className="font-bold">{sixPartResult.coreShares.toLocaleString('en-US')} / {sixPartResult.rotatingShares.toLocaleString('en-US')} CP</div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Alpha vs Buy & Hold</div>
                    <div className="font-bold text-[14px]" style={{ color: sixPartResult.alphaVsBuyHoldPct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                      {sixPartResult.alphaVsBuyHoldPct >= 0 ? '+' : ''}{sixPartResult.alphaVsBuyHoldPct.toFixed(2)}%
                    </div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Tiền đút túi hạ giá vốn</div>
                    <div className="font-bold">{Math.round(sixPartResult.netPocketCashGenerated).toLocaleString('en-US')} đ</div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Vòng đảo hoàn tất</div>
                    <div className="font-bold">{sixPartResult.completedRotations} vòng · Giữ {sixPartResult.finalSharesHeld.toLocaleString('en-US')} CP</div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Max DD (Đảo vs B&H)</div>
                    <div className="font-bold text-[#F23645]">-{sixPartResult.maxDrawdownPct.toFixed(1)}% vs -{sixPartResult.buyHoldMaxDrawdownPct.toFixed(1)}%</div>
                  </div>
                </div>
                {sixPartResult.events.length > 0 && (
                  <table className="tv-table">
                    <thead>
                      <tr>
                        <th>Nến</th>
                        <th>Hành động</th>
                        <th className="text-right">KL</th>
                        <th className="text-right">Giá khớp</th>
                        <th className="text-right">Tiền tích lũy</th>
                        <th>Diễn giải QMV</th>
                      </tr>
                    </thead>
                    <tbody>
                      {sixPartResult.events.slice(-12).map((ev, idx) => (
                        <tr key={`${ev.barIndex}_${idx}`}>
                          <td>#{ev.barIndex}</td>
                          <td className="font-bold" style={{ color: ev.action === 'SELL_ROTATE' ? 'var(--tv-warn-text)' : '#089981' }}>{ev.action}</td>
                          <td className="text-right">{ev.shares.toLocaleString('en-US')}</td>
                          <td className="text-right">{ev.execPrice.toLocaleString('en-US', { maximumFractionDigits: 1 })}</td>
                          <td className="text-right">{Math.round(ev.pocketCashAfter).toLocaleString('en-US')}</td>
                          <td>{ev.noteVi}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            )}
          </div>
        )}

        {view === 'derivatives' && (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2 p-2 rounded text-[11px]" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
              <span style={{ color: 'var(--tv-text-secondary)' }}>
                Playbook <strong>S11 Phái Sinh / Crypto 2 Chiều (T+0)</strong>: Căn chỉnh nhân quả <code>HTF Medio Keylevel</code> × <code>LTF Nukida 123BO</code>, định cỡ 1% NAV/1R, dời BE +1R, cầu dao -2R/ngày.
              </span>
              <div className="flex items-center gap-1.5 shrink-0">
                <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                  <span>Khung LTF / HTF:</span>
                  <select
                    aria-label="Chọn cặp khung LTF / HTF cho S11"
                    value={s11Pair}
                    onChange={(e) => setS11Pair(e.target.value as typeof s11Pair)}
                    className="px-1.5 py-0.5 rounded text-[10.5px] font-semibold"
                    style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                  >
                    <option value="15m_1H">15m + 1H (Intraday)</option>
                    <option value="5m_15m">5m + 15m (Scalp)</option>
                    <option value="1H_1D">1H + 1D (Swing)</option>
                    <option value="1D_1W">1D + 1W (Offline / Dài hơn)</option>
                  </select>
                </label>
                <button
                  type="button"
                  disabled={running !== null}
                  onClick={() => void handleRunDerivatives()}
                  className="px-2.5 py-1 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
                >
                  {running === 'deriv' ? 'Đang chạy S11...' : `Chạy S11 2 Chiều (${isVnStock ? 'HNX:VN30F1!' : activePane.ticker})`}
                </button>
              </div>
            </div>
            {!derivResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Nhấn nút chạy để kiểm định hệ thống Phái sinh <code>VN30F1M</code> (hệ số 100.000đ/điểm) hoặc Crypto <code>T+0</code> 2 chiều Long &amp; Short.
              </div>
            ) : (
              <div className="grid grid-cols-2 md:grid-cols-6 gap-2 tabular-nums text-[11px]">
                <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>LN Ròng S11</div>
                  <div className="font-bold text-[14px]" style={{ color: derivResult.tearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                    {derivResult.tearsheet.total_return_pct >= 0 ? '+' : ''}{derivResult.tearsheet.total_return_pct.toFixed(2)}%
                  </div>
                </div>
                <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Long / Short</div>
                  <div className="font-bold">{derivResult.longTrades}L / {derivResult.shortTrades}S</div>
                </div>
                <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Win Rate · PF</div>
                  <div className="font-bold">{derivResult.tearsheet.win_rate_pct.toFixed(1)}% · {derivResult.tearsheet.profit_factor != null ? derivResult.tearsheet.profit_factor.toFixed(2) : '—'}</div>
                </div>
                <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Dời BE +1R</div>
                  <div className="font-bold text-[#089981]">{derivResult.breakevenShifts} lần</div>
                </div>
                <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Hủy Limit ≥1.5R</div>
                  <div className="font-bold">{derivResult.cancelledRunawayLimits} lệnh</div>
                </div>
                <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                  <div style={{ color: 'var(--tv-text-secondary)' }}>Cầu dao -2R/ngày</div>
                  <div className="font-bold" style={{ color: 'var(--tv-warn-text)' }}>{derivResult.circuitBreakerDays} phiên</div>
                </div>
              </div>
            )}
          </div>
        )}

        {view === 'trades' && (
          <table className="tv-table tabular-nums">
            <caption className="sr-only-live">Danh sách lệnh Backtest — nhấp để cuộn biểu đồ</caption>
            <thead>
              <tr>
                <th scope="col">#</th>
                <th scope="col">Chiều</th>
                <th scope="col">Ngày vào (Nhấp xem nến)</th>
                <th scope="col">Giá vào</th>
                <th scope="col">Ngày ra</th>
                <th scope="col">Giá ra</th>
                <th scope="col">Net PnL</th>
                <th scope="col">%</th>
                <th scope="col">MAE / MFE</th>
                <th scope="col">Lý do thoát</th>
              </tr>
            </thead>
            <tbody>
              {(btResult?.trades ?? []).length === 0 ? (
                <tr>
                  <td colSpan={10} className="text-center py-6" style={{ color: 'var(--tv-text-secondary)' }}>
                    Chạy Backtest để xem danh sách lệnh chi tiết.
                  </td>
                </tr>
              ) : (
                btResult!.trades.map((tr) => (
                  /* unslop-anything-ignore clickable-div */
                  <tr
                    key={tr.tradeId}
                    className="cursor-pointer"
                    onClick={() => scrollActiveChartToTimestamp(tr.entryTimestampMs)}
                    title="Nhấp để cuộn biểu đồ chính tới đúng cây nến vào lệnh"
                  >
                    <td>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation()
                          scrollActiveChartToTimestamp(tr.entryTimestampMs)
                        }}
                        className="bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                      >
                        #{tr.tradeId}
                      </button>
                    </td>
                    <td style={{ color: tr.side === 'LONG' ? 'var(--tv-up)' : 'var(--tv-down)', fontWeight: 600 }}>
                      {tr.side}
                    </td>
                    <td className="text-[#2962FF] underline">
                      {new Date(tr.entryTimestampMs).toLocaleDateString('vi-VN', {
                        year: 'numeric',
                        month: '2-digit',
                        day: '2-digit',
                        timeZone: 'Asia/Ho_Chi_Minh',
                      })}
                    </td>
                    <td>{tr.entryPrice.toLocaleString('en-US')}</td>
                    <td>
                      {new Date(tr.exitTimestampMs).toLocaleDateString('vi-VN', {
                        year: 'numeric',
                        month: '2-digit',
                        day: '2-digit',
                        timeZone: 'Asia/Ho_Chi_Minh',
                      })}
                    </td>
                    <td>{tr.exitPrice.toLocaleString('en-US')}</td>
                    <td style={{ color: tr.netPnl >= 0 ? 'var(--tv-up)' : 'var(--tv-down)', fontWeight: 600 }}>
                      {Math.round(tr.netPnl).toLocaleString('en-US')}
                    </td>
                    <td style={{ color: tr.returnPct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                      {tr.returnPct >= 0 ? '+' : ''}
                      {tr.returnPct.toFixed(2)}%
                    </td>
                    <td>
                      <span style={{ color: 'var(--tv-down)' }}>{tr.maePct.toFixed(1)}%</span> /{' '}
                      <span style={{ color: 'var(--tv-up)' }}>+{tr.mfePct.toFixed(1)}%</span>
                    </td>
                    <td>{tr.exitReason}</td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        )}

        {view === 'portfolio' && (
          <div role="tabpanel" className="space-y-2.5">
            <div
              className="flex flex-wrap items-center gap-2 p-2 rounded text-[11px]"
              style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
            >
              <label className="flex items-center gap-1.5" style={{ color: 'var(--tv-text-secondary)' }}>
                <span>Phân nhóm kiểm định:</span>
                <select
                  aria-label="Chọn Rổ / Nhóm Dòng tiền / Ngành QMV"
                  value={portfolioTarget}
                  onChange={(e) => setPortfolioTarget(e.target.value)}
                  className="px-2 py-0.5 rounded text-[11px] font-semibold"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                >
                  <optgroup label="Phân nhóm Chuẩn QMV (Rổ · Dòng tiền · Ngành)">
                    {QMV_PORTFOLIO_GROUPS.map((g) => (
                      <option key={g.value} value={g.value}>
                        {g.label}
                      </option>
                    ))}
                  </optgroup>
                  <optgroup label="Watchlist Cá Nhân">
                    {watchlists.map((w) => (
                      <option key={w.id} value={w.id}>
                        {w.name} ({w.tickers.length} mã)
                      </option>
                    ))}
                  </optgroup>
                </select>
              </label>

              <label className="flex items-center gap-1.5" style={{ color: 'var(--tv-text-secondary)' }}>
                <span>Phân bổ vốn:</span>
                <select
                  aria-label="Phương pháp phân bổ tỷ trọng danh mục"
                  value={portfolioWeighting}
                  onChange={(e) =>
                    setPortfolioWeighting(e.target.value as 'equal' | 'inverse_vol' | 'active_leaders')
                  }
                  className="px-2 py-0.5 rounded text-[11px]"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                >
                  <option value="active_leaders">Tập trung Vị thế Đang Mở (Max 6 mã dẫn dắt)</option>
                  <option value="equal">Tỷ trọng đều cố định (1/N)</option>
                  <option value="inverse_vol">Nghịch đảo biến động (1/σ · 20 phiên)</option>
                </select>
              </label>

              <button
                type="button"
                disabled={running !== null}
                onClick={() => void handleRunPortfolio()}
                className="flex items-center gap-1 px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50"
              >
                <Briefcase className="w-3 h-3" />
                <span>{running === 'pf' ? 'Đang chạy...' : 'Chạy Kiểm Định Phân Nhóm'}</span>
              </button>

              {portfolioResult && (
                <div className="flex flex-wrap items-center gap-3 ml-auto tabular-nums">
                  <span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>LN Nhóm: </span>
                    <strong style={{ color: portfolioResult.tearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                      {portfolioResult.tearsheet.total_return_pct >= 0 ? '+' : ''}
                      {portfolioResult.tearsheet.total_return_pct.toFixed(2)}%
                    </strong>
                  </span>
                  <span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>CAGR: </span>
                    <strong>
                      {portfolioResult.tearsheet.cagr_pct != null
                        ? `${portfolioResult.tearsheet.cagr_pct.toFixed(2)}%`
                        : '—'}
                    </strong>
                  </span>
                  <span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>Max DD: </span>
                    <strong style={{ color: 'var(--tv-down)' }}>-{portfolioResult.tearsheet.max_drawdown_pct.toFixed(2)}%</strong>
                  </span>
                  <span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>Sharpe: </span>
                    <strong>
                      {portfolioResult.tearsheet.sharpe_ratio != null
                        ? portfolioResult.tearsheet.sharpe_ratio.toFixed(2)
                        : '—'}
                    </strong>
                  </span>
                </div>
              )}
            </div>

            {!portfolioResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Chọn Rổ QMV30, QMV60, Nhóm Dòng tiền (DT1/DT2/DT3) hoặc từng Ngành QMV để kiểm định chiến lược đa mã trên dữ liệu lịch sử sàn VN <code>sumi_market.db</code>.
              </div>
            ) : (
              <div className="grid grid-cols-1 lg:grid-cols-[1fr_1.15fr] gap-2.5">
                <div
                  className="rounded p-2 flex flex-col min-h-[155px]"
                  style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                >
                  <div className="flex items-center justify-between text-[10.5px] mb-1" style={{ color: 'var(--tv-text-secondary)' }}>
                    <span>
                      Đường cong vốn Nhóm ({portfolioResult.constituentCount} mã · {portfolioResult.weightingLabel})
                    </span>
                    <span>{portfolioResult.presetLabel}</span>
                  </div>
                  <div className="flex-1 min-h-0">
                    <EquityAndDrawdownChart points={portfolioResult.equityCurve} />
                  </div>
                  {portfolioResult.survivorBiasCaveat && (
                    <div className="mt-1 text-[10px]" style={{ color: 'var(--tv-vn-ref)' }}>
                      Lưu ý: {portfolioResult.survivorBiasCaveat}
                    </div>
                  )}
                </div>

                <div
                  className="rounded overflow-auto max-h-[210px] tv-scroll"
                  style={{ border: '1px solid var(--tv-border)' }}
                >
                  <table className="tv-table tabular-nums">
                    <caption className="sr-only-live">Đóng góp từng mã trong Phân nhóm QMV</caption>
                    <thead>
                      <tr>
                        <th scope="col">Mã</th>
                        <th scope="col" className="text-right">Tỷ trọng</th>
                        <th scope="col" className="text-right">LN độc lập</th>
                        <th scope="col" className="text-right">Max DD</th>
                        <th scope="col" className="text-right">Đóng góp LN</th>
                        <th scope="col" className="text-right">Lệnh</th>
                      </tr>
                    </thead>
                    <tbody>
                      {portfolioResult.constituents.map((c) => (
                        /* unslop-anything-ignore clickable-div */
                        <tr
                          key={c.instrument_id}
                          className="cursor-pointer"
                          onClick={() => setActiveTicker(c.instrument_id || c.symbol)}
                          title={`Nhấp để mở biểu đồ ${c.instrument_id}`}
                        >
                          <td className="font-bold text-[#2962FF]">
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                setActiveTicker(c.instrument_id || c.symbol)
                              }}
                              className="bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                            >
                              {c.symbol}
                            </button>
                          </td>
                          <td className="text-right">{c.final_weight_pct.toFixed(1)}%</td>
                          <td
                            className="text-right font-semibold"
                            style={{ color: c.standalone_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                          >
                            {c.standalone_return_pct >= 0 ? '+' : ''}
                            {c.standalone_return_pct.toFixed(2)}%
                          </td>
                          <td className="text-right" style={{ color: 'var(--tv-down)' }}>
                            -{c.standalone_max_dd_pct.toFixed(1)}%
                          </td>
                          <td
                            className="text-right font-semibold"
                            style={{ color: c.weighted_return_contribution_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                          >
                            {c.weighted_return_contribution_pct >= 0 ? '+' : ''}
                            {c.weighted_return_contribution_pct.toFixed(2)}%
                          </td>
                          <td className="text-right">{c.num_trades}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}
          </div>
        )}

        {view === 'wfo' && (
          <div className="space-y-2">
            {/* Configurable WFO Controls */}
            <div
              className="flex flex-wrap items-center gap-2 p-2 rounded text-[11px]"
              style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
            >
              <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                <span>Số Fold (2–8):</span>
                <input
                  type="number"
                  min={2}
                  max={8}
                  value={wfoFolds}
                  onChange={(e) => setWfoFolds(e.target.value)}
                  className="w-12 px-1 py-0.5 rounded text-center tabular-nums no-spinner"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                />
              </label>
              <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
                <span>Tỷ lệ IS %:</span>
                <input
                  type="number"
                  min={50}
                  max={85}
                  value={wfoIsRatio}
                  onChange={(e) => setWfoIsRatio(e.target.value)}
                  className="w-12 px-1 py-0.5 rounded text-center tabular-nums no-spinner"
                  style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
                />
              </label>
              <label className="inline-flex items-center gap-1 cursor-pointer" style={{ color: 'var(--tv-text-secondary)' }}>
                <input type="checkbox" checked={wfoAnchored} onChange={(e) => setWfoAnchored(e.target.checked)} className="m-0" />
                <span>Anchored WFO</span>
              </label>
              <button
                type="button"
                disabled={running !== null}
                onClick={() => void handleRunWfo()}
                className="px-2.5 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              >
                {running === 'wfo' ? 'Đang chạy...' : 'Chạy WFO'}
              </button>
            </div>

            {!wfoResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Nhấn "Chạy WFO" để chạy tối ưu hóa Walk-Forward Out-of-Sample chống Overfitting trên lưới tham số QMV.
              </div>
            ) : (
              <>
                <div className="flex flex-wrap items-center gap-4 text-[11.5px] tabular-nums">
                  <span className="px-2 py-0.5 rounded font-bold bg-[#2962FF] text-white">
                    {wfoResult.verdictLabel}
                  </span>
                  <span>
                    Fold có lãi: <strong>{wfoResult.profitableFolds}/{wfoResult.foldCount}</strong>
                  </span>
                  <span>
                    Pardo WFE: <strong>{wfoResult.wfePct != null ? `${wfoResult.wfePct.toFixed(1)}%` : '—'}</strong>
                  </span>
                  <span>
                    Độ ổn định tham số: <strong>{wfoResult.paramStabilityPct.toFixed(1)}%</strong>
                  </span>
                  <span>
                    OOS Stitched Return:{' '}
                    <strong
                      style={{
                        color: wfoResult.stitchedOosTearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)',
                      }}
                    >
                      {wfoResult.stitchedOosTearsheet.total_return_pct >= 0 ? '+' : ''}
                      {wfoResult.stitchedOosTearsheet.total_return_pct.toFixed(2)}%
                    </strong>
                  </span>
                  {wfoResult.fullWindowIllusionReturnPct != null && (
                    <span>
                      Ảo giác Tối ưu Toàn kỳ:{' '}
                      <strong className="text-[#F59E0B]">
                        {wfoResult.fullWindowIllusionReturnPct >= 0 ? '+' : ''}
                        {wfoResult.fullWindowIllusionReturnPct.toFixed(2)}%
                      </strong>
                    </span>
                  )}
                  <span>
                    Độ suy hao ngoài mẫu (Degradation %):{' '}
                    <strong
                      style={{
                        color:
                          wfoResult.returnDegradationPct == null
                            ? 'var(--tv-text-secondary)'
                            : wfoResult.returnDegradationPct <= 35
                              ? 'var(--tv-up)'
                              : wfoResult.returnDegradationPct <= 65
                                ? 'var(--tv-warn-text)'
                                : 'var(--tv-down)',
                      }}
                    >
                      {wfoResult.returnDegradationPct != null
                        ? `${wfoResult.returnDegradationPct.toFixed(1)}%`
                        : '—'}
                    </strong>
                  </span>
                </div>
                <div className="rounded p-1.5" style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}>
                  {wfoResult.fullWindowBestIsCurve && wfoResult.fullWindowBestIsCurve.length >= 2 && (
                    <div className="flex items-center justify-end gap-3 text-[10px] px-1 pb-0.5" style={{ color: 'var(--tv-text-secondary)' }}>
                      <span>━ Stitched Blind OOS</span>
                      <span className="text-[#F59E0B]">┅ Ảo giác Tối ưu Toàn kỳ (Full-IS)</span>
                    </div>
                  )}
                  <div className="h-[112px]">
                    <EquityAndDrawdownChart
                      points={wfoResult.stitchedOosCurve}
                      referencePoints={wfoResult.fullWindowBestIsCurve}
                    />
                  </div>
                </div>
                {/* Full Per-Fold Breakdown Table */}
                {wfoResult.folds.length > 0 && (
                  <div className="rounded overflow-auto max-h-[160px] tv-scroll" style={{ border: '1px solid var(--tv-border)' }}>
                    <table className="tv-table tabular-nums">
                      <thead>
                        <tr>
                          <th scope="col">Fold</th>
                          <th scope="col">Cửa sổ IS / OOS</th>
                          <th scope="col">Bộ tham số thắng IS</th>
                          <th scope="col" className="text-right">IS %</th>
                          <th scope="col" className="text-right">OOS %</th>
                          <th scope="col" className="text-right">OOS Sharpe</th>
                          <th scope="col" className="text-right">OOS DD</th>
                        </tr>
                      </thead>
                      <tbody>
                        {wfoResult.folds.map((f) => (
                          <tr key={f.fold_index}>
                            <td>#{f.fold_index + 1}</td>
                            <td>
                              {f.is_start_bar}..{f.is_end_bar} / {f.oos_start_bar}..{f.oos_end_bar}
                            </td>
                            <td className="font-medium">{f.winning_label}</td>
                            <td className="text-right" style={{ color: f.is_tearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                              {f.is_tearsheet.total_return_pct >= 0 ? '+' : ''}{f.is_tearsheet.total_return_pct.toFixed(1)}%
                            </td>
                            <td className="text-right font-semibold" style={{ color: f.oos_tearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                              {f.oos_tearsheet.total_return_pct >= 0 ? '+' : ''}{f.oos_tearsheet.total_return_pct.toFixed(1)}%
                            </td>
                            <td className="text-right">
                              {f.oos_tearsheet.sharpe_ratio != null ? f.oos_tearsheet.sharpe_ratio.toFixed(2) : '—'}
                            </td>
                            <td className="text-right text-[#F23645]">-{f.oos_tearsheet.max_drawdown_pct.toFixed(1)}%</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </>
            )}
          </div>
        )}

        {view === 'mc' && (
          <div className="space-y-2">
            {!mcResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Nhấn "Monte Carlo" để chạy 2,000 kịch bản Bootstrap SplitMix64 đánh giá rủi ro đuôi (VaR95 / CVaR95) & vẽ Nón phân vị.
              </div>
            ) : !mcResult.metrics ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-vn-ref)' }}>
                Không đủ số lệnh mẫu để chạy Monte Carlo ({mcResult.statusReason})
              </div>
            ) : (
              <>
                <div className="grid grid-cols-2 md:grid-cols-5 gap-2 tabular-nums text-[11.5px]">
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Xác suất có lãi</div>
                    <div className="text-[15px] font-bold" style={{ color: 'var(--tv-up)' }}>
                      {mcResult.metrics.prob_of_profit_pct.toFixed(1)}%
                    </div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Xác suất sụt &gt;50%</div>
                    <div className="text-[15px] font-bold" style={{ color: 'var(--tv-down)' }}>
                      {mcResult.metrics.prob_of_ruin_pct.toFixed(2)}%
                    </div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Lợi nhuận P50 (Trung vị)</div>
                    <div className="text-[15px] font-bold">
                      {mcResult.metrics.terminal_return_pct.p50 >= 0 ? '+' : ''}
                      {mcResult.metrics.terminal_return_pct.p50.toFixed(2)}%
                    </div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Biên P5 — P95</div>
                    <div className="text-[13px] font-bold">
                      <span style={{ color: 'var(--tv-down)' }}>{mcResult.metrics.terminal_return_pct.p5.toFixed(1)}%</span>
                      {' .. '}
                      <span style={{ color: 'var(--tv-up)' }}>+{mcResult.metrics.terminal_return_pct.p95.toFixed(1)}%</span>
                    </div>
                  </div>
                  <div className="p-2 rounded" style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}>
                    <div style={{ color: 'var(--tv-text-secondary)' }}>Max DD VaR95 / CVaR95</div>
                    <div className="text-[13px] font-bold" style={{ color: 'var(--tv-down)' }}>
                      -{mcResult.metrics.max_drawdown_var_95_pct.toFixed(1)}% / -{mcResult.metrics.max_drawdown_cvar_95_pct.toFixed(1)}%
                    </div>
                  </div>
                </div>
                {mcResult.checkpointEnvelopes.length >= 2 && (
                  <div className="rounded p-2" style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}>
                    <div className="flex items-center justify-between text-[10.5px] mb-1" style={{ color: 'var(--tv-text-secondary)' }}>
                      <span>Biểu đồ Quạt Monte Carlo ({mcResult.simulations.toLocaleString('en-US')} kịch bản · P5–P95 ngoài / P25–P75 lõi / P50 trung vị)</span>
                      <span>Mẫu: {mcResult.sampleCount} lệnh</span>
                    </div>
                    <MonteCarloFanChart
                      envelopes={mcResult.checkpointEnvelopes}
                      initialCash={Number(initialCash) || 500_000_000}
                    />
                  </div>
                )}
              </>
            )}
          </div>
        )}

        {view === 'sweep' && (
          <div className="space-y-2">
            <div className="flex items-center gap-2 text-[11px]">
              <span style={{ color: 'var(--tv-text-secondary)' }}>Xếp hạng theo:</span>
              <select
                value={rankMetric}
                onChange={(e) => setRankMetric(e.target.value as typeof rankMetric)}
                className="px-2 py-0.5 rounded"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              >
                <option value="sharpe">Sharpe Ratio</option>
                <option value="return">Tổng Lợi nhuận %</option>
                <option value="calmar">Calmar Ratio</option>
                <option value="profit_factor">Profit Factor</option>
              </select>
              <button
                type="button"
                disabled={running !== null}
                onClick={() => void handleRunSweep()}
                className="px-2.5 py-0.5 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              >
                {running === 'sweep' ? 'Đang quét...' : 'Chạy Quét Lưới Tham Số'}
              </button>
            </div>
            {!sweepResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Nhấn "Chạy Quét Lưới Tham Số" để tự động so sánh các tổ hợp tham số cho chiến lược đang chọn.
              </div>
            ) : (
              <>
                {(() => {
                  const rets = sweepResult.variants.map((v) => v.tearsheet.total_return_pct).sort((a, b) => a - b)
                  const totalV = sweepResult.plateau?.total_variants ?? rets.length
                  const profV =
                    sweepResult.plateau?.profitable_variants ?? rets.filter((r) => r > 0).length
                  const profPct =
                    sweepResult.plateau?.profitable_variants_pct ??
                    (totalV > 0 ? (profV / totalV) * 100 : 0)
                  const mid = Math.floor(rets.length / 2)
                  const fallbackMedian =
                    rets.length === 0
                      ? 0
                      : rets.length % 2 === 0
                        ? 0.5 * (rets[mid - 1] + rets[mid])
                        : rets[mid]
                  const medianRet = sweepResult.plateau?.median_return_pct ?? fallbackMedian
                  const passed =
                    sweepResult.plateau?.plateau_passed ?? (profPct >= 65 && medianRet > 0)

                  return (
                    <div
                      className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 rounded text-[11px] tabular-nums"
                      style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
                    >
                      <span>
                        Độ bền Cao nguyên (Plateau):{' '}
                        <strong>
                          {profV}/{totalV} cấu hình có lãi ({profPct.toFixed(1)}%)
                        </strong>{' '}
                        · Trung vị{' '}
                        <strong style={{ color: medianRet >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                          {medianRet >= 0 ? '+' : ''}
                          {medianRet.toFixed(2)}%
                        </strong>
                      </span>
                      <span
                        className="px-2 py-0.5 rounded text-[10px] font-bold"
                        style={
                          passed
                            ? { backgroundColor: 'rgba(8, 153, 129, 0.16)', color: '#089981' }
                            : { backgroundColor: 'rgba(242, 54, 69, 0.16)', color: '#F23645' }
                        }
                      >
                        {passed ? 'CAO NGUYÊN BỀN (>=65%)' : 'CẢNH BÁO ĐỈNH NHỌN (<65%)'}
                      </span>
                    </div>
                  )
                })()}
                <table className="tv-table tabular-nums">
                <thead>
                  <tr>
                    <th scope="col">#</th>
                    <th scope="col">Tổ hợp tham số</th>
                    <th scope="col" className="text-right">LN %</th>
                    <th scope="col" className="text-right">Max DD</th>
                    <th scope="col" className="text-right">Sharpe</th>
                    <th scope="col" className="text-right">PF</th>
                    <th scope="col" className="text-right">IS / OOS %</th>
                    <th scope="col">Độ bền</th>
                  </tr>
                </thead>
                <tbody>
                  {sweepResult.variants.map((v) => (
                    <tr key={`${v.rank}_${v.label}`}>
                      <td className="font-bold">#{v.rank}</td>
                      <td className="font-medium">{v.label}</td>
                      <td className="text-right font-semibold" style={{ color: v.tearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                        {v.tearsheet.total_return_pct >= 0 ? '+' : ''}{v.tearsheet.total_return_pct.toFixed(2)}%
                      </td>
                      <td className="text-right text-[#F23645]">-{v.tearsheet.max_drawdown_pct.toFixed(1)}%</td>
                      <td className="text-right">{v.tearsheet.sharpe_ratio != null ? v.tearsheet.sharpe_ratio.toFixed(2) : '—'}</td>
                      <td className="text-right">{v.tearsheet.profit_factor != null ? v.tearsheet.profit_factor.toFixed(2) : '—'}</td>
                      <td className="text-right">
                        {v.in_sample_return_pct != null ? `${v.in_sample_return_pct.toFixed(0)}%` : '—'} /{' '}
                        {v.out_of_sample_return_pct != null ? `${v.out_of_sample_return_pct.toFixed(0)}%` : '—'}
                      </td>
                      <td>
                        <span className="px-1.5 py-0 rounded text-[10px] font-semibold" style={{ backgroundColor: 'var(--tv-hover)' }}>
                          {v.robustness ?? '—'}
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              </>
            )}
          </div>
        )}

        {view === 'battle' && (
          <div className="space-y-2">
            <div className="flex items-center gap-2 text-[11px]">
              <span style={{ color: 'var(--tv-text-secondary)' }}>Xếp hạng Đấu trường:</span>
              <select
                value={rankMetric}
                onChange={(e) => setRankMetric(e.target.value as typeof rankMetric)}
                className="px-2 py-0.5 rounded"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              >
                <option value="sharpe">Sharpe Ratio</option>
                <option value="return">Tổng Lợi nhuận %</option>
                <option value="calmar">Calmar Ratio</option>
                <option value="profit_factor">Profit Factor</option>
              </select>
              <button
                type="button"
                disabled={running !== null}
                onClick={() => void handleRunBattle()}
                className="px-2.5 py-0.5 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              >
                {running === 'battle' ? 'Đang chạy...' : 'Chạy Đấu Trường 12 Chiến Lược'}
              </button>
            </div>
            {!battleResult ? (
              <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                Chạy Đấu trường Chiến lược để so găng trực tiếp toàn bộ 6 chiến lược QMV + 6 chiến lược Tham chiếu trên {activePane.ticker}.
              </div>
            ) : (
              <table className="tv-table tabular-nums">
                <thead>
                  <tr>
                    <th scope="col">#</th>
                    <th scope="col">Chiến lược</th>
                    <th scope="col" className="text-right">LN %</th>
                    <th scope="col" className="text-right">Max DD</th>
                    <th scope="col" className="text-right">Win%</th>
                    <th scope="col" className="text-right">Sharpe</th>
                    <th scope="col" className="text-right">PF</th>
                    <th scope="col">Độ bền</th>
                    <th scope="col">Chọn</th>
                  </tr>
                </thead>
                <tbody>
                  {battleResult.rows.map((r) => (
                    <tr key={r.presetSlug}>
                      <td className="font-bold">#{r.rank}</td>
                      <td className="font-medium">{r.presetLabel}</td>
                      <td className="text-right font-semibold" style={{ color: r.tearsheet.total_return_pct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}>
                        {r.tearsheet.total_return_pct >= 0 ? '+' : ''}{r.tearsheet.total_return_pct.toFixed(2)}%
                      </td>
                      <td className="text-right text-[#F23645]">-{r.tearsheet.max_drawdown_pct.toFixed(1)}%</td>
                      <td className="text-right">{r.tearsheet.win_rate_pct.toFixed(0)}% ({r.tearsheet.num_trades})</td>
                      <td className="text-right">{r.tearsheet.sharpe_ratio != null ? r.tearsheet.sharpe_ratio.toFixed(2) : '—'}</td>
                      <td className="text-right">{r.tearsheet.profit_factor != null ? r.tearsheet.profit_factor.toFixed(2) : '—'}</td>
                      <td>
                        <span className="px-1.5 py-0 rounded text-[10px] font-semibold" style={{ backgroundColor: 'var(--tv-hover)' }}>
                          {r.robustness ?? '—'}
                        </span>
                      </td>
                      <td>
                        <button
                          type="button"
                          onClick={() => {
                            setPreset(r.presetSlug as StrategyPresetSlug)
                            setView('overview')
                            pushToast('info', `Đã chuyển sang chiến lược ${r.presetLabel}`)
                          }}
                          className="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
                        >
                          Dùng
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
