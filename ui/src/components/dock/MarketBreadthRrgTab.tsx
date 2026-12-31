import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Grid2x2, RefreshCw, Compass } from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type { MarketBreadthRrgResponse, RrgQuadrant, SymbolBreadthRotation } from '../../types/market'

const QUAD_LABELS_VI: Record<RrgQuadrant, string> = {
  Leading: 'Dẫn dắt',
  Weakening: 'Suy yếu',
  Lagging: 'Tụt hậu',
  Improving: 'Cải thiện',
}

const QMV_11_SECTORS: ReadonlyArray<{ code: string; label: string }> = [
  { code: 'BANKING', label: 'Ngân hàng' },
  { code: 'BROKERAGE', label: 'Chứng khoán' },
  { code: 'REAL_ESTATE', label: 'BĐS Dân cư' },
  { code: 'CONSTRUCTION_STEEL', label: 'XD & VLXD / Thép' },
  { code: 'RETAIL', label: 'Bán lẻ' },
  { code: 'TECH_TELECOM', label: 'Công nghệ & Viễn thông' },
  { code: 'INDUSTRIAL_LOGISTICS', label: 'KCN & Cảng / Logistics' },
  { code: 'OIL_GAS_CHEM', label: 'Dầu khí & Hóa chất' },
  { code: 'CONSUMER_FNB', label: 'Thực phẩm & Thủy sản (F&B)' },
  { code: 'UTILITIES_DEFENSIVE', label: 'Điện / Nước / Bảo hiểm / Dược' },
  { code: 'OTHER_CYCLICAL', label: 'Sản xuất & Chu kỳ khác' },
]

const SCOPES = [
  { id: 'PIT_DT1_DT2', label: '★ PIT DT1+DT2' },
  { id: 'ALL_VN', label: 'Toàn VN' },
  { id: 'QMV60', label: 'QMV60' },
  { id: 'QMV30', label: 'QMV30' },
  { id: 'DT1', label: 'DT1' },
  { id: 'HOSE', label: 'HOSE' },
  { id: 'HNX', label: 'HNX' },
  { id: 'UPCOM', label: 'UPCOM' },
] as const

export const RRG_SCOPE_STORAGE_KEY = 'sumi_rrg_scope_v45'

const VALID_RRG_SCOPES: ReadonlySet<string> = new Set(SCOPES.map((s) => s.id))

function resolveRrgBrowserStorage(): Storage | null {
  if (typeof window === 'undefined') return null
  try {
    const ls = window.localStorage
    return ls && typeof ls.getItem === 'function' ? ls : null
  } catch {
    return null
  }
}

export function readInitialRrgScopeV45(
  storage: Pick<Storage, 'getItem'> | null = resolveRrgBrowserStorage(),
): string {
  if (!storage) return 'PIT_DT1_DT2'
  try {
    const saved = storage.getItem(RRG_SCOPE_STORAGE_KEY)?.trim().toUpperCase()
    return saved && VALID_RRG_SCOPES.has(saved) ? saved : 'PIT_DT1_DT2'
  } catch {
    return 'PIT_DT1_DT2'
  }
}

export function persistRrgScopeV45(
  scope: string,
  storage: Pick<Storage, 'setItem'> | null = resolveRrgBrowserStorage(),
): void {
  if (!storage) return
  try {
    storage.setItem(RRG_SCOPE_STORAGE_KEY, scope)
  } catch {
    // ignore quota / sandbox errors
  }
}

const QUAD_COLORS_DARK: Record<RrgQuadrant, string> = {
  Leading: '#089981',
  Weakening: '#FBC02D',
  Lagging: '#F23645',
  Improving: '#2962FF',
}

const QUAD_COLORS_LIGHT: Record<RrgQuadrant, string> = {
  Leading: '#047857',
  Weakening: '#B45309',
  Lagging: '#DC2626',
  Improving: '#1D4ED8',
}

export function resolveRrgQuadrantColors(theme: 'dark' | 'light'): Record<RrgQuadrant, string> {
  return theme === 'light' ? QUAD_COLORS_LIGHT : QUAD_COLORS_DARK
}

export function heatTileStyle(
  theme: 'dark' | 'light',
  mode: 'change' | 'flow',
  changePct: number,
  buyFlowPct: number,
): { backgroundColor: string; color: string } {
  if (theme === 'light') {
    if (mode === 'flow') {
      if (buyFlowPct >= 68) return { backgroundColor: '#047857', color: '#FFFFFF' }
      if (buyFlowPct >= 56) return { backgroundColor: '#D1FAE5', color: '#064E3B' }
      if (buyFlowPct <= 32) return { backgroundColor: '#C81E1E', color: '#FFFFFF' }
      if (buyFlowPct <= 44) return { backgroundColor: '#FEE2E2', color: '#991B1B' }
      return { backgroundColor: '#E2E8F0', color: '#1E293B' }
    }
    if (changePct >= 6.5) return { backgroundColor: '#7E22CE', color: '#FFFFFF' } // Trần tím VN
    if (changePct >= 2.5) return { backgroundColor: '#047857', color: '#FFFFFF' }
    if (changePct > 0.05) return { backgroundColor: '#D1FAE5', color: '#064E3B' }
    if (changePct <= -6.5) return { backgroundColor: '#0E7490', color: '#FFFFFF' } // Sàn xanh lơ VN
    if (changePct <= -2.5) return { backgroundColor: '#C81E1E', color: '#FFFFFF' }
    if (changePct < -0.05) return { backgroundColor: '#FEE2E2', color: '#991B1B' }
    return { backgroundColor: '#FEF3C7', color: '#92400E' } // Tham chiếu vàng
  }

  if (mode === 'flow') {
    if (buyFlowPct >= 68) return { backgroundColor: 'rgba(8, 153, 129, 0.72)', color: '#FFFFFF' }
    if (buyFlowPct >= 56) return { backgroundColor: 'rgba(8, 153, 129, 0.42)', color: '#FFFFFF' }
    if (buyFlowPct <= 32) return { backgroundColor: 'rgba(242, 54, 69, 0.72)', color: '#FFFFFF' }
    if (buyFlowPct <= 44) return { backgroundColor: 'rgba(242, 54, 69, 0.42)', color: '#FFFFFF' }
    return { backgroundColor: 'rgba(120, 123, 134, 0.28)', color: '#FFFFFF' }
  }
  if (changePct >= 6.5) return { backgroundColor: 'rgba(186, 85, 211, 0.78)', color: '#FFFFFF' } // Trần tím VN
  if (changePct >= 2.5) return { backgroundColor: 'rgba(8, 153, 129, 0.72)', color: '#FFFFFF' }
  if (changePct > 0.05) return { backgroundColor: 'rgba(8, 153, 129, 0.40)', color: '#FFFFFF' }
  if (changePct <= -6.5) return { backgroundColor: 'rgba(0, 188, 212, 0.75)', color: '#FFFFFF' } // Sàn xanh lơ VN
  if (changePct <= -2.5) return { backgroundColor: 'rgba(242, 54, 69, 0.72)', color: '#FFFFFF' }
  if (changePct < -0.05) return { backgroundColor: 'rgba(242, 54, 69, 0.40)', color: '#FFFFFF' }
  return { backgroundColor: 'rgba(251, 192, 45, 0.30)', color: '#FFFFFF' } // Tham chiếu vàng
}

export interface RrgLabelPlacement {
  show: boolean
  x: number
  y: number
  textAnchor: 'start' | 'end' | 'middle'
}

export function computeRrgLabelPlacements(
  points: ReadonlyArray<{ id: string; px: number; py: number }>,
  hoveredId: string | null,
  bounds: { minX: number; maxX: number; minY: number; maxY: number },
): Map<string, RrgLabelPlacement> {
  const BOX_W = 44
  const BOX_H = 13
  const occupied: Array<{ left: number; top: number; right: number; bottom: number }> = []
  const result = new Map<string, RrgLabelPlacement>()

  const buildCandidates = (px: number, py: number) => [
    { x: px + 6, y: py + 3.5, textAnchor: 'start' as const, left: px + 5, top: py - 6 },
    { x: px - 6, y: py + 3.5, textAnchor: 'end' as const, left: px - 5 - BOX_W, top: py - 6 },
    { x: px, y: py - 6, textAnchor: 'middle' as const, left: px - BOX_W / 2, top: py - 18 },
    { x: px, y: py + 13, textAnchor: 'middle' as const, left: px - BOX_W / 2, top: py + 3 },
  ]

  const overlaps = (a: { left: number; top: number; right: number; bottom: number }) =>
    occupied.some(
      (b) => a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top,
    )

  const dotBoxes = points.map((p) => ({
    id: p.id,
    left: p.px - 4,
    top: p.py - 4,
    right: p.px + 4,
    bottom: p.py + 4,
  }))

  if (hoveredId) {
    const hov = points.find((p) => p.id === hoveredId)
    if (hov) {
      const cands = buildCandidates(hov.px, hov.py)
      const inBounds =
        cands.find(
          (c) =>
            c.left >= bounds.minX &&
            c.left + BOX_W <= bounds.maxX &&
            c.top >= bounds.minY &&
            c.top + BOX_H <= bounds.maxY,
        ) ?? cands[0]!
      occupied.push({
        left: inBounds.left,
        top: inBounds.top,
        right: inBounds.left + BOX_W,
        bottom: inBounds.top + BOX_H,
      })
      result.set(hov.id, {
        show: true,
        x: inBounds.x,
        y: inBounds.y,
        textAnchor: inBounds.textAnchor,
      })
    }
  }

  for (const pt of points) {
    if (result.has(pt.id)) continue
    const cands = buildCandidates(pt.px, pt.py)
    let chosen: (typeof cands)[number] | null = null
    for (const c of cands) {
      const rect = { left: c.left, top: c.top, right: c.left + BOX_W, bottom: c.top + BOX_H }
      if (
        rect.left < bounds.minX ||
        rect.right > bounds.maxX ||
        rect.top < bounds.minY ||
        rect.bottom > bounds.maxY
      ) {
        continue
      }
      const hitsOtherDot = dotBoxes.some(
        (d) =>
          d.id !== pt.id &&
          rect.left < d.right &&
          rect.right > d.left &&
          rect.top < d.bottom &&
          rect.bottom > d.top,
      )
      if (!hitsOtherDot && !overlaps(rect)) {
        chosen = c
        occupied.push(rect)
        break
      }
    }
    if (chosen) {
      result.set(pt.id, {
        show: true,
        x: chosen.x,
        y: chosen.y,
        textAnchor: chosen.textAnchor,
      })
    } else {
      result.set(pt.id, {
        show: false,
        x: pt.px + 6,
        y: pt.py + 3.5,
        textAnchor: 'start',
      })
    }
  }

  return result
}

function fmtBillion(vnd: number): string {
  if (!Number.isFinite(vnd) || vnd <= 0) return '0 tỷ'
  const bn = vnd / 1_000_000_000
  if (bn >= 1000) return `${(bn / 1000).toFixed(1)} nghìn tỷ`
  return `${bn.toFixed(0)} tỷ`
}

const RrgScatterPlot: React.FC<{
  rotations: SymbolBreadthRotation[]
  selectedQuad: RrgQuadrant | 'ALL'
  theme: 'dark' | 'light'
  tallMode?: boolean
  onSelectSymbol: (ticker: string) => void
}> = ({ rotations, selectedQuad, theme, tallMode = false, onSelectSymbol }) => {
  const containerRef = useRef<HTMLDivElement | null>(null)
  const [cardSize, setCardSize] = useState<{ w: number; h: number }>(() => ({
    w: 560,
    h: tallMode ? 480 : 260,
  }))
  const [hovered, setHovered] = useState<SymbolBreadthRotation | null>(null)
  const quadColors = resolveRrgQuadrantColors(theme)

  useEffect(() => {
    const el = containerRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect
      if (rect && rect.width > 100 && rect.height > 100) {
        setCardSize({ w: Math.round(rect.width), h: Math.round(rect.height) })
      }
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const visible = useMemo(() => {
    const filtered =
      selectedQuad === 'ALL' ? rotations : rotations.filter((r) => r.quadrant === selectedQuad)
    // Show top 60 by traded value; 1:1 CSS-pixel viewBox culls overlapping labels cleanly
    return [...filtered]
      .sort((a, b) => b.traded_value - a.traded_value)
      .slice(0, 60)
  }, [rotations, selectedQuad])

  const W = Math.max(260, cardSize.w)
  const H = Math.max(190, cardSize.h)
  const pad = 28

  const { minX, maxX, minY, maxY } = useMemo(() => {
    let xLo = 96
    let xHi = 104
    let yLo = 96
    let yHi = 104
    for (const r of visible) {
      xLo = Math.min(xLo, r.rs_ratio)
      xHi = Math.max(xHi, r.rs_ratio)
      yLo = Math.min(yLo, r.rs_momentum)
      yHi = Math.max(yHi, r.rs_momentum)
      for (const [tx, ty] of r.trail) {
        xLo = Math.min(xLo, tx)
        xHi = Math.max(xHi, tx)
        yLo = Math.min(yLo, ty)
        yHi = Math.max(yHi, ty)
      }
    }
    const dx = Math.max(2, Math.max(100 - xLo, xHi - 100) * 1.12)
    const dy = Math.max(2, Math.max(100 - yLo, yHi - 100) * 1.12)
    return { minX: 100 - dx, maxX: 100 + dx, minY: 100 - dy, maxY: 100 + dy }
  }, [visible])

  const toX = (v: number) => pad + ((v - minX) / Math.max(1e-6, maxX - minX)) * (W - pad * 2)
  const toY = (v: number) => H - pad - ((v - minY) / Math.max(1e-6, maxY - minY)) * (H - pad * 2)
  const cx = toX(100)
  const cy = toY(100)

  const labelPlacements = useMemo(() => {
    const pts = visible.map((r) => ({
      id: r.instrument_id,
      px: pad + ((r.rs_ratio - minX) / Math.max(1e-6, maxX - minX)) * (W - pad * 2),
      py: H - pad - ((r.rs_momentum - minY) / Math.max(1e-6, maxY - minY)) * (H - pad * 2),
    }))
    return computeRrgLabelPlacements(pts, hovered?.instrument_id ?? null, {
      minX: pad,
      maxX: W - pad,
      minY: pad + 14,
      maxY: H - pad - 14,
    })
  }, [visible, hovered?.instrument_id, minX, maxX, minY, maxY, W, H])

  return (
    <div
      ref={containerRef}
      data-testid="rrg-scatter-card"
      className="relative rounded overflow-hidden h-full min-h-[190px]"
      style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
    >
      <svg viewBox={`0 0 ${W} ${H}`} className="block w-full h-full">
        {/* 4 Quadrant tinted backgrounds */}
        <rect x={cx} y={pad} width={Math.max(0, W - pad - cx)} height={Math.max(0, cy - pad)} fill="rgba(8, 153, 129, 0.08)" />
        <rect x={cx} y={cy} width={Math.max(0, W - pad - cx)} height={Math.max(0, H - pad - cy)} fill="rgba(251, 192, 45, 0.07)" />
        <rect x={pad} y={cy} width={Math.max(0, cx - pad)} height={Math.max(0, H - pad - cy)} fill="rgba(242, 54, 69, 0.08)" />
        <rect x={pad} y={pad} width={Math.max(0, cx - pad)} height={Math.max(0, cy - pad)} fill="rgba(41, 98, 255, 0.08)" />

        {/* Crosshair at (100, 100) */}
        <line x1={cx} y1={pad} x2={cx} y2={H - pad} stroke="var(--tv-border)" strokeDasharray="3 3" />
        <line x1={pad} y1={cy} x2={W - pad} y2={cy} stroke="var(--tv-border)" strokeDasharray="3 3" />

        {/* Quadrant corner labels (Vietnamese, 1:1 11px CSS pixels) */}
        <text x={W - pad - 6} y={pad + 14} textAnchor="end" fontSize="11" fontWeight="700" fill={quadColors.Leading}>
          Dẫn dắt
        </text>
        <text x={W - pad - 6} y={H - pad - 6} textAnchor="end" fontSize="11" fontWeight="700" fill={quadColors.Weakening}>
          Suy yếu
        </text>
        <text x={pad + 6} y={H - pad - 6} textAnchor="start" fontSize="11" fontWeight="700" fill={quadColors.Lagging}>
          Tụt hậu
        </text>
        <text x={pad + 6} y={pad + 14} textAnchor="start" fontSize="11" fontWeight="700" fill={quadColors.Improving}>
          Cải thiện
        </text>

        {/* Trails & Dots */}
        {visible.map((r) => {
          const color = quadColors[r.quadrant] ?? '#64748B'
          const px = toX(r.rs_ratio)
          const py = toY(r.rs_momentum)
          const isHov = hovered?.instrument_id === r.instrument_id
          const lbl = labelPlacements.get(r.instrument_id)
          const pts =
            r.trail.length >= 2
              ? r.trail.map(([tx, ty]) => `${toX(tx).toFixed(1)},${toY(ty).toFixed(1)}`).join(' ')
              : ''
          return (
            <g
              key={r.instrument_id}
              className="cursor-pointer"
              onMouseEnter={() => setHovered(r)}
              onMouseLeave={() => setHovered((cur) => (cur?.instrument_id === r.instrument_id ? null : cur))}
              onClick={() => onSelectSymbol(r.instrument_id)}
            >
              {pts && (
                <polyline
                  points={pts}
                  fill="none"
                  stroke={color}
                  strokeOpacity={isHov ? 0.95 : 0.42}
                  strokeWidth={isHov ? 1.8 : 1.15}
                />
              )}
              <circle
                cx={px}
                cy={py}
                r={isHov ? 5 : 3.5}
                fill={color}
                stroke={theme === 'light' ? '#FFFFFF' : '#0D111A'}
                strokeWidth="1"
              />
              {(isHov || lbl?.show) && (
                <text
                  x={lbl?.x ?? px + 6}
                  y={lbl?.y ?? py + 3.5}
                  textAnchor={lbl?.textAnchor ?? 'start'}
                  fontSize={isHov ? '11.5' : '11'}
                  fontWeight={isHov ? '700' : '600'}
                  fill={isHov ? (theme === 'light' ? '#1E3A8A' : '#FFFFFF') : 'var(--tv-text-primary)'}
                >
                  {r.symbol}
                </text>
              )}
            </g>
          )
        })}

        {/* Axis Captions */}
        <text x={W / 2} y={H - 7} textAnchor="middle" fontSize="11" fill="var(--tv-text-secondary)">
          JdK RS-Ratio (Sức mạnh tương đối vs VNINDEX) →
        </text>
      </svg>

      {hovered && (
        <div
          className="absolute top-2 left-2 px-2 py-1 rounded text-[11px] tabular-nums pointer-events-none shadow-lg"
          style={{
            backgroundColor: 'var(--tv-bg-elevated)',
            border: '1px solid var(--tv-border)',
            color: 'var(--tv-text-primary)',
          }}
        >
          <div className="font-bold">
            {hovered.symbol}{' '}
            <span style={{ color: quadColors[hovered.quadrant] }}>
              ({QUAD_LABELS_VI[hovered.quadrant]})
            </span>
          </div>
          <div>
            Giá: {hovered.last_close.toLocaleString('en-US')} (
            <span style={{ color: hovered.return_1bar_pct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
              {hovered.return_1bar_pct >= 0 ? '+' : ''}
              {hovered.return_1bar_pct.toFixed(2)}%
            </span>
            ) · Dòng tiền Mua: {hovered.buy_flow_ratio_pct.toFixed(0)}%
          </div>
          <div style={{ color: 'var(--tv-text-secondary)' }}>
            RS-Ratio: {hovered.rs_ratio.toFixed(2)} · RS-Mom: {hovered.rs_momentum.toFixed(2)} · Nhấp để mở biểu đồ
          </div>
        </div>
      )}
    </div>
  )
}

export const MarketBreadthRrgTab: React.FC = () => {
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setBottomDockFullTableMode = useWorkspaceStore((s) => s.setBottomDockFullTableMode)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const replay = useWorkspaceStore((s) => s.replay)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const theme = useWorkspaceStore((s) => s.theme)
  const bottomDockFullTableMode = useWorkspaceStore((s) => s.bottomDockFullTableMode)
  const bottomDockMaximized = useWorkspaceStore((s) => s.bottomDockMaximized)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const quadColors = resolveRrgQuadrantColors(theme)

  const storeRrgScope = useWorkspaceStore((s) => s.rrgScope)
  const setStoreRrgScope = useWorkspaceStore((s) => s.setRrgScope)
  const [scope, setScopeState] = useState<string>(() => {
    const fromStore = useWorkspaceStore.getState().rrgScope?.trim().toUpperCase()
    return fromStore && VALID_RRG_SCOPES.has(fromStore) ? fromStore : readInitialRrgScopeV45()
  })
  useEffect(() => {
    const clean = storeRrgScope?.trim().toUpperCase()
    if (clean && VALID_RRG_SCOPES.has(clean) && clean !== scope) {
      setScopeState(clean)
      persistRrgScopeV45(clean)
    }
  }, [storeRrgScope, scope])
  const setScope = useCallback(
    (nextScope: string) => {
      const clean = nextScope.trim().toUpperCase()
      const resolved = VALID_RRG_SCOPES.has(clean) ? clean : 'PIT_DT1_DT2'
      setScopeState(resolved)
      persistRrgScopeV45(resolved)
      setStoreRrgScope(resolved)
    },
    [setStoreRrgScope],
  )
  const [subMode, setSubMode] = useState<'rrg' | 'heatmap'>('rrg')
  const [heatMetric, setHeatMetric] = useState<'change' | 'flow'>('change')
  const [selectedQuad, setSelectedQuad] = useState<RrgQuadrant | 'ALL'>('ALL')
  const [selectedSector, setSelectedSector] = useState<string>('ALL')
  const [loading, setLoading] = useState(false)
  const [data, setData] = useState<MarketBreadthRrgResponse | null>(null)

  const loadData = useCallback(async () => {
    setLoading(true)
    try {
      const resp = await api.getMarketBreadthAndRrg(scope, yumekoAsOf)
      setData(resp)
    } catch (err) {
      pushToast('error', `Lỗi tính Thị trường & RRG: ${String(err)}`)
    } finally {
      setLoading(false)
    }
  }, [scope, yumekoAsOf, pushToast])

  useEffect(() => {
    if (replay?.active && replayPlaying) return
    void loadData()
  }, [loadData, replay?.active, replay?.cutoffTimestampMs, replayPlaying, eodSyncCompletedNonce])

  const snap = data?.snapshot
  const bb = data?.marketBreadthBb
  const nb = data?.nineBallRotation

  const { tickerToSectorMap, sectorFilterOptions } = useMemo(() => {
    const map = new Map<string, string>()
    const countByCode = new Map<string, { label: string; count: number }>()
    for (const sec of data?.sectors ?? []) {
      countByCode.set(sec.sectorCode, { label: sec.sectorLabel, count: sec.stockCount })
      for (const st of sec.stocks) {
        map.set(st.ticker.toUpperCase(), sec.sectorCode)
        map.set(st.symbol.toUpperCase(), sec.sectorCode)
      }
    }
    const opts = QMV_11_SECTORS.map((canonical) => {
      const live = countByCode.get(canonical.code)
      return {
        code: canonical.code,
        label: live?.label ?? canonical.label,
        count: live?.count ?? 0,
      }
    })
    for (const [code, meta] of countByCode.entries()) {
      if (!opts.some((o) => o.code === code)) {
        opts.push({ code, label: meta.label, count: meta.count })
      }
    }
    return { tickerToSectorMap: map, sectorFilterOptions: opts }
  }, [data?.sectors])

  const sectorFilteredRotations = useMemo(() => {
    const base = snap?.rotations ?? []
    if (selectedSector === 'ALL') return base
    return base.filter((r) => {
      const sec =
        tickerToSectorMap.get(r.instrument_id.toUpperCase()) ??
        tickerToSectorMap.get(r.symbol.toUpperCase())
      return sec === selectedSector
    })
  }, [snap?.rotations, selectedSector, tickerToSectorMap])

  const sectorQuadCounts = useMemo<[number, number, number, number]>(() => {
    if (selectedSector === 'ALL' && snap) return snap.quadrant_counts
    const counts: [number, number, number, number] = [0, 0, 0, 0]
    for (const r of sectorFilteredRotations) {
      if (r.quadrant === 'Leading') counts[0] += 1
      else if (r.quadrant === 'Weakening') counts[1] += 1
      else if (r.quadrant === 'Lagging') counts[2] += 1
      else if (r.quadrant === 'Improving') counts[3] += 1
    }
    return counts
  }, [selectedSector, snap, sectorFilteredRotations])

  const selectedSectorLabel = useMemo(() => {
    if (selectedSector === 'ALL') return null
    return sectorFilterOptions.find((s) => s.code === selectedSector)?.label ?? selectedSector
  }, [selectedSector, sectorFilterOptions])

  return (
    <div className="flex flex-col h-full min-h-0 overflow-hidden">
      {/* Top Toolbar: Scope + View Toggle + 11-Sector Filter + Breadth KPI Strip */}
      <div
        className="flex flex-wrap items-center justify-between gap-2 px-3 py-1.5 shrink-0"
        style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-elevated)' }}
      >
        <div className="flex items-center gap-1.5 flex-wrap">
          <div className="flex items-center gap-0.5">
            {SCOPES.map((s) => (
              <button
                key={s.id}
                type="button"
                className="px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
                style={{
                  backgroundColor: scope === s.id ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: scope === s.id ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: scope === s.id ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
                onClick={() => setScope(s.id)}
              >
                {s.label}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-0.5 ml-1">
            <button
              type="button"
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
              style={{
                backgroundColor: subMode === 'rrg' ? 'var(--tv-accent)' : 'transparent',
                borderColor: subMode === 'rrg' ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: subMode === 'rrg' ? '#FFFFFF' : 'var(--tv-text-primary)',
              }}
              onClick={() => setSubMode('rrg')}
            >
              <Compass className="w-3 h-3" />
              <span>RRG 4 Góc Phần Tư</span>
            </button>
            <button
              type="button"
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
              style={{
                backgroundColor: subMode === 'heatmap' ? 'var(--tv-accent)' : 'transparent',
                borderColor: subMode === 'heatmap' ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: subMode === 'heatmap' ? '#FFFFFF' : 'var(--tv-text-primary)',
              }}
              onClick={() => setSubMode('heatmap')}
            >
              <Grid2x2 className="w-3 h-3" />
              <span>Bản đồ 11 Ngành QMV</span>
            </button>
          </div>

          <select
            data-testid="rrg-sector-filter-select"
            aria-label="Lọc theo 11 Ngành QMV"
            title="Lọc cổ phiếu theo 11 Ngành QMV trên biểu đồ RRG và Bản đồ nhiệt"
            value={selectedSector}
            onChange={(e) => setSelectedSector(e.target.value)}
            className="px-2 py-0.5 rounded text-[11px] font-semibold cursor-pointer"
            style={{
              backgroundColor: selectedSector !== 'ALL' ? 'var(--tv-accent-soft)' : 'var(--tv-bg-input)',
              color: selectedSector !== 'ALL' ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
              border: `1px solid ${selectedSector !== 'ALL' ? 'var(--tv-accent)' : 'var(--tv-border)'}`,
            }}
          >
            <option value="ALL">Tất cả 11 Ngành QMV</option>
            {sectorFilterOptions.map((sec) => (
              <option key={sec.code} value={sec.code}>
                {sec.label} ({sec.count})
              </option>
            ))}
          </select>

          {subMode === 'heatmap' && (
            <select
              aria-label="Màu bản đồ nhiệt ngành"
              value={heatMetric}
              onChange={(e) => setHeatMetric(e.target.value as 'change' | 'flow')}
              className="px-1.5 py-0.5 rounded text-[11px]"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <option value="change">Tô màu theo % Đổi</option>
              <option value="flow">Tô màu theo Dòng tiền Mua %</option>
            </select>
          )}
        </div>

        {/* Causal Breadth KPI Strip */}
        <div className="flex items-center gap-3 text-[11px] tabular-nums flex-wrap">
          {data?.replayLocked && (
            <span className="px-1.5 py-0.5 rounded text-[9.5px] font-bold bg-[#2962FF] text-white">
              REPLAY CAUSAL
            </span>
          )}
          {bb && (
            <span
              className="px-1.5 py-0.5 rounded text-[11px] font-bold"
              style={{
                backgroundColor:
                  bb.exposureCode === '0/3'
                    ? 'rgba(242, 54, 69, 0.16)'
                    : bb.exposureCode === '3/3'
                      ? 'rgba(16, 185, 129, 0.16)'
                      : 'rgba(59, 130, 246, 0.16)',
                color:
                  bb.exposureCode === '0/3'
                    ? theme === 'light'
                      ? '#991B1B'
                      : '#FF7A85'
                    : bb.exposureCode === '3/3'
                      ? theme === 'light'
                        ? '#064E3B'
                        : '#34D399'
                      : theme === 'light'
                        ? '#1E3A8A'
                        : '#82AAFF',
              }}
              title={`${bb.headlineVi}${nb?.leadingBallId ? ` · Bóng dẫn dắt: ${nb.leadingBallId}` : ''}`}
            >
              Trần 9 Bóng {bb.exposureCode} · BBS20 {bb.bbs20Pct.toFixed(0)}% / BBS50{' '}
              {bb.bbs50Pct.toFixed(0)}%
            </span>
          )}
          {snap && (
            <>
              <span>
                <span style={{ color: 'var(--tv-text-secondary)' }}>Tăng/Giảm: </span>
                <strong style={{ color: 'var(--tv-up-text)' }}>{snap.advancers}</strong>/
                <strong style={{ color: 'var(--tv-down-text)' }}>{snap.decliners}</strong>
                <span style={{ color: 'var(--tv-text-secondary)' }}> ({snap.unchanged})</span>
              </span>
              <span>
                <span style={{ color: 'var(--tv-text-secondary)' }}>&gt;SMA20: </span>
                <strong>{snap.pct_above_sma20.toFixed(0)}%</strong>
              </span>
              <span>
                <span style={{ color: 'var(--tv-text-secondary)' }}>&gt;EMA50: </span>
                <strong>{snap.pct_above_ema50.toFixed(0)}%</strong>
              </span>
              <span>
                <span style={{ color: 'var(--tv-text-secondary)' }}>Dòng tiền Mua: </span>
                <strong style={{ color: snap.money_flow_buy_pct >= 50 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                  {snap.money_flow_buy_pct.toFixed(1)}%
                </strong>
                <span style={{ color: 'var(--tv-text-secondary)' }}>
                  {' '}
                  (VN30: {snap.vn30_money_flow_buy_pct.toFixed(1)}%)
                </span>
              </span>
            </>
          )}
          <button
            type="button"
            className="tv-icon-btn w-6 h-6"
            onClick={() => void loadData()}
            disabled={loading}
            title="Tính lại Độ rộng & RRG"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>
        </div>
      </div>

      {/* Main Content Area */}
      <div className="flex-1 min-h-0 overflow-auto tv-scroll p-2.5">
        {loading && !data ? (
          <div className="flex items-center justify-center h-full gap-2 text-[12px]" style={{ color: 'var(--tv-text-secondary)' }}>
            <RefreshCw className="w-4 h-4 animate-spin motion-reduce:animate-none" />
            <span>Đang tổng hợp độ rộng thị trường & RRG nhân quả so với HOSE:VNINDEX...</span>
          </div>
        ) : !snap ? (
          <div className="text-center py-6 text-[11.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
            Chưa có dữ liệu độ rộng thị trường. Hãy đồng bộ dữ liệu EOD trong cài đặt.
          </div>
        ) : subMode === 'rrg' ? (
          <div className="grid grid-cols-1 lg:grid-cols-[1.25fr_1fr] gap-2.5 h-full min-h-[190px]">
            <RrgScatterPlot
              rotations={sectorFilteredRotations}
              selectedQuad={selectedQuad}
              theme={theme}
              tallMode={bottomDockFullTableMode || bottomDockMaximized}
              onSelectSymbol={(t) => setActiveTicker(t)}
            />

            <div className="flex flex-col min-h-0 overflow-hidden rounded" style={{ border: '1px solid var(--tv-border)' }}>
              {/* Quadrant filter pills (Vietnamese) */}
              <div
                className="flex items-center gap-1 px-2 py-1 text-[11px] shrink-0 flex-wrap"
                style={{ backgroundColor: 'var(--tv-bg-elevated)', borderBottom: '1px solid var(--tv-border)' }}
              >
                {(
                  [
                    {
                      id: 'ALL',
                      label: `Tất cả (${selectedSector === 'ALL' ? snap.participating_count : sectorFilteredRotations.length})`,
                      color: 'var(--tv-text-primary)',
                    },
                    { id: 'Leading', label: `Dẫn dắt (${sectorQuadCounts[0]})`, color: quadColors.Leading },
                    { id: 'Weakening', label: `Suy yếu (${sectorQuadCounts[1]})`, color: quadColors.Weakening },
                    { id: 'Lagging', label: `Tụt hậu (${sectorQuadCounts[2]})`, color: quadColors.Lagging },
                    { id: 'Improving', label: `Cải thiện (${sectorQuadCounts[3]})`, color: quadColors.Improving },
                  ] as const
                ).map((q) => (
                  <button
                    key={q.id}
                    type="button"
                    onClick={() => setSelectedQuad(q.id)}
                    className="px-1.5 py-0.5 rounded font-semibold border cursor-pointer"
                    style={{
                      backgroundColor: selectedQuad === q.id ? 'var(--tv-hover)' : 'transparent',
                      borderColor: selectedQuad === q.id ? q.color : 'transparent',
                      color: q.color,
                    }}
                  >
                    {q.label}
                  </button>
                ))}
                {selectedSectorLabel && (
                  <button
                    type="button"
                    onClick={() => setSelectedSector('ALL')}
                    title="Xóa lọc ngành QMV để xem toàn bộ thị trường"
                    aria-label="Xóa lọc ngành QMV"
                    className="ml-auto px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
                    style={{
                      backgroundColor: 'var(--tv-accent-soft)',
                      borderColor: 'var(--tv-accent)',
                      color: 'var(--tv-accent-text)',
                    }}
                  >
                    {selectedSectorLabel} ✕
                  </button>
                )}
              </div>
              <div className="flex-1 overflow-auto tv-scroll">
                <table className="tv-table tabular-nums">
                  <thead>
                    <tr>
                      <th scope="col">Mã</th>
                      <th scope="col">Góc RRG</th>
                      <th scope="col" className="text-right">RS-Ratio</th>
                      <th scope="col" className="text-right">RS-Mom</th>
                      <th scope="col" className="text-right">% Đổi</th>
                      <th scope="col" className="text-right">Flow Mua</th>
                    </tr>
                  </thead>
                  <tbody>
                    {sectorFilteredRotations
                      .filter((r) => selectedQuad === 'ALL' || r.quadrant === selectedQuad)
                      .slice(0, 80)
                      .map((r) => (
                        /* unslop-anything-ignore clickable-div */
                        <tr
                          key={r.instrument_id}
                          className="cursor-pointer"
                          onClick={() => setActiveTicker(r.instrument_id)}
                          onDoubleClick={() => {
                            setActiveTicker(r.instrument_id)
                            setBottomDockFullTableMode(false)
                          }}
                        >
                          <td className="font-bold" style={{ color: 'var(--tv-accent-text)' }}>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation()
                                setActiveTicker(r.instrument_id)
                              }}
                              className="bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                            >
                              {r.symbol}
                            </button>
                          </td>
                          <td>
                            <span
                              className="px-1.5 py-0 rounded text-[11px] font-bold"
                              style={{
                                backgroundColor: `${quadColors[r.quadrant]}22`,
                                color: quadColors[r.quadrant],
                              }}
                            >
                              {QUAD_LABELS_VI[r.quadrant]}
                            </span>
                          </td>
                          <td className="text-right">{r.rs_ratio.toFixed(2)}</td>
                          <td className="text-right">{r.rs_momentum.toFixed(2)}</td>
                          <td
                            className="text-right font-semibold"
                            style={{ color: r.return_1bar_pct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                          >
                            {r.return_1bar_pct >= 0 ? '+' : ''}
                            {r.return_1bar_pct.toFixed(2)}%
                          </td>
                          <td className="text-right">{r.buy_flow_ratio_pct.toFixed(0)}%</td>
                        </tr>
                      ))}
                  </tbody>
                </table>
              </div>
            </div>
          </div>
        ) : (
          /* 11-Sector QMV Interactive Treemap Heatmap (Click sector header to filter RRG) */
          <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-2">
            {(data?.sectors ?? [])
              .filter((sec) => selectedSector === 'ALL' || sec.sectorCode === selectedSector)
              .map((sec) => {
                const isSectorFiltered = selectedSector === sec.sectorCode
                return (
                  <div
                    key={sec.sectorCode}
                    className="rounded p-2 flex flex-col gap-1.5"
                    style={{
                      backgroundColor: 'var(--tv-bg-elevated)',
                      border: `1px solid ${isSectorFiltered ? 'var(--tv-accent)' : 'var(--tv-border)'}`,
                    }}
                  >
                    <button
                      type="button"
                      data-testid={`heatmap-sector-header-${sec.sectorCode}`}
                      onClick={() => {
                        setSelectedSector(sec.sectorCode)
                        setSubMode('rrg')
                      }}
                      title={`Lọc ngành ${sec.sectorLabel} trên biểu đồ RRG 4 Góc Phần Tư`}
                      aria-label={`Lọc ngành ${sec.sectorLabel} trên biểu đồ RRG`}
                      className="flex items-center justify-between gap-1 text-[11px] w-full text-left bg-transparent border-0 p-1 -m-1 rounded cursor-pointer transition-colors hover:bg-[var(--tv-hover)]"
                      style={{ color: 'var(--tv-text-primary)' }}
                    >
                      <div className="min-w-0">
                        <div className="font-bold truncate flex items-center gap-1">
                          <span className="truncate">{sec.sectorLabel}</span>
                          <span
                            className="text-[11px] font-semibold shrink-0"
                            style={{ color: 'var(--tv-accent-text)' }}
                          >
                            → RRG
                          </span>
                        </div>
                        <div className="text-[11px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                          {sec.stockCount} mã · GTGD {fmtBillion(sec.totalTradedValue)} · Flow {sec.avgBuyFlowPct.toFixed(0)}%
                        </div>
                      </div>
                      <div className="text-right tabular-nums shrink-0">
                        <div
                          className="font-bold text-[12px]"
                          style={{ color: sec.weightedChangePct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                        >
                          {sec.weightedChangePct >= 0 ? '+' : ''}
                          {sec.weightedChangePct.toFixed(2)}%
                        </div>
                        <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                          <span style={{ color: 'var(--tv-up-text)' }}>{sec.advancers}↑</span>{' '}
                          <span style={{ color: 'var(--tv-down-text)' }}>{sec.decliners}↓</span>
                        </div>
                      </div>
                    </button>

                    <div className="grid grid-cols-4 sm:grid-cols-5 gap-1">
                      {sec.stocks.slice(0, 10).map((st) => (
                        <button
                          key={st.ticker}
                          type="button"
                          onClick={() => setActiveTicker(st.ticker)}
                          onDoubleClick={() => {
                            setActiveTicker(st.ticker)
                            setBottomDockFullTableMode(false)
                          }}
                          title={`${st.ticker}: ${st.lastClose.toLocaleString('en-US')} (${st.changePct >= 0 ? '+' : ''}${st.changePct.toFixed(2)}%) · Flow Mua ${st.buyFlowRatioPct.toFixed(0)}% · RRG ${QUAD_LABELS_VI[st.quadrant]}`}
                          className="rounded px-1 py-1 text-center border-0 cursor-pointer transition-opacity hover:opacity-90"
                          style={heatTileStyle(theme, heatMetric, st.changePct, st.buyFlowRatioPct)}
                        >
                          <div className="text-[11px] font-bold leading-tight truncate">{st.symbol}</div>
                          <div className="text-[11px] tabular-nums leading-tight">
                            {heatMetric === 'flow'
                              ? `${st.buyFlowRatioPct.toFixed(0)}%`
                              : `${st.changePct >= 0 ? '+' : ''}${st.changePct.toFixed(1)}%`}
                          </div>
                        </button>
                      ))}
                    </div>
                  </div>
                )
              })}
          </div>
        )}
      </div>
    </div>
  )
}
