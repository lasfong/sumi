import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Bookmark,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Download,
  FilterX,
  ListPlus,
  Lock,
  Radar,
  RefreshCw,
  SlidersHorizontal,
  Trash2,
  X,
} from 'lucide-react'
import * as api from '../../api/tauri'
import { computeRenderedSplitBottomDockHeight } from '../../store/layoutGeometryPersistence'
import { useWorkspaceStore } from '../../store/workspaceStore'
import { normalizeViSearch } from '../../utils/vnMarket'
import type {
  MarketTacticalPhaseSnapshotDto,
  ScreenerExchangeFilter,
  ScreenerRowDto,
  SignalCatalogItemDto,
  StockScreenerResponse,
  YumekoPracticalBasketsDto,
} from '../../types/market'

type SortKey =
  | 'symbol'
  | 'lastClose'
  | 'changePct'
  | 'lastVolume'
  | 'rvol20'
  | 'nativeBbPriorityScore'
  | 'starRating'
  | 'qmvFlowZ50T05'
  | 'rsi14'
  | 'pe'
  | 'roe'
  | 'qmvRealTmc'
  | 'healthScore'

export type SumiV4QuickPresetMode =
  | 'none'
  | 'flipzone_dryup'
  | 'stealth_accum'
  | 'tier1_only'
  | 'exit_warning'

export const SCREENER_LAST_FILTER_STORAGE_KEY = 'sumi_screener_last_filter_v45'

export const SCREENER_ROW_HEIGHT_PX = 28
export const SCREENER_OVERSCAN_ROWS = 10
export const SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX = 384
export const SCREENER_COMPACT_VIEWPORT_HEIGHT_CUTOFF_PX = 860
export const SCREENER_MIN_DOCK_HEIGHT_FOR_AUTO_MACRO_DRAWER_PX = 350

export function resolveDefaultScreenerMacroDrawerOpen(
  viewportHeightPx?: number,
  renderedDockHeightPx?: number,
  isDockMaximized = false,
): boolean {
  if (
    !isDockMaximized &&
    typeof renderedDockHeightPx === 'number' &&
    Number.isFinite(renderedDockHeightPx) &&
    renderedDockHeightPx < SCREENER_MIN_DOCK_HEIGHT_FOR_AUTO_MACRO_DRAWER_PX
  ) {
    return false
  }
  if (typeof viewportHeightPx === 'number' && Number.isFinite(viewportHeightPx)) {
    return viewportHeightPx >= SCREENER_COMPACT_VIEWPORT_HEIGHT_CUTOFF_PX
  }
  if (typeof window === 'undefined') {
    return true
  }
  return window.innerHeight >= SCREENER_COMPACT_VIEWPORT_HEIGHT_CUTOFF_PX
}

export type IndexedScreenerRow = ScreenerRowDto & {
  readonly _searchKey: string
}

export interface ScreenerVirtualWindow {
  startIdx: number
  endIdx: number
  topPadPx: number
  bottomPadPx: number
}

export function buildScreenerRowSearchKey(
  row: Pick<
    ScreenerRowDto,
    'ticker' | 'symbol' | 'description' | 'qmvSectorLabel' | 'moneyTier'
  >,
): string {
  return normalizeViSearch(
    [row.ticker, row.symbol, row.description, row.qmvSectorLabel, row.moneyTier]
      .filter(Boolean)
      .join(' '),
  )
}

export function tokenizeScreenerSearchQuery(rawQuery: string | null | undefined): string[] {
  const qNorm = normalizeViSearch(rawQuery)
  return qNorm ? qNorm.split(/\s+/).filter(Boolean) : []
}

export function matchesPrecomputedScreenerSearchKey(
  searchKey: string,
  queryTokens: readonly string[],
): boolean {
  if (queryTokens.length === 0) return true
  return queryTokens.every((tok) => searchKey.includes(tok))
}

export function computeScreenerVirtualWindow(params: {
  totalRows: number
  scrollTop: number
  viewportHeight: number
  rowHeightPx?: number
  overscanRows?: number
}): ScreenerVirtualWindow {
  const totalRows = Math.max(0, Math.floor(params.totalRows))
  if (totalRows === 0) {
    return { startIdx: 0, endIdx: 0, topPadPx: 0, bottomPadPx: 0 }
  }
  const rowH =
    typeof params.rowHeightPx === 'number' && params.rowHeightPx > 0
      ? params.rowHeightPx
      : SCREENER_ROW_HEIGHT_PX
  const overscan =
    typeof params.overscanRows === 'number' && params.overscanRows >= 0
      ? Math.floor(params.overscanRows)
      : SCREENER_OVERSCAN_ROWS
  const effViewportH =
    typeof params.viewportHeight === 'number' &&
    Number.isFinite(params.viewportHeight) &&
    params.viewportHeight > 0
      ? params.viewportHeight
      : SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX
  const maxScrollTop = Math.max(0, totalRows * rowH - effViewportH)
  const clampedScrollTop = Math.max(
    0,
    Math.min(Number.isFinite(params.scrollTop) ? params.scrollTop : 0, maxScrollTop),
  )
  const visibleCount = Math.max(1, Math.ceil(effViewportH / rowH))
  const rawFirst = Math.max(0, Math.floor(clampedScrollTop / rowH))
  const startIdx = Math.max(0, rawFirst - overscan)
  const endIdx = Math.min(
    totalRows,
    Math.max(
      startIdx + visibleCount + overscan * 2,
      Math.ceil((clampedScrollTop + effViewportH) / rowH) + overscan,
    ),
  )
  const topPadPx = startIdx * rowH
  const bottomPadPx = Math.max(0, (totalRows - endIdx) * rowH)
  return { startIdx, endIdx, topPadPx, bottomPadPx }
}

export interface PersistedScreenerFilterV45 {
  exchangeFilter: ScreenerExchangeFilter
  sectorGroupFilter: string
  sectorFilter: string
  moneyTierFilter: string
  priceTierFilter: string
  defaultLiq50k: boolean
  hideBoCung: boolean
  onlySafeAntiDelisting: boolean
  onlyU6QualityPass: boolean
  onlyU3LeaderPass: boolean
  v4PresetMode: SumiV4QuickPresetMode
  categoryFilter: string
  selectedSignals: string[]
  regimeFilter: string
  minRsi: string
  maxRsi: string
  minRvol: string
  minChangePct: string
  macdFilter: 'all' | 'positive' | 'negative'
  minHealthScore: string
  weeklyRegimeFilter: string
  enableMtf1h: boolean
  maxPe: string
  maxPb: string
  minRoe: string
  onlyMoneyInToday: boolean
  minQmvTmc: string
}

/** Smart QMV first-open default: `★ Ứng Viên Tiền Vào Chuẩn QMV` (`~15–35` high-conviction inflow candidates). */
export const DEFAULT_V45_QMV_SCREENER_FILTER: PersistedScreenerFilterV45 = {
  exchangeFilter: 'PIT_DT1_DT2',
  sectorGroupFilter: '',
  sectorFilter: '',
  moneyTierFilter: '',
  priceTierFilter: '',
  defaultLiq50k: true,
  hideBoCung: true,
  onlySafeAntiDelisting: true,
  onlyU6QualityPass: false,
  onlyU3LeaderPass: false,
  v4PresetMode: 'tier1_only',
  categoryFilter: 'all',
  selectedSignals: [],
  regimeFilter: '',
  minRsi: '',
  maxRsi: '',
  minRvol: '',
  minChangePct: '',
  macdFilter: 'all',
  minHealthScore: '',
  weeklyRegimeFilter: '',
  enableMtf1h: false,
  maxPe: '',
  maxPb: '',
  minRoe: '',
  onlyMoneyInToday: false,
  minQmvTmc: '',
}

const VALID_V4_PRESET_MODES: ReadonlySet<SumiV4QuickPresetMode> = new Set([
  'none',
  'flipzone_dryup',
  'stealth_accum',
  'tier1_only',
  'exit_warning',
])

function resolveBrowserStorage(): Storage | null {
  if (typeof window === 'undefined') return null
  try {
    const ls = window.localStorage
    return ls && typeof ls.getItem === 'function' ? ls : null
  } catch {
    return null
  }
}

export function parseScreenerFilterRecordV45(raw: unknown): PersistedScreenerFilterV45 | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return null
  }
  const parsed = raw as Record<string, unknown>
  const rawPreset = parsed.v4PresetMode as SumiV4QuickPresetMode
  const rawMacd = parsed.macdFilter
  return {
    exchangeFilter:
      typeof parsed.exchangeFilter === 'string' && parsed.exchangeFilter.trim()
        ? (parsed.exchangeFilter as ScreenerExchangeFilter)
        : DEFAULT_V45_QMV_SCREENER_FILTER.exchangeFilter,
    sectorGroupFilter: String(parsed.sectorGroupFilter ?? ''),
    sectorFilter: String(parsed.sectorFilter ?? ''),
    moneyTierFilter: String(parsed.moneyTierFilter ?? ''),
    priceTierFilter: String(parsed.priceTierFilter ?? ''),
    defaultLiq50k:
      typeof parsed.defaultLiq50k === 'boolean'
        ? parsed.defaultLiq50k
        : DEFAULT_V45_QMV_SCREENER_FILTER.defaultLiq50k,
    hideBoCung:
      typeof parsed.hideBoCung === 'boolean'
        ? parsed.hideBoCung
        : DEFAULT_V45_QMV_SCREENER_FILTER.hideBoCung,
    onlySafeAntiDelisting:
      typeof parsed.onlySafeAntiDelisting === 'boolean'
        ? parsed.onlySafeAntiDelisting
        : DEFAULT_V45_QMV_SCREENER_FILTER.onlySafeAntiDelisting,
    onlyU6QualityPass: Boolean(parsed.onlyU6QualityPass ?? false),
    onlyU3LeaderPass: Boolean(parsed.onlyU3LeaderPass ?? false),
    v4PresetMode: VALID_V4_PRESET_MODES.has(rawPreset)
      ? rawPreset
      : DEFAULT_V45_QMV_SCREENER_FILTER.v4PresetMode,
    categoryFilter: String(parsed.categoryFilter ?? 'all'),
    selectedSignals: Array.isArray(parsed.selectedSignals)
      ? parsed.selectedSignals.filter((x): x is string => typeof x === 'string')
      : [],
    regimeFilter: String(parsed.regimeFilter ?? ''),
    minRsi: String(parsed.minRsi ?? ''),
    maxRsi: String(parsed.maxRsi ?? ''),
    minRvol: String(parsed.minRvol ?? ''),
    minChangePct: String(parsed.minChangePct ?? ''),
    macdFilter: rawMacd === 'positive' || rawMacd === 'negative' ? rawMacd : 'all',
    minHealthScore: String(parsed.minHealthScore ?? ''),
    weeklyRegimeFilter: String(parsed.weeklyRegimeFilter ?? ''),
    enableMtf1h: Boolean(parsed.enableMtf1h ?? false),
    maxPe: String(parsed.maxPe ?? ''),
    maxPb: String(parsed.maxPb ?? ''),
    minRoe: String(parsed.minRoe ?? ''),
    onlyMoneyInToday: Boolean(parsed.onlyMoneyInToday ?? false),
    minQmvTmc: String(parsed.minQmvTmc ?? ''),
  }
}

export function readInitialScreenerFilterV45(
  storage: Pick<Storage, 'getItem'> | null = resolveBrowserStorage(),
): PersistedScreenerFilterV45 {
  if (!storage) return { ...DEFAULT_V45_QMV_SCREENER_FILTER }
  try {
    const raw = storage.getItem(SCREENER_LAST_FILTER_STORAGE_KEY)
    if (!raw) return { ...DEFAULT_V45_QMV_SCREENER_FILTER }
    return (
      parseScreenerFilterRecordV45(JSON.parse(raw)) ?? {
        ...DEFAULT_V45_QMV_SCREENER_FILTER,
      }
    )
  } catch {
    return { ...DEFAULT_V45_QMV_SCREENER_FILTER }
  }
}

export function persistScreenerFilterV45(
  filter: PersistedScreenerFilterV45,
  storage: Pick<Storage, 'setItem'> | null = resolveBrowserStorage(),
): void {
  if (!storage) return
  try {
    storage.setItem(SCREENER_LAST_FILTER_STORAGE_KEY, JSON.stringify(filter))
  } catch {
    // ignore quota / sandbox errors
  }
}

export interface ScreenerActiveFilterCheckInput {
  defaultLiq50k: boolean
  hideBoCung: boolean
  onlySafeAntiDelisting: boolean
  onlyU6QualityPass: boolean
  onlyU3LeaderPass: boolean
  effLockPhase4WeakRs20: boolean
  v4PresetMode: SumiV4QuickPresetMode
  moneyTierFilter: string
  selectedSignalsCount: number
  sectorGroupFilter: string
  sectorFilter: string
  priceTierFilter: string
  regimeFilter: string
  minRsi: string
  maxRsi: string
  minRvol: string
  minChangePct: string
  macdFilter: 'all' | 'positive' | 'negative'
  minHealthScore: string
  weeklyRegimeFilter: string
  enableMtf1h: boolean
  maxPe: string
  maxPb: string
  minRoe: string
  onlyMoneyInToday: boolean
  minQmvTmc: string
  isQmvPracticalBasket?: boolean
}

export function isYumekoPracticalBasketFilter(
  filter: ScreenerExchangeFilter | string,
): boolean {
  return (
    filter === 'QMV_PORTFOLIO' ||
    filter === 'QMV_SCREENER' ||
    filter === 'QMV_IDEALS'
  )
}

export function resolveYumekoPracticalPluginVisible(
  result: Pick<StockScreenerResponse, 'yumekoBaskets'> | null | undefined,
  yumekoDbDetected: boolean | null | undefined,
  isDojoBlindUnrevealed: boolean,
): boolean {
  if (isDojoBlindUnrevealed) return false
  if (result) return Boolean(result.yumekoBaskets)
  return Boolean(yumekoDbDetected)
}

export function isTacticalPhase4(
  tp: MarketTacticalPhaseSnapshotDto | null | undefined,
): boolean {
  if (!tp) return false
  if (tp.phaseNumber === 4) return true
  const code = String(tp.phaseCode || tp.phase || '')
    .trim()
    .toLowerCase()
  return (
    code === 'phase4_narrow_pillar_sideway' ||
    code === 'phase_4_narrow_pillar_sideway'
  )
}

export function reconcilePhase4WeakRs20Override(
  override: boolean | null,
  tp: MarketTacticalPhaseSnapshotDto | null | undefined,
): boolean | null {
  if (!tp) return override
  return isTacticalPhase4(tp) ? override : null
}

export function resolveEffectivePhase4WeakRs20Lock(
  override: boolean | null,
  tp: MarketTacticalPhaseSnapshotDto | null | undefined,
): boolean {
  const reconciled = reconcilePhase4WeakRs20Override(override, tp)
  return reconciled ?? Boolean(tp?.lockWeakRs20Default)
}

export function clearPhase4WeakRs20OverrideForRuleB5(
  tp: MarketTacticalPhaseSnapshotDto | null | undefined,
): boolean | null {
  return !tp || isTacticalPhase4(tp) ? false : null
}

export function computeHasAnyActiveScreenerFilter(
  s: ScreenerActiveFilterCheckInput,
): boolean {
  return Boolean(
    s.defaultLiq50k ||
      s.hideBoCung ||
      s.onlySafeAntiDelisting ||
      s.onlyU6QualityPass ||
      s.onlyU3LeaderPass ||
      s.effLockPhase4WeakRs20 ||
      s.v4PresetMode !== 'none' ||
      s.moneyTierFilter ||
      s.selectedSignalsCount > 0 ||
      s.sectorGroupFilter ||
      s.sectorFilter ||
      s.priceTierFilter ||
      s.regimeFilter ||
      s.minRsi.trim() ||
      s.maxRsi.trim() ||
      s.minRvol.trim() ||
      s.minChangePct.trim() ||
      s.macdFilter !== 'all' ||
      s.minHealthScore.trim() ||
      s.weeklyRegimeFilter ||
      s.enableMtf1h ||
      s.maxPe.trim() ||
      s.maxPb.trim() ||
      s.minRoe.trim() ||
      s.onlyMoneyInToday ||
      s.minQmvTmc.trim() ||
      Boolean(s.isQmvPracticalBasket),
  )
}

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

const SUMI_V4_TWO_STEP_PRESETS: Array<{
  mode: Exclude<SumiV4QuickPresetMode, 'none'>
  label: string
  title: string
  isWarning?: boolean
}> = [
  {
    mode: 'flipzone_dryup',
    label: '★ Sumi v4 Chuẩn: Điểm Mua M2 (Vượt Cản LVN · Sig 4) & M3 (Retest Tiết Cung · Sig 3)',
    title:
      'Bước 1 đạt Cổng Dòng Tiền Sumi Native BB v4.1 (Tiền Khỏe/Duy Trì, EM03 ≥ -0.05, không FOMO ≥82, Node 0..3 trên SMA50) + Bước 2 kích hoạt M2 Vượt Cản LVN (↔ QMV Signal 4) hoặc M3 Retest Flip-Zone ≤2 chạm tiết cung 2A-2 (↔ QMV Signal 3) với R:R ≥ 1.2',
  },
  {
    mode: 'stealth_accum',
    label: '★ Sumi v4: Tầng 1 Tiền Vào + Gom Ngầm Nền Hẹp (Stealth Accum)',
    title:
      'Bước 1 đạt Cổng Dòng Tiền Sumi Native BB v4.1 + Gom ngầm nền hẹp (TMC > TMA50, EM05 > 0, biên độ hẹp trước khi nổ sóng)',
  },
  {
    mode: 'tier1_only',
    label: '◇ Tầng 1 Đơn Thuần: Danh Sách Cổ Phiếu Có Tiền Vào (Native BB v4.1)',
    title:
      'Lọc toàn bộ cổ phiếu đang có Dòng tiền Tổ chức T+2 chảy vào (Sumi Native BB v4.1 đạt cổng Tầng 1), xếp hạng theo Điểm Ưu Tiên Vốn 0–100',
  },
  {
    mode: 'exit_warning',
    label: '⚠ Cảnh Báo Tiền Ra / Phân Kỳ Đỉnh ≥2/3 & Climax (Canh Bán)',
    title:
      'Cảnh báo Đỉnh Cây Thông Climax, Phân kỳ Âm đồng thuận ≥2/3 kèm EM05 < 0, Hộp 6–7 phân phối hoặc Tiền Bão Hòa quay đầu — ưu tiên khóa lãi / hạ tỷ trọng',
    isWarning: true,
  },
]

const DRYUP_SIGNAL_IDS = new Set([
  'qmv.vsa_support_dry_up',
  'qmv.vsa_withholding_supply',
  'qmv.congestion_zone',
  'vsa.no_supply',
  'volume.dry_up_pullback',
])

const VOL_SPIKE_SIGNAL_IDS = new Set([
  'vol.rvol_spike_2x',
  'volume.spike_2x',
  'volume.rvol_spike_1_5x',
  'volume.climax_3x',
  'qmv.new_high_50',
])

export const StockScreenerTab: React.FC<{ initialResult?: StockScreenerResponse | null }> = ({
  initialResult = null,
}) => {
  const watchlists = useWorkspaceStore((s) => s.watchlists)
  const activeWatchlistId = useWorkspaceStore((s) => s.activeWatchlistId)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const eodSyncProgress = useWorkspaceStore((s) => s.eodSyncProgress)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setBottomDockFullTableMode = useWorkspaceStore((s) => s.setBottomDockFullTableMode)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const savedScreens = useWorkspaceStore((s) => s.savedScreens)
  const refreshSavedScreens = useWorkspaceStore((s) => s.refreshSavedScreens)
  const saveScreenerPreset = useWorkspaceStore((s) => s.saveScreenerPreset)
  const deleteScreenerPreset = useWorkspaceStore((s) => s.deleteScreenerPreset)
  const createWatchlistWithSymbols = useWorkspaceStore((s) => s.createWatchlistWithSymbols)
  const storeScreenerLastFilter = useWorkspaceStore((s) => s.screenerLastFilter)
  const setStoreScreenerLastFilter = useWorkspaceStore((s) => s.setScreenerLastFilter)
  const bottomDockHeight = useWorkspaceStore((s) => s.bottomDockHeight)
  const bottomDockMaximized = useWorkspaceStore((s) => s.bottomDockMaximized)
  const bottomDockFullTableMode = useWorkspaceStore((s) => s.bottomDockFullTableMode)
  const bottomDockResizedInSession = useWorkspaceStore((s) => s.bottomDockResizedInSession)
  const replay = useWorkspaceStore((s) => s.replay)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)

  const initialPersisted = useMemo(
    () =>
      parseScreenerFilterRecordV45(useWorkspaceStore.getState().screenerLastFilter) ??
      readInitialScreenerFilterV45(),
    [],
  )
  const lastSyncedFilterJsonRef = useRef<string>(JSON.stringify(initialPersisted))

  const [catalog, setCatalog] = useState<SignalCatalogItemDto[]>([])
  const [showDeprecatedSignals, setShowDeprecatedSignals] = useState(false)
  const [v4PresetMode, setV4PresetMode] = useState<SumiV4QuickPresetMode>(
    initialPersisted.v4PresetMode,
  )
  const [showAdvancedFilters, setShowAdvancedFilters] = useState(false)
  const isDockMaximized = bottomDockMaximized || bottomDockFullTableMode
  const initWinH =
    typeof window !== 'undefined' && window.innerHeight > 0 ? window.innerHeight : 900
  const effectiveRenderedDockHeightPx = computeRenderedSplitBottomDockHeight({
    persistedOrCurrentHeight: bottomDockHeight,
    viewportH: initWinH,
    replayActive: Boolean(replay?.active),
    userResizedInCurrentSession: bottomDockResizedInSession,
    isSsr: typeof window === 'undefined',
  })
  const [showMacroFilterDrawer, setShowMacroFilterDrawer] = useState<boolean>(() =>
    resolveDefaultScreenerMacroDrawerOpen(
      initWinH,
      effectiveRenderedDockHeightPx,
      isDockMaximized,
    ),
  )
  const macroDrawerManualRef = useRef<boolean>(false)

  useEffect(() => {
    if (!macroDrawerManualRef.current) {
      setShowMacroFilterDrawer(
        resolveDefaultScreenerMacroDrawerOpen(
          typeof window !== 'undefined' && window.innerHeight > 0 ? window.innerHeight : 900,
          effectiveRenderedDockHeightPx,
          isDockMaximized,
        ),
      )
    }
  }, [effectiveRenderedDockHeightPx, isDockMaximized])

  useEffect(() => {
    if (typeof window === 'undefined') return
    const onResize = () => {
      if (macroDrawerManualRef.current) return
      const curDockH = computeRenderedSplitBottomDockHeight({
        persistedOrCurrentHeight: useWorkspaceStore.getState().bottomDockHeight,
        viewportH: window.innerHeight,
        replayActive: Boolean(useWorkspaceStore.getState().replay?.active),
        userResizedInCurrentSession: useWorkspaceStore.getState().bottomDockResizedInSession,
        isSsr: false,
      })
      const curMax =
        useWorkspaceStore.getState().bottomDockMaximized ||
        useWorkspaceStore.getState().bottomDockFullTableMode
      setShowMacroFilterDrawer(
        resolveDefaultScreenerMacroDrawerOpen(window.innerHeight, curDockH, curMax),
      )
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])

  // QMV Universe & Taxonomy filters (remembers last filter; defaults first-open to `★ Ứng Viên Tiền Vào Chuẩn QMV`)
  const [exchangeFilter, setExchangeFilter] = useState<ScreenerExchangeFilter>(
    initialPersisted.exchangeFilter,
  )
  const [sectorGroupFilter, setSectorGroupFilter] = useState<string>(
    initialPersisted.sectorGroupFilter,
  )
  const [sectorFilter, setSectorFilter] = useState<string>(initialPersisted.sectorFilter)
  const [moneyTierFilter, setMoneyTierFilter] = useState<string>(initialPersisted.moneyTierFilter)
  const [priceTierFilter, setPriceTierFilter] = useState<string>(initialPersisted.priceTierFilter)
  const [defaultLiq50k, setDefaultLiq50k] = useState<boolean>(initialPersisted.defaultLiq50k)
  const [hideBoCung, setHideBoCung] = useState<boolean>(initialPersisted.hideBoCung)
  const [onlySafeAntiDelisting, setOnlySafeAntiDelisting] = useState<boolean>(
    initialPersisted.onlySafeAntiDelisting,
  )
  const [onlyU6QualityPass, setOnlyU6QualityPass] = useState<boolean>(
    initialPersisted.onlyU6QualityPass,
  )
  const [onlyU3LeaderPass, setOnlyU3LeaderPass] = useState<boolean>(
    initialPersisted.onlyU3LeaderPass,
  )
  const [showNineBallRadar, setShowNineBallRadar] = useState<boolean>(true)

  // Multi-Signal `AND` Builder
  const [categoryFilter, setCategoryFilter] = useState<string>(initialPersisted.categoryFilter)
  const [selectedSignals, setSelectedSignals] = useState<string[]>(initialPersisted.selectedSignals)
  const [pendingSignalId, setPendingSignalId] = useState<string>('')
  const [regimeFilter, setRegimeFilter] = useState<string>(initialPersisted.regimeFilter)
  const [searchQuery, setSearchQuery] = useState<string>('')

  // Numeric filters
  const [minRsi, setMinRsi] = useState<string>(initialPersisted.minRsi)
  const [maxRsi, setMaxRsi] = useState<string>(initialPersisted.maxRsi)
  const [minRvol, setMinRvol] = useState<string>(initialPersisted.minRvol)
  const [minChangePct, setMinChangePct] = useState<string>(initialPersisted.minChangePct)
  const [macdFilter, setMacdFilter] = useState<'all' | 'positive' | 'negative'>(
    initialPersisted.macdFilter,
  )
  const [minHealthScore, setMinHealthScore] = useState<string>(initialPersisted.minHealthScore)

  // Wave 4 MTF + Fundamentals + Yumeko Blackbox + Saved Screens + Auto-Refresh
  const [weeklyRegimeFilter, setWeeklyRegimeFilter] = useState<string>(
    initialPersisted.weeklyRegimeFilter,
  )
  const [enableMtf1h, setEnableMtf1h] = useState<boolean>(initialPersisted.enableMtf1h)
  const [maxPe, setMaxPe] = useState<string>(initialPersisted.maxPe)
  const [maxPb, setMaxPb] = useState<string>(initialPersisted.maxPb)
  const [minRoe, setMinRoe] = useState<string>(initialPersisted.minRoe)
  const [onlyMoneyInToday, setOnlyMoneyInToday] = useState<boolean>(
    initialPersisted.onlyMoneyInToday,
  )
  const [minQmvTmc, setMinQmvTmc] = useState<string>(initialPersisted.minQmvTmc)
  const [autoRefreshSec, setAutoRefreshSec] = useState<0 | 30 | 60>(0)
  const [saveScreenName, setSaveScreenName] = useState<string>('')
  const [selectedSavedId, setSelectedSavedId] = useState<string>('')

  const [scanning, setScanning] = useState(false)
  const [result, setResult] = useState<StockScreenerResponse | null>(initialResult)
  const [sortCol, setSortCol] = useState<SortKey>('nativeBbPriorityScore')
  const [sortDir, setSortDir] = useState<'ascending' | 'descending'>('descending')
  const [liveStatus, setLiveStatus] = useState('')
  const [viewportHeight, setViewportHeight] = useState<number>(SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX)
  const [scrollView, setScrollView] = useState<{ key: string; top: number }>({
    key: '',
    top: 0,
  })
  const pendingScrollRafRef = useRef<number | null>(null)
  const pendingScrollSampleRef = useRef<{ top: number; height: number } | null>(null)
  const [phase4WeakRs20Override, setPhase4WeakRs20Override] = useState<boolean | null>(null)
  useEffect(() => {
    if (
      result?.tacticalPhase &&
      !isTacticalPhase4(result.tacticalPhase) &&
      phase4WeakRs20Override !== null
    ) {
      setPhase4WeakRs20Override(null)
    }
  }, [phase4WeakRs20Override, result?.tacticalPhase])

  const effectivePhase4Override = reconcilePhase4WeakRs20Override(
    phase4WeakRs20Override,
    result?.tacticalPhase,
  )
  const effLockPhase4WeakRs20 = resolveEffectivePhase4WeakRs20Lock(
    phase4WeakRs20Override,
    result?.tacticalPhase,
  )
  const requestSeqRef = useRef(0)
  const skipNextPhase4AutoResetScanRef = useRef(false)
  const lastNonPhase4DepsKeyRef = useRef<string | null>(null)
  const popoverRef = useRef<HTMLDivElement | null>(null)
  const popoverBtnRef = useRef<HTMLButtonElement | null>(null)

  const isDojoBlindUnrevealed = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )
  const yumekoBaskets: YumekoPracticalBasketsDto | null = !isDojoBlindUnrevealed
    ? (result?.yumekoBaskets ?? null)
    : null
  const hasYumekoPlugin = resolveYumekoPracticalPluginVisible(
    result,
    dataStatus?.yumekoDbDetected,
    isDojoBlindUnrevealed,
  )

  useEffect(() => {
    if (result && !hasYumekoPlugin && isYumekoPracticalBasketFilter(exchangeFilter)) {
      setExchangeFilter('ALL_VN')
    }
  }, [exchangeFilter, hasYumekoPlugin, result])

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

  const groupedSignalOptions = useMemo(() => {
    const filtered = categoryFilter === 'all' ? catalog : catalog.filter((c) => c.category === categoryFilter)
    const tier1: SignalCatalogItemDto[] = []
    const tier2Entry: SignalCatalogItemDto[] = []
    const tier2Exit: SignalCatalogItemDto[] = []
    const derivS11: SignalCatalogItemDto[] = []
    const deprecated: SignalCatalogItemDto[] = []
    for (const sig of filtered) {
      switch (sig.qmvRole) {
        case 'tier1_flow_context':
          tier1.push(sig)
          break
        case 'tier2_exit_warning':
          tier2Exit.push(sig)
          break
        case 'derivatives_only_s11':
          derivS11.push(sig)
          break
        case 'deprecated_anti_pattern':
          deprecated.push(sig)
          break
        case 'tier2_entry_trigger':
        default:
          tier2Entry.push(sig)
          break
      }
    }
    return { tier1, tier2Entry, tier2Exit, derivS11, deprecated }
  }, [catalog, categoryFilter])

  const signalLabelMap = useMemo(() => {
    const m = new Map<string, SignalCatalogItemDto>()
    for (const c of catalog) m.set(c.id, c)
    return m
  }, [catalog])

  const contradictionWarningVi = useMemo(() => {
    if (selectedSignals.length < 2) return null
    const hasDryup = selectedSignals.some(
      (id) => DRYUP_SIGNAL_IDS.has(id) || id.includes('dry_up') || id.includes('withholding'),
    )
    const hasSpike = selectedSignals.some(
      (id) => VOL_SPIKE_SIGNAL_IDS.has(id) || id.includes('spike') || id.includes('climax'),
    )
    if (hasDryup && hasSpike) {
      return 'Cảnh báo mâu thuẫn vật lý: Đang ghép AND đồng thời "Tiết cung / Vol cạn" với "Nổ Vol đột biến" trên cùng 1 phiên.'
    }
    const roles = new Set(selectedSignals.map((id) => signalLabelMap.get(id)?.qmvRole).filter(Boolean))
    if (
      roles.has('tier2_exit_warning') &&
      (roles.has('tier1_flow_context') || roles.has('tier2_entry_trigger'))
    ) {
      return 'Cảnh báo mâu thuẫn vật lý: Đang ghép AND đồng thời tín hiệu "Mua Tầng 1–2" với "Cảnh báo Bán / Climax".'
    }
    return null
  }, [selectedSignals, signalLabelMap])

  const parseOptNum = (v: string): number | null => {
    const t = v.trim()
    if (!t) return null
    const n = Number(t)
    return Number.isFinite(n) ? n : null
  }

  const hasAnyActiveFilter = computeHasAnyActiveScreenerFilter({
    defaultLiq50k,
    hideBoCung,
    onlySafeAntiDelisting,
    onlyU6QualityPass,
    onlyU3LeaderPass,
    effLockPhase4WeakRs20,
    v4PresetMode,
    moneyTierFilter,
    selectedSignalsCount: selectedSignals.length,
    sectorGroupFilter,
    sectorFilter,
    priceTierFilter,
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
    isQmvPracticalBasket: isYumekoPracticalBasketFilter(exchangeFilter),
  })

  /** Quy tắc QMV `B5`: Gỡ toàn bộ bộ lọc mặc định (gồm cả ngưỡng KLGD 50k & khóa Pha 4 RS20 < 0%) để quan sát toàn thị trường. */
  const handleClearAllDefaultFilters = () => {
    if (isYumekoPracticalBasketFilter(exchangeFilter)) {
      setExchangeFilter('ALL_VN')
    }
    setDefaultLiq50k(false)
    setHideBoCung(false)
    setOnlySafeAntiDelisting(false)
    setOnlyU6QualityPass(false)
    setOnlyU3LeaderPass(false)
    setPhase4WeakRs20Override(clearPhase4WeakRs20OverrideForRuleB5(result?.tacticalPhase))
    setV4PresetMode('none')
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

  /** Khôi phục 1 chạm bộ lọc thông minh `★ Ứng Viên Tiền Vào Chuẩn QMV` (`PIT_DT1_DT2 · KL20 >= 50k · Ẩn Bo cung · Không được chết · Tầng 1 Native BB`). */
  const handleApplySmartQmvDefaultFilter = () => {
    setExchangeFilter(DEFAULT_V45_QMV_SCREENER_FILTER.exchangeFilter)
    setDefaultLiq50k(DEFAULT_V45_QMV_SCREENER_FILTER.defaultLiq50k)
    setHideBoCung(DEFAULT_V45_QMV_SCREENER_FILTER.hideBoCung)
    setOnlySafeAntiDelisting(DEFAULT_V45_QMV_SCREENER_FILTER.onlySafeAntiDelisting)
    setOnlyU6QualityPass(DEFAULT_V45_QMV_SCREENER_FILTER.onlyU6QualityPass)
    setOnlyU3LeaderPass(DEFAULT_V45_QMV_SCREENER_FILTER.onlyU3LeaderPass)
    setPhase4WeakRs20Override(null)
    setV4PresetMode(DEFAULT_V45_QMV_SCREENER_FILTER.v4PresetMode)
    setSelectedSignals([])
    setPendingSignalId('')
    setCategoryFilter('all')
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

  /** Mở rộng 1 chạm sang `🌐 Toàn sàn 1,500 mã` (gỡ giới hạn rổ PIT & Tầng 1 để quan sát toàn thị trường). */
  const handleExpandToAllVn1500 = () => {
    setExchangeFilter('ALL_VN')
    handleClearAllDefaultFilters()
  }

  useEffect(() => {
    const remoteParsed = parseScreenerFilterRecordV45(storeScreenerLastFilter)
    if (!remoteParsed) return
    const remoteJson = JSON.stringify(remoteParsed)
    if (remoteJson === lastSyncedFilterJsonRef.current) return
    lastSyncedFilterJsonRef.current = remoteJson
    persistScreenerFilterV45(remoteParsed)
    setExchangeFilter(remoteParsed.exchangeFilter)
    setSectorGroupFilter(remoteParsed.sectorGroupFilter)
    setSectorFilter(remoteParsed.sectorFilter)
    setMoneyTierFilter(remoteParsed.moneyTierFilter)
    setPriceTierFilter(remoteParsed.priceTierFilter)
    setDefaultLiq50k(remoteParsed.defaultLiq50k)
    setHideBoCung(remoteParsed.hideBoCung)
    setOnlySafeAntiDelisting(remoteParsed.onlySafeAntiDelisting)
    setOnlyU6QualityPass(remoteParsed.onlyU6QualityPass)
    setOnlyU3LeaderPass(remoteParsed.onlyU3LeaderPass)
    setV4PresetMode(remoteParsed.v4PresetMode)
    setCategoryFilter(remoteParsed.categoryFilter)
    setSelectedSignals(remoteParsed.selectedSignals)
    setRegimeFilter(remoteParsed.regimeFilter)
    setMinRsi(remoteParsed.minRsi)
    setMaxRsi(remoteParsed.maxRsi)
    setMinRvol(remoteParsed.minRvol)
    setMinChangePct(remoteParsed.minChangePct)
    setMacdFilter(remoteParsed.macdFilter)
    setMinHealthScore(remoteParsed.minHealthScore)
    setWeeklyRegimeFilter(remoteParsed.weeklyRegimeFilter)
    setEnableMtf1h(remoteParsed.enableMtf1h)
    setMaxPe(remoteParsed.maxPe)
    setMaxPb(remoteParsed.maxPb)
    setMinRoe(remoteParsed.minRoe)
    setOnlyMoneyInToday(remoteParsed.onlyMoneyInToday)
    setMinQmvTmc(remoteParsed.minQmvTmc)
  }, [storeScreenerLastFilter])

  useEffect(() => {
    const nextFilter: PersistedScreenerFilterV45 = {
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
      v4PresetMode,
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
    }
    persistScreenerFilterV45(nextFilter)
    const nextJson = JSON.stringify(nextFilter)
    if (nextJson !== lastSyncedFilterJsonRef.current) {
      lastSyncedFilterJsonRef.current = nextJson
      setStoreScreenerLastFilter(nextFilter as unknown as Record<string, unknown>)
    }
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
    v4PresetMode,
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
  ])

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
    v4PresetMode,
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
    setV4PresetMode((filterJson.v4PresetMode as SumiV4QuickPresetMode) ?? 'none')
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
    setPhase4WeakRs20Override(
      typeof filterJson.phase4WeakRs20Override === 'boolean'
        ? filterJson.phase4WeakRs20Override
        : null,
    )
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
        maxSymbols: 1500,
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
        onlyTier1FlowPass:
          v4PresetMode === 'flipzone_dryup' ||
          v4PresetMode === 'stealth_accum' ||
          v4PresetMode === 'tier1_only',
        onlyV4FlipzoneDryup: v4PresetMode === 'flipzone_dryup',
        onlyNativeBbStealthAccum: v4PresetMode === 'stealth_accum',
        onlyNativeBbOutflowWarn: v4PresetMode === 'exit_warning',
        lockPhase4WeakRs20: effectivePhase4Override,
      })
      if (seq !== requestSeqRef.current) return
      if (
        res.tacticalPhase &&
        !isTacticalPhase4(res.tacticalPhase) &&
        phase4WeakRs20Override !== null
      ) {
        skipNextPhase4AutoResetScanRef.current = true
        setPhase4WeakRs20Override(null)
      }
      setResult(res)
      setScrollView((prev) => (prev.top === 0 ? prev : { key: prev.key, top: 0 }))
      if (tableScrollRef.current) {
        tableScrollRef.current.scrollTop = 0
      }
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

  const latchedScreenerReplayCursorRef = useRef<number | null>(replay?.cursorIndex ?? null)
  if (!replay?.active || !replayPlaying || latchedScreenerReplayCursorRef.current === null) {
    latchedScreenerReplayCursorRef.current = replay?.cursorIndex ?? null
  }
  const effectiveScreenerReplayCursor =
    replay?.active && replayPlaying
      ? latchedScreenerReplayCursorRef.current
      : (replay?.cursorIndex ?? null)

  const nonPhase4DepsKey = JSON.stringify([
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
    v4PresetMode,
    selectedSignals,
    categoryFilter,
    regimeFilter,
    macdFilter,
    weeklyRegimeFilter,
    enableMtf1h,
    onlyMoneyInToday,
    eodSyncCompletedNonce,
    replay?.active ?? false,
    effectiveScreenerReplayCursor,
    replay?.blindDrill?.revealed ?? null,
  ])

  useEffect(() => {
    if (
      skipNextPhase4AutoResetScanRef.current &&
      effectivePhase4Override === null &&
      lastNonPhase4DepsKeyRef.current === nonPhase4DepsKey
    ) {
      skipNextPhase4AutoResetScanRef.current = false
      return
    }
    skipNextPhase4AutoResetScanRef.current = false
    lastNonPhase4DepsKeyRef.current = nonPhase4DepsKey
    void runScan()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nonPhase4DepsKey, effectivePhase4Override])

  // Auto-Refresh interval timer (`Tắt / 30s / 60s`, Wave 4)
  useEffect(() => {
    if (autoRefreshSec === 0) return
    const timer = window.setInterval(() => {
      void runScan()
    }, autoRefreshSec * 1000)
    return () => window.clearInterval(timer)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoRefreshSec])

  const scrollResetKey = useMemo(
    () =>
      JSON.stringify([
        nonPhase4DepsKey,
        effectivePhase4Override,
        searchQuery.trim(),
        sortCol,
        sortDir,
        minRsi,
        maxRsi,
        minRvol,
        minChangePct,
        minHealthScore,
        maxPe,
        maxPb,
        minRoe,
        minQmvTmc,
      ]),
    [
      nonPhase4DepsKey,
      effectivePhase4Override,
      searchQuery,
      sortCol,
      sortDir,
      minRsi,
      maxRsi,
      minRvol,
      minChangePct,
      minHealthScore,
      maxPe,
      maxPb,
      minRoe,
      minQmvTmc,
    ],
  )
  const scrollResetKeyRef = useRef(scrollResetKey)
  scrollResetKeyRef.current = scrollResetKey
  const effectiveScrollTop = scrollView.key === scrollResetKey ? scrollView.top : 0

  const handleSort = (col: SortKey) => {
    const nextDir = sortCol === col && sortDir === 'ascending' ? 'descending' : 'ascending'
    setSortCol(col)
    setSortDir(nextDir)
    setScrollView({ key: scrollResetKeyRef.current, top: 0 })
    if (tableScrollRef.current) {
      tableScrollRef.current.scrollTop = 0
    }
  }

  // Precompute NFD-stripped lowercase search key ONCE per `result?.rows` reference (`[P0-09]` / `F1`)
  const indexedRows = useMemo<IndexedScreenerRow[]>(() => {
    const base = result?.rows ?? []
    return base.map((r) => ({
      ...r,
      _searchKey: buildScreenerRowSearchKey(r),
    }))
  }, [result?.rows])

  const sortedRows = useMemo(() => {
    const queryTokens = tokenizeScreenerSearchQuery(searchQuery)
    const rows: IndexedScreenerRow[] =
      queryTokens.length > 0
        ? indexedRows.filter((r) => matchesPrecomputedScreenerSearchKey(r._searchKey, queryTokens))
        : [...indexedRows]
    const factor = sortDir === 'ascending' ? 1 : -1
    rows.sort((a, b) => {
      if (sortCol === 'symbol') return factor * collator.compare(a.symbol, b.symbol)
      const va = (a[sortCol] ?? -Infinity) as number
      const vb = (b[sortCol] ?? -Infinity) as number
      return factor * (va - vb)
    })
    return rows
  }, [indexedRows, searchQuery, sortCol, sortDir])

  const tableScrollRef = useRef<HTMLDivElement | null>(null)
  const [hasScrollLeft, setHasScrollLeft] = useState<boolean>(false)
  const [hasScrollRight, setHasScrollRight] = useState<boolean>(false)

  useEffect(() => {
    if (pendingScrollRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(pendingScrollRafRef.current)
      pendingScrollRafRef.current = null
    }
    pendingScrollSampleRef.current = null
    const el = tableScrollRef.current
    if (el && el.scrollTop !== 0) {
      el.scrollTop = 0
    }
  }, [scrollResetKey])

  useEffect(() => {
    return () => {
      if (pendingScrollRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(pendingScrollRafRef.current)
        pendingScrollRafRef.current = null
      }
    }
  }, [])

  const commitVirtualScrollSample = useCallback((nextTop: number, nextHeight: number) => {
    if (nextHeight > 0) {
      setViewportHeight((prev) => (prev === nextHeight ? prev : nextHeight))
    }
    const activeKey = scrollResetKeyRef.current
    setScrollView((prev) => {
      if (
        prev.key === activeKey &&
        Math.floor(prev.top / SCREENER_ROW_HEIGHT_PX) ===
          Math.floor(nextTop / SCREENER_ROW_HEIGHT_PX) &&
        (nextTop !== 0 || prev.top === 0)
      ) {
        return prev
      }
      return { key: activeKey, top: nextTop }
    })
  }, [])

  const handleVirtualTableScroll = useCallback(
    (nextTop: number, nextHeight: number) => {
      pendingScrollSampleRef.current = { top: nextTop, height: nextHeight }
      if (typeof requestAnimationFrame !== 'function') {
        commitVirtualScrollSample(nextTop, nextHeight)
        return
      }
      if (pendingScrollRafRef.current !== null) return
      pendingScrollRafRef.current = requestAnimationFrame(() => {
        pendingScrollRafRef.current = null
        const sample = pendingScrollSampleRef.current
        pendingScrollSampleRef.current = null
        if (sample) {
          commitVirtualScrollSample(sample.top, sample.height)
        }
      })
    },
    [commitVirtualScrollSample],
  )

  const updateTableScrollShadows = useCallback(() => {
    const el = tableScrollRef.current
    if (!el) return
    setHasScrollLeft(el.scrollLeft > 2)
    setHasScrollRight(el.scrollLeft + el.clientWidth < el.scrollWidth - 2)
    if (el.clientHeight > 0) {
      setViewportHeight((prev) => (prev === el.clientHeight ? prev : el.clientHeight))
    }
  }, [])

  const scrollTableHorizontally = useCallback((deltaPx: number) => {
    const el = tableScrollRef.current
    if (!el) return
    el.scrollBy({ left: deltaPx, behavior: 'smooth' })
  }, [])

  useEffect(() => {
    updateTableScrollShadows()
    const el = tableScrollRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(() => updateTableScrollShadows())
    ro.observe(el)
    return () => ro.disconnect()
  }, [updateTableScrollShadows, sortedRows.length])

  const renderSortHeader = (
    col: SortKey,
    label: React.ReactNode,
    alignRight = false,
    title?: string,
    stickySide?: 'left' | 'right',
  ) => (
    <th
      scope="col"
      aria-sort={sortCol === col ? sortDir : undefined}
      title={title}
      className={
        stickySide === 'left'
          ? 'sticky left-0 z-30 tv-sticky-col-left'
          : stickySide === 'right'
            ? 'sticky right-0 z-30 tv-sticky-col-right min-w-[256px] w-[256px]'
            : undefined
      }
      style={
        stickySide === 'left'
          ? {
              backgroundColor: 'var(--tv-bg-panel)',
              boxShadow: hasScrollLeft ? '8px 0 12px -6px rgba(0, 0, 0, 0.35)' : undefined,
            }
          : stickySide === 'right'
            ? {
                backgroundColor: 'var(--tv-bg-panel)',
                borderLeft: '1px solid var(--tv-border)',
                boxShadow: hasScrollRight
                  ? '-8px 0 12px -4px rgba(0, 0, 0, 0.42)'
                  : '-6px 0 8px -4px rgba(0, 0, 0, 0.28)',
              }
            : undefined
      }
    >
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
      'UuTienVon_NativeBB_v41',
      'TrangThai_NativeBB_v41',
      'EM03_v41',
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
          r.nativeBbPriorityScore != null ? r.nativeBbPriorityScore.toFixed(1) : '',
          r.nativeBbStatus ?? '',
          r.nativeBbEm03 != null ? r.nativeBbEm03.toFixed(2) : '',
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
    if (tier === 'DT1') return { bg: 'rgba(41, 98, 255, 0.16)', fg: 'var(--tv-accent-text)' }
    if (tier === 'DT2') return { bg: 'rgba(8, 153, 129, 0.16)', fg: 'var(--tv-up-text)' }
    if (tier === 'DT3') return { bg: 'rgba(255, 152, 0, 0.16)', fg: 'var(--tv-amber-text)' }
    return { bg: 'var(--tv-bg-elevated)', fg: 'var(--tv-text-secondary)' }
  }

  const virtualWindow = useMemo(
    () =>
      computeScreenerVirtualWindow({
        totalRows: sortedRows.length,
        scrollTop: effectiveScrollTop,
        viewportHeight,
      }),
    [sortedRows.length, effectiveScrollTop, viewportHeight],
  )

  const visibleRows = useMemo(
    () => sortedRows.slice(virtualWindow.startIdx, virtualWindow.endIdx),
    [sortedRows, virtualWindow.startIdx, virtualWindow.endIdx],
  )
  const tableColCount = hasYumekoPlugin ? 16 : 15

  return (
    <div className="relative flex flex-col h-full min-h-0 overflow-hidden">
      {/* Single 32px Primary Daily Screener Toolbar (`[P1-04]` — frees ~144px vertical space so 1280×760 Split-Dock displays >= 7 full stock rows!) */}
      <div
        data-testid="screener-primary-bar"
        className="h-[32px] flex items-center gap-1.5 px-2.5 shrink-0 flex-nowrap overflow-x-auto no-scrollbar text-[11px]"
        style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-elevated)' }}
      >
        <input
          type="text"
          aria-label="Tìm nhanh theo mã hoặc ngành trong bảng lọc"
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') void runScan()
          }}
          placeholder="Tìm mã / ngành..."
          className="w-28 sm:w-32 h-[24px] px-2 rounded text-[11px] shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        />

        <button
          type="button"
          data-testid="screener-preset-qmv-default-btn"
          onClick={handleApplySmartQmvDefaultFilter}
          className="h-[24px] px-2 rounded text-[11px] font-bold border cursor-pointer shrink-0 whitespace-nowrap inline-flex items-center"
          style={{
            backgroundColor:
              exchangeFilter === 'PIT_DT1_DT2' &&
              defaultLiq50k &&
              hideBoCung &&
              onlySafeAntiDelisting &&
              v4PresetMode === 'tier1_only'
                ? 'rgba(8, 153, 129, 0.18)'
                : 'var(--tv-bg-panel)',
            borderColor:
              exchangeFilter === 'PIT_DT1_DT2' &&
              defaultLiq50k &&
              hideBoCung &&
              onlySafeAntiDelisting &&
              v4PresetMode === 'tier1_only'
                ? '#089981'
                : 'var(--tv-border)',
            color:
              exchangeFilter === 'PIT_DT1_DT2' &&
              defaultLiq50k &&
              hideBoCung &&
              onlySafeAntiDelisting &&
              v4PresetMode === 'tier1_only'
                ? 'var(--tv-up-text)'
                : 'var(--tv-text-primary)',
          }}
          title="★ Ứng Viên Tiền Vào Chuẩn QMV: Rổ PIT DT1+DT2 · KL20 ≥ 50k · Ẩn Bo cung · Không được chết · Tầng 1 Native BB"
        >
          ★ Mặc định QMV
        </button>

        <button
          type="button"
          data-testid="screener-preset-all-vn-1500-btn"
          onClick={handleExpandToAllVn1500}
          className="h-[24px] px-2 rounded text-[11px] font-semibold border cursor-pointer shrink-0 whitespace-nowrap inline-flex items-center"
          style={{
            backgroundColor:
              exchangeFilter === 'ALL_VN' && !hasAnyActiveFilter
                ? 'rgba(41, 98, 255, 0.16)'
                : 'var(--tv-bg-panel)',
            borderColor:
              exchangeFilter === 'ALL_VN' && !hasAnyActiveFilter
                ? 'var(--tv-accent)'
                : 'var(--tv-border)',
            color:
              exchangeFilter === 'ALL_VN' && !hasAnyActiveFilter
                ? 'var(--tv-accent-text)'
                : 'var(--tv-text-secondary)',
          }}
          title="Mở rộng toàn thị trường Việt Nam (~1,500 mã HOSE / HNX / UPCOM, gỡ lọc mặc định)"
        >
          🌐 Toàn sàn 1,500 mã
        </button>

        <select
          aria-label="Rổ cổ phiếu & Sàn VN"
          value={exchangeFilter}
          onChange={(e) => setExchangeFilter(e.target.value as ScreenerExchangeFilter)}
          className="h-[24px] px-1.5 rounded text-[11px] font-semibold shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="ALL_VN">Toàn TT VN (1,500 mã)</option>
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
          {hasYumekoPlugin && (
            <optgroup label="Cộng hưởng Yumeko QMV (PIT)">
              <option value="QMV_PORTFOLIO">
                💼 Danh mục hiện tại ({yumekoBaskets?.portfolioSymbols.length ?? 0})
              </option>
              <option value="QMV_SCREENER">
                ⭐ Cơ hội Screener QMV ({yumekoBaskets?.screenerSymbols.length ?? 0})
              </option>
              <option value="QMV_IDEALS">
                💡 Cơ hội Ideals QMV ({yumekoBaskets?.idealsSymbols.length ?? 0})
              </option>
            </optgroup>
          )}
        </select>

        <select
          aria-label="Nhóm tín hiệu nhanh Sumi v4"
          value={v4PresetMode}
          onChange={(e) => {
            const nextMode = e.target.value as SumiV4QuickPresetMode
            setV4PresetMode(nextMode)
            if (nextMode !== 'none' && nextMode !== 'exit_warning') {
              setSortCol('nativeBbPriorityScore')
              setSortDir('descending')
            }
          }}
          className="h-[24px] max-w-[170px] px-1.5 rounded text-[11px] font-medium shrink-0"
          style={{
            backgroundColor: v4PresetMode !== 'none' ? 'rgba(8, 153, 129, 0.14)' : 'var(--tv-bg-input)',
            color: v4PresetMode !== 'none' ? 'var(--tv-up-text)' : 'var(--tv-text-primary)',
            border: `1px solid ${v4PresetMode !== 'none' ? '#089981' : 'var(--tv-border)'}`,
          }}
        >
          <option value="none">Tín hiệu nhanh: Mọi mã</option>
          {SUMI_V4_TWO_STEP_PRESETS.map((preset) => (
            <option key={preset.mode} value={preset.mode}>
              {preset.label}
            </option>
          ))}
        </select>

        <button
          type="button"
          data-testid="screener-macro-drawer-toggle-btn"
          aria-expanded={showMacroFilterDrawer}
          onClick={() => {
            macroDrawerManualRef.current = true
            setShowMacroFilterDrawer((v) => !v)
          }}
          className="h-[24px] inline-flex items-center gap-1 px-2 rounded text-[11px] font-medium border cursor-pointer shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: showMacroFilterDrawer ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
            borderColor: showMacroFilterDrawer ? 'var(--tv-accent)' : 'var(--tv-border)',
            color: showMacroFilterDrawer ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
          }}
          title="Thu/mở ngăn Ngành, Cổng Chất lượng U6/U3, Hộp Số Vốn Vĩ Mô, Bàn cờ 9 Bóng & Phễu 2 Bước AND"
        >
          <span>Bộ lọc &amp; Vĩ mô</span>
          {selectedSignals.length > 0 && (
            <span
              className="px-1 py-0 rounded text-[10px] font-bold"
              style={{ backgroundColor: 'rgba(41, 98, 255, 0.2)', color: 'var(--tv-accent-text)' }}
            >
              +{selectedSignals.length}
            </span>
          )}
          <ChevronDown
            className={`w-3 h-3 shrink-0 transition-transform ${showMacroFilterDrawer ? 'rotate-180' : ''}`}
          />
        </button>

        <button
          ref={popoverBtnRef}
          type="button"
          data-testid="screener-advanced-filters-btn"
          aria-expanded={showAdvancedFilters}
          onClick={() => setShowAdvancedFilters((v) => !v)}
          className="h-[24px] inline-flex items-center gap-1 px-2 rounded text-[11px] font-medium border cursor-pointer shrink-0 whitespace-nowrap"
          style={{
            backgroundColor: showAdvancedFilters ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
            borderColor: showAdvancedFilters ? 'var(--tv-accent)' : 'var(--tv-border)',
            color: showAdvancedFilters ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
          }}
          title="Mở bảng Bộ lọc nâng cao MTF 1W/1H, RSI/RVol, Cơ bản DN01, Bộ lọc đã lưu & Đồng bộ EOD"
        >
          <SlidersHorizontal className="w-3 h-3 shrink-0" />
          <span>Bộ lọc nâng cao</span>
          <ChevronDown
            className={`w-3 h-3 shrink-0 transition-transform ${showAdvancedFilters ? 'rotate-180' : ''}`}
          />
        </button>

        <div className="flex items-center gap-1 ml-auto shrink-0">
          {result && !isDojoBlindUnrevealed && (
            <span
              data-testid="screener-result-count-badge"
              className="text-[11px] tabular-nums pr-1 whitespace-nowrap"
              style={{ color: 'var(--tv-text-secondary)' }}
              title={`Khớp ${result.matchedSymbols} / ${result.scannedSymbols} mã (${result.elapsedMs}ms)`}
            >
              <strong>{result.matchedSymbols}</strong>/{result.scannedSymbols}
            </span>
          )}
          <button
            type="button"
            disabled={scanning}
            onClick={() => void runScan()}
            className="h-[24px] inline-flex items-center gap-1 px-2 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50 shrink-0 whitespace-nowrap"
          >
            <Radar className="w-3 h-3 shrink-0" />
            <span>{scanning ? 'Đang lọc...' : 'Lọc QMV'}</span>
          </button>
          <button
            type="button"
            disabled={sortedRows.length === 0 || isDojoBlindUnrevealed}
            onClick={() => {
              const topTickers = sortedRows.slice(0, 60).map((r) => r.ticker)
              const wlName = `Lọc ${exchangeFilter} (${new Date().toISOString().slice(5, 10)})`
              void createWatchlistWithSymbols(wlName, topTickers)
            }}
            className="h-[24px] inline-flex items-center gap-1 px-1.5 rounded text-[10.5px] font-medium border cursor-pointer disabled:opacity-40 shrink-0 whitespace-nowrap"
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
            className="h-[24px] inline-flex items-center gap-1 px-1.5 rounded text-[11px] font-medium border cursor-pointer disabled:opacity-40 shrink-0 whitespace-nowrap"
            style={{ backgroundColor: 'var(--tv-bg-panel)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
            title="Xuất bảng kết quả QMV Screener ra CSV"
          >
            <Download className="w-3 h-3 shrink-0" />
            <span>CSV</span>
          </button>
          <div
            role="group"
            aria-label="Cuộn ngang bảng lọc cổ phiếu"
            className="inline-flex items-center rounded border overflow-hidden shrink-0"
            style={{ borderColor: 'var(--tv-border)', backgroundColor: 'var(--tv-bg-panel)' }}
          >
            <button
              type="button"
              data-testid="screener-scroll-left-btn"
              disabled={isDojoBlindUnrevealed || sortedRows.length === 0}
              onClick={() => scrollTableHorizontally(-280)}
              title="Cuộn ngang bảng sang trái (‹)"
              aria-label="Cuộn ngang bảng sang trái"
              className="min-w-[24px] min-h-[24px] w-[24px] h-[24px] inline-flex items-center justify-center border-0 bg-transparent cursor-pointer disabled:opacity-40"
              style={{
                color: hasScrollLeft ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                borderRight: '1px solid var(--tv-border)',
              }}
            >
              <ChevronLeft className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              data-testid="screener-scroll-right-btn"
              disabled={isDojoBlindUnrevealed || sortedRows.length === 0}
              onClick={() => scrollTableHorizontally(280)}
              title="Cuộn ngang bảng sang phải để xem thêm cột kỹ thuật & định giá (›)"
              aria-label="Cuộn ngang bảng sang phải"
              className="min-w-[24px] min-h-[24px] w-[24px] h-[24px] inline-flex items-center justify-center border-0 bg-transparent cursor-pointer disabled:opacity-40"
              style={{
                color: hasScrollRight ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
              }}
            >
              <ChevronRight className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </div>

      {/* Collapsible Secondary Gates & Macro/9-Ball/2-Step Drawer (collapsed by default on < 860px screens!) */}
      <div
        data-testid="screener-macro-filter-drawer"
        hidden={!showMacroFilterDrawer}
        className="shrink-0"
        style={{ display: showMacroFilterDrawer ? 'block' : 'none' }}
      >
        <div
          className="h-[30px] flex items-center gap-1.5 px-2.5 py-0.5 flex-nowrap overflow-x-auto no-scrollbar text-[10.5px]"
          style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-elevated)' }}
        >
          {hasYumekoPlugin && yumekoBaskets && (
            <div className="inline-flex items-center gap-1 shrink-0">
              {(
                [
                  {
                    key: 'QMV_PORTFOLIO' as const,
                    label: `💼 Danh mục (${yumekoBaskets.portfolioSymbols.length})`,
                    title: `💼 Danh mục hiện tại (PIT <= ${yumekoBaskets.portfolioAsOf ?? yumekoBaskets.asOf ?? 'hiện tại'})`,
                  },
                  {
                    key: 'QMV_SCREENER' as const,
                    label: `⭐ Screener QMV (${yumekoBaskets.screenerSymbols.length})`,
                    title: `⭐ Cơ hội Screener QMV (PIT <= ${yumekoBaskets.screenerAsOf ?? yumekoBaskets.asOf ?? 'hiện tại'})`,
                  },
                  {
                    key: 'QMV_IDEALS' as const,
                    label: `💡 Ideals QMV (${yumekoBaskets.idealsSymbols.length})`,
                    title: `💡 Cơ hội Ideals QMV (PIT <= ${yumekoBaskets.idealsAsOf ?? yumekoBaskets.asOf ?? 'hiện tại'})`,
                  },
                ] as const
              ).map((b) => {
                const active = exchangeFilter === b.key
                return (
                  <button
                    key={b.key}
                    type="button"
                    onClick={() => setExchangeFilter(active ? 'ALL_VN' : b.key)}
                    title={b.title}
                    className="px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0 whitespace-nowrap"
                    style={{
                      backgroundColor: active ? 'rgba(41, 98, 255, 0.18)' : 'var(--tv-bg-panel)',
                      borderColor: active ? 'var(--tv-accent)' : 'var(--tv-border)',
                      color: active ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                    }}
                  >
                    {b.label}
                  </button>
                )
              })}
            </div>
          )}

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
              color: defaultLiq50k ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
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
              color: onlySafeAntiDelisting ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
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
              color: onlyU6QualityPass ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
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
              color: onlyU3LeaderPass ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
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
              borderColor: showNineBallRadar ? 'var(--tv-up)' : 'var(--tv-border)',
              color: showNineBallRadar ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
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
                color: 'var(--tv-down-text)',
              }}
              title="Quy tắc QMV B5: Gỡ bộ lọc mặc định để xem toàn bộ cổ phiếu kể cả thanh khoản thấp"
            >
              <FilterX className="w-3 h-3 shrink-0" />
              <span>Gỡ bộ lọc mặc định</span>
            </button>
          )}
        </div>
      </div>

      {/* Floating Popover Panel: Advanced MTF / DN01 / Numeric / Saved Screens / EOD (`Bộ lọc nâng cao`) */}
      {showAdvancedFilters && (
        <div
          ref={popoverRef}
          className="absolute left-2 right-2 top-[37px] z-30 rounded-md p-2.5 shadow-2xl space-y-2 text-[10.5px] tabular-nums max-h-[210px] overflow-y-auto tv-scroll"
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
                color: enableMtf1h ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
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

            {hasYumekoPlugin && (
              <>
                <label
                  className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded cursor-pointer select-none"
                  style={{
                    backgroundColor: onlyMoneyInToday ? 'rgba(8, 153, 129, 0.16)' : 'var(--tv-bg-input)',
                    border: `1px solid ${onlyMoneyInToday ? 'var(--tv-up)' : 'var(--tv-border)'}`,
                    color: onlyMoneyInToday ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)',
                  }}
                  title="Chỉ nhận cờ TIENVAO_TODAY còn tươi trong <= 5 phiên giao dịch gần nhất từ Yumeko QMV"
                >
                  <input
                    type="checkbox"
                    checked={onlyMoneyInToday}
                    onChange={(e) => setOnlyMoneyInToday(e.target.checked)}
                    className="m-0"
                  />
                  <span className="font-semibold">Tiền vào QMV Gốc (≤5p)</span>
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
              </>
            )}

            {/* Saved Screens CRUD & EOD Sync */}
            <div className="flex items-center gap-1 ml-auto">
              {result && (result.staleSymbolsCount ?? 0) > 0 && (
                <button
                  type="button"
                  disabled={syncingEod || Boolean(dataStatus?.offlineMode)}
                  onClick={() => {
                    void syncUniverseEod(exchangeFilter, 1500).then(() => runScan())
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
              <Bookmark className="w-3 h-3 text-[var(--tv-accent-text)]" />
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
                  className="min-w-[24px] min-h-[24px] inline-flex items-center justify-center p-0.5 border-0 bg-transparent cursor-pointer text-[var(--tv-down-text)]"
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

      {/* Bar 2 (`30px` single-line horizontal scroll inside collapsible Macro/Signal Drawer: Slot Gearbox + Thermometer + 9-Ball + 2-Step Sumi v4 Presets & Signal Builder) */}
      <div
        data-testid="screener-macro-diagnostics-strip"
        hidden={!showMacroFilterDrawer}
        className="shrink-0"
        style={{ display: showMacroFilterDrawer ? 'block' : 'none' }}
      >
        <div
          className="h-[30px] flex items-center gap-1.5 px-2.5 py-0.5 flex-nowrap overflow-x-auto no-scrollbar text-[10px] tabular-nums"
          style={{ borderBottom: '1px solid var(--tv-border)', backgroundColor: 'var(--tv-bg-panel)' }}
        >
        {result && (
          <div
            className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded border shrink-0 whitespace-nowrap"
            style={{
              backgroundColor: 'var(--tv-bg-elevated)',
              borderColor:
                (result.recommendedMaxSlots ?? 0) === 0
                  ? 'rgba(242, 54, 69, 0.5)'
                  : (result.recommendedMaxSlots ?? 0) >= 6
                    ? 'rgba(8, 153, 129, 0.5)'
                    : 'var(--tv-border)',
            }}
            title={
              result.slotGearReasonVi ??
              'Đồng hồ Hộp số Vốn Thị Trường nhân quả (VNINDEX vs SMA20–50, RV20, Độ rộng PIT >= SMA50)'
            }
          >
            <span className="font-bold" style={{ color: 'var(--tv-text-secondary)' }}>
              Hộp Số Vốn Thị Trường:
            </span>
            <span
              className="px-1.5 py-0 rounded font-extrabold"
              style={{
                backgroundColor:
                  (result.recommendedMaxSlots ?? 0) === 0
                    ? 'rgba(242, 54, 69, 0.22)'
                    : (result.recommendedMaxSlots ?? 0) >= 4
                      ? 'rgba(8, 153, 129, 0.22)'
                      : 'rgba(251, 192, 45, 0.22)',
                color:
                  (result.recommendedMaxSlots ?? 0) === 0
                    ? 'var(--tv-down-text)'
                    : (result.recommendedMaxSlots ?? 0) >= 4
                      ? 'var(--tv-up-text)'
                      : 'var(--tv-warn-text)',
              }}
            >
              {result.recommendedMaxSlots ?? 4} Slot Mở Mới (× {(result.slotNavPct ?? 12.5).toFixed(1)}% NAV)
            </span>
            <span className="max-w-[260px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
              {result.vnindexRv20Pct != null ? `RV20 ${result.vnindexRv20Pct.toFixed(1)}% · ` : ''}
              {result.pitBreadthAboveSma50Pct != null
                ? `Độ rộng ≥SMA50 ${result.pitBreadthAboveSma50Pct.toFixed(0)}%`
                : (result.slotGearReasonVi ?? '')}
            </span>
          </div>
        )}
        {result?.tacticalPhase && (
          <div
            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded border shrink-0 whitespace-nowrap"
            style={{
              backgroundColor:
                result.tacticalPhase.phaseNumber === 5
                  ? 'rgba(242, 54, 69, 0.14)'
                  : result.tacticalPhase.phaseNumber === 4
                    ? 'rgba(251, 192, 45, 0.14)'
                    : result.tacticalPhase.phaseNumber === 3
                      ? 'rgba(8, 153, 129, 0.14)'
                      : 'rgba(41, 98, 255, 0.14)',
              borderColor:
                result.tacticalPhase.phaseNumber === 5
                  ? 'rgba(242, 54, 69, 0.45)'
                  : result.tacticalPhase.phaseNumber === 4
                    ? 'rgba(180, 83, 9, 0.45)'
                    : result.tacticalPhase.phaseNumber === 3
                      ? 'rgba(8, 153, 129, 0.45)'
                      : 'rgba(41, 98, 255, 0.45)',
            }}
            title={`${result.tacticalPhase.tacticalGuidanceVi}\n${result.tacticalPhase.tacticalGuardrailsVi.map((g) => `• ${g}`).join('\n')}`}
          >
            <span
              className="font-bold"
              style={{
                color:
                  result.tacticalPhase.phaseNumber === 5
                    ? 'var(--tv-down-text)'
                    : result.tacticalPhase.phaseNumber === 4
                      ? 'var(--tv-warn-text)'
                      : result.tacticalPhase.phaseNumber === 3
                        ? 'var(--tv-up-text)'
                        : 'var(--tv-accent-text)',
              }}
            >
              {result.tacticalPhase.phaseLabelVi}
            </span>
            {(result.tacticalPhase.lockWeakRs20Default || effectivePhase4Override !== null) && (
              <button
                type="button"
                onClick={() => {
                  setPhase4WeakRs20Override(!effLockPhase4WeakRs20)
                }}
                className="px-1.5 py-0 rounded text-[9.5px] font-bold border cursor-pointer"
                style={{
                  backgroundColor: effLockPhase4WeakRs20
                    ? 'rgba(251, 192, 45, 0.22)'
                    : 'var(--tv-bg-panel)',
                  borderColor: effLockPhase4WeakRs20
                    ? 'rgba(180, 83, 9, 0.5)'
                    : 'var(--tv-border)',
                  color: effLockPhase4WeakRs20
                    ? 'var(--tv-warn-text)'
                    : 'var(--tv-text-secondary)',
                }}
                title="Bật/tắt minh bạch bộ lọc chiến thuật Pha 4: Khóa các mã yếu tụt lại sau chỉ số (RS20 < 0%)"
              >
                {effLockPhase4WeakRs20
                  ? '🔒 Khóa RS20 < 0'
                  : '🔓 Mở RS20 < 0'}
              </button>
            )}
          </div>
        )}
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
                    ? 'var(--tv-down-text)'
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
                    ? 'var(--tv-down-text)'
                    : result.marketBreadthBb.exposureCode === '3/3'
                      ? 'var(--tv-up-text)'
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
                ? 'var(--tv-up-text)'
                : cell.quadrantState === 'IMPROVING'
                  ? 'var(--tv-accent-text)'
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
                {/* unslop-anything-ignore status-dot */}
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

        <span
          className="inline-flex items-center gap-0.5 font-semibold shrink-0 whitespace-nowrap"
          style={{ color: 'var(--tv-accent-text)' }}
        >
          <Radar className="w-2.5 h-2.5" />
          <span>Phễu 2 Bước Sumi v4:</span>
        </span>
        {SUMI_V4_TWO_STEP_PRESETS.map((preset) => {
          const active = v4PresetMode === preset.mode
          return (
            <button
              key={preset.mode}
              type="button"
              onClick={() => {
                const nextMode = active ? 'none' : preset.mode
                setV4PresetMode(nextMode)
                if (nextMode !== 'none' && nextMode !== 'exit_warning') {
                  setSortCol('nativeBbPriorityScore')
                  setSortDir('descending')
                }
              }}
              title={preset.title}
              className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border cursor-pointer shrink-0 whitespace-nowrap font-medium"
              style={{
                backgroundColor: active
                  ? preset.isWarning
                    ? 'rgba(242, 54, 69, 0.16)'
                    : 'rgba(8, 153, 129, 0.16)'
                  : 'var(--tv-bg-elevated)',
                borderColor: active
                  ? preset.isWarning
                    ? 'var(--tv-down)'
                    : 'var(--tv-up)'
                  : 'var(--tv-border)',
                color: active
                  ? preset.isWarning
                    ? 'var(--tv-down-text)'
                    : 'var(--tv-up-text)'
                  : 'var(--tv-text-primary)',
              }}
            >
              <span>{preset.label}</span>
            </button>
          )
        })}

        <div className="tv-divider-v shrink-0" />

        <select
          aria-label="Thêm tín hiệu QMV theo Phễu 2 Bước (AND)"
          value={pendingSignalId}
          onChange={(e) => addSignalChip(e.target.value)}
          className="max-w-[215px] px-1.5 py-0.5 rounded text-[10px] shrink-0"
          style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
        >
          <option value="">+ Tín hiệu Phễu 2 Bước (AND)...</option>
          {groupedSignalOptions.tier1.length > 0 && (
            <optgroup label="Bước 1 (Tầng 1 — Tiền Vào & Bối Cảnh)">
              {groupedSignalOptions.tier1.map((sig) => (
                <option key={sig.id} value={sig.id}>
                  {sig.labelVi}
                </option>
              ))}
            </optgroup>
          )}
          {groupedSignalOptions.tier2Entry.length > 0 && (
            <optgroup label="Bước 2 (Tầng 2 — Điểm Vào Giá & Khối Lượng)">
              {groupedSignalOptions.tier2Entry.map((sig) => (
                <option key={sig.id} value={sig.id}>
                  {sig.labelVi}
                </option>
              ))}
            </optgroup>
          )}
          {groupedSignalOptions.tier2Exit.length > 0 && (
            <optgroup label="Bước 2 (Tầng 2 — Cảnh Báo Bán & Phân Kỳ Đỉnh)">
              {groupedSignalOptions.tier2Exit.map((sig) => (
                <option key={sig.id} value={sig.id}>
                  {sig.labelVi}
                </option>
              ))}
            </optgroup>
          )}
          {groupedSignalOptions.derivS11.length > 0 && (
            <optgroup label="Phái Sinh Chuyên Biệt (S11 VN30F1! T+0)">
              {groupedSignalOptions.derivS11.map((sig) => (
                <option key={sig.id} value={sig.id}>
                  {sig.labelVi}
                </option>
              ))}
            </optgroup>
          )}
          {showDeprecatedSignals && groupedSignalOptions.deprecated.length > 0 && (
            <optgroup label="Nghiên Cứu Đối Chứng (13 TH Nhiễu / Đã Loại Bỏ)">
              {groupedSignalOptions.deprecated.map((sig) => (
                <option key={sig.id} value={sig.id}>
                  [Đã ẩn] {sig.labelVi}
                </option>
              ))}
            </optgroup>
          )}
        </select>

        <label
          className="inline-flex items-center gap-1 cursor-pointer select-none shrink-0 whitespace-nowrap"
          style={{ color: 'var(--tv-text-secondary)' }}
          title="Mặc định ẩn 13 tín hiệu nhiễu / bẫy bắt dao rơi (DeprecatedAntiPattern); bật để tra cứu nghiên cứu"
        >
          <input
            type="checkbox"
            checked={showDeprecatedSignals}
            onChange={(e) => setShowDeprecatedSignals(e.target.checked)}
            className="m-0"
          />
          <span>Hiện 13 TH Nhiễu</span>
        </label>

        {selectedSignals.map((sigId) => {
          const meta = signalLabelMap.get(sigId)
          return (
            <span
              key={sigId}
              className="inline-flex items-center gap-0.5 min-h-[24px] pl-1.5 pr-0 rounded font-semibold shrink-0 whitespace-nowrap"
              style={{
                backgroundColor: 'rgba(41, 98, 255, 0.16)',
                border: '1px solid rgba(41, 98, 255, 0.45)',
                color: 'var(--tv-accent-text)',
              }}
            >
              <span>{meta?.labelVi ?? sigId}</span>
              <button
                type="button"
                onClick={() => removeSignalChip(sigId)}
                className="min-w-[24px] min-h-[24px] w-[24px] h-[24px] inline-flex items-center justify-center p-0 bg-transparent border-0 cursor-pointer text-current rounded hover:bg-[var(--tv-hover)]"
                title="Gỡ điều kiện này"
              >
                <X className="w-3 h-3" />
              </button>
            </span>
          )
        })}

        {contradictionWarningVi && (
          <span
            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded font-semibold shrink-0 whitespace-nowrap"
            style={{
              backgroundColor: 'rgba(255, 152, 0, 0.16)',
              border: '1px solid rgba(180, 83, 9, 0.5)',
              color: 'var(--tv-warn-text)',
            }}
            title={contradictionWarningVi}
          >
            <AlertTriangle className="w-3 h-3 shrink-0" />
            <span>{contradictionWarningVi}</span>
          </span>
        )}
        </div>
      </div>

      <div role="status" className="sr-only-live">
        {liveStatus}
      </div>

      {/* Semantic Sortable QMV Screener Table (`>= 145px` scrollRegion / `>= 115px` tbody at 276px dock!) */}
      <div
        ref={tableScrollRef}
        role="region"
        aria-labelledby="screener-table-caption"
        tabIndex={0}
        className="flex-1 min-h-0 overflow-auto tv-scroll"
        onScroll={(e) => {
          updateTableScrollShadows()
          const el = e.currentTarget
          handleVirtualTableScroll(el.scrollTop, el.clientHeight)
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
              Bảng lọc {result?.scannedSymbols && result.scannedSymbols > 0 ? `${result.scannedSymbols.toLocaleString('en-US')} mã` : 'toàn thị trường'} đang được ẩn tạm thời trong phiên Luyện Mù ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) để không tiết lộ tên mã gốc hay phân ngành. Nhấn <strong>&ldquo;Lật Mở Đề&rdquo;</strong> trên thanh Dojo để mở lại toàn bộ bảng tầm soát.
            </p>
          </div>
        ) : (
        <table
          className="tv-table tv-screener-compact-table tabular-nums min-w-[940px]"
          style={{ borderCollapse: 'separate', borderSpacing: 0 }}
        >
          <caption id="screener-table-caption" className="sr-only-live">
            Bảng lọc kỹ thuật chuẩn QMV ({result?.scannedSymbols && result.scannedSymbols > 0 ? `${result.scannedSymbols.toLocaleString('en-US')} mã` : 'toàn thị trường'} Việt Nam · Phân nhóm Ngành &amp; Dòng tiền DT1/DT2/DT3)
          </caption>
          <thead>
            <tr>
              {renderSortHeader('symbol', 'Mã', false, undefined, 'left')}
              <th scope="col">Ngành QMV</th>
              <th scope="col" title="Phân nhóm Dòng tiền QMV: DT1 (Tạo lập/Trụ) · DT2 (Mid-cap) · DT3 (Đầu cơ)">
                DT
              </th>
              {renderSortHeader('lastClose', 'Giá đóng', true)}
              {renderSortHeader('changePct', '% Đổi', true)}
              {renderSortHeader('lastVolume', 'KLGD', true)}
              {renderSortHeader('rvol20', 'RVol(20)', true)}
              {renderSortHeader(
                'nativeBbPriorityScore',
                <>
                  <span className="sr-only-live">Điểm Ưu Tiên Vốn (BB v4.1 0–100)</span>
                  <span aria-hidden="true">Ưu tiên BB v4</span>
                </>,
                true,
                'Điểm Ưu Tiên Vốn Sumi Native BB v4.1 (Tie-Breaker 0–100): Trạng thái Dòng tiền Vật lý T+2 + EM03 + RS20',
              )}
              {renderSortHeader('starRating', '0–5★ Động lượng', true, 'Thang điểm QMV Blackbox Proxy v2 (0–5★ + Tốt hơn/Ổn định/Kém hơn)')}
              {renderSortHeader(
                'qmvFlowZ50T05',
                'Chu kỳ Z50 (T+/Sóng)',
                true,
                'OHLCV Proxy Z-50 [0..100]: <=30 Duy trì (xanh) · >=70 Bão hòa (đỏ)',
              )}
              {renderSortHeader('rsi14', 'RSI(14)', true)}
              {hasYumekoPlugin &&
                renderSortHeader('qmvRealTmc', 'QMV TMC', true, 'Hộp đen QMV Gốc từ Yumeko (TTL cờ dòng tiền ≤ 5 phiên)')}
              <th scope="col">1W / 1D / 1H</th>
              {renderSortHeader('healthScore', 'Điểm SK', true)}
              <th scope="col">Tín hiệu QMV kích hoạt</th>
              {renderSortHeader(
                'pe',
                'P/E · ROE · An toàn & Pháp y',
                true,
                'Cột ghim cố định bên phải: Định giá PIT 59-Cột + Pháp y BCTC (Dechow F / Altman Z″ / CĐTS) + Cổng U6 + Tín hiệu M2/M3',
                'right',
              )}
            </tr>
          </thead>
          <tbody>
            {sortedRows.length === 0 ? (
              <tr>
                <td colSpan={tableColCount} className="text-center py-6" style={{ color: 'var(--tv-text-secondary)' }}>
                  {scanning
                    ? `Đang quét ${result?.scannedSymbols && result.scannedSymbols > 0 ? `${result.scannedSymbols.toLocaleString('en-US')} mã` : 'toàn thị trường'} Việt Nam theo bộ tiêu chí QMV...`
                    : 'Không có cổ phiếu nào khớp tổ hợp điều kiện hiện tại. Nhấn "Gỡ bộ lọc mặc định" để mở rộng.'}
                </td>
              </tr>
            ) : (
              <>
                {virtualWindow.topPadPx > 0 && (
                  <tr
                    aria-hidden="true"
                    data-screener-spacer="top"
                    style={{ height: virtualWindow.topPadPx }}
                  >
                    <td
                      colSpan={tableColCount}
                      style={{ height: virtualWindow.topPadPx, padding: 0, border: 0 }}
                    />
                  </tr>
                )}
                {visibleRows.map((row) => {
                  const tb = tierBadgeStyle(row.moneyTier)
                  const z5 = row.qmvFlowZ50T05
                  const z20 = row.qmvFlowZ50T20
                  return (
                    /* unslop-anything-ignore clickable-div */
                    <tr
                      key={row.ticker}
                      data-screener-row={row.ticker}
                      className="cursor-pointer"
                      style={{ height: SCREENER_ROW_HEIGHT_PX }}
                      onClick={() => setActiveTicker(row.ticker)}
                    onDoubleClick={() => {
                      setActiveTicker(row.ticker)
                      setBottomDockFullTableMode(false)
                    }}
                    title={`Nhấp chọn mã · Nhấp đúp mở biểu đồ ${row.ticker} (${row.qmvSectorLabel ?? row.exchange})`}
                  >
                    <td
                      data-testid="screener-sticky-symbol-col"
                      className="sticky left-0 tv-sticky-col-left"
                      style={{
                        boxShadow: hasScrollLeft ? '8px 0 12px -6px rgba(0, 0, 0, 0.35)' : undefined,
                      }}
                    >
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation()
                            setActiveTicker(row.ticker)
                          }}
                          className="inline-flex items-center min-w-[24px] min-h-[24px] bg-transparent border-0 p-0 font-bold cursor-pointer text-left hover:underline"
                          style={{ color: 'var(--tv-accent-text)' }}
                        >
                          {row.symbol}
                        </button>
                        <span className="text-[11px]" style={{ color: 'var(--tv-text-muted)' }}>
                          {row.exchange}
                        </span>
                        {row.inQmv30 ? (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(251, 192, 45, 0.18)', color: 'var(--tv-warn-text)' }}
                          >
                            QMV30
                          </span>
                        ) : row.inQmv60 ? (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-semibold"
                            style={{ backgroundColor: 'rgba(41, 98, 255, 0.14)', color: 'var(--tv-accent-text)' }}
                          >
                            QMV60
                          </span>
                        ) : null}
                        {hasYumekoPlugin && row.inQmvPortfolio && (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(41, 98, 255, 0.18)', color: 'var(--tv-accent-text)' }}
                            title="💼 Đang nắm giữ trong Danh mục hiện tại (PIT)"
                          >
                            💼
                          </span>
                        )}
                        {hasYumekoPlugin && row.inQmvScreener && (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(251, 192, 45, 0.18)', color: 'var(--tv-warn-text)' }}
                            title="⭐ Nằm trong rổ Cơ hội Screener QMV"
                          >
                            ⭐
                          </span>
                        )}
                        {hasYumekoPlugin && row.inQmvIdeals && (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(8, 153, 129, 0.18)', color: 'var(--tv-up-text)' }}
                            title="💡 Nằm trong rổ Cơ hội Ideals QMV (Trading Ideas)"
                          >
                            💡
                          </span>
                        )}
                      </div>
                    </td>
                    <td className="text-[11px] w-[108px] max-w-[108px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      <div className="truncate pr-1.5">{row.qmvSectorLabel ?? '—'}</div>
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
                      style={{ color: row.changePct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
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
                            ? 'var(--tv-up-text)'
                            : row.rvol20 != null && row.rvol20 <= 0.65
                              ? 'var(--tv-warn-text)'
                              : undefined,
                      }}
                    >
                      {row.rvol20 != null ? `${row.rvol20.toFixed(2)}x` : '—'}
                    </td>
                    <td className="text-right text-[10.5px] w-[144px] max-w-[144px]">
                      <div className="truncate pr-2.5">
                        <strong
                          className="mr-1"
                          style={{
                            color:
                              (row.nativeBbPriorityScore ?? 0) >= 65
                                ? 'var(--tv-up-text)'
                                : (row.nativeBbPriorityScore ?? 0) <= 35
                                  ? 'var(--tv-down-text)'
                                  : 'var(--tv-text-primary)',
                          }}
                        >
                          {row.nativeBbPriorityScore != null ? row.nativeBbPriorityScore.toFixed(0) : '—'}
                        </strong>
                        {row.nativeBbStatus && (
                          <span
                            className="px-1 py-0 mr-1 rounded text-[11px] font-bold"
                            style={{
                              backgroundColor:
                                row.nativeBbStatus === 'TienKhoe'
                                  ? 'rgba(8, 153, 129, 0.18)'
                                  : row.nativeBbStatus === 'TienDuyTri'
                                    ? 'rgba(41, 98, 255, 0.16)'
                                    : row.nativeBbStatus === 'TienBaoHoa'
                                      ? 'rgba(255, 152, 0, 0.16)'
                                      : 'rgba(242, 54, 69, 0.16)',
                              color:
                                row.nativeBbStatus === 'TienKhoe'
                                  ? 'var(--tv-up-text)'
                                  : row.nativeBbStatus === 'TienDuyTri'
                                    ? 'var(--tv-accent-text)'
                                    : row.nativeBbStatus === 'TienBaoHoa'
                                      ? 'var(--tv-warn-text)'
                                      : 'var(--tv-down-text)',
                            }}
                            title={`Sumi Native BB v4.1: ${row.nativeBbStatus} · EM03 ${row.nativeBbEm03 != null ? `${row.nativeBbEm03 >= 0 ? '+' : ''}${row.nativeBbEm03.toFixed(2)}` : '—'}`}
                          >
                            {row.nativeBbStatus === 'TienKhoe'
                              ? 'Khỏe'
                              : row.nativeBbStatus === 'TienDuyTri'
                                ? 'Duy trì'
                                : row.nativeBbStatus === 'TienBaoHoa'
                                  ? 'Bão hòa'
                                  : 'Yếu'}
                          </span>
                        )}
                        {row.v4BuySignalKind === 'm2_breakout_lvn' && (
                          <span
                            className="px-1 py-0 mr-1 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(5, 150, 105, 0.20)', color: 'var(--tv-up-text)' }}
                            title={`★ M2 · Vượt Cản LVN (Tương ứng QMV Signal 4)${row.v4CausalRr != null ? ` · R:R ${row.v4CausalRr.toFixed(2)}` : ' · Open Air'}`}
                          >
                            M2
                          </span>
                        )}
                        {row.v4BuySignalKind === 'm3_flip_retest' && (
                          <span
                            className="px-1 py-0 mr-1 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(2, 132, 199, 0.20)', color: 'var(--tv-cyan-text)' }}
                            title={`★ M3 · Retest Flip-Zone Tiết Cung 2A-2 (Tương ứng QMV Signal 3)${row.v4CausalRr != null ? ` · R:R ${row.v4CausalRr.toFixed(2)}` : ' · Open Air'}`}
                          >
                            M3
                          </span>
                        )}
                        {row.v4BuySignalKind === 'watch_m1_support' && (
                          <span
                            className="px-1 py-0 mr-1 rounded text-[11px] font-semibold"
                            style={{ backgroundColor: 'rgba(148, 163, 184, 0.16)', color: 'var(--tv-muted-badge-text)' }}
                            title="◇ Nền M1 · Quan sát hộp đi ngang (Tương ứng QMV Signal 1–2)"
                          >
                            M1
                          </span>
                        )}
                        {row.nativeBbSupplyDryup && (
                          <span
                            className="px-1 py-0 mr-1 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(8, 153, 129, 0.14)', color: 'var(--tv-up-text)' }}
                            title="Tiết cung Tăng giá (dM > 0, dS < 0, EM03 > 0)"
                          >
                            2A2
                          </span>
                        )}
                        {row.nativeBbStealthAccum && (
                          <span
                            className="px-1 py-0 mr-1 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(59, 130, 246, 0.16)', color: 'var(--tv-accent-text)' }}
                            title="Gom ngầm Nền hẹp (Stealth Accumulation)"
                          >
                            GOM
                          </span>
                        )}
                        {row.nativeBbFomoVeto && (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(242, 54, 69, 0.18)', color: 'var(--tv-down-text)' }}
                            title="Khóa FOMO Nhỏ lẻ (MPICP ≥ 82)"
                          >
                            FOMO
                          </span>
                        )}
                      </div>
                    </td>
                    <td className="text-right text-[10.5px]">
                      <span
                        className="font-bold"
                        style={{
                          color:
                            (row.starRating ?? 0) >= 4
                              ? 'var(--tv-up-text)'
                              : (row.starRating ?? 0) <= 1
                                ? 'var(--tv-down-text)'
                                : 'var(--tv-warn-text)',
                        }}
                      >
                        {'★'.repeat(Math.max(0, Math.min(5, row.starRating ?? 0)))}
                        {'☆'.repeat(Math.max(0, 5 - Math.max(0, Math.min(5, row.starRating ?? 0))))}
                      </span>{' '}
                      <span
                        className="text-[11px]"
                        style={{
                          color:
                            row.starMomentum === 'Tốt hơn'
                              ? 'var(--tv-up-text)'
                              : row.starMomentum === 'Kém hơn'
                                ? 'var(--tv-down-text)'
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
                              color:
                                z5 <= 30
                                  ? 'var(--tv-up-text)'
                                  : z5 >= 70
                                    ? 'var(--tv-down-text)'
                                    : 'var(--tv-text-primary)',
                            }}
                          >
                            {z5.toFixed(0)}
                          </strong>
                          <span style={{ color: 'var(--tv-text-muted)' }}> / </span>
                          <span
                            style={{
                              color:
                                z20 != null && z20 <= 30
                                  ? 'var(--tv-up-text)'
                                  : z20 != null && z20 >= 70
                                    ? 'var(--tv-down-text)'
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
                            ? 'var(--tv-up-text)'
                            : row.rsi14 != null && row.rsi14 >= 70
                              ? 'var(--tv-down-text)'
                              : undefined,
                      }}
                    >
                      {row.rsi14 != null ? row.rsi14.toFixed(1) : '—'}
                    </td>
                    {hasYumekoPlugin && (
                      <td className="text-right text-[10.5px]">
                        {row.qmvRealProvenance ? (
                          <span
                            className="inline-flex items-center gap-1"
                            title={`QMV Blackbox (${row.qmvRealContentDate ?? '—'})${
                              row.qmvRealStalenessSessions != null
                                ? ` · trễ ${row.qmvRealStalenessSessions} phiên${row.qmvRealFresh5d === false ? ' (>5p: đã khóa cờ dòng tiền ngày)' : ''}`
                                : ''
                            }`}
                          >
                            {row.qmvRealMoneyInToday && (
                              /* unslop-anything-ignore status-dot */
                              <span
                                role="img"
                                aria-label="Tiền vào hôm nay"
                                className="w-1.5 h-1.5 rounded-full"
                                style={{ backgroundColor: 'var(--tv-up)' }}
                                title="TIENVAO_TODAY (Yumeko QMV Gốc · tươi <= 5 phiên)"
                              />
                            )}
                            <span
                              className="font-semibold"
                              style={{
                                color:
                                  row.qmvRealFresh5d === false
                                    ? 'var(--tv-text-secondary)'
                                    : (row.qmvRealTmc ?? 0) > 0
                                      ? 'var(--tv-up-text)'
                                      : (row.qmvRealTmc ?? 0) < 0
                                        ? 'var(--tv-down-text)'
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
                    )}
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
                                ? 'var(--tv-up-text)'
                                : row.regime === 'Downtrend'
                                  ? 'var(--tv-down-text)'
                                  : 'var(--tv-text-secondary)',
                          }}
                        >
                          {row.regimeShort}
                        </span>
                        {row.hourlyTiming && (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{
                              backgroundColor:
                                row.hourlyTiming === 'BULL_1H'
                                  ? 'rgba(8, 153, 129, 0.18)'
                                  : row.hourlyTiming === 'PULLBACK_1H'
                                    ? 'rgba(41, 98, 255, 0.16)'
                                    : 'rgba(242, 54, 69, 0.14)',
                              color:
                                row.hourlyTiming === 'BULL_1H'
                                  ? 'var(--tv-up-text)'
                                  : row.hourlyTiming === 'PULLBACK_1H'
                                    ? 'var(--tv-accent-text)'
                                    : 'var(--tv-down-text)',
                            }}
                          >
                            {row.hourlyTiming.replace('_1H', '')}
                          </span>
                        )}
                        {row.mtfAligned && (
                          <span
                            className="px-1 py-0 rounded text-[11px] font-bold"
                            style={{ backgroundColor: 'rgba(8, 153, 129, 0.2)', color: 'var(--tv-up-text)' }}
                            title="Đồng pha Đa Khung (MTF Aligned)"
                          >
                            MTF
                          </span>
                        )}
                      </div>
                    </td>
                    <td
                      className="text-right font-bold pr-3"
                      style={{
                        color:
                          (row.healthScore ?? 0) >= 25
                            ? 'var(--tv-up-text)'
                            : (row.healthScore ?? 0) <= -25
                              ? 'var(--tv-down-text)'
                              : 'var(--tv-text-primary)',
                      }}
                    >
                      {row.healthScore != null ? row.healthScore.toFixed(0) : '—'}
                    </td>
                    <td className="w-[210px] max-w-[210px] text-[11px] pr-3 overflow-hidden" style={{ color: 'var(--tv-text-secondary)' }}>
                      <div className="truncate pr-1">
                        {row.matchedSignals.length > 0 ? row.matchedSignals.join(' · ') : '—'}
                      </div>
                    </td>
                    <td
                      data-testid="screener-sticky-forensic-col"
                      className="sticky right-0 z-20 tv-sticky-col-right text-right text-[11px] min-w-[256px] w-[256px] whitespace-nowrap"
                      style={{
                        borderLeft: '1px solid var(--tv-border)',
                        boxShadow: hasScrollRight
                          ? '-8px 0 12px -4px rgba(0, 0, 0, 0.42)'
                          : '-6px 0 8px -4px rgba(0, 0, 0, 0.28)',
                      }}
                    >
                      <div className="flex items-center gap-1 justify-end whitespace-nowrap">
                        {row.v4BuySignalKind === 'm2_breakout_lvn' && (
                          <span
                            className="px-1 py-0 rounded text-[10px] font-bold bg-[#047857] text-white shrink-0"
                            title="M2 · Nổ Breakout 2/3 LVN (Điểm mua hành động Sumi v4)"
                          >
                            M2
                          </span>
                        )}
                        {row.v4BuySignalKind === 'm3_flip_retest' && (
                          <span
                            className="px-1 py-0 rounded text-[10px] font-bold bg-[#0369A1] text-white shrink-0"
                            title="M3 · Retest Tiết Cung Flip-Zone (Điểm mua hành động Sumi v4)"
                          >
                            M3
                          </span>
                        )}
                        {row.pe != null || row.roe != null ? (
                          <span
                            className="shrink-0"
                            title={`Live P/E ${row.pe != null ? `${row.pe.toFixed(2)}x` : '—'} · P/B ${row.pb != null ? `${row.pb.toFixed(2)}x` : '—'} · Vốn hóa ${row.marketCapBn != null ? `${row.marketCapBn.toFixed(0)} tỷ` : '—'}`}
                          >
                            <span>{row.pe != null ? `${row.pe.toFixed(1)}x` : '—'}</span>
                            <span style={{ color: 'var(--tv-text-muted)' }}> · </span>
                            <span style={{ color: (row.roe ?? 0) >= 15 ? 'var(--tv-up-text)' : 'var(--tv-text-secondary)' }}>
                              {row.roe != null ? `${row.roe.toFixed(0)}%` : '—'}
                            </span>
                          </span>
                        ) : (
                          <span className="shrink-0">—</span>
                        )}
                        {row.valuationAnomalyFlag && (
                          <span
                            className="px-1 py-0 rounded text-[10px] font-bold shrink-0"
                            style={{ backgroundColor: 'rgba(251, 192, 45, 0.18)', color: 'var(--tv-warn-text)' }}
                            title="Cảnh báo dị biệt định giá PIT (Lỗ TTM, VCSH âm hoặc P/E < 1.8x / > 120x / P/B < 0.20x)"
                          >
                            ⚠ ĐG
                          </span>
                        )}
                        {row.minorityLeakagePct != null && row.minorityLeakagePct >= 30 && (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{
                              backgroundColor:
                                row.minorityLeakagePct >= 50
                                  ? 'rgba(242, 54, 69, 0.2)'
                                  : 'rgba(251, 192, 45, 0.18)',
                              color: row.minorityLeakagePct >= 50 ? 'var(--tv-down-text)' : 'var(--tv-warn-text)',
                            }}
                            title={`Cảnh báo rò rỉ lợi nhuận cổ đông thiểu số TTM = ${row.minorityLeakagePct.toFixed(1)}% (≥ 30%)`}
                          >
                            CĐTS {row.minorityLeakagePct.toFixed(0)}%
                          </span>
                        )}
                        {(row.forensicTier === 'severe' || row.forensicTier === 'watch') && (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{
                              backgroundColor:
                                row.forensicTier === 'severe'
                                  ? 'rgba(242, 54, 69, 0.2)'
                                  : 'rgba(251, 192, 45, 0.18)',
                              color: row.forensicTier === 'severe' ? 'var(--tv-down-text)' : 'var(--tv-warn-text)',
                            }}
                            title={`Pháp y BCTC (${row.forensicTier}): Dechow F=${row.dechowFScore != null ? row.dechowFScore.toFixed(2) : '—'} · Altman Z''=${row.altmanZDoublePrime != null ? row.altmanZDoublePrime.toFixed(2) : '—'}`}
                          >
                            {row.forensicTier === 'severe' ? 'PHÁP Y!' : 'F/Z″'}
                          </span>
                        )}
                        {row.safetyPassed === false || row.beneishManipulatorRisk ? (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{ backgroundColor: 'rgba(242, 54, 69, 0.18)', color: 'var(--tv-down-text)' }}
                            title={row.safetySummary ?? 'Cảnh báo rủi ro BCTC / M-Score'}
                          >
                            RỦI RO
                          </span>
                        ) : row.safetyPassed === true ? (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{ backgroundColor: 'rgba(8, 153, 129, 0.16)', color: 'var(--tv-up-badge-text)' }}
                            title={`${row.safetySummary ?? 'Đạt Không được chết'}${row.beneishMScore != null ? ` · M=${row.beneishMScore.toFixed(2)}` : ''}`}
                          >
                            SAFE
                          </span>
                        ) : null}
                        {row.u6QualityPassed === false ? (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{ backgroundColor: 'rgba(242, 54, 69, 0.2)', color: 'var(--tv-down-text)' }}
                            title={row.u6VetoReasonVi ?? 'Chặn cứng Cổng U6 BCTC PIT'}
                          >
                            CHẶN U6
                          </span>
                        ) : row.pitQuarterLabel ? (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{ backgroundColor: 'rgba(16, 185, 129, 0.16)', color: 'var(--tv-up-badge-text)' }}
                            title={`PIT ${row.pitQuarterLabel} · ROE ${row.pitRoePct != null ? `${row.pitRoePct.toFixed(1)}%` : '—'} · EPS YoY ${row.pitEpsYoyPct != null ? `${row.pitEpsYoyPct >= 0 ? '+' : ''}${row.pitEpsYoyPct.toFixed(1)}%` : '—'} · Pha loãng IAS-33 ${row.pitDilutionPct != null ? `${row.pitDilutionPct.toFixed(1)}%` : '0%'}`}
                          >
                            U6 {row.pitEpsYoyPct != null ? `${row.pitEpsYoyPct >= 0 ? '+' : ''}${row.pitEpsYoyPct.toFixed(0)}%` : '✓'}
                          </span>
                        ) : null}
                        {row.u3GatePassed && (
                          <span
                            className="px-1 py-0 rounded text-[10.5px] font-bold shrink-0"
                            style={{ backgroundColor: 'rgba(59, 130, 246, 0.16)', color: 'var(--tv-accent-text)' }}
                            title={`Đạt Cổng U3 RS · RS20 ${row.rs20Pct != null ? `${row.rs20Pct >= 0 ? '+' : ''}${row.rs20Pct.toFixed(1)}%` : '—'} · Ext SMA50 ${row.extSma50Pct != null ? `${row.extSma50Pct >= 0 ? '+' : ''}${row.extSma50Pct.toFixed(1)}%` : '—'}`}
                          >
                            U3
                          </span>
                        )}
                      </div>
                    </td>
                  </tr>
                )
                })}
                {virtualWindow.bottomPadPx > 0 && (
                  <tr
                    aria-hidden="true"
                    data-screener-spacer="bottom"
                    style={{ height: virtualWindow.bottomPadPx }}
                  >
                    <td
                      colSpan={tableColCount}
                      style={{ height: virtualWindow.bottomPadPx, padding: 0, border: 0 }}
                    />
                  </tr>
                )}
              </>
            )}
          </tbody>
        </table>
        )}
      </div>
    </div>
  )
}
