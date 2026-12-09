import React, { useEffect, useMemo, useRef, useState } from 'react'
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Bookmark,
  Download,
  FilterX,
  ListPlus,
  Lock,
  Plus,
  Radar,
  RefreshCw,
  SlidersHorizontal,
  Trash2,
  X,
} from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type {
  ScreenerExchangeFilter,
  ScreenerRowDto,
  SignalCatalogItemDto,
  StockScreenerResponse,
} from '../../types/market'

type SortKey =
  | 'symbol'
  | 'lastClose'
  | 'changePct'
  | 'lastVolume'
  | 'rvol20'
  | 'starRating'
  | 'qmvFlowZ50T05'
  | 'rsi14'
  | 'pe'
  | 'roe'
  | 'qmvRealTmc'
  | 'healthScore'

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

const CATEGORY_TABS = [
  { key: 'all', label: 'Tất cả tín hiệu QMV' },
  { key: 'flow', label: 'Chu kỳ Dòng tiền (Proxy)' },
  { key: 'ichimoku', label: 'Ichimoku V7 (6-18-36)' },
  { key: 'vsa', label: 'VSA & Cạn cung' },
  { key: 'sr', label: 'Hỗ trợ / Tắc nghẽn / Đỉnh 50p' },
  { key: 'structure', label: 'Cấu trúc Đỉnh / Đáy' },
  { key: 'pattern', label: 'Mô hình nến (12 mẫu)' },
  { key: 'divergence', label: 'Phân kỳ RSI / MACD / CCI' },
  { key: 'regime', label: 'Xu hướng & Chế độ' },
  { key: 'technical', label: 'Giao cắt MA / Bollinger' },
  { key: 'volume', label: 'Đột biến Khối lượng' },
  { key: 'health', label: 'Điểm Sức khỏe' },
]

const QMV_QUICK_PRESETS: Array<{ label: string; title: string; signals: string[] }> = [
  {
    label: 'Hỗ trợ cạn cung (KT01)',
    title: 'Giá tích lũy sát hỗ trợ cứng >=2 phiên kèm tiết cung Vol < 0.75x MA20',
    signals: ['qmv.vsa_support_dry_up'],
  },
  {
    label: 'Vượt Mây V7 (6-18-36)',
    title: 'Giá cắt lên trên đám mây Kumo chuẩn QMV V7 (6, 18, 36, dịch 18)',
    signals: ['qmv.ichimoku_v7_kumo_break_up'],
  },
  {
    label: 'Đảo chiều T+ (Proxy)',
    title: 'Chu kỳ T+ (Z-50 OHLCV Proxy) cắt lên từ vùng Duy trì <= 35 kèm nến hồi phục',
    signals: ['qmv.reversal_up_t_plus'],
  },
  {
    label: 'Phân kỳ Đáy CCI(14)',
    title: 'Phân kỳ dương thường trên CCI(14) tại vùng đáy (trễ nhân quả 3 nến xác nhận)',
    signals: ['divergence.cci_regular_bullish'],
  },
  {
    label: 'Vượt Đỉnh 50p + Vol',
    title: 'Thiết lập đỉnh cao mới 50 phiên kèm khối lượng >= 1.5x MA20',
    signals: ['qmv.new_high_50', 'volume.rvol_spike_1_5x'],
  },
  {
    label: '★ Hộp đen ≥4★ + Medio CHoCH',
    title: 'QMV Blackbox >= 4 sao Tốt hơn đồng thuận kết thúc sóng hồi Medio Keylevel',
    signals: ['qmv.v2.blackbox_star_4plus', 'pa.medio_pullback_end_choch'],
  },
  {
    label: '★ Nukida 123BO + VPA Hấp thụ',
    title: 'Phá vỡ 123BO Nukida thuận Vùng Bò kèm VPA hấp thụ cầu khỏe / Kill Nến Đỏ',
    signals: ['pa.nukida_123bo_bull_trigger', 'qmv.v2.vpa_effort_result_bull'],
  },
]

export const StockScreenerTab: React.FC = () => {
  const watchlists = useWorkspaceStore((s) => s.watchlists)
  const activeWatchlistId = useWorkspaceStore((s) => s.activeWatchlistId)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const eodSyncProgress = useWorkspaceStore((s) => s.eodSyncProgress)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const savedScreens = useWorkspaceStore((s) => s.savedScreens)
  const refreshSavedScreens = useWorkspaceStore((s) => s.refreshSavedScreens)
  const saveScreenerPreset = useWorkspaceStore((s) => s.saveScreenerPreset)
  const deleteScreenerPreset = useWorkspaceStore((s) => s.deleteScreenerPreset)
  const createWatchlistWithSymbols = useWorkspaceStore((s) => s.createWatchlistWithSymbols)

  const [catalog, setCatalog] = useState<SignalCatalogItemDto[]>([])
  const [showAllCatalog, setShowAllCatalog] = useState(false)
  const [showAdvancedFilters, setShowAdvancedFilters] = useState(false)

  // QMV Universe & Taxonomy filters
  const [exchangeFilter, setExchangeFilter] = useState<ScreenerExchangeFilter>('ALL_VN')
  const [sectorGroupFilter, setSectorGroupFilter] = useState<string>('')
  const [sectorFilter, setSectorFilter] = useState<string>('')
  const [moneyTierFilter, setMoneyTierFilter] = useState<string>('')
  const [priceTierFilter, setPriceTierFilter] = useState<string>('')
  const [defaultLiq50k, setDefaultLiq50k] = useState<boolean>(true)
  const [hideBoCung, setHideBoCung] = useState<boolean>(true)
  const [onlySafeAntiDelisting, setOnlySafeAntiDelisting] = useState<boolean>(false)
  const [onlyU6QualityPass, setOnlyU6QualityPass] = useState<boolean>(false)
  const [onlyU3LeaderPass, setOnlyU3LeaderPass] = useState<boolean>(false)
  const [showNineBallRadar, setShowNineBallRadar] = useState<boolean>(true)
  const replay = useWorkspaceStore((s) => s.replay)

  // Multi-Signal `AND` Builder
  const [categoryFilter, setCategoryFilter] = useState<string>('all')
  const [selectedSignals, setSelectedSignals] = useState<string[]>([])
  const [pendingSignalId, setPendingSignalId] = useState<string>('')
  const [regimeFilter, setRegimeFilter] = useState<string>('')
  const [searchQuery, setSearchQuery] = useState<string>('')

  // Numeric filters
  const [minRsi, setMinRsi] = useState<string>('')
  const [maxRsi, setMaxRsi] = useState<string>('')
  const [minRvol, setMinRvol] = useState<string>('')
  const [minChangePct, setMinChangePct] = useState<string>('')
  const [macdFilter, setMacdFilter] = useState<'all' | 'positive' | 'negative'>('all')
  const [minHealthScore, setMinHealthScore] = useState<string>('')

  // Wave 4 MTF + Fundamentals + Yumeko Blackbox + Saved Screens + Auto-Refresh
  const [weeklyRegimeFilter, setWeeklyRegimeFilter] = useState<string>('')
  const [enableMtf1h, setEnableMtf1h] = useState<boolean>(false)
  const [maxPe, setMaxPe] = useState<string>('')
  const [maxPb, setMaxPb] = useState<string>('')
  const [minRoe, setMinRoe] = useState<string>('')
  const [onlyMoneyInToday, setOnlyMoneyInToday] = useState<boolean>(false)
  const [minQmvTmc, setMinQmvTmc] = useState<string>('')
  const [autoRefreshSec, setAutoRefreshSec] = useState<0 | 30 | 60>(0)
  const [saveScreenName, setSaveScreenName] = useState<string>('')
  const [selectedSavedId, setSelectedSavedId] = useState<string>('')

  const [scanning, setScanning] = useState(false)
  const [result, setResult] = useState<StockScreenerResponse | null>(null)
  const [sortCol, setSortCol] = useState<SortKey>('healthScore')
  const [sortDir, setSortDir] = useState<'ascending' | 'descending'>('descending')
  const [liveStatus, setLiveStatus] = useState('')
  const [renderLimit, setRenderLimit] = useState(80)
  const requestSeqRef = useRef(0)
  const popoverRef = useRef<HTMLDivElement | null>(null)
  const popoverBtnRef = useRef<HTMLButtonElement | null>(null)

  const isDojoBlindUnrevealed = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )

  useEffect(() => {
    if (!showAdvancedFilters) return
    const onPointerDown = (e: PointerEvent) => {
      const t = e.target as Node
      if (
        popoverRef.current &&
        !popoverRef.current.contains(t) &&
        popoverBtnRef.current &&
        !popoverBtnRef.current.contains(t)
      ) {
        setShowAdvancedFilters(false)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setShowAdvancedFilters(false)
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [showAdvancedFilters])

  useEffect(() => {
    void api.getSignalCatalog().then(setCatalog)
    void refreshSavedScreens()
  }, [refreshSavedScreens])

  const visibleCatalog = useMemo(() => {
    const base = showAllCatalog ? catalog : catalog.filter((c) => c.isQmvCore !== false)
    if (categoryFilter === 'all') return base
    return base.filter((c) => c.category === categoryFilter)
  }, [catalog, showAllCatalog, categoryFilter])

  const signalLabelMap = useMemo(() => {
    const m = new Map<string, SignalCatalogItemDto>()
    for (const c of catalog) m.set(c.id, c)
    return m
  }, [catalog])

  const parseOptNum = (v: string): number | null => {
    const t = v.trim()
    if (!t) return null
    const n = Number(t)
    return Number.isFinite(n) ? n : null
  }

  const hasAnyActiveFilter = Boolean(
    defaultLiq50k ||
      hideBoCung ||
      onlySafeAntiDelisting ||
      onlyU6QualityPass ||
      onlyU3LeaderPass ||
      moneyTierFilter ||
      selectedSignals.length > 0 ||
      sectorGroupFilter ||
      sectorFilter ||
      priceTierFilter ||
      regimeFilter ||
      minRsi.trim() ||
      maxRsi.trim() ||
      minRvol.trim() ||
      minChangePct.trim() ||
      macdFilter !== 'all' ||
      minHealthScore.trim() ||
      weeklyRegimeFilter ||
      enableMtf1h ||
      maxPe.trim() ||
      maxPb.trim() ||
      minRoe.trim() ||
      onlyMoneyInToday ||
      minQmvTmc.trim(),
  )

  /** Quy tắc QMV `B5`: Gỡ toàn bộ bộ lọc mặc định (gồm cả ngưỡng KLGD 50k) để quan sát toàn thị trường. */
  const handleClearAllDefaultFilters = () => {
    setDefaultLiq50k(false)
    setHideBoCung(false)
    setOnlySafeAntiDelisting(false)
    setOnlyU6QualityPass(false)
    setOnlyU3LeaderPass(false)
    setSelectedSignals([])
    setPendingSignalId('')
    setSectorGroupFilter('')
    setSectorFilter('')
    setMoneyTierFilter('')
    setPriceTierFilter('')
    setRegimeFilter('')
    setMinRsi('')
    setMaxRsi('')
    setMinRvol('')
    setMinChangePct('')
    setMacdFilter('all')
    setMinHealthScore('')
    setWeeklyRegimeFilter('')
    setEnableMtf1h(false)
    setMaxPe('')
    setMaxPb('')
    setMinRoe('')
    setOnlyMoneyInToday(false)
    setMinQmvTmc('')
  }

  const snapshotCurrentFilterJson = (): Record<string, unknown> => ({
    exchangeFilter,
    sectorGroupFilter,
    sectorFilter,
    moneyTierFilter,
    priceTierFilter,
    defaultLiq50k,
    hideBoCung,
    onlySafeAntiDelisting,
    onlyU6QualityPass,
    onlyU3LeaderPass,
    categoryFilter,
    selectedSignals,
    regimeFilter,
    minRsi,
    maxRsi,
    minRvol,
    minChangePct,
    macdFilter,
    minHealthScore,
    weeklyRegimeFilter,
    enableMtf1h,
    maxPe,
    maxPb,
    minRoe,
    onlyMoneyInToday,
    minQmvTmc,
  })

  const applySavedScreen = (filterJson: Record<string, unknown>) => {
    if (typeof filterJson.exchangeFilter === 'string') {
      setExchangeFilter(filterJson.exchangeFilter as ScreenerExchangeFilter)
    }
    setSectorGroupFilter(String(filterJson.sectorGroupFilter ?? ''))
    setSectorFilter(String(filterJson.sectorFilter ?? ''))
    setMoneyTierFilter(String(filterJson.moneyTierFilter ?? ''))
    setPriceTierFilter(String(filterJson.priceTierFilter ?? ''))
    setDefaultLiq50k(Boolean(filterJson.defaultLiq50k ?? true))
    setHideBoCung(
      typeof filterJson.hideBoCung === 'boolean' ? filterJson.hideBoCung : true,
    )
    setOnlySafeAntiDelisting(Boolean(filterJson.onlySafeAntiDelisting ?? false))
    setOnlyU6QualityPass(Boolean(filterJson.onlyU6QualityPass ?? false))
    setOnlyU3LeaderPass(Boolean(filterJson.onlyU3LeaderPass ?? false))
    setCategoryFilter(String(filterJson.categoryFilter ?? 'all'))
    setSelectedSignals(Array.isArray(filterJson.selectedSignals) ? (filterJson.selectedSignals as string[]) : [])
    setRegimeFilter(String(filterJson.regimeFilter ?? ''))
    setMinRsi(String(filterJson.minRsi ?? ''))
    setMaxRsi(String(filterJson.maxRsi ?? ''))
    setMinRvol(String(filterJson.minRvol ?? ''))
    setMinChangePct(String(filterJson.minChangePct ?? ''))
    setMacdFilter((filterJson.macdFilter as 'all' | 'positive' | 'negative') ?? 'all')
    setMinHealthScore(String(filterJson.minHealthScore ?? ''))
    setWeeklyRegimeFilter(String(filterJson.weeklyRegimeFilter ?? ''))
    setEnableMtf1h(Boolean(filterJson.enableMtf1h ?? false))
    setMaxPe(String(filterJson.maxPe ?? ''))
    setMaxPb(String(filterJson.maxPb ?? ''))
    setMinRoe(String(filterJson.minRoe ?? ''))
    setOnlyMoneyInToday(Boolean(filterJson.onlyMoneyInToday ?? false))
    setMinQmvTmc(String(filterJson.minQmvTmc ?? ''))
  }

  const addSignalChip = (id: string) => {
    if (!id) return
    setSelectedSignals((prev) => (prev.includes(id) ? prev : [...prev, id]))
    setPendingSignalId('')
  }

  const removeSignalChip = (id: string) => {
    setSelectedSignals((prev) => prev.filter((s) => s !== id))
  }

  const runScan = async () => {
    const seq = ++requestSeqRef.current
    setScanning(true)
    try {
      const wl = watchlists.find((w) => w.id === activeWatchlistId)
      const res = await api.runStockScreener({
        exchangeFilter,
        tickers: exchangeFilter === 'WATCHLIST' ? (wl?.tickers ?? []) : undefined,
        signalIds: selectedSignals,
        signalId: selectedSignals.length === 1 ? selectedSignals[0] : undefined,
        sectorGroupFilter: sectorGroupFilter || null,
        sectorFilter: sectorFilter || null,
        moneyTierFilter: moneyTierFilter || null,
        priceTierFilter: priceTierFilter || null,
        minAvgVol20: defaultLiq50k ? 50_000 : null,
        hideBoCung,
        onlySafeAntiDelisting,
        onlyU6QualityPass,
        onlyU3LeaderPass,
        respectReplayCursor: true,
        categoryFilter: categoryFilter !== 'all' && selectedSignals.length === 0 ? categoryFilter : undefined,
        regimeFilter: regimeFilter || undefined,
        searchQuery: searchQuery.trim() || undefined,
        maxSymbols: 500,
        minRsi: parseOptNum(minRsi),
        maxRsi: parseOptNum(maxRsi),
        minRvol: parseOptNum(minRvol),
        minChangePct: parseOptNum(minChangePct),
        macdFilter: macdFilter === 'all' ? null : macdFilter,
        minHealthScore: parseOptNum(minHealthScore),
        weeklyRegimeFilter: weeklyRegimeFilter || null,
        enableMtf1h,
        maxPe: parseOptNum(maxPe),
        maxPb: parseOptNum(maxPb),
        minRoe: parseOptNum(minRoe),
        onlyMoneyInToday,
        minQmvTmc: parseOptNum(minQmvTmc),
      })
      if (seq !== requestSeqRef.current) return
      setResult(res)
      setRenderLimit(80)
      setLiveStatus(`Đã quét ${res.scannedSymbols} mã VN, khớp ${res.matchedSymbols} mã theo chuẩn QMV`)
    } catch (err) {
      if (seq !== requestSeqRef.current) return
      pushToast('error', `Lỗi quét QMV Screener: ${String(err)}`)
    } finally {
      if (seq === requestSeqRef.current) {
        setScanning(false)
      }
    }
  }

  useEffect(() => {
    void runScan()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    exchangeFilter,
    sectorGroupFilter,
    sectorFilter,
    moneyTierFilter,
    priceTierFilter,
    defaultLiq50k,
    hideBoCung,
    onlySafeAntiDelisting,
    onlyU6QualityPass,
    onlyU3LeaderPass,
    selectedSignals,
    categoryFilter,
    regimeFilter,
    macdFilter,
    weeklyRegimeFilter,
    enableMtf1h,
    onlyMoneyInToday,
    eodSyncCompletedNonce,
    replay?.active,
    replay?.cursorIndex,
    replay?.blindDrill?.revealed,
  ])

  // Auto-Refresh interval timer (`Tắt / 30s / 60s`, Wave 4)
  useEffect(() => {
    if (autoRefreshSec === 0) return
    const timer = window.setInterval(() => {
      void runScan()
    }, autoRefreshSec * 1000)
    return () => window.clearInterval(timer)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoRefreshSec])

  const handleSort = (col: SortKey) => {
    const nextDir = sortCol === col && sortDir === 'ascending' ? 'descending' : 'ascending'
    setSortCol(col)
    setSortDir(nextDir)
  }

  const sortedRows = useMemo(() => {
    const rows = [...(result?.rows ?? [])]
    const factor = sortDir === 'ascending' ? 1 : -1
    rows.sort((a: ScreenerRowDto, b: ScreenerRowDto) => {
      if (sortCol === 'symbol') return factor * collator.compare(a.symbol, b.symbol)
      const va = (a[sortCol] ?? -Infinity) as number
      const vb = (b[sortCol] ?? -Infinity) as number
      return factor * (va - vb)
    })
    return rows
  }, [result, sortCol, sortDir])

  const renderSortHeader = (col: SortKey, label: string, alignRight = false, title?: string) => (
    <th scope="col" aria-sort={sortCol === col ? sortDir : undefined} title={title}>
      <button
        type="button"
        onClick={() => handleSort(col)}
        className={alignRight ? 'justify-end' : 'justify-start'}
      >
        <span>{label}</span>
        {sortCol === col && (
          <span aria-hidden="true">
            {sortDir === 'ascending' ? <ArrowUp className="w-3 h-3" /> : <ArrowDown className="w-3 h-3" />}
          </span>
        )}
      </button>
    </th>
  )

  const handleExportCsv = () => {
    if (sortedRows.length === 0) {
      pushToast('info', 'Không có dữ liệu lọc QMV để xuất CSV')
      return
    }
    const headers = [
      'Ma',
      'San',
      'NganhQMV',
      'NhomDongTien',
      'GiaDong',
      'ThayDoiPct',
      'KhoiLuong',
      'KLGD20_TB',
      'RVol20',
      'QMV_Flow_Z50_T05_Proxy',
      'QMV_Flow_Z50_T20_Proxy',
      'RSI14',
      'XuHuong',
      'DiemSucKhoe',
      'TinHieuQMV',
    ]
    const esc = (v: unknown) => {
      const s = String(v ?? '')
      return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s
    }
    const lines = [
      headers.join(','),
      ...sortedRows.map((r) =>
        [
          r.symbol,
          r.exchange,
          r.qmvSectorLabel ?? '',
          r.moneyTier ?? '',
          r.lastClose,
          r.changePct.toFixed(2),
          Math.round(r.lastVolume),
          r.avgVol20 != null ? Math.round(r.avgVol20) : '',
          r.rvol20 != null ? r.rvol20.toFixed(2) : '',
          r.qmvFlowZ50T05 != null ? r.qmvFlowZ50T05.toFixed(1) : '',
          r.qmvFlowZ50T20 != null ? r.qmvFlowZ50T20.toFixed(1) : '',
          r.rsi14 != null ? r.rsi14.toFixed(1) : '',
          r.regime,
          r.healthScore != null ? r.healthScore.toFixed(0) : '',
          r.matchedSignals.join(' | '),
        ]
          .map(esc)
          .join(','),
      ),
    ]
    const blob = new Blob(['\uFEFF' + lines.join('\n')], { type: 'text/csv;charset=utf-8;' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = `qmv_screener_${exchangeFilter.toLowerCase()}_${new Date().toISOString().slice(0, 10)}.csv`
    document.body.appendChild(a)
    a.click()
    a.remove()
    URL.revokeObjectURL(url)
    pushToast('success', `Đã xuất ${sortedRows.length} mã QMV Screener ra CSV`)
  }

  const tierBadgeStyle = (tier?: string) => {
    if (tier === 'DT1') return { bg: 'rgba(41, 98, 255, 0.16)', fg: '#5B8DEF' }
    if (tier === 'DT2') return { bg: 'rgba(8, 153, 129, 0.16)', fg: '#089981' }
    if (tier === 'DT3') return { bg: 'rgba(255, 152, 0, 0.16)', fg: 'var(--tv-amber-text)' }
    return { bg: 'var(--tv-bg-elevated)', fg: 'var(--tv-text-secondary)' }
  }

  const visibleRows = useMemo(
    () => sortedRows.slice(0, renderLimit),
    [sortedRows, renderLimit],
  )

  return (
    <div className="relative flex flex-col h-full min-h-0 overflow-hidden">
      {/* Bar 1 (`32px` compact single-row toolbar — `BUG-V32-003`) */}
      <div
        className="h-[32px] flex items-center gap-1.5 px-2.5 py-0.5 flex-nowrap overflow-x-auto no-scrollbar shrink-0 text-[10.5px]"
        style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-elevated)' }}
      >
        <select
          aria-label="Rổ cổ phiếu & Sàn VN"
          value={exchangeFilter}
          onChange={(e) => setExchangeFilter(e.target.value as ScreenerExchangeFilter)}
          className="px-1.5 py-0.5 rounded text-[11px] font-semibold shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="ALL_VN">Toàn TT VN (475 mã)</option>
          <option value="PIT_DT1_DT2">★ Rổ PIT DT1+DT2 (CAND_K)</option>
          <option value="PIT_DT1">★ Rổ PIT DT1 (Trụ Tổ Chức)</option>
          <option value="QMV60">★ Rổ QMV60</option>
          <option value="QMV30">★ Rổ QMV30</option>
          <option value="DT1">DT1 · Tạo lập</option>
          <option value="DT2">DT2 · Mid-cap</option>
          <option value="DT3">DT3 · Đầu cơ</option>
          <option value="HOSE">Sàn HOSE</option>
          <option value="HNX">Sàn HNX</option>
          <option value="UPCOM">Sàn UPCOM</option>
          <option value="WATCHLIST">Danh mục mở</option>
        </select>

        <select
          aria-label="Nhóm ngành chu kỳ QMV"
          value={sectorGroupFilter}
          onChange={(e) => {
            setSectorGroupFilter(e.target.value)
            setSectorFilter('')
          }}
          className="px-1.5 py-0.5 rounded text-[10.5px] shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="">Nhóm 1–3</option>
          <option value="GROUP_1">Nhóm 1: Tài chính</option>
          <option value="GROUP_2">Nhóm 2: Chu kỳ</option>
          <option value="GROUP_3">Nhóm 3: Phòng thủ</option>
        </select>

        <select
          aria-label="Ngành QMV chi tiết"
          value={sectorFilter}
          onChange={(e) => setSectorFilter(e.target.value)}
          className="px-1.5 py-0.5 rounded text-[10.5px] shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="">11 Ngành QMV</option>
          <option value="BANKING">Ngân hàng</option>
          <option value="BROKERAGE">Chứng khoán</option>
          <option value="REAL_ESTATE">BĐS Dân cư</option>
          <option value="CONSTRUCTION_STEEL">XD &amp; Thép</option>
          <option value="RETAIL">Bán lẻ</option>
          <option value="TECH_TELECOM">Công nghệ</option>
          <option value="INDUSTRIAL_LOGISTICS">KCN &amp; Cảng</option>
          <option value="OIL_GAS_CHEM">Dầu khí &amp; HC</option>
          <option value="CONSUMER_FNB">Thực phẩm F&amp;B</option>
          <option value="UTILITIES_DEFENSIVE">Điện / Nước / BH</option>
          <option value="OTHER_CYCLICAL">Sản xuất khác</option>
        </select>

        <select
          aria-label="Phân tầng thị giá QMV"
          value={priceTierFilter}
          onChange={(e) => setPriceTierFilter(e.target.value)}
          className="px-1.5 py-0.5 rounded text-[10.5px] shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="">Mọi thị giá</option>
          <option value="OVER_50K">≥ 50k</option>
          <option value="30K_50K">30k – 50k</option>
          <option value="10K_30K">10k – 30k</option>
          <option value="UNDER_10K">Trà đá (&lt; 10k)</option>
        </select>

        <label
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: defaultLiq50k ? 'rgba(8, 153, 129, 0.14)' : 'var(--tv-bg-input)',
            border: `1px solid ${defaultLiq50k ? 'rgba(8, 153, 129, 0.45)' : 'var(--tv-border)'}`,
            color: defaultLiq50k ? '#089981' : 'var(--tv-text-secondary)',
          }}
          title="Ngưỡng thanh khoản mặc định trên QMV Screener V7: KLGD bình quân 20 phiên >= 50,000 cp"
        >
          <input
            type="checkbox"
            checked={defaultLiq50k}
            onChange={(e) => setDefaultLiq50k(e.target.checked)}
            className="m-0"
          />
          <span className="font-medium">KL20 ≥ 50k</span>
        </label>

        <label
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: hideBoCung ? 'rgba(255, 152, 0, 0.14)' : 'var(--tv-bg-input)',
            border: `1px solid ${hideBoCung ? 'rgba(180, 83, 9, 0.45)' : 'var(--tv-border)'}`,
            color: hideBoCung ? 'var(--tv-amber-text)' : 'var(--tv-text-secondary)',
          }}
          title="Tự động phát hiện và ẩn cổ phiếu Bo cung quay tay (CV Vol thấp bất thường + neo giá đóng cửa)"
        >
          <input
            type="checkbox"
            checked={hideBoCung}
            onChange={(e) => setHideBoCung(e.target.checked)}
            className="m-0"
          />
          <span className="font-medium">
            Ẩn Bo cung{result?.boCungHiddenCount ? ` (${result.boCungHiddenCount})` : ''}
          </span>
        </label>

        <label
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: onlySafeAntiDelisting ? 'rgba(41, 98, 255, 0.15)' : 'var(--tv-bg-input)',
            border: `1px solid ${onlySafeAntiDelisting ? 'rgba(41, 98, 255, 0.45)' : 'var(--tv-border)'}`,
            color: onlySafeAntiDelisting ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
          }}
          title="Cổng 'Không được chết' (5 tiêu chí QMV) + lọc rủi ro Beneish M-Score > -1.78"
        >
          <input
            type="checkbox"
            checked={onlySafeAntiDelisting}
            onChange={(e) => setOnlySafeAntiDelisting(e.target.checked)}
            className="m-0"
          />
          <span className="font-medium">Không được chết</span>
        </label>

        <label
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: onlyU6QualityPass ? 'rgba(16, 185, 129, 0.16)' : 'var(--tv-bg-input)',
            border: `1px solid ${onlyU6QualityPass ? 'rgba(16, 185, 129, 0.48)' : 'var(--tv-border)'}`,
            color: onlyU6QualityPass ? '#10B981' : 'var(--tv-text-secondary)',
          }}
          title="Cổng U6 BCTC PIT (CAND_K): Loại lỗ TTM / ROE âm, loại pha loãng giấy IAS-33 >= 20% ROE yếu & DT2 suy thoái"
        >
          <input
            type="checkbox"
            checked={onlyU6QualityPass}
            onChange={(e) => setOnlyU6QualityPass(e.target.checked)}
            className="m-0"
          />
          <span className="font-medium">Cổng U6 BCTC</span>
        </label>

        <label
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: onlyU3LeaderPass ? 'rgba(59, 130, 246, 0.16)' : 'var(--tv-bg-input)',
            border: `1px solid ${onlyU3LeaderPass ? 'rgba(59, 130, 246, 0.48)' : 'var(--tv-border)'}`,
            color: onlyU3LeaderPass ? '#60A5FA' : 'var(--tv-text-secondary)',
          }}
          title="Cổng U3 (CAND_K): Sức mạnh tương đối RS20/RS60 khỏe hơn VNINDEX, không kẹp cung 120p & không mua đuổi quá xa SMA50"
        >
          <input
            type="checkbox"
            checked={onlyU3LeaderPass}
            onChange={(e) => setOnlyU3LeaderPass(e.target.checked)}
            className="m-0"
          />
          <span className="font-medium">Cổng U3 RS</span>
        </label>

        <button
          type="button"
          onClick={() => setShowNineBallRadar((v) => !v)}
          className="px-1.5 py-0.5 rounded font-semibold border cursor-pointer shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: showNineBallRadar ? 'rgba(8, 153, 129, 0.14)' : 'var(--tv-bg-panel)',
            borderColor: showNineBallRadar ? '#089981' : 'var(--tv-border)',
            color: showNineBallRadar ? '#089981' : 'var(--tv-text-secondary)',
          }}
          title="Ẩn/hiện Trạm Radar Top-Down (Nhiệt kế Tỷ trọng Vốn + Bàn cờ 9 Quả Bóng)"
        >
          9 Bóng
        </button>

        {hasAnyActiveFilter && (
          <button
            type="button"
            onClick={handleClearAllDefaultFilters}
            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded font-medium border cursor-pointer shrink-0 whitespace-nowrap"
            style={{
              backgroundColor: 'rgba(242, 54, 69, 0.10)',
              borderColor: 'rgba(242, 54, 69, 0.35)',
              color: '#F23645',
            }}
            title="Quy tắc QMV B5: Gỡ bộ lọc mặc định để xem toàn bộ cổ phiếu kể cả thanh khoản thấp"
          >
            <FilterX className="w-3 h-3 shrink-0" />
            <span>Gỡ bộ lọc mặc định</span>
          </button>
        )}

        <div className="flex items-center gap-1 ml-auto shrink-0">
          <input
            type="text"
            aria-label="Tìm nhanh theo mã hoặc ngành trong bảng lọc"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') void runScan()
            }}
            placeholder="Tìm mã..."
            className="w-18 px-1.5 py-0.5 rounded text-[10.5px] shrink-0"
            style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
          />
          <button
            type="button"
            disabled={scanning}
            onClick={() => void runScan()}
            className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          >
            <Radar className="w-3 h-3 shrink-0" />
            <span>{scanning ? 'Đang lọc...' : 'Lọc QMV'}</span>
          </button>
          <button
            ref={popoverBtnRef}
            type="button"
            onClick={() => setShowAdvancedFilters((v) => !v)}
            className="flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] font-medium border cursor-pointer shrink-0 whitespace-nowrap"
            style={{
              backgroundColor: showAdvancedFilters ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
              borderColor: showAdvancedFilters ? 'var(--tv-accent)' : 'var(--tv-border)',
              color: showAdvancedFilters ? 'var(--tv-accent)' : 'var(--tv-text-primary)',
            }}
            title="Mở bảng Lọc sâu MTF 1W/1H, RSI/RVol, Cơ bản DN01, Bộ lọc đã lưu & Đồng bộ EOD"
          >
            <SlidersHorizontal className="w-3 h-3 shrink-0" />
            <span>⚙ Lọc sâu</span>
          </button>
          <button
            type="button"
            disabled={sortedRows.length === 0 || isDojoBlindUnrevealed}
            onClick={() => {
              const topTickers = sortedRows.slice(0, 60).map((r) => r.ticker)
              const wlName = `Lọc ${exchangeFilter} (${new Date().toISOString().slice(5, 10)})`
              void createWatchlistWithSymbols(wlName, topTickers)
            }}
            className="flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] font-medium border cursor-pointer disabled:opacity-40 shrink-0 whitespace-nowrap"
            style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
            title="Lưu nhanh các mã lọc được (tối đa 60 mã) thành một Danh mục Watchlist mới"
          >
            <ListPlus className="w-3 h-3 shrink-0" />
            <span>→ WL</span>
          </button>
          <button
            type="button"
            disabled={isDojoBlindUnrevealed}
            onClick={handleExportCsv}
            className="flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] font-medium border cursor-pointer disabled:opacity-40 shrink-0 whitespace-nowrap"
            style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
            title="Xuất bảng kết quả QMV Screener ra CSV"
          >
            <Download className="w-3 h-3 shrink-0" />
            <span>CSV</span>
          </button>
          {result && !isDojoBlindUnrevealed && (
            <span className="text-[10px] tabular-nums pl-1 whitespace-nowrap" style={{ color: 'var(--tv-text-secondary)' }}>
              <strong>{result.matchedSymbols}</strong>/{result.scannedSymbols} · {result.elapsedMs}ms
            </span>
          )}
        </div>
      </div>

      {/* Floating Popover Panel: Advanced MTF / DN01 / Numeric / Saved Screens / EOD (`⚙ Lọc sâu`) */}
      {showAdvancedFilters && (
        <div
          ref={popoverRef}
          className="absolute left-2 right-2 top-[33px] z-30 rounded-md p-2.5 shadow-2xl space-y-2 text-[10.5px] tabular-nums max-h-[210px] overflow-y-auto tv-scroll"
          style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
        >
          <div className="flex flex-wrap items-center gap-1.5">
            <select
              aria-label="Nhóm trụ cột tín hiệu QMV"
              value={categoryFilter}
              onChange={(e) => setCategoryFilter(e.target.value)}
              className="px-1.5 py-0.5 rounded"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              {CATEGORY_TABS.map((c) => (
                <option key={c.key} value={c.key}>
                  {c.label}
                </option>
              ))}
            </select>

            <select
              aria-label="Lọc trạng thái xu hướng"
              value={regimeFilter}
              onChange={(e) => setRegimeFilter(e.target.value)}
              className="px-1.5 py-0.5 rounded"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              <option value="">Mọi xu hướng</option>
              <option value="Uptrend">Uptrend (Xu hướng lên)</option>
              <option value="Recovery">Recovery (Hồi phục)</option>
              <option value="Pullback">Pullback (Điều chỉnh)</option>
              <option value="SidewaysSqueeze">Squeeze (Nén chặt)</option>
              <option value="Downtrend">Downtrend (Xu hướng xuống)</option>
            </select>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>RSI</span>
              <input
                aria-label="RSI tối thiểu"
                type="number"
                placeholder="Từ"
                value={minRsi}
                onChange={(e) => setMinRsi(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
              <span>–</span>
              <input
                aria-label="RSI tối đa"
                type="number"
                placeholder="Đến"
                value={maxRsi}
                onChange={(e) => setMaxRsi(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>RVol ≥</span>
              <input
                aria-label="RVol tối thiểu"
                type="number"
                step="0.1"
                placeholder="1.3"
                value={minRvol}
                onChange={(e) => setMinRvol(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-12 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <select
              aria-label="Xu hướng khung Tuần (1W)"
              value={weeklyRegimeFilter}
              onChange={(e) => setWeeklyRegimeFilter(e.target.value)}
              className="px-1.5 py-0.5 rounded"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              <option value="">Khung Tuần 1W: Mọi</option>
              <option value="Uptrend">1W: Uptrend</option>
              <option value="Recovery">1W: Recovery</option>
              <option value="Pullback">1W: Pullback</option>
              <option value="SidewaysSqueeze">1W: Squeeze</option>
              <option value="Downtrend">1W: Downtrend</option>
            </select>

            <label
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none"
              style={{
                backgroundColor: enableMtf1h ? 'var(--tv-accent-soft)' : 'var(--tv-bg-input)',
                border: `1px solid ${enableMtf1h ? 'var(--tv-accent)' : 'var(--tv-border)'}`,
                color: enableMtf1h ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
              }}
            >
              <input type="checkbox" checked={enableMtf1h} onChange={(e) => setEnableMtf1h(e.target.checked)} className="m-0" />
              <span className="font-semibold">Phễu 1H (Top 25)</span>
            </label>

            <select
              aria-label="Tự động quét lại định kỳ"
              value={autoRefreshSec}
              onChange={(e) => setAutoRefreshSec(Number(e.target.value) as 0 | 30 | 60)}
              className="px-1.5 py-0.5 rounded"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              <option value={0}>Auto: Tắt</option>
              <option value={30}>Auto: 30s</option>
              <option value={60}>Auto: 60s</option>
            </select>
          </div>

          <div className="flex flex-wrap items-center gap-1.5 pt-1.5 border-t" style={{ borderColor: 'var(--tv-border)' }}>
            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>%Đổi ≥</span>
              <input
                type="number"
                step="0.5"
                placeholder="-"
                value={minChangePct}
                onChange={(e) => setMinChangePct(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <select
              aria-label="Lọc MACD Histogram"
              value={macdFilter}
              onChange={(e) => setMacdFilter(e.target.value as 'all' | 'positive' | 'negative')}
              className="px-1.5 py-0.5 rounded"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              <option value="all">MACD: Mọi</option>
              <option value="positive">MACD &gt; 0</option>
              <option value="negative">MACD &lt; 0</option>
            </select>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>SK ≥</span>
              <input
                type="number"
                placeholder="20"
                value={minHealthScore}
                onChange={(e) => setMinHealthScore(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>P/E ≤</span>
              <input
                type="number"
                step="1"
                placeholder="15"
                value={maxPe}
                onChange={(e) => setMaxPe(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>P/B ≤</span>
              <input
                type="number"
                step="0.2"
                placeholder="2.5"
                value={maxPb}
                onChange={(e) => setMaxPb(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>ROE ≥</span>
              <input
                type="number"
                step="1"
                placeholder="15"
                value={minRoe}
                onChange={(e) => setMinRoe(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            <label
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none"
              style={{
                backgroundColor: onlyMoneyInToday ? 'rgba(8, 153, 129, 0.16)' : 'var(--tv-bg-input)',
                border: `1px solid ${onlyMoneyInToday ? '#089981' : 'var(--tv-border)'}`,
                color: onlyMoneyInToday ? '#089981' : 'var(--tv-text-secondary)',
              }}
            >
              <input
                type="checkbox"
                checked={onlyMoneyInToday}
                onChange={(e) => setOnlyMoneyInToday(e.target.checked)}
                className="m-0"
              />
              <span className="font-semibold">Tiền vào QMV Thật</span>
            </label>

            <label className="flex items-center gap-1" style={{ color: 'var(--tv-text-secondary)' }}>
              <span>TMC ≥</span>
              <input
                type="number"
                step="1"
                placeholder="-"
                value={minQmvTmc}
                onChange={(e) => setMinQmvTmc(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void runScan()}
                className="w-11 px-1 py-0.5 rounded text-center no-spinner"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
            </label>

            {/* Saved Screens CRUD & EOD Sync */}
            <div className="flex items-center gap-1 ml-auto">
              {result && (result.staleSymbolsCount ?? 0) > 0 && (
                <button
                  type="button"
                  disabled={syncingEod || Boolean(dataStatus?.offlineMode)}
                  onClick={() => {
                    void syncUniverseEod(exchangeFilter, 500).then(() => runScan())
                  }}
                  className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded font-semibold border cursor-pointer disabled:opacity-50"
                  style={{
                    backgroundColor: 'rgba(251, 192, 45, 0.14)',
                    borderColor: 'rgba(180, 83, 9, 0.45)',
                    color: 'var(--tv-warn-text)',
                  }}
                >
                  <RefreshCw className={`w-3 h-3 ${syncingEod ? 'animate-spin' : ''}`} />
                  <span>
                    {syncingEod && eodSyncProgress
                      ? `EOD ${eodSyncProgress.completed}/${eodSyncProgress.total}`
                      : `${result.staleSymbolsCount} mã cũ · Đồng bộ EOD`}
                  </span>
                </button>
              )}
              <Bookmark className="w-3 h-3 text-[#2962FF]" />
              <select
                aria-label="Bộ lọc đã lưu"
                value={selectedSavedId}
                onChange={(e) => {
                  const id = e.target.value
                  setSelectedSavedId(id)
                  const found = savedScreens.find((s) => s.id === id)
                  if (found) applySavedScreen(found.filterJson)
                }}
                className="max-w-[130px] px-1.5 py-0.5 rounded"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              >
                <option value="">Bộ lọc đã lưu ({savedScreens.length})</option>
                {savedScreens.map((sc) => (
                  <option key={sc.id} value={sc.id}>
                    {sc.name}
                  </option>
                ))}
              </select>
              {selectedSavedId && (
                <button
                  type="button"
                  aria-label="Xóa bộ lọc đang chọn"
                  onClick={() => {
                    void deleteScreenerPreset(selectedSavedId)
                    setSelectedSavedId('')
                  }}
                  className="p-0.5 border-0 bg-transparent cursor-pointer text-[#F23645]"
                  title="Xóa bộ lọc đang chọn"
                >
                  <Trash2 className="w-3 h-3" />
                </button>
              )}
              <input
                type="text"
                aria-label="Tên bộ lọc cổ phiếu muốn lưu"
                value={saveScreenName}
                onChange={(e) => setSaveScreenName(e.target.value)}
                placeholder="Tên bộ lọc..."
                className="w-24 px-1.5 py-0.5 rounded"
                style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
              />
              <button
                type="button"
                onClick={() => {
                  if (!saveScreenName.trim()) return
                  void saveScreenerPreset(saveScreenName.trim(), snapshotCurrentFilterJson())
                  setSaveScreenName('')
                }}
                className="px-2 py-0.5 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
              >
                Lưu
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Bar 2 (`30px` single-line horizontal scroll: Thermometer + 9-Ball + Trà đá + Signal Builder & Quick Presets — `BUG-V32-003`) */}
      <div
        className="h-[30px] flex items-center gap-1.5 px-2.5 py-0.5 flex-nowrap overflow-x-auto no-scrollbar shrink-0 text-[10px] tabular-nums"
        style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-panel)' }}
      >
        {result?.marketBreadthBb &&
          result?.nineBallRotation &&
          (result.nineBallRotation.alertBannerVi ||
            result.marketBreadthBb.guardChangeRedAlert ||
            result.marketBreadthBb.postDistributionBullTrap ||
            result.marketBreadthBb.saturationWarning) && (
            <span
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded font-bold shrink-0 whitespace-nowrap"
              style={{
                backgroundColor:
                  result.marketBreadthBb.guardChangeRedAlert || result.marketBreadthBb.postDistributionBullTrap
                    ? 'rgba(242, 54, 69, 0.16)'
                    : 'rgba(255, 152, 0, 0.16)',
                border: `1px solid ${
                  result.marketBreadthBb.guardChangeRedAlert || result.marketBreadthBb.postDistributionBullTrap
                    ? '#F23645'
                    : 'rgba(180, 83, 9, 0.5)'
                }`,
                color:
                  result.marketBreadthBb.guardChangeRedAlert || result.marketBreadthBb.postDistributionBullTrap
                    ? '#F23645'
                    : 'var(--tv-warn-text)',
              }}
              title={result.nineBallRotation.alertBannerVi ?? result.marketBreadthBb.headlineVi}
            >
              <AlertTriangle className="w-3 h-3 shrink-0" />
              <span>
                {result.marketBreadthBb.guardChangeRedAlert ? 'Đổi gác!' : 'Cảnh báo TT'}
              </span>
            </span>
          )}

        {showNineBallRadar && result?.marketBreadthBb && (
          <div
            className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded border shrink-0 whitespace-nowrap"
            style={{ backgroundColor: 'var(--tv-bg-elevated)', borderColor: 'var(--tv-border)' }}
            title={`${result.marketBreadthBb.exposureLabelVi} · ${result.marketBreadthBb.sentimentLabelVi}`}
          >
            <span className="font-bold" style={{ color: 'var(--tv-text-secondary)' }}>
              Trần vốn:
            </span>
            <span
              className="px-1 py-0 rounded font-extrabold"
              style={{
                backgroundColor:
                  result.marketBreadthBb.exposureCode === '0/3'
                    ? 'rgba(242, 54, 69, 0.2)'
                    : result.marketBreadthBb.exposureCode === '3/3'
                      ? 'rgba(8, 153, 129, 0.2)'
                      : 'rgba(251, 192, 45, 0.2)',
                color:
                  result.marketBreadthBb.exposureCode === '0/3'
                    ? '#F23645'
                    : result.marketBreadthBb.exposureCode === '3/3'
                      ? '#089981'
                      : 'var(--tv-warn-text)',
              }}
            >
              {result.marketBreadthBb.exposureCode} ({result.marketBreadthBb.maxExposurePct.toFixed(0)}%)
            </span>
            <span style={{ color: 'var(--tv-text-secondary)' }}>
              BBS20 <strong>{result.marketBreadthBb.bbs20Pct.toFixed(0)}%</strong> · BBS50{' '}
              <strong>{result.marketBreadthBb.bbs50Pct.toFixed(0)}%</strong> · BBS200{' '}
              <strong>{result.marketBreadthBb.bbs200Pct.toFixed(0)}%</strong> · MBZ{' '}
              <strong>{result.marketBreadthBb.mbzFlowZ50.toFixed(0)}</strong>
            </span>
          </div>
        )}

        {showNineBallRadar &&
          result?.nineBallRotation &&
          result.nineBallRotation.cells.map((cell) => {
            const isSelected =
              sectorGroupFilter === cell.sectorGroup && moneyTierFilter === cell.moneyTier && !priceTierFilter
            const qColor =
              cell.quadrantState === 'LEADING'
                ? '#089981'
                : cell.quadrantState === 'IMPROVING'
                  ? '#2962FF'
                  : cell.quadrantState === 'WEAKENING'
                    ? 'var(--tv-amber-text)'
                    : 'var(--tv-text-muted)'
            return (
              <button
                key={cell.cellId}
                type="button"
                onClick={() => {
                  if (isSelected) {
                    setSectorGroupFilter('')
                    setMoneyTierFilter('')
                  } else {
                    setPriceTierFilter('')
                    setSectorGroupFilter(cell.sectorGroup)
                    setMoneyTierFilter(cell.moneyTier)
                  }
                }}
                title={`${cell.labelVi} · ${cell.symbolCount} mã · Tiền vào ${cell.inflowPct.toFixed(0)}% · Δ5p ${cell.flowAccel5d >= 0 ? '+' : ''}${cell.flowAccel5d.toFixed(0)}% · Top: ${cell.topTickers.join(', ') || '—'}`}
                className="px-1.5 py-0.5 rounded border cursor-pointer inline-flex items-center gap-1 shrink-0 whitespace-nowrap"
                style={{
                  backgroundColor: isSelected ? 'rgba(41, 98, 255, 0.2)' : 'var(--tv-bg-elevated)',
                  borderColor: isSelected ? '#2962FF' : 'var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <span className="w-1.5 h-1.5 rounded-full shrink-0" style={{ backgroundColor: qColor }} />
                <span className="font-bold">
                  {cell.sectorGroup.replace('GROUP_', 'N')}-{cell.moneyTier}
                </span>
                <span style={{ color: qColor }}>{cell.inflowPct.toFixed(0)}%</span>
              </button>
            )
          })}

        {showNineBallRadar &&
          result?.nineBallRotation &&
          (() => {
            const pCell = result.nineBallRotation.pennyCell
            const pennySelected = priceTierFilter === 'UNDER_10K'
            return (
              <button
                type="button"
                onClick={() => {
                  if (pennySelected) {
                    setPriceTierFilter('')
                  } else {
                    setSectorGroupFilter('')
                    setMoneyTierFilter('')
                    setPriceTierFilter('UNDER_10K')
                  }
                }}
                title={`${pCell.labelVi} (tính trên giá Raw chưa chia tách) · ${pCell.symbolCount} mã · Tiền vào ${pCell.inflowPct.toFixed(0)}%`}
                className="px-1.5 py-0.5 rounded border cursor-pointer inline-flex items-center gap-1 font-semibold shrink-0 whitespace-nowrap"
                style={{
                  backgroundColor: pennySelected ? 'rgba(255, 152, 0, 0.22)' : 'var(--tv-bg-elevated)',
                  borderColor: pennySelected ? 'rgba(180, 83, 9, 0.65)' : 'var(--tv-border)',
                  color: 'var(--tv-amber-text)',
                }}
              >
                <span>Trà đá &lt;10k ({pCell.symbolCount})</span>
                <span>{pCell.inflowPct.toFixed(0)}%</span>
              </button>
            )
          })()}

        <div className="tv-divider-v shrink-0" />

        <select
          aria-label="Thêm tín hiệu QMV kết hợp (AND)"
          value={pendingSignalId}
          onChange={(e) => addSignalChip(e.target.value)}
          className="max-w-[185px] px-1.5 py-0.5 rounded text-[10px] shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="">+ Tín hiệu QMV (AND)...</option>
          {visibleCatalog.map((sig) => (
            <option key={sig.id} value={sig.id}>
              {sig.isOhlcvProxy ? '[Proxy] ' : ''}
              {sig.labelVi}
            </option>
          ))}
        </select>

        <label
          className="inline-flex items-center gap-1 cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{ color: 'var(--tv-text-secondary)' }}
          title="Mặc định ẩn các tín hiệu nến nhiễu ngoài QMV; bật để hiện đủ 135 tín hiệu sumi-core"
        >
          <input
            type="checkbox"
            checked={showAllCatalog}
            onChange={(e) => setShowAllCatalog(e.target.checked)}
            className="m-0"
          />
          <span>Đủ 135 TH</span>
        </label>

        {selectedSignals.map((sigId) => {
          const meta = signalLabelMap.get(sigId)
          return (
            <span
              key={sigId}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded font-semibold shrink-0 whitespace-nowrap"
              style={{
                backgroundColor: 'rgba(41, 98, 255, 0.16)',
                border: '1px solid rgba(41, 98, 255, 0.45)',
                color: 'var(--tv-accent)',
              }}
            >
              <span>{meta?.labelVi ?? sigId}</span>
              <button
                type="button"
                onClick={() => removeSignalChip(sigId)}
                className="p-0 bg-transparent border-0 cursor-pointer text-current"
                title="Gỡ điều kiện này"
              >
                <X className="w-3 h-3" />
              </button>
            </span>
          )
        })}

        <span className="inline-flex items-center gap-0.5 font-semibold text-[#2962FF] shrink-0 whitespace-nowrap">
          <Radar className="w-2.5 h-2.5" />
          <span>Lọc nhanh:</span>
        </span>
        {QMV_QUICK_PRESETS.map((preset) => {
          const active =
            preset.signals.length === selectedSignals.length &&
            preset.signals.every((s) => selectedSignals.includes(s))
          return (
            <button
              key={preset.label}
              type="button"
              onClick={() => setSelectedSignals(active ? [] : preset.signals)}
              title={preset.title}
              className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border cursor-pointer shrink-0 whitespace-nowrap"
              style={{
                backgroundColor: active ? 'var(--tv-accent-soft)' : 'var(--tv-bg-elevated)',
                borderColor: active ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: active ? 'var(--tv-accent)' : 'var(--tv-text-primary)',
              }}
            >
              <Plus className="w-2.5 h-2.5" />
              <span>{preset.label}</span>
            </button>
          )
        })}
      </div>

      <div role="status" className="sr-only-live">
        {liveStatus}
      </div>

      {/* Semantic Sortable QMV Screener Table (`>= 145px` scrollRegion / `>= 115px` tbody at 276px dock!) */}
      <div
        role="region"
        aria-labelledby="screener-table-caption"
        tabIndex={0}
        className="flex-1 min-h-0 overflow-auto tv-scroll"
        onScroll={(e) => {
          const el = e.currentTarget
          if (renderLimit < sortedRows.length && el.scrollTop + el.clientHeight >= el.scrollHeight - 160) {
            setRenderLimit((prev) => Math.min(sortedRows.length, prev + 100))
          }
        }}
      >
        {isDojoBlindUnrevealed ? (
          <div
            className="flex flex-col items-center justify-center h-full p-4 text-center gap-1.5 text-[11px]"
            style={{ color: 'var(--tv-text-secondary)' }}
          >
            <div
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded font-bold text-[11.5px]"
              style={{
                backgroundColor: 'rgba(251, 192, 45, 0.14)',
                border: '1px solid rgba(180, 83, 9, 0.4)',
                color: 'var(--tv-warn-text)',
              }}
            >
              <Lock className="w-3.5 h-3.5 shrink-0" />
              <span>🔒 Đang Thi Mù Dojo — Tạm Khóa Bảng Tầm Soát Chống Lộ Đề</span>
            </div>
            <p className="m-0 max-w-xl">
              Bảng lọc 475 mã đang được ẩn tạm thời trong phiên Luyện Mù ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) để không tiết lộ tên mã thật hay phân ngành. Nhấn <strong>&ldquo;Lật Mở Mã Thật&rdquo;</strong> trên thanh Dojo để mở lại toàn bộ bảng tầm soát.
            </p>
          </div>
        ) : (
        <table className="tv-table tabular-nums min-w-[940px]">
          <caption id="screener-table-caption" className="sr-only-live">
            Bảng lọc kỹ thuật chuẩn QMV (475 mã Việt Nam · Phân nhóm Ngành & Dòng tiền DT1/DT2/DT3)
          </caption>
          <thead>
            <tr>
              {renderSortHeader('symbol', 'Mã')}
              <th scope="col">Ngành QMV</th>
              <th scope="col" title="Phân nhóm Dòng tiền QMV: DT1 (Tạo lập/Trụ) · DT2 (Mid-cap) · DT3 (Đầu cơ)">
                DT
              </th>
              {renderSortHeader('lastClose', 'Giá đóng', true)}
              {renderSortHeader('changePct', '% Đổi', true)}
              {renderSortHeader('lastVolume', 'KLGD', true)}
              {renderSortHeader('rvol20', 'RVol(20)', true)}
              {renderSortHeader('starRating', '0–5★ Động lượng', true, 'Thang điểm QMV Blackbox Proxy v2 (0–5★ + Tốt hơn/Ổn định/Kém hơn)')}
              {renderSortHeader(
                'qmvFlowZ50T05',
                'Chu kỳ Z50 (T+/Sóng)',
                true,
                'OHLCV Proxy Z-50 [0..100]: <=30 Duy trì (xanh) · >=70 Bão hòa (đỏ)',
              )}
              {renderSortHeader('rsi14', 'RSI(14)', true)}
              {renderSortHeader('pe', 'P/E · ROE · An toàn', true, 'Định giá DN01 + Cổng Không được chết / Beneish M-Score')}
              {renderSortHeader('qmvRealTmc', 'QMV TMC', true, 'Hộp đen QMV Thật từ Yumeko')}
              <th scope="col">1W / 1D / 1H</th>
              {renderSortHeader('healthScore', 'Điểm SK', true)}
              <th scope="col">Tín hiệu QMV kích hoạt</th>
            </tr>
          </thead>
          <tbody>
            {sortedRows.length === 0 ? (
              <tr>
                <td colSpan={15} className="text-center py-6" style={{ color: 'var(--tv-text-secondary)' }}>
                  {scanning
                    ? 'Đang quét 475 mã Việt Nam theo bộ tiêu chí QMV...'
                    : 'Không có cổ phiếu nào khớp tổ hợp điều kiện hiện tại. Nhấn "Gỡ bộ lọc mặc định" để mở rộng.'}
                </td>
              </tr>
            ) : (
              visibleRows.map((row) => {
                const tb = tierBadgeStyle(row.moneyTier)
                const z5 = row.qmvFlowZ50T05
                const z20 = row.qmvFlowZ50T20
                return (
                  /* unslop-anything-ignore clickable-div */
                  <tr
                    key={row.ticker}
                    className="cursor-pointer"
                    onClick={() => setActiveTicker(row.ticker)}
                    title={`Nhấp để mở biểu đồ ${row.ticker} (${row.qmvSectorLabel ?? row.exchange})`}
                  >
                    <td>
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation()
                            setActiveTicker(row.ticker)
                          }}
                          className="bg-transparent border-0 p-0 font-bold text-[#2962FF] cursor-pointer text-left hover:underline"
                        >
                          {row.symbol}
                        </button>
                        <span className="text-[9.5px]" style={{ color: 'var(--tv-text-muted)' }}>
                          {row.exchange}
                        </span>
                        {row.inQmv30 ? (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(251, 192, 45, 0.18)', color: 'var(--tv-warn-text)' }}
                          >
                            QMV30
                          </span>
                        ) : row.inQmv60 ? (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-semibold"
                            style={{ backgroundColor: 'rgba(41, 98, 255, 0.14)', color: '#5B8DEF' }}
                          >
                            QMV60
                          </span>
                        ) : null}
                      </div>
                    </td>
                    <td className="text-[11px] max-w-[145px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                      {row.qmvSectorLabel ?? '—'}
                    </td>
                    <td>
                      {row.moneyTier ? (
                        <span
                          className="px-1.5 py-0.5 rounded text-[10px] font-bold"
                          style={{ backgroundColor: tb.bg, color: tb.fg }}
                        >
                          {row.moneyTier}
                        </span>
                      ) : (
                        '—'
                      )}
                    </td>
                    <td className="text-right font-medium">{row.lastClose.toLocaleString('en-US')}</td>
                    <td
                      className="text-right font-semibold"
                      style={{ color: row.changePct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                    >
                      {row.changePct >= 0 ? '+' : ''}
                      {row.changePct.toFixed(2)}%
                    </td>
                    <td className="text-right">{Math.round(row.lastVolume).toLocaleString('en-US')}</td>
                    <td
                      className="text-right font-medium"
                      style={{
                        color:
                          row.rvol20 != null && row.rvol20 >= 1.5
                            ? 'var(--tv-up)'
                            : row.rvol20 != null && row.rvol20 <= 0.65
                              ? 'var(--tv-warn-text)'
                              : undefined,
                      }}
                    >
                      {row.rvol20 != null ? `${row.rvol20.toFixed(2)}x` : '—'}
                    </td>
                    <td className="text-right text-[10.5px]">
                      <span
                        className="font-bold"
                        style={{
                          color:
                            (row.starRating ?? 0) >= 4
                              ? 'var(--tv-up)'
                              : (row.starRating ?? 0) <= 1
                                ? 'var(--tv-down)'
                                : 'var(--tv-warn-text)',
                        }}
                      >
                        {'★'.repeat(Math.max(0, Math.min(5, row.starRating ?? 0)))}
                        {'☆'.repeat(Math.max(0, 5 - Math.max(0, Math.min(5, row.starRating ?? 0))))}
                      </span>{' '}
                      <span
                        className="text-[9.5px]"
                        style={{
                          color:
                            row.starMomentum === 'Tốt hơn'
                              ? '#089981'
                              : row.starMomentum === 'Kém hơn'
                                ? '#F23645'
                                : 'var(--tv-text-muted)',
                        }}
                      >
                        {row.starMomentum ?? ''}
                      </span>
                    </td>
                    <td className="text-right text-[11px]">
                      {z5 != null ? (
                        <span>
                          <strong
                            style={{
                              color: z5 <= 30 ? 'var(--tv-up)' : z5 >= 70 ? 'var(--tv-down)' : 'var(--tv-text-primary)',
                            }}
                          >
                            {z5.toFixed(0)}
                          </strong>
                          <span style={{ color: 'var(--tv-text-muted)' }}> / </span>
                          <span
                            style={{
                              color:
                                z20 != null && z20 <= 30
                                  ? 'var(--tv-up)'
                                  : z20 != null && z20 >= 70
                                    ? 'var(--tv-down)'
                                    : 'var(--tv-text-secondary)',
                            }}
                          >
                            {z20 != null ? z20.toFixed(0) : '—'}
                          </span>
                        </span>
                      ) : (
                        '—'
                      )}
                    </td>
                    <td
                      className="text-right"
                      style={{
                        color:
                          row.rsi14 != null && row.rsi14 <= 30
                            ? 'var(--tv-up)'
                            : row.rsi14 != null && row.rsi14 >= 70
                              ? 'var(--tv-down)'
                              : undefined,
                      }}
                    >
                      {row.rsi14 != null ? row.rsi14.toFixed(1) : '—'}
                    </td>
                    <td className="text-right text-[10.5px]">
                      <div className="inline-flex items-center gap-1 justify-end">
                        {row.pe != null || row.roe != null ? (
                          <span>
                            <span>{row.pe != null ? `${row.pe.toFixed(1)}x` : '—'}</span>
                            <span style={{ color: 'var(--tv-text-muted)' }}> · </span>
                            <span style={{ color: (row.roe ?? 0) >= 15 ? 'var(--tv-up)' : 'var(--tv-text-secondary)' }}>
                              {row.roe != null ? `${row.roe.toFixed(0)}%` : '—'}
                            </span>
                          </span>
                        ) : (
                          <span>—</span>
                        )}
                        {row.safetyPassed === false || row.beneishManipulatorRisk ? (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(242, 54, 69, 0.18)', color: '#F23645' }}
                            title={row.safetySummary ?? 'Cảnh báo rủi ro BCTC / M-Score'}
                          >
                            RỦI RO
                          </span>
                        ) : row.safetyPassed === true ? (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(8, 153, 129, 0.16)', color: '#089981' }}
                            title={`${row.safetySummary ?? 'Đạt Không được chết'}${row.beneishMScore != null ? ` · M=${row.beneishMScore.toFixed(2)}` : ''}`}
                          >
                            SAFE
                          </span>
                        ) : null}
                        {row.u6QualityPassed === false ? (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(242, 54, 69, 0.2)', color: '#F87171' }}
                            title={row.u6VetoReasonVi ?? 'Chặn cứng Cổng U6 BCTC PIT'}
                          >
                            CHẶN U6
                          </span>
                        ) : row.pitQuarterLabel ? (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(16, 185, 129, 0.16)', color: '#10B981' }}
                            title={`PIT ${row.pitQuarterLabel} · ROE ${row.pitRoePct != null ? `${row.pitRoePct.toFixed(1)}%` : '—'} · EPS YoY ${row.pitEpsYoyPct != null ? `${row.pitEpsYoyPct >= 0 ? '+' : ''}${row.pitEpsYoyPct.toFixed(1)}%` : '—'} · Pha loãng IAS-33 ${row.pitDilutionPct != null ? `${row.pitDilutionPct.toFixed(1)}%` : '0%'}`}
                          >
                            U6 {row.pitEpsYoyPct != null ? `${row.pitEpsYoyPct >= 0 ? '+' : ''}${row.pitEpsYoyPct.toFixed(0)}%` : '✓'}
                          </span>
                        ) : null}
                        {row.u3GatePassed && (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(59, 130, 246, 0.16)', color: '#60A5FA' }}
                            title={`Đạt Cổng U3 RS · RS20 ${row.rs20Pct != null ? `${row.rs20Pct >= 0 ? '+' : ''}${row.rs20Pct.toFixed(1)}%` : '—'} · Ext SMA50 ${row.extSma50Pct != null ? `${row.extSma50Pct >= 0 ? '+' : ''}${row.extSma50Pct.toFixed(1)}%` : '—'}`}
                          >
                            U3
                          </span>
                        )}
                      </div>
                    </td>
                    <td className="text-right text-[10.5px]">
                      {row.qmvRealProvenance ? (
                        <span className="inline-flex items-center gap-1">
                          {row.qmvRealMoneyInToday && (
                            <span
                              role="img"
                              aria-label="Tiền vào hôm nay"
                              className="w-1.5 h-1.5 rounded-full"
                              style={{ backgroundColor: '#089981' }}
                              title="TIENVAO_TODAY (Yumeko QMV Thật)"
                            />
                          )}
                          <span
                            className="font-semibold"
                            style={{
                              color:
                                (row.qmvRealTmc ?? 0) > 0
                                  ? 'var(--tv-up)'
                                  : (row.qmvRealTmc ?? 0) < 0
                                    ? 'var(--tv-down)'
                                    : 'var(--tv-text-primary)',
                            }}
                          >
                            {row.qmvRealTmc != null ? row.qmvRealTmc.toFixed(1) : '✓'}
                          </span>
                        </span>
                      ) : (
                        <span style={{ color: 'var(--tv-text-muted)' }}>—</span>
                      )}
                    </td>
                    <td>
                      <div className="flex items-center gap-1">
                        {row.weeklyRegimeShort && (
                          <span
                            className="px-1 py-0 rounded text-[9.5px] font-semibold"
                            style={{ backgroundColor: 'var(--tv-bg-elevated)', color: 'var(--tv-text-secondary)' }}
                            title={`Khung tuần 1W: ${row.weeklyRegime ?? ''}`}
                          >
                            W:{row.weeklyRegimeShort}
                          </span>
                        )}
                        <span
                          className="px-1.5 py-0.5 rounded text-[10px] font-semibold"
                          style={{
                            backgroundColor:
                              row.regime === 'Uptrend' || row.regime === 'Recovery'
                                ? 'rgba(8, 153, 129, 0.16)'
                                : row.regime === 'Downtrend'
                                  ? 'rgba(242, 54, 69, 0.16)'
                                  : 'var(--tv-bg-elevated)',
                            color:
                              row.regime === 'Uptrend' || row.regime === 'Recovery'
                                ? 'var(--tv-up)'
                                : row.regime === 'Downtrend'
                                  ? 'var(--tv-down)'
                                  : 'var(--tv-text-secondary)',
                          }}
                        >
                          {row.regimeShort}
                        </span>
                        {row.hourlyTiming && (
                          <span
                            className="px-1 py-0 rounded text-[9.5px] font-bold"
                            style={{
                              backgroundColor:
                                row.hourlyTiming === 'BULL_1H'
                                  ? 'rgba(8, 153, 129, 0.18)'
                                  : row.hourlyTiming === 'PULLBACK_1H'
                                    ? 'rgba(41, 98, 255, 0.16)'
                                    : 'rgba(242, 54, 69, 0.14)',
                              color:
                                row.hourlyTiming === 'BULL_1H'
                                  ? '#089981'
                                  : row.hourlyTiming === 'PULLBACK_1H'
                                    ? '#5B8DEF'
                                    : '#F23645',
                            }}
                          >
                            {row.hourlyTiming.replace('_1H', '')}
                          </span>
                        )}
                        {row.mtfAligned && (
                          <span
                            className="px-1 py-0 rounded text-[9px] font-bold"
                            style={{ backgroundColor: 'rgba(8, 153, 129, 0.2)', color: '#089981' }}
                            title="Đồng pha Đa Khung (MTF Aligned)"
                          >
                            MTF
                          </span>
                        )}
                      </div>
                    </td>
                    <td
                      className="text-right font-bold"
                      style={{
                        color:
                          (row.healthScore ?? 0) >= 25
                            ? 'var(--tv-up)'
                            : (row.healthScore ?? 0) <= -25
                              ? 'var(--tv-down)'
                              : 'var(--tv-text-primary)',
                      }}
                    >
                      {row.healthScore != null ? row.healthScore.toFixed(0) : '—'}
                    </td>
                    <td className="max-w-[270px] truncate text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      {row.matchedSignals.length > 0 ? row.matchedSignals.join(' · ') : '—'}
                    </td>
                  </tr>
                )
              })
            )}
          </tbody>
        </table>
        )}
      </div>
    </div>
  )
}
