import React, { useEffect, useRef, useState } from 'react'
import {
  Activity,
  Bot,
  Camera,
  CandlestickChart,
  ChevronDown,
  Clock,
  Cloud,
  CloudOff,
  Columns2,
  Database,
  Download,
  ExternalLink,
  FolderOpen,
  FolderSync,
  Globe,
  Grid2x2,
  HelpCircle,
  History,
  Layers,
  LayoutGrid,
  LayoutPanelLeft,
  LogIn,
  LogOut,
  Maximize2,
  Minimize2,
  Moon,
  MoreHorizontal,
  PanelBottom,
  PanelRight,
  PlusCircle,
  Redo2,
  RefreshCw,
  RotateCcw,
  Rows2,
  Save,
  Search,
  SlidersHorizontal,
  Square,
  Sun,
  Target,
  Trash2,
  Undo2,
  Upload,
  Wifi,
  WifiOff,
  X,
} from 'lucide-react'
import * as api from '../api/tauri'
import { INDICATOR_CATALOG, findIndicatorMeta } from '../chart/indicators/catalog'
import { COMPARE_COLORS } from '../chart/indicators/fundamentalIndicators'
import { ALL_INTERVALS, QUICK_INTERVALS } from '../chart/periods'
import {
  BUILTIN_SUMI_V4_INDICATOR_TEMPLATES,
  resolveEffectiveActiveSlotId,
  useWorkspaceStore,
  type TimezoneMode,
} from '../store/workspaceStore'
import type {
  ChartStyleKind,
  CloudSyncActivityState,
  GridLayoutKind,
  PriceScaleKind,
} from '../types/market'
import { formatShortcut } from '../utils/platform'
import { resolveEffectiveShowVnBands } from '../utils/vnMarket'

export interface CloudSyncIndicatorMeta {
  status: 'synced' | 'syncing' | 'offline' | 'error' | 'idle'
  titleVi: string
  colorVar: string
}

export function resolveCloudSyncIndicatorMeta(params: {
  offlineMode: boolean
  cloudSyncActivity: CloudSyncActivityState
  readyForCloudPush: boolean
}): CloudSyncIndicatorMeta {
  if (params.offlineMode || params.cloudSyncActivity === 'offline') {
    return {
      status: 'offline',
      titleVi: 'Ngoại tuyến — tạm dừng đồng bộ đám mây tự động',
      colorVar: 'var(--tv-text-muted)',
    }
  }
  if (
    params.cloudSyncActivity === 'syncing' ||
    params.cloudSyncActivity === 'checking'
  ) {
    return {
      status: 'syncing',
      titleVi: '⟳ Đang đồng bộ đám mây...',
      colorVar: 'var(--tv-accent-text)',
    }
  }
  if (params.cloudSyncActivity === 'error') {
    return {
      status: 'error',
      titleVi: '⚠ Tạm gián đoạn đồng bộ đám mây Doraemi — sẽ tự thử lại khi có thay đổi mới',
      colorVar: 'var(--tv-warn-text)',
    }
  }
  if (params.cloudSyncActivity === 'synced' || params.readyForCloudPush) {
    return {
      status: 'synced',
      titleVi: '☁ Đã đồng bộ tự động với Doraemi',
      colorVar: 'var(--tv-up-text)',
    }
  }
  return {
    status: 'idle',
    titleVi: 'Lưu tự động trên máy (chưa kết nối Doraemi Cloud)',
    colorVar: 'var(--tv-text-muted)',
  }
}

const CHART_STYLE_OPTIONS: Array<{ key: ChartStyleKind; label: string }> = [
  { key: 'candle_solid', label: 'Nến Nhật (Candles)' },
  { key: 'candle_stroke', label: 'Nến Rỗng (Hollow Candles)' },
  { key: 'heikin_ashi', label: 'Heikin-Ashi' },
  { key: 'ohlc', label: 'Thanh OHLC (Bars)' },
  { key: 'line', label: 'Đường (Line)' },
  { key: 'area', label: 'Vùng (Area)' },
]

const SCALE_OPTIONS: Array<{ key: PriceScaleKind; short: string; label: string }> = [
  { key: 'normal', short: 'TĐ', label: 'Thang thường (Normal)' },
  { key: 'percentage', short: '%', label: 'Phần trăm (%)' },
  { key: 'logarithm', short: 'Log', label: 'Logarit (Log)' },
]

export const TopHeader: React.FC = () => {
  const theme = useWorkspaceStore((s) => s.theme)
  const timezoneMode = useWorkspaceStore((s) => s.timezoneMode)
  const gridLayout = useWorkspaceStore((s) => s.gridLayout)
  const sync = useWorkspaceStore((s) => s.sync)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const panes = useWorkspaceStore((s) => s.panes)
  const layouts = useWorkspaceStore((s) => s.layouts)
  const indicatorTemplates = useWorkspaceStore((s) => s.indicatorTemplates)
  const showVnSessionBreaks = useWorkspaceStore((s) => s.showVnSessionBreaks)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const syncStatus = useWorkspaceStore((s) => s.syncStatus)
  const cloudSyncActivity = useWorkspaceStore((s) => s.cloudSyncActivity)
  const importingCafeF = useWorkspaceStore((s) => s.importingCafeF)
  const syncingCatalog = useWorkspaceStore((s) => s.syncingCatalog)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const miniSyncingPriority = useWorkspaceStore((s) => s.miniSyncingPriority)
  const syncingAllOneClick = useWorkspaceStore((s) => s.syncingAllOneClick)
  const localBackupSnapshots = useWorkspaceStore((s) => s.localBackupSnapshots)
  const eodSyncProgress = useWorkspaceStore((s) => s.eodSyncProgress)
  const rightPanelOpen = useWorkspaceStore((s) => s.rightPanelOpen)
  const bottomDockOpen = useWorkspaceStore((s) => s.bottomDockOpen)
  const sumiAgentOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const toggleSumiAgentDrawer = useWorkspaceStore((s) => s.toggleSumiAgentDrawer)
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const setUiMode = useWorkspaceStore((s) => s.setUiMode)
  const companionPreset = useWorkspaceStore((s) => s.companionPreset)
  const proZenMode = useWorkspaceStore((s) => s.proZenMode)
  const toggleZenChartMode = useWorkspaceStore((s) => s.toggleZenChartMode)
  const setHelpGuideModalOpen = useWorkspaceStore((s) => s.setHelpGuideModalOpen)
  const replay = useWorkspaceStore((s) => s.replay)
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)

  const openSymbolSearch = useWorkspaceStore((s) => s.openSymbolSearch)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const setTimezoneMode = useWorkspaceStore((s) => s.setTimezoneMode)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const setActiveInterval = useWorkspaceStore((s) => s.setActiveInterval)
  const setActiveChartStyle = useWorkspaceStore((s) => s.setActiveChartStyle)
  const setActivePriceScale = useWorkspaceStore((s) => s.setActivePriceScale)
  const toggleActiveVnBands = useWorkspaceStore((s) => s.toggleActiveVnBands)
  const toggleVnSessionBreaks = useWorkspaceStore((s) => s.toggleVnSessionBreaks)
  const toggleActiveCountdown = useWorkspaceStore((s) => s.toggleActiveCountdown)
  const setIndicatorsModalOpen = useWorkspaceStore((s) => s.setIndicatorsModalOpen)
  const saveCurrentIndicatorTemplate = useWorkspaceStore((s) => s.saveCurrentIndicatorTemplate)
  const applyIndicatorTemplate = useWorkspaceStore((s) => s.applyIndicatorTemplate)
  const deleteIndicatorTemplate = useWorkspaceStore((s) => s.deleteIndicatorTemplate)
  const setGridLayout = useWorkspaceStore((s) => s.setGridLayout)
  const setSyncOption = useWorkspaceStore((s) => s.setSyncOption)
  const saveCurrentLayout = useWorkspaceStore((s) => s.saveCurrentLayout)
  const applySavedLayout = useWorkspaceStore((s) => s.applySavedLayout)
  const deleteSavedLayout = useWorkspaceStore((s) => s.deleteSavedLayout)
  const toggleTheme = useWorkspaceStore((s) => s.toggleTheme)
  const toggleOfflineMode = useWorkspaceStore((s) => s.toggleOfflineMode)
  const importCafeFDirectory = useWorkspaceStore((s) => s.importCafeFDirectory)
  const refreshSyncStatus = useWorkspaceStore((s) => s.refreshSyncStatus)
  const syncVnUniverseCatalog = useWorkspaceStore((s) => s.syncVnUniverseCatalog)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const runPriorityMiniSync = useWorkspaceStore((s) => s.runPriorityMiniSync)
  const syncAllDataOneClick = useWorkspaceStore((s) => s.syncAllDataOneClick)
  const refreshBackupSnapshots = useWorkspaceStore((s) => s.refreshBackupSnapshots)
  const createFullLocalBackupNow = useWorkspaceStore((s) => s.createFullLocalBackupNow)
  const restoreLocalBackupNow = useWorkspaceStore((s) => s.restoreLocalBackupNow)
  const eodSyncIncludePitBctc = useWorkspaceStore((s) => s.eodSyncIncludePitBctc)
  const setEodSyncIncludePitBctc = useWorkspaceStore((s) => s.setEodSyncIncludePitBctc)
  const bootstrap = useWorkspaceStore((s) => s.bootstrap)
  const setRightPanelOpen = useWorkspaceStore((s) => s.setRightPanelOpen)
  const setBottomDockOpen = useWorkspaceStore((s) => s.setBottomDockOpen)
  const setReplaySelectingCut = useWorkspaceStore((s) => s.setReplaySelectingCut)
  const stopReplay = useWorkspaceStore((s) => s.stopReplay)
  const triggerExportPng = useWorkspaceStore((s) => s.triggerExportPng)
  const compareTickersBySlot = useWorkspaceStore((s) => s.compareTickersBySlot)
  const addCompareTicker = useWorkspaceStore((s) => s.addCompareTicker)
  const removeCompareTicker = useWorkspaceStore((s) => s.removeCompareTicker)
  const clearCompareTickers = useWorkspaceStore((s) => s.clearCompareTickers)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const undoIndicatorChange = useWorkspaceStore((s) => s.undoIndicatorChange)
  const redoIndicatorChange = useWorkspaceStore((s) => s.redoIndicatorChange)

  const effectiveSlotId = resolveEffectiveActiveSlotId({ uiMode, activeSlotId, replay })
  const activePane = panes.find((p) => p.slotId === effectiveSlotId) ?? panes[0]
  const activeCompares = compareTickersBySlot[activePane.slotId] ?? []
  const [openMenu, setOpenMenu] = useState<
    'interval' | 'style' | 'templates' | 'axis' | 'layout' | 'saved' | 'data' | 'compare' | 'more' | null
  >(null)

  const handleToolbarUndo = () => {
    if (typeof window !== 'undefined' && typeof KeyboardEvent === 'function') {
      const ev = new KeyboardEvent('keydown', {
        key: 'z',
        code: 'KeyZ',
        ctrlKey: true,
        metaKey: true,
        shiftKey: false,
        bubbles: true,
        cancelable: true,
      })
      const handled = !window.dispatchEvent(ev)
      if (!handled) {
        undoIndicatorChange()
      }
    } else {
      undoIndicatorChange()
    }
  }

  const handleToolbarRedo = () => {
    if (typeof window !== 'undefined' && typeof KeyboardEvent === 'function') {
      const ev = new KeyboardEvent('keydown', {
        key: 'z',
        code: 'KeyZ',
        ctrlKey: true,
        metaKey: true,
        shiftKey: true,
        bubbles: true,
        cancelable: true,
      })
      const handled = !window.dispatchEvent(ev)
      if (!handled) {
        redoIndicatorChange()
      }
    } else {
      redoIndicatorChange()
    }
  }
  const [compareInput, setCompareInput] = useState('')
  const [layoutNameInput, setLayoutNameInput] = useState('')
  const [tplNameInput, setTplNameInput] = useState('')
  const [cafefDirInput, setCafefDirInput] = useState('data/raw/cafef')
  const [cafefIncludeRaw, setCafefIncludeRaw] = useState(true)
  const [dataHubTab, setDataHubTab] = useState<'market' | 'sync'>('market')
  const [syncFolderInput, setSyncFolderInput] = useState('')
  const [importBundlePath, setImportBundlePath] = useState('')
  const [doraemiUrlInput, setDoraemiUrlInput] = useState('https://ai.hieupb.io.vn')
  const [syncBusy, setSyncBusy] = useState(false)
  const [backupBusy, setBackupBusy] = useState(false)
  const [confirmRestoreId, setConfirmRestoreId] = useState<string | null>(null)
  const [askingYumeko, setAskingYumeko] = useState(false)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )
  const headerRef = useRef<HTMLElement | null>(null)

  useEffect(() => {
    if (syncStatus?.syncFolder && !syncFolderInput) {
      setSyncFolderInput(syncStatus.syncFolder)
    }
  }, [syncStatus?.syncFolder, syncFolderInput])

  useEffect(() => {
    const onPointerDown = (e: PointerEvent) => {
      if (headerRef.current && !headerRef.current.contains(e.target as Node)) {
        setOpenMenu(null)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpenMenu(null)
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [])

  const effectiveHeaderTicker = isBlindMasked
    ? (replay?.blindDrill?.aliasCode ?? 'MÃ ẨN')
    : activePane.ticker
  const shortSymbol = effectiveHeaderTicker.includes(':')
    ? effectiveHeaderTicker.split(':')[1]
    : effectiveHeaderTicker
  const exchangeLabel =
    !isBlindMasked && effectiveHeaderTicker.includes(':')
      ? effectiveHeaderTicker.split(':')[0]
      : ''
  const isVn = ['HOSE', 'HNX', 'UPCOM'].includes(exchangeLabel)

  return (
    <header
      ref={headerRef}
      className="relative z-40 flex items-center justify-between px-[6px] shrink-0 overflow-visible"
      style={{
        height: 38,
        backgroundColor: 'var(--tv-bg-panel)',
        borderBottom: '1px solid var(--tv-border)',
      }}
    >
      {/* Left Cluster: Dual-Mode Switch + Symbol Search + Timeframes + Style + Indicators + Replay + Undo/Redo + Axis Menu */}
      <div className="flex items-center gap-[2px] shrink-0 pr-[2px] min-w-0">
        {/* Sumi v4.4.0 3-Workspace Segmented Switch (`🧭 Hôm Nay` · `📈 Phân Tích & Lọc Mã` · `🧪 Luyện Tập & Lab`) */}
        <div
          role="tablist"
          aria-label="3 Không gian làm việc Sumi v4.4"
          className="inline-flex items-center rounded p-[2px] mr-[3px] shrink-0"
          style={{
            backgroundColor: 'var(--tv-bg-chart)',
            border: '1px solid var(--tv-border)',
          }}
        >
          <button
            type="button"
            role="tab"
            aria-selected={uiMode === 'companion'}
            onClick={() => setUiMode('companion')}
            data-testid="mode-switch-companion"
            className={`min-h-[26px] px-[6px] min-[2200px]:px-2 py-0.5 rounded text-[11px] font-bold border-0 cursor-pointer whitespace-nowrap ${
              uiMode === 'companion' ? 'bg-[#047857] hover:bg-[#065F46] text-white' : ''
            }`}
            style={
              uiMode === 'companion'
                ? undefined
                : { backgroundColor: 'transparent', color: 'var(--tv-text-secondary)' }
            }
            title="Không gian 1 — Hôm Nay (15 phút/ngày: Kế hoạch & Hộp số Slot + Danh mục + Kỷ luật + Sumi AI + Biểu đồ sạch)"
          >
            🧭 Hôm Nay
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={uiMode === 'pro'}
            onClick={() => setUiMode('pro')}
            data-testid="mode-switch-pro"
            className="min-h-[26px] px-[6px] min-[2200px]:px-2 py-0.5 rounded text-[11px] font-bold border-0 cursor-pointer whitespace-nowrap"
            style={{
              backgroundColor: uiMode === 'pro' ? '#2962FF' : 'transparent',
              color: uiMode === 'pro' ? '#FFFFFF' : 'var(--tv-text-secondary)',
            }}
            title="Không gian 2 — 📈 Phân Tích & Lọc Mã (Đa biểu đồ Supercharts, 41 chỉ báo, 43 công cụ vẽ, Bộ lọc QMV & Bản đồ RRG)"
          >
            📈 Phân Tích<span className="hidden min-[2200px]:inline"> &amp; Lọc Mã</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={uiMode === 'lab'}
            onClick={() => setUiMode('lab')}
            data-testid="mode-switch-lab"
            className="min-h-[26px] px-[6px] min-[2200px]:px-2 py-0.5 rounded text-[11px] font-bold border-0 cursor-pointer whitespace-nowrap"
            style={{
              backgroundColor: uiMode === 'lab' ? '#7E22CE' : 'transparent',
              color: uiMode === 'lab' ? '#FFFFFF' : 'var(--tv-text-secondary)',
            }}
            title="Không gian 3 — 🧪 Luyện Tập & Lab (Phòng Tập Mù Dojo T+2, So Găng Người vs Máy, Kiểm Định WFO/MC, Khảo Nghiệm 16 Năm, Sổ Tiền Kiểm & AI Skill Lab)"
          >
            🧪 Luyện Tập<span className="hidden min-[2200px]:inline"> &amp; Lab</span>
          </button>
        </div>

        {/* Symbol Search Trigger */}
        <button
          type="button"
          className="tv-btn font-semibold px-[6px]"
          onClick={() => openSymbolSearch('')}
          title="Tìm kiếm mã chứng khoán / Crypto / Phái sinh (gõ chữ cái bất kỳ)"
        >
          <Search className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-accent-text)' }} />
          <span className="text-[12.5px] tracking-tight">{shortSymbol}</span>
          {exchangeLabel && (
            <span
              className="hidden min-[1560px]:inline text-[10px] px-1 py-0.2 rounded font-medium"
              style={{
                backgroundColor: 'var(--tv-hover)',
                color: 'var(--tv-text-secondary)',
              }}
            >
              {exchangeLabel}
            </span>
          )}
        </button>

        {/* Compare (+) & Synthetic Formula Quick Popover (Wave 4 — grouped into `[⋯]` below 1440px unless active) */}
        <div className="relative">
          <button
            type="button"
            className={`tv-btn px-1.5 ${activeCompares.length > 0 || openMenu === 'compare' ? 'inline-flex' : 'hidden min-[1440px]:inline-flex'}`}
            data-active={activeCompares.length > 0 || openMenu === 'compare'}
            onClick={() => setOpenMenu(openMenu === 'compare' ? null : 'compare')}
            title="So sánh đa mã (% quy chiếu) & Biểu đồ Công thức Tổng hợp (Ratio/Spread)"
            aria-label="So sánh mã hoặc mở biểu đồ công thức"
          >
            <PlusCircle className="w-3.5 h-3.5" />
            {activeCompares.length > 0 && (
              <span
                className="px-1 rounded-full text-[10px] font-bold"
                style={{ backgroundColor: 'var(--tv-accent-soft)', color: 'var(--tv-accent-text)' }}
              >
                {activeCompares.length}
              </span>
            )}
          </button>
          {openMenu === 'compare' && (
            <div
              className="absolute left-0 top-[34px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2.5 text-[11.5px]"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                  So sánh mã (% quy chiếu nhân quả)
                </span>
                {activeCompares.length > 0 && (
                  <button
                    type="button"
                    onClick={() => clearCompareTickers(activePane.slotId)}
                    className="min-h-[26px] px-1.5 text-[11px] border-0 bg-transparent cursor-pointer"
                    style={{ color: 'var(--tv-down-text)' }}
                  >
                    Xóa hết
                  </button>
                )}
              </div>
              <form
                className="flex gap-1"
                onSubmit={(e) => {
                  e.preventDefault()
                  if (!compareInput.trim()) return
                  addCompareTicker(compareInput, activePane.slotId)
                  setCompareInput('')
                }}
              >
                <input
                  type="text"
                  aria-label="Nhập mã so sánh tương quan"
                  value={compareInput}
                  onChange={(e) => setCompareInput(e.target.value)}
                  placeholder="Nhập mã (VD: VNINDEX, SSI, HPG)..."
                  className="flex-1 min-h-[28px] px-2 py-1 rounded text-[11.5px]"
                  style={{
                    backgroundColor: 'var(--tv-bg-input)',
                    border: '1px solid var(--tv-border)',
                    color: 'var(--tv-text-primary)',
                  }}
                />
                <button
                  type="submit"
                  className="min-h-[28px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
                >
                  Thêm
                </button>
              </form>

              <div className="flex flex-wrap gap-1">
                {['HOSE:VNINDEX', 'HOSE:VN30', 'HOSE:FPT', 'HOSE:SSI', 'HOSE:HPG', 'HOSE:VCB'].map((tk) => {
                  const active = activeCompares.includes(tk)
                  return (
                    <button
                      key={tk}
                      type="button"
                      onClick={() =>
                        active
                          ? removeCompareTicker(tk, activePane.slotId)
                          : addCompareTicker(tk, activePane.slotId)
                      }
                      className="min-h-[26px] px-1.5 py-0.5 rounded text-[11px] border cursor-pointer"
                      style={{
                        backgroundColor: active ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                        borderColor: active ? 'var(--tv-accent)' : 'var(--tv-border)',
                        color: active ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                      }}
                    >
                      {active ? '✓ ' : '+ '}
                      {tk.split(':')[1]}
                    </button>
                  )
                })}
              </div>

              {activeCompares.length > 0 && (
                <div className="space-y-1 pt-1 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                  {activeCompares.map((tk, idx) => (
                    <div
                      key={tk}
                      className="flex items-center justify-between px-2 py-1 rounded"
                      style={{ backgroundColor: 'var(--tv-bg-panel)' }}
                    >
                      <span className="flex items-center gap-1.5 font-semibold text-[11px]">
                        {/* unslop-anything-ignore status-dot */}
                        <span
                          className="w-2.5 h-2.5 rounded-full shrink-0"
                          style={{ backgroundColor: COMPARE_COLORS[idx % COMPARE_COLORS.length] }}
                        />
                        <span>{tk}</span>
                      </span>
                      <button
                        type="button"
                        onClick={() => removeCompareTicker(tk, activePane.slotId)}
                        className="min-w-[26px] min-h-[26px] inline-flex items-center justify-center border-0 bg-transparent p-0.5 cursor-pointer text-[var(--tv-text-secondary)] hover:text-[var(--tv-down-text)]"
                        aria-label={`Gỡ so sánh ${tk}`}
                      >
                        <X className="w-3 h-3" />
                      </button>
                    </div>
                  ))}
                </div>
              )}

              <div className="pt-2 border-t space-y-1" style={{ borderColor: 'var(--tv-border)' }}>
                <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                  Biểu đồ Công thức Tổng hợp (Ratio / Spread)
                </div>
                {[
                  { label: `${shortSymbol} / VNINDEX (Sức mạnh tương đối)`, expr: `${activePane.ticker} / HOSE:VNINDEX` },
                  { label: 'VN30F1! - VN30 (Basis Phái sinh)', expr: 'HNX:VN30F1! - HOSE:VN30' },
                  { label: 'SSI / VNINDEX (RS Chứng khoán)', expr: 'HOSE:SSI / HOSE:VNINDEX' },
                ].map((item) => (
                  <button
                    key={item.expr}
                    type="button"
                    onClick={() => {
                      setActiveTicker(item.expr, activePane.slotId)
                      setOpenMenu(null)
                    }}
                    className="w-full min-h-[26px] text-left px-2 py-1 rounded text-[11px] border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)] truncate"
                  >
                    <span className="font-semibold" style={{ color: 'var(--tv-accent-text)' }}>𝑓 </span>
                    {item.label}
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>

        <div className="tv-divider-v" />

        {/* Quick Timeframe Pills (`15m · 1H · 1D · 1W` + active badge + full dropdown) */}
        <div className="flex items-center gap-[2px] shrink-0">
          {QUICK_INTERVALS.map((iv) => (
            <button
              key={iv}
              type="button"
              className="tv-btn px-[5px] text-[11.5px]"
              data-active={activePane.interval === iv}
              onClick={() => setActiveInterval(iv)}
            >
              {iv === '1h' ? '1H' : iv === '4h' ? '4H' : iv}
            </button>
          ))}
          {!QUICK_INTERVALS.includes(activePane.interval) && (
            <button
              type="button"
              className="tv-btn px-1.5 text-[11.5px]"
              data-active={true}
              onClick={() => setOpenMenu(openMenu === 'interval' ? null : 'interval')}
              title="Khung thời gian đang chọn"
            >
              {activePane.interval === '4h' ? '4H' : activePane.interval}
            </button>
          )}
          <div className="relative">
            <button
              type="button"
              className="tv-btn px-1"
              onClick={() => setOpenMenu(openMenu === 'interval' ? null : 'interval')}
              title="Tất cả khung thời gian (phím tắt: gõ số hoặc phím , trên biểu đồ)"
              aria-label="Tất cả khung thời gian"
            >
              <ChevronDown className="w-3.5 h-3.5" style={{ color: 'var(--tv-text-secondary)' }} />
            </button>
            {openMenu === 'interval' && (
              <div
                className="absolute left-0 top-[34px] w-[176px] rounded-md p-1.5 shadow-2xl z-50"
                style={{
                  backgroundColor: 'var(--tv-bg-elevated)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                {ALL_INTERVALS.map((iv) => (
                  <button
                    key={iv.key}
                    type="button"
                    className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left text-[12px] hover:bg-[var(--tv-hover)] cursor-pointer border-0 bg-transparent text-[var(--tv-text-primary)]"
                    style={activePane.interval === iv.key ? { color: 'var(--tv-accent-text)', fontWeight: 600 } : undefined}
                    onClick={() => {
                      setActiveInterval(iv.key)
                      setOpenMenu(null)
                    }}
                  >
                    <span>{iv.label}</span>
                    <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      {iv.group}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>

        <div className="tv-divider-v" />

        {/* Chart Style Picker */}
        <div className="relative">
          <button
            type="button"
            className="tv-btn px-1.5"
            onClick={() => setOpenMenu(openMenu === 'style' ? null : 'style')}
            title="Kiểu biểu đồ (Nến Nhật / Rỗng / Heikin-Ashi / Đường / Vùng)"
          >
            <CandlestickChart className="w-4 h-4" />
            <ChevronDown className="w-3 h-3" style={{ color: 'var(--tv-text-secondary)' }} />
          </button>
          {openMenu === 'style' && (
            <div
              className="absolute left-0 top-[34px] w-[220px] rounded-md p-1.5 shadow-2xl z-50"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              {CHART_STYLE_OPTIONS.map((opt) => (
                <button
                  key={opt.key}
                  type="button"
                  className="w-full min-h-[28px] flex items-center justify-between px-2.5 py-1 rounded text-left text-[12px] hover:bg-[var(--tv-hover)] cursor-pointer border-0 bg-transparent text-[var(--tv-text-primary)]"
                  style={activePane.chartStyle === opt.key ? { color: 'var(--tv-accent-text)', fontWeight: 600 } : undefined}
                  onClick={() => {
                    setActiveChartStyle(opt.key)
                    setOpenMenu(null)
                  }}
                >
                  <span>{opt.label}</span>
                  {activePane.chartStyle === opt.key && <span>●</span>}
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="tv-divider-v" />

        {/* Indicators Modal Trigger */}
        <button
          type="button"
          aria-label="Chỉ báo kỹ thuật"
          className="tv-btn px-[6px]"
          onClick={() => setIndicatorsModalOpen(true)}
          title={`Chỉ báo kỹ thuật (${INDICATOR_CATALOG.length} chỉ báo QMV, Price Action Medio/Nukida & BCTC PIT 59 cột)`}
        >
          <Activity className="w-4 h-4" />
          <span className="hidden min-[2200px]:inline">Chỉ báo</span>
          {activePane.indicators.length > 0 && (
            <span
              className="px-1.5 py-0 rounded-full text-[11px] font-semibold"
              style={{ backgroundColor: 'var(--tv-accent-soft)', color: 'var(--tv-accent-text)' }}
            >
              {activePane.indicators.length}
            </span>
          )}
        </button>

        {/* 1-Tap Sumi v4 Best-Practice Indicator Templates Dropdown (`[Mẫu v4 ▾]`) */}
        <div className="relative">
          <button
            type="button"
            data-testid="topheader-indicator-templates-btn"
            className="tv-btn px-1.5 text-[11px] font-semibold"
            data-active={openMenu === 'templates'}
            aria-expanded={openMenu === 'templates'}
            onClick={() => setOpenMenu(openMenu === 'templates' ? null : 'templates')}
            title="Mẫu chỉ báo chuẩn Sumi v4 (áp dụng nhanh 1 chạm)"
            aria-label="Mẫu chỉ báo chuẩn Sumi v4"
          >
            <Layers className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-up-text)' }} />
            <span className="whitespace-nowrap">Mẫu v4</span>
            <ChevronDown className="w-3 h-3 shrink-0" style={{ color: 'var(--tv-text-secondary)' }} />
          </button>
          {openMenu === 'templates' && (
            <div
              data-testid="topheader-indicator-templates-popover"
              className="absolute left-0 top-[34px] w-[320px] max-h-[calc(100vh-48px)] overflow-y-auto tv-scroll rounded-md p-2.5 shadow-2xl z-50 space-y-2"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                05 Mẫu Thực Chiến Chuẩn Sumi v4 (1 Chạm)
              </div>
              <div className="space-y-1 pb-1.5 border-b" style={{ borderColor: 'var(--tv-border)' }}>
                {BUILTIN_SUMI_V4_INDICATOR_TEMPLATES.map((preset) => (
                  <button
                    key={preset.id}
                    type="button"
                    data-testid={`indicator-preset-${preset.id}`}
                    onClick={() => {
                      applyIndicatorTemplate({ ...preset, updatedAtMs: Date.now() })
                      setOpenMenu(null)
                    }}
                    className="w-full text-left px-2 py-1.5 rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer"
                  >
                    <div className="text-[11.5px] font-semibold" style={{ color: 'var(--tv-cyan-text)' }}>{preset.name}</div>
                    <div className="text-[11px] leading-snug" style={{ color: 'var(--tv-text-secondary)' }}>
                      {preset.description}
                    </div>
                  </button>
                ))}
              </div>
              <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                Mẫu cá nhân đã lưu ({indicatorTemplates.length})
              </div>
              <div className="flex gap-1">
                <input
                  type="text"
                  aria-label="Tên mẫu bộ chỉ báo muốn lưu"
                  value={tplNameInput}
                  onChange={(e) => setTplNameInput(e.target.value)}
                  placeholder="Lưu bộ hiện tại (VD: Swing FPT)..."
                  className="flex-1 px-2 py-1 rounded text-[11.5px]"
                  style={{
                    backgroundColor: 'var(--tv-bg-input)',
                    border: '1px solid var(--tv-border)',
                    color: 'var(--tv-text-primary)',
                  }}
                />
                <button
                  type="button"
                  className="min-h-[26px] px-2 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
                  onClick={() => {
                    if (!tplNameInput.trim()) return
                    void saveCurrentIndicatorTemplate(tplNameInput.trim())
                    setTplNameInput('')
                  }}
                >
                  Lưu
                </button>
              </div>
              {indicatorTemplates.length > 0 && (
                <div className="max-h-44 overflow-y-auto tv-scroll space-y-1">
                  {indicatorTemplates.map((tpl) => (
                    <div
                      key={tpl.id}
                      className="flex items-center justify-between gap-1 px-2 py-1.5 rounded hover:bg-[var(--tv-hover)]"
                    >
                      <button
                        type="button"
                        className="flex-1 min-w-0 min-h-[24px] text-left border-0 bg-transparent p-0 cursor-pointer"
                        onClick={() => {
                          applyIndicatorTemplate(tpl)
                          setOpenMenu(null)
                        }}
                      >
                        <div className="text-[11.5px] font-semibold truncate text-[var(--tv-text-primary)]">
                          {tpl.name}
                        </div>
                        <div className="text-[11px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                          {tpl.indicators
                            .map((i) => findIndicatorMeta(i.name)?.titleVi.split(' (')[0] ?? i.name)
                            .join(' + ')}
                        </div>
                      </button>
                      <button
                        type="button"
                        aria-label={`Xóa mẫu ${tpl.name}`}
                        className="min-w-[24px] min-h-[24px] inline-flex items-center justify-center rounded border-0 bg-transparent p-1 cursor-pointer text-[var(--tv-text-secondary)] hover:text-[var(--tv-down-text)]"
                        onClick={() => void deleteIndicatorTemplate(tpl.id)}
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Causal Bar Replay Button — opens Interactive Scissor Curtain immediately like TradingView */}
        <button
          type="button"
          aria-label="Phát lại nến nhân quả"
          className="tv-btn px-[6px]"
          data-active={Boolean(replay?.active) || replaySelectingCut}
          onClick={() => {
            if (replay?.active) {
              void stopReplay()
            } else {
              setReplaySelectingCut(!replaySelectingCut)
            }
          }}
          title="Phát lại nến nhân quả (Bar Replay — kéo rèm cắt chọn điểm bất kỳ trên biểu đồ)"
        >
          <History className="w-4 h-4" />
          <span className="hidden min-[2200px]:inline">Phát lại</span>
        </button>

        {/* `[↶]` Undo & `[↷]` Redo Drawing / Indicator Toolbar Buttons (`28×28px`, `[P0-06]`) */}
        <button
          type="button"
          data-testid="topheader-undo-btn"
          aria-label="Hoàn tác nét vẽ hoặc chỉ báo"
          className="tv-icon-btn min-w-[28px] min-h-[28px] !w-[28px] !h-[28px] shrink-0"
          onClick={handleToolbarUndo}
          title={`Hoàn tác nét vẽ / chỉ báo (${formatShortcut('Z', { mod: true })})`}
        >
          <Undo2 className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          data-testid="topheader-redo-btn"
          aria-label="Làm lại nét vẽ hoặc chỉ báo"
          className="tv-icon-btn min-w-[28px] min-h-[28px] !w-[28px] !h-[28px] shrink-0"
          onClick={handleToolbarRedo}
          title={`Làm lại nét vẽ / chỉ báo (${formatShortcut('Z', { mod: true, shift: true })})`}
        >
          <Redo2 className="w-3.5 h-3.5" />
        </button>

        <div className="tv-divider-v hidden min-[1560px]:block" />

        {/* Compact Axis, VN Bands, Session Breaks & Timezone Menu (`BUG-V32-006`) */}
        <div className="relative shrink-0">
          <button
            type="button"
            className={`tv-btn px-[6px] text-[11px] ${openMenu === 'axis' || activePane.priceScale !== 'normal' ? 'inline-flex' : 'hidden min-[1560px]:inline-flex'}`}
            data-active={openMenu === 'axis' || activePane.priceScale !== 'normal'}
            onClick={() => setOpenMenu(openMenu === 'axis' ? null : 'axis')}
            title="Cài đặt Thang giá (TĐ / % / Log), Biên độ Trần/TC/Sàn, Vạch Phiên & Múi giờ"
            aria-label="Cài đặt Trục giá và Phiên giao dịch"
          >
            <SlidersHorizontal className="w-3.5 h-3.5" />
            <span className="hidden min-[2200px]:inline">Trục &amp; Phiên</span>
            <ChevronDown className="w-3 h-3" style={{ color: 'var(--tv-text-secondary)' }} />
          </button>
          {openMenu === 'axis' && (
            <div
              className="absolute left-0 top-[34px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2.5 text-[11.5px]"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="space-y-1">
                <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                  Thang trục giá Y
                </div>
                <div className="grid grid-cols-3 gap-1">
                  {SCALE_OPTIONS.map((sc) => (
                    <button
                      key={sc.key}
                      type="button"
                      onClick={() => setActivePriceScale(sc.key)}
                      className="min-h-[28px] py-1 px-1.5 rounded text-[11px] font-semibold border cursor-pointer"
                      style={{
                        backgroundColor: activePane.priceScale === sc.key ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                        borderColor: activePane.priceScale === sc.key ? 'var(--tv-accent)' : 'var(--tv-border)',
                        color: activePane.priceScale === sc.key ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                      }}
                      title={sc.label}
                    >
                      {sc.short}
                    </button>
                  ))}
                </div>
              </div>

              {isVn && (
                <div className="space-y-1.5 pt-1.5 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                  <div className="text-[10.5px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                    Vi cấu trúc Sàn Việt Nam
                  </div>
                  <label className="flex items-center justify-between cursor-pointer py-0.5">
                    <span>
                      Biên độ{' '}
                      <strong style={{ color: 'var(--tv-vn-ceil)' }}>Trần</strong> /{' '}
                      <strong style={{ color: 'var(--tv-vn-ref)' }}>TC</strong> /{' '}
                      <strong style={{ color: 'var(--tv-vn-floor)' }}>Sàn</strong>
                    </span>
                    <input
                      type="checkbox"
                      checked={resolveEffectiveShowVnBands(
                        activePane.interval,
                        activePane.ticker,
                        activePane.vnBandsMode,
                        activePane.showVnBands,
                      )}
                      onChange={toggleActiveVnBands}
                    />
                  </label>
                  <label className="flex items-center justify-between cursor-pointer py-0.5">
                    <span>Vạch tách Phiên (09:00 / 13:00 / ATC)</span>
                    <input
                      type="checkbox"
                      checked={showVnSessionBreaks}
                      onChange={toggleVnSessionBreaks}
                    />
                  </label>
                </div>
              )}

              <div className="space-y-1.5 pt-1.5 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                <label className="flex items-center justify-between cursor-pointer py-0.5">
                  <span className="inline-flex items-center gap-1">
                    <Clock className="w-3 h-3" />
                    <span>Đếm ngược đóng nến</span>
                  </span>
                  <input
                    type="checkbox"
                    checked={activePane.showCountdown}
                    onChange={toggleActiveCountdown}
                  />
                </label>

                <div className="flex items-center justify-between gap-1 pt-0.5">
                  <span className="inline-flex items-center gap-1 text-[11px] whitespace-nowrap shrink-0" style={{ color: 'var(--tv-text-secondary)' }}>
                    <Globe className="w-3 h-3 shrink-0" />
                    <span>Múi giờ:</span>
                  </span>
                  <select
                    aria-label="Chuyển đổi múi giờ biểu đồ"
                    value={timezoneMode}
                    onChange={(e) => {
                      const next = e.target.value as TimezoneMode
                      setTimezoneMode(next)
                      pushToast(
                        'info',
                        next === 'Asia/Ho_Chi_Minh'
                          ? 'Múi giờ biểu đồ: UTC+7 (Giờ Việt Nam)'
                          : next === 'Etc/UTC'
                            ? 'Múi giờ biểu đồ: UTC (Quốc tế)'
                            : 'Múi giờ biểu đồ: Tự động theo sàn',
                      )
                    }}
                    className="px-1.5 py-0.5 rounded text-[11px]"
                    style={{
                      backgroundColor: 'var(--tv-bg-input)',
                      color: 'var(--tv-text-primary)',
                      border: '1px solid var(--tv-border)',
                    }}
                  >
                    <option value="auto">Tự động (Auto TZ)</option>
                    <option value="Asia/Ho_Chi_Minh">UTC+7 (Việt Nam)</option>
                    <option value="Etc/UTC">UTC (Quốc tế)</option>
                  </select>
                </div>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Right Cluster: Direct Trade Planner + Ask Yumeko AI + Layout + Data & Backup + More `[⋯]` + Sumi AI */}
      <div className="flex items-center gap-[2px] shrink-0 pl-[2px]">
        {/* Direct 1-Click Trade Planner & Deja-Vu Gate (`🎯 Lập Lệnh`) */}
        <button
          type="button"
          data-testid="topheader-open-trade-planner-btn"
          className="tv-btn px-[6px] text-[11.5px] font-bold"
          style={{
            backgroundColor: 'rgba(41, 98, 255, 0.16)',
            color: 'var(--tv-accent-text)',
            border: '1px solid rgba(41, 98, 255, 0.45)',
          }}
          onClick={() => openTradePlanner({ ticker: activePane.ticker })}
          title={`Lập kế hoạch đi vốn 1 Slot (12.5% NAV · Lô 100 · R:R) & Kiểm tra Gác cổng Deja-Vu cho ${effectiveHeaderTicker}`}
        >
          <Target className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-accent-text)' }} />
          <span className="whitespace-nowrap">Lập Lệnh</span>
        </button>

        {/* 1-Click Companion Bridge: Ask Yumeko AI (grouped into `[⋯]` below 1560px) */}
        <button
          type="button"
          disabled={askingYumeko || isBlindMasked}
          className="tv-btn hidden min-[1560px]:inline-flex px-[6px] text-[11.5px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed"
          style={{
            backgroundColor: 'rgba(8, 153, 129, 0.14)',
            color: 'var(--tv-up-text)',
            border: '1px solid rgba(8, 153, 129, 0.35)',
          }}
          onClick={() => {
            if (askingYumeko || isBlindMasked) return
            setAskingYumeko(true)
            void api
              .yumekoAskAi(activePane.ticker, activePane.interval, yumekoAsOf)
              .then((res) => {
                if (res.verdictReceipt) {
                  useWorkspaceStore.setState({ lastExportedReceipt: res.verdictReceipt })
                  void useWorkspaceStore.getState().refreshExportedVerdicts()
                }
                pushToast('success', res.launch.message)
              })
              .catch((err) => pushToast('error', `Không thể mở Yumeko AI: ${String(err)}`))
              .finally(() => setAskingYumeko(false))
          }}
          title={
            isBlindMasked
              ? 'Chế độ Luyện Mù đang ẩn danh tính mã — hãy bấm Lật Mở Đề trước khi hỏi Yumeko AI'
              : 'Xuất bằng chứng KT01 và mở thẳng khung Chat AI trên Yumeko.app'
          }
        >
          <ExternalLink className="w-3.5 h-3.5 shrink-0" />
          <span className="hidden min-[2200px]:inline">
            {isBlindMasked ? 'Đã khóa (Luyện Mù)' : askingYumeko ? 'Đang gửi...' : 'Hỏi Yumeko AI'}
          </span>
        </button>

        <div className="tv-divider-v" />

        {/* Companion Zen Chart Toggle (Trang 1 `🧭 Hôm Nay`) OR Multi-Chart Layout + Saved Layouts (Trang 2 `📈 Phân Tích`) */}
        {uiMode === 'companion' ? (
          <>
            <button
              type="button"
              data-testid="companion-zen-toggle-btn"
              className="tv-icon-btn"
              data-active={companionPreset === 'zen_chart'}
              aria-pressed={companionPreset === 'zen_chart'}
              aria-label={
                companionPreset === 'zen_chart'
                  ? 'Thoát chế độ Zen Chart'
                  : 'Chế độ Zen Chart toàn màn hình biểu đồ'
              }
              onClick={toggleZenChartMode}
              title={`Chế độ Zen Chart toàn màn hình biểu đồ (${formatShortcut('Z', { alt: true })} / Shift+F)`}
            >
              {companionPreset === 'zen_chart' ? (
                <Minimize2 className="w-3.5 h-3.5" />
              ) : (
                <Maximize2 className="w-3.5 h-3.5" />
              )}
            </button>
            <div className="tv-divider-v" />
          </>
        ) : uiMode === 'pro' ? (
          <>
        {/* Multi-Chart Layout Menu (1 / 2v / 2h / 4 + Sync) */}
        <div className="relative">
          <button
            type="button"
            className="tv-btn px-1.5"
            onClick={() => setOpenMenu(openMenu === 'layout' ? null : 'layout')}
            title="Bố cục đa biểu đồ & Đồng bộ"
          >
            <LayoutGrid className="w-4 h-4" />
            <ChevronDown className="w-3 h-3" style={{ color: 'var(--tv-text-secondary)' }} />
          </button>
          {openMenu === 'layout' && (
            <div
              className="absolute right-0 top-[34px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2.5"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                Khung đa biểu đồ (Đa khung thời gian)
              </div>
              <div className="grid grid-cols-5 gap-1.5">
                {(
                  [
                    { key: '1', label: '1 ô', Icon: Square },
                    { key: '2v', label: '2 dọc', Icon: Columns2 },
                    { key: '2h', label: '2 ngang', Icon: Rows2 },
                    { key: '3', label: '3 ô', Icon: LayoutPanelLeft },
                    { key: '4', label: '4 ô', Icon: Grid2x2 },
                  ] as Array<{ key: GridLayoutKind; label: string; Icon: React.ComponentType<{ className?: string }> }>
                ).map(({ key, label, Icon }) => (
                  <button
                    key={key}
                    type="button"
                    className="flex flex-col items-center gap-1 py-1.5 px-1 rounded border cursor-pointer text-[11px] whitespace-nowrap"
                    style={{
                      backgroundColor: gridLayout === key ? 'var(--tv-accent-soft)' : 'transparent',
                      borderColor: gridLayout === key ? 'var(--tv-accent)' : 'var(--tv-border)',
                      color: gridLayout === key ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                    }}
                    onClick={() => {
                      setGridLayout(key)
                      setOpenMenu(null)
                    }}
                  >
                    <Icon className="w-4 h-4 shrink-0" />
                    <span className="whitespace-nowrap">{label}</span>
                  </button>
                ))}
              </div>
              <div className="border-t pt-2 space-y-1.5" style={{ borderColor: 'var(--tv-border)' }}>
                <div className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                  Đồng bộ giữa các ô
                </div>
                {(
                  [
                    { key: 'symbol', label: 'Đồng bộ Mã (Symbol)' },
                    { key: 'interval', label: 'Đồng bộ Khung giờ' },
                    { key: 'crosshair', label: 'Đồng bộ Con trỏ chữ thập' },
                    { key: 'dateRange', label: 'Đồng bộ Vùng thời gian (Time)' },
                    { key: 'drawings', label: 'Đồng bộ Hình vẽ cùng mã' },
                  ] as const
                ).map((item) => (
                  <label key={item.key} className="flex items-center justify-between text-[12px] cursor-pointer py-0.5">
                    <span>{item.label}</span>
                    <input
                      type="checkbox"
                      checked={sync[item.key]}
                      onChange={(e) => setSyncOption(item.key, e.target.checked)}
                    />
                  </label>
                ))}
              </div>
              <div className="border-t pt-2" style={{ borderColor: 'var(--tv-border)' }}>
                <button
                  type="button"
                  className="w-full tv-btn justify-center text-[11.5px] py-1"
                  onClick={() => {
                    const nextIv = activePane.interval === '1h' ? '4h' : activePane.interval === '4h' ? '1h' : '4h'
                    void api
                      .openDetachedWindow(activePane.ticker, nextIv)
                      .then((label) => {
                        if (label) {
                          pushToast('success', `Đã mở cửa sổ rời ${activePane.ticker} (${nextIv}) — đồng bộ Replay & Hình vẽ`)
                        } else {
                          pushToast('info', 'Tính năng mở cửa sổ rời khả dụng trên ứng dụng Desktop Tauri')
                        }
                      })
                      .catch((err) => pushToast('error', String(err)))
                    setOpenMenu(null)
                  }}
                >
                  <ExternalLink className="w-3.5 h-3.5" aria-hidden="true" />
                  <span>Mở cửa sổ biểu đồ rời (Đa màn hình)</span>
                </button>
              </div>
            </div>
          )}
        </div>

        {/* Saved Layouts (SQLite — grouped into `[⋯]` below 1440px unless open) */}
        <div className="relative">
          <button
            type="button"
            className={`tv-btn px-[6px] ${openMenu === 'saved' ? 'inline-flex' : 'hidden min-[1440px]:inline-flex'}`}
            onClick={() => setOpenMenu(openMenu === 'saved' ? null : 'saved')}
            title="Lưu & Khôi phục Bố cục (SQLite)"
          >
            <Save className="w-3.5 h-3.5" />
            <span className="hidden min-[2200px]:inline">Lưu</span>
          </button>
          {openMenu === 'saved' && (
            <div
              className="absolute right-0 top-[34px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 space-y-2"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="text-[11px] font-semibold" style={{ color: 'var(--tv-text-secondary)' }}>
                LƯU BỐ CỤC KHÔNG GIAN LÀM VIỆC
              </div>
              <div className="flex gap-1.5">
                <input
                  type="text"
                  aria-label="Tên bố cục không gian làm việc mới"
                  value={layoutNameInput}
                  onChange={(e) => setLayoutNameInput(e.target.value)}
                  placeholder="Tên bố cục mới..."
                  className="flex-1 px-2 py-1 rounded text-[12px]"
                  style={{
                    backgroundColor: 'var(--tv-bg-input)',
                    border: '1px solid var(--tv-border)',
                    color: 'var(--tv-text-primary)',
                  }}
                />
                <button
                  type="button"
                  className="min-h-[26px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
                  onClick={() => {
                    if (!layoutNameInput.trim()) return
                    void saveCurrentLayout(layoutNameInput)
                    setLayoutNameInput('')
                  }}
                >
                  Lưu
                </button>
              </div>
              <div className="max-h-44 overflow-y-auto tv-scroll space-y-1">
                {layouts.length === 0 ? (
                  <div className="text-[11px] py-2 text-center" style={{ color: 'var(--tv-text-secondary)' }}>
                    Chưa có bố cục nào được lưu
                  </div>
                ) : (
                  layouts.map((l) => (
                    <div
                      key={l.id}
                      className="flex items-center justify-between px-2 py-1 rounded hover:bg-[var(--tv-hover)]"
                    >
                      <button
                        type="button"
                        className="flex-1 min-h-[24px] text-left bg-transparent border-0 text-[var(--tv-text-primary)] cursor-pointer text-[12px] truncate"
                        onClick={() => {
                          applySavedLayout(l)
                          setOpenMenu(null)
                        }}
                      >
                        {l.name}
                      </button>
                      <button
                        type="button"
                        className="min-w-[24px] min-h-[24px] inline-flex items-center justify-center rounded p-1 bg-transparent border-0 cursor-pointer text-[var(--tv-text-secondary)] hover:text-[var(--tv-down-text)]"
                        onClick={() => void deleteSavedLayout(l.id)}
                        title="Xóa bố cục"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))
                )}
              </div>
            </div>
          )}
        </div>

        <div className="tv-divider-v hidden min-[1560px]:block" />
          </>
        ) : null}

        {/* Export PNG (grouped into `[⋯]` below 1560px) */}
        <button
          type="button"
          className="tv-icon-btn hidden min-[1560px]:inline-flex"
          onClick={triggerExportPng}
          title="Chụp ảnh biểu đồ PNG"
        >
          <Camera className="w-4 h-4" />
        </button>

        {/* Unified Data Freshness, 4-Source Store Inspector & Dual-DB Local Backup Center */}
        <div className="relative flex items-center gap-0.5">
          {(() => {
            const isAnySyncRunning = miniSyncingPriority || syncingEod || syncingAllOneClick
            const rawVniDate = !isBlindMasked
              ? (dataStatus?.vnindexLatestDate ??
                dataStatus?.freshness?.newestCachedDate ??
                null)
              : null
            const shortDdMm =
              rawVniDate && rawVniDate.length >= 10
                ? `${rawVniDate.slice(8, 10)}/${rawVniDate.slice(5, 7)}`
                : null
            const desyncCount = !isBlindMasked
              ? (dataStatus?.desyncedHoldingSymbols?.length ?? 0)
              : 0
            const cloudBadge = resolveCloudSyncIndicatorMeta({
              offlineMode: Boolean(dataStatus?.offlineMode),
              cloudSyncActivity,
              readyForCloudPush: Boolean(syncStatus?.doraemiTransport?.readyForCloudPush),
            })
            return (
              <button
                type="button"
                data-testid="open-data-backup-center-btn"
                className="tv-btn px-1.5 text-[11px] font-semibold gap-1"
                data-active={openMenu === 'data'}
                aria-expanded={openMenu === 'data'}
                aria-label="Trung tâm Dữ liệu 4 nguồn & Sao lưu toàn bộ"
                onClick={() => {
                  const next = openMenu === 'data' ? null : 'data'
                  setOpenMenu(next)
                  if (next === 'data') {
                    void api
                      .getDataStatus()
                      .then((st) => useWorkspaceStore.setState({ dataStatus: st }))
                      .catch(() => {})
                    void refreshSyncStatus()
                    void refreshBackupSnapshots()
                  }
                }}
                title={
                  isAnySyncRunning
                    ? 'Đang đồng bộ dữ liệu thị trường...'
                    : desyncCount > 0
                      ? `Cảnh báo: ${desyncCount} mã trong Danh mục chưa đồng bộ đủ Splits + Raw — bấm mở Trung tâm Dữ liệu`
                      : `Trung tâm Dữ liệu 4 nguồn (OHLCV · BCTC 59 cột · Danh mục MBS · QMV Yumeko) & Sao lưu trên máy · ${cloudBadge.titleVi}`
                }
              >
                <span className="relative inline-flex items-center justify-center w-3.5 h-3.5 shrink-0">
                  {isAnySyncRunning ? (
                    <RefreshCw aria-hidden="true" className="w-3.5 h-3.5 animate-spin" style={{ color: 'var(--tv-up-text)' }} />
                  ) : (
                    <Database
                      aria-hidden="true"
                      className="w-3.5 h-3.5"
                      style={{ color: desyncCount > 0 ? 'var(--tv-warn-text)' : undefined }}
                    />
                  )}
                  <span
                    data-testid="cloud-sync-status-indicator"
                    data-cloud-status={cloudBadge.status}
                    title={cloudBadge.titleVi}
                    className="absolute -top-1 -right-1 inline-flex items-center justify-center rounded-sm px-[1px]"
                    style={{
                      backgroundColor: 'var(--tv-bg-panel)',
                      color: cloudBadge.colorVar,
                    }}
                  >
                    {cloudBadge.status === 'syncing' ? (
                      <RefreshCw aria-hidden="true" className="w-2 h-2 animate-spin" />
                    ) : cloudBadge.status === 'offline' ? (
                      <CloudOff aria-hidden="true" className="w-2 h-2" />
                    ) : (
                      <Cloud aria-hidden="true" className="w-2 h-2" />
                    )}
                  </span>
                </span>
                <span className="min-[2200px]:hidden whitespace-nowrap">
                  {shortDdMm ?? 'Data'}
                </span>
                <span className="hidden min-[2200px]:inline whitespace-nowrap">
                  Dữ Liệu{shortDdMm ? ` (${shortDdMm})` : ''}
                </span>
              </button>
            )
          })()}
          <button
            type="button"
            className={`tv-icon-btn ${dataStatus?.offlineMode ? 'inline-flex' : 'hidden min-[1560px]:inline-flex'}`}
            data-active={dataStatus?.offlineMode}
            aria-pressed={Boolean(dataStatus?.offlineMode)}
            aria-label={dataStatus?.offlineMode ? 'Bật lại chế độ Online Realtime' : 'Chuyển sang chế độ Offline SQLite'}
            onClick={() => void toggleOfflineMode()}
            title={
              dataStatus?.offlineMode
                ? `Đang ở chế độ Offline (${dataStatus.stats.total_symbols} mã / ${dataStatus.stats.total_bars.toLocaleString('vi-VN')} nến)`
                : `Online + Cache (${dataStatus?.stats.total_symbols ?? 0} mã trong SQLite)`
            }
          >
            {dataStatus?.offlineMode ? (
              <WifiOff aria-hidden="true" className="w-4 h-4" style={{ color: 'var(--tv-warn-text)' }} />
            ) : (
              <Wifi aria-hidden="true" className="w-4 h-4" style={{ color: 'var(--tv-up-text)' }} />
            )}
          </button>

          {openMenu === 'data' && (
            <div
              data-testid="data-backup-center-popover"
              className="absolute right-0 top-[34px] w-[420px] max-w-[94vw] rounded-md p-3 shadow-2xl z-50 space-y-2.5 max-h-[82vh] overflow-y-auto tv-scroll text-[11px]"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="flex items-center justify-between gap-2">
                <div role="tablist" aria-label="Phân mục Trung tâm Dữ liệu & Sao lưu" className="flex items-center gap-1">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={dataHubTab === 'market'}
                    data-testid="data-hub-tab-market"
                    onClick={() => setDataHubTab('market')}
                    className="min-h-[28px] px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer"
                    style={{
                      backgroundColor: dataHubTab === 'market' ? 'var(--tv-accent-soft)' : 'transparent',
                      borderColor: dataHubTab === 'market' ? 'var(--tv-accent)' : 'var(--tv-border)',
                      color: dataHubTab === 'market' ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                    }}
                  >
                    🗄️ Kho Dữ Liệu
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={dataHubTab === 'sync'}
                    data-testid="data-hub-tab-sync"
                    onClick={() => {
                      setDataHubTab('sync')
                      setConfirmRestoreId(null)
                      void refreshSyncStatus()
                      void refreshBackupSnapshots()
                    }}
                    className="min-h-[28px] px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer"
                    style={{
                      backgroundColor: dataHubTab === 'sync' ? 'var(--tv-accent-soft)' : 'transparent',
                      borderColor: dataHubTab === 'sync' ? 'var(--tv-accent)' : 'var(--tv-border)',
                      color: dataHubTab === 'sync' ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                    }}
                  >
                    💾 Sao Lưu &amp; Đồng Bộ Máy
                  </button>
                </div>
                <span
                  className="px-1.5 py-0.5 rounded text-[11px] font-semibold shrink-0"
                  style={{
                    backgroundColor: dataStatus?.offlineMode ? 'rgba(251, 192, 45, 0.16)' : 'var(--tv-up-soft)',
                    color: dataStatus?.offlineMode ? 'var(--tv-warn-text)' : 'var(--tv-up-text)',
                  }}
                >
                  {dataStatus?.offlineMode ? 'OFFLINE' : 'ONLINE'}
                </span>
              </div>

              {dataHubTab === 'market' ? (
                <>
                  {/* Unified 1-Click Full Refresh + Fast Priority Mini-Sync */}
                  <div className="space-y-1.5">
                    <button
                      type="button"
                      data-testid="sync-all-one-click-btn"
                      disabled={
                        syncingAllOneClick ||
                        syncingEod ||
                        Boolean(dataStatus?.offlineMode) ||
                        Boolean(replay?.active)
                      }
                      onClick={() => void syncAllDataOneClick()}
                      className="w-full min-h-[32px] flex items-center justify-center gap-1.5 py-2 px-3 rounded text-[11.5px] font-bold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer disabled:opacity-50"
                      title="1 Chạm làm mới tất cả: Kéo Kế hoạch Tuần & Danh mục từ Yumeko/Doraemi + Đồng bộ nến EOD toàn sàn (Splits + Raw) + BCTC mùa công bố + làm mới toàn bộ bảng"
                    >
                      <RefreshCw className={`w-3.5 h-3.5 ${syncingAllOneClick || syncingEod ? 'animate-spin' : ''}`} />
                      <span>
                        {syncingAllOneClick || syncingEod
                          ? 'Đang Làm Mới Toàn Bộ Dữ Liệu...'
                          : 'Làm Mới Toàn Bộ (1 Chạm)'}
                      </span>
                    </button>

                    <div className="grid grid-cols-2 gap-1.5">
                      <button
                        type="button"
                        data-testid="priority-mini-sync-btn"
                        disabled={
                          miniSyncingPriority ||
                          syncingEod ||
                          Boolean(dataStatus?.offlineMode) ||
                          Boolean(replay?.active)
                        }
                        onClick={() => void runPriorityMiniSync(false, false)}
                        className="flex items-center justify-center gap-1 py-1.5 px-2 rounded text-[11px] font-semibold border cursor-pointer disabled:opacity-50"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          borderColor: 'var(--tv-border)',
                          color: 'var(--tv-text-primary)',
                        }}
                        title="Làm mới siêu tốc (< 3 giây) cặp Splits + Raw cho VNINDEX, VN30F1M, Danh mục & Watchlist đang mở"
                      >
                        <RefreshCw className={`w-3 h-3 ${miniSyncingPriority ? 'animate-spin text-[var(--tv-up-text)]' : ''}`} />
                        <span>{miniSyncingPriority ? 'Đang kéo <3s...' : 'Nhóm ưu tiên (<3s)'}</span>
                      </button>
                      <button
                        type="button"
                        disabled={syncingEod || Boolean(dataStatus?.offlineMode) || Boolean(replay?.active)}
                        onClick={() => void syncUniverseEod('ALL_VN', 1500, eodSyncIncludePitBctc)}
                        className="flex items-center justify-center gap-1 py-1.5 px-2 rounded text-[11px] font-semibold border cursor-pointer disabled:opacity-50"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          borderColor: 'var(--tv-border)',
                          color: 'var(--tv-text-primary)',
                        }}
                        title="Chỉ đồng bộ nến chốt phiên 15:10 toàn sàn VN (không kéo lại Doraemi Cloud)"
                      >
                        <RefreshCw className={`w-3 h-3 ${syncingEod ? 'animate-spin' : ''}`} />
                        <span>Chốt phiên EOD sàn VN</span>
                      </button>
                    </div>
                  </div>

                  {eodSyncProgress && syncingEod && (
                    <div
                      className="p-2 rounded text-[11px] space-y-1"
                      style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
                    >
                      <div className="flex justify-between tabular-nums">
                        <span className="truncate">
                          {eodSyncProgress.currentTicker
                            ? `Đang đồng bộ ${eodSyncProgress.currentTicker}...`
                            : 'Đang kiểm tra các mã VN cũ...'}
                        </span>
                        <span>
                          {eodSyncProgress.completed}/{eodSyncProgress.total}
                        </span>
                      </div>
                      <div className="w-full h-1.5 rounded overflow-hidden" style={{ backgroundColor: 'var(--tv-border)' }}>
                        <div
                          className="w-full h-full bg-[#089981] origin-left transition-transform duration-150"
                          style={{
                            transform: `scaleX(${eodSyncProgress.total > 0 ? Math.min(1, eodSyncProgress.completed / eodSyncProgress.total) : 0.15})`,
                          }}
                        />
                      </div>
                    </div>
                  )}

                  {/* 4-Source Transparent Data Freshness Table */}
                  {isBlindMasked ? (
                    <div
                      className="p-2.5 rounded text-[11px] leading-relaxed"
                      style={{
                        backgroundColor: 'rgba(251, 192, 45, 0.12)',
                        border: '1px solid rgba(180, 83, 9, 0.45)',
                        color: 'var(--tv-warn-text)',
                      }}
                    >
                      🔒 Đang ở chế độ Thi Mù Dojo — bảng ngày cập nhật chi tiết tạm ẩn để chống lộ mốc thời gian lịch sử.
                    </div>
                  ) : (
                    <div
                      data-testid="four-source-data-table"
                      className="rounded divide-y tabular-nums text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-panel)',
                        border: '1px solid var(--tv-border)',
                        borderColor: 'var(--tv-border)',
                      }}
                    >
                      {/* Source 1: Market OHLCV */}
                      <div className="p-2 space-y-0.5" style={{ borderColor: 'var(--tv-border)' }}>
                        <div className="flex items-center justify-between font-bold">
                          <span>1. Giá &amp; Nến Thị Trường</span>
                          <span style={{ color: 'var(--tv-up-text)' }}>
                            VNINDEX: {dataStatus?.vnindexLatestDate ?? dataStatus?.freshness?.expectedSessionDate ?? '—'}
                          </span>
                        </div>
                        <div className="flex items-center justify-between" style={{ color: 'var(--tv-text-secondary)' }}>
                          <span>
                            Kho <code>sumi_market.db</code> (
                            {dataStatus?.marketDbBytes
                              ? `${(dataStatus.marketDbBytes / 1_048_576).toFixed(1)} MB`
                              : `${(dataStatus?.stats.total_symbols ?? 0).toLocaleString('en-US')} mã`}
                            )
                          </span>
                          <span
                            data-testid="datahub-vn-universe-freshness-span"
                            title="Tổng chuỗi nến 1D trong kho PIT (gồm cả phiên UPCOM không khớp lệnh & mã lịch sử hủy niêm yết U1 phục vụ kiểm định chống thiên kiến sống sót); các mã đang giao dịch & Danh mục khớp theo phiên VNINDEX."
                          >
                            Toàn sàn: {dataStatus?.freshness?.freshSeries ?? 0}/
                            {dataStatus?.freshness?.totalVnD1Series ?? dataStatus?.stats.total_symbols ?? 0} mã mới
                          </span>
                        </div>
                        {(dataStatus?.realHoldingsTotal ?? 0) > 0 && (
                          <div
                            className="font-semibold"
                            style={{
                              color:
                                (dataStatus?.desyncedHoldingSymbols?.length ?? 0) > 0
                                  ? 'var(--tv-warn-text)'
                                  : 'var(--tv-up-text)',
                            }}
                          >
                            Danh mục: {dataStatus?.realHoldingsDualFresh ?? 0}/
                            {dataStatus?.realHoldingsTotal ?? 0} mã đồng bộ đủ Splits + Raw
                            {(dataStatus?.desyncedHoldingSymbols?.length ?? 0) > 0
                              ? ` (Lệch: ${dataStatus!.desyncedHoldingSymbols!.join(', ')})`
                              : ' ✓'}
                          </div>
                        )}
                      </div>

                      {/* Source 2: 59-Col PIT Forensic BCTC */}
                      <div className="p-2 space-y-0.5" style={{ borderColor: 'var(--tv-border)' }}>
                        <div className="flex items-center justify-between font-bold">
                          <span>2. BCTC Pháp Y 59 Cột (PIT)</span>
                          <span>Kỳ mới nhất: {dataStatus?.pitBctcLatestPeriod ?? '—'}</span>
                        </div>
                        <div className="flex items-center justify-between" style={{ color: 'var(--tv-text-secondary)' }}>
                          <span>Độc lập trong <code>sumi_market.db</code></span>
                          <span>{(dataStatus?.pitBctcRows ?? 0).toLocaleString('en-US')} bản ghi quý</span>
                        </div>
                      </div>

                      {/* Source 3: Portfolio & 2021-2026 Ledger */}
                      <div className="p-2 space-y-0.5" style={{ borderColor: 'var(--tv-border)' }}>
                        <div className="flex items-center justify-between font-bold">
                          <span>3. Danh Mục &amp; Lịch Sử Khớp Lệnh</span>
                          <span>
                            {dataStatus?.realHoldingsTotal ?? 0} mã ·{' '}
                            {(dataStatus?.realTransactionsCount ?? 0).toLocaleString('en-US')} lệnh
                          </span>
                        </div>
                        <div className="flex items-center justify-between" style={{ color: 'var(--tv-text-secondary)' }}>
                          <span>
                            <code>sumi_agent_memory.sqlite</code>
                            {dataStatus?.agentMemoryDbBytes
                              ? ` (${(dataStatus.agentMemoryDbBytes / 1_048_576).toFixed(1)} MB)`
                              : ''}
                          </span>
                          <span>
                            {dataStatus?.realPortfolioSyncedAtMs
                              ? `Sync: ${new Date(dataStatus.realPortfolioSyncedAtMs).toLocaleDateString('vi-VN')}`
                              : 'Read-Only Doraemi'}
                          </span>
                        </div>
                      </div>

                      {/* Source 4: Yumeko QMV Blackbox & Weekly Scenario Plan */}
                      <div className="p-2 space-y-0.5" style={{ borderColor: 'var(--tv-border)' }}>
                        <div className="flex items-center justify-between font-bold">
                          <span>4. Hộp Đen QMV &amp; Kế Hoạch Tuần</span>
                          <span
                            style={{
                              color:
                                dataStatus?.yumekoQmvLatestDate &&
                                dataStatus?.vnindexLatestDate &&
                                dataStatus.yumekoQmvLatestDate < dataStatus.vnindexLatestDate
                                  ? 'var(--tv-warn-text)'
                                  : 'var(--tv-text-primary)',
                            }}
                          >
                            QMV: {dataStatus?.yumekoQmvLatestDate ?? 'Độc lập (Proxy)'}
                          </span>
                        </div>
                        <div className="flex items-center justify-between" style={{ color: 'var(--tv-text-secondary)' }}>
                          <span>Kế hoạch Tuần (Yumeko/Doraemi)</span>
                          <span className="font-semibold">
                            {dataStatus?.weeklyPlanWeekId
                              ? `${dataStatus.weeklyPlanWeekId} (${dataStatus.weeklyPlanStatus === 'sealed' ? 'Đã niêm phong ✓' : 'Nháp'})`
                              : 'Chưa niêm phong'}
                          </span>
                        </div>
                        {dataStatus?.yumekoQmvLatestDate &&
                          dataStatus?.vnindexLatestDate &&
                          dataStatus.yumekoQmvLatestDate < dataStatus.vnindexLatestDate && (
                            <div style={{ color: 'var(--tv-warn-text)' }}>
                              ℹ Mới nhất bên Yumeko là {dataStatus.yumekoQmvLatestDate} — mở Yumeko nếu muốn kéo QMV mới.
                            </div>
                          )}
                      </div>
                    </div>
                  )}

                  {/* Advanced Offline CSV / Catalog Tools tucked inside <details> */}
                  <details
                    className="rounded p-2"
                    style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
                  >
                    <summary className="font-semibold cursor-pointer select-none text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      Công cụ nạp CSV lịch sử Offline &amp; Danh mục sàn (Nâng cao)
                    </summary>
                    <div className="mt-2 space-y-2">
                      <div className="flex items-center justify-between gap-1.5">
                        <label className="flex items-center gap-1.5 cursor-pointer select-none">
                          <input
                            type="checkbox"
                            name="topHeaderEodSyncIncludePitBctc"
                            checked={eodSyncIncludePitBctc}
                            disabled={syncingEod || Boolean(dataStatus?.offlineMode)}
                            onChange={(e) => setEodSyncIncludePitBctc(e.target.checked)}
                            className="w-3.5 h-3.5 accent-[#089981] cursor-pointer shrink-0"
                          />
                          <span>Ép quét thêm BCTC Quý mới (append-only)</span>
                        </label>
                        <button
                          type="button"
                          disabled={syncingCatalog || Boolean(dataStatus?.offlineMode)}
                          onClick={() => void syncVnUniverseCatalog()}
                          className="px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer disabled:opacity-50 shrink-0"
                          style={{
                            backgroundColor: 'var(--tv-bg-elevated)',
                            borderColor: 'var(--tv-border)',
                            color: 'var(--tv-text-primary)',
                          }}
                        >
                          {syncingCatalog ? 'Đang quét...' : 'Quét ~1.600 mã'}
                        </button>
                      </div>

                      <form
                        className="space-y-1.5 border-t pt-2"
                        style={{ borderColor: 'var(--tv-border)' }}
                        onSubmit={(e) => {
                          e.preventDefault()
                          void importCafeFDirectory(cafefDirInput, cafefIncludeRaw)
                        }}
                      >
                        <div className="flex items-center justify-between gap-1">
                          <label
                            htmlFor="sumi-cafef-dir-input"
                            className="font-medium"
                            style={{ color: 'var(--tv-text-secondary)' }}
                          >
                            Nạp thư mục CSV CafeF
                          </label>
                          <label className="inline-flex items-center gap-1 cursor-pointer" style={{ color: 'var(--tv-text-secondary)' }}>
                            <input
                              type="checkbox"
                              checked={cafefIncludeRaw}
                              onChange={(e) => setCafefIncludeRaw(e.target.checked)}
                              className="m-0"
                            />
                            <span>Kèm RAW (D/S)</span>
                          </label>
                        </div>
                        <input
                          id="sumi-cafef-dir-input"
                          type="text"
                          value={cafefDirInput}
                          onChange={(e) => setCafefDirInput(e.target.value)}
                          placeholder="VD: D:\CafeFData hoặc data/raw/cafef"
                          className="w-full px-2 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            border: '1px solid var(--tv-border)',
                            color: 'var(--tv-text-primary)',
                          }}
                        />
                        <button
                          type="submit"
                          disabled={importingCafeF || !cafefDirInput.trim()}
                          className="w-full py-1.5 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50"
                        >
                          {importingCafeF ? 'Đang nạp CSV vào SQLite...' : 'Nạp thư mục CafeF vào SQLite'}
                        </button>
                      </form>
                    </div>
                  </details>

                  {dataStatus?.dataDir && (
                    <div className="text-[11px] font-mono truncate pt-1 border-t" style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-muted)' }} title={dataStatus.dataDir}>
                      Kho máy: {dataStatus.dataDir} {dataStatus.yumekoDbDetected ? '· ✓ Yumeko RO' : ''}
                    </div>
                  )}
                </>
              ) : (
                <div data-testid="backup-and-sync-panel" className="space-y-2.5 text-[11px]">
                  {/* SECTION A: FULL DUAL-DB LOCAL BACKUP & 1-CLICK RESTORE (0 Cloud / 0 R2) */}
                  <div
                    className="p-2.5 rounded space-y-2"
                    style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div>
                        <div className="font-bold text-[11.5px]">
                          💾 Sao Lưu Toàn Diện Trên Máy (Dual-DB)
                        </div>
                        <div style={{ color: 'var(--tv-text-secondary)' }}>
                          Gồm Hình vẽ, Watchlist, Cảnh báo, Ký ức AI, Kỹ năng học &amp; Kế hoạch Tuần (0 chạm Cloud)
                        </div>
                      </div>
                    </div>

                    <div className="grid grid-cols-2 gap-1.5">
                      <button
                        type="button"
                        data-testid="backup-create-now-btn"
                        disabled={backupBusy || syncBusy}
                        onClick={() => {
                          setBackupBusy(true)
                          void createFullLocalBackupNow().finally(() => setBackupBusy(false))
                        }}
                        className="min-h-[30px] flex items-center justify-center gap-1 py-1.5 px-2 rounded text-[11px] font-bold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer disabled:opacity-50"
                      >
                        <Save className="w-3.5 h-3.5 shrink-0" />
                        <span>{backupBusy ? 'Đang sao lưu...' : 'Sao Lưu Toàn Bộ Ngay'}</span>
                      </button>
                      <button
                        type="button"
                        data-testid="backup-reveal-folder-btn"
                        disabled={backupBusy}
                        onClick={() => {
                          void api
                            .backupRevealFolder(null)
                            .then((folder) => pushToast('info', `📂 Đã mở thư mục sao lưu: ${folder}`))
                            .catch((err) => pushToast('error', String(err)))
                        }}
                        className="flex items-center justify-center gap-1 py-1.5 px-2 rounded text-[11px] font-semibold border cursor-pointer"
                        style={{
                          backgroundColor: 'var(--tv-bg-elevated)',
                          borderColor: 'var(--tv-border)',
                          color: 'var(--tv-text-primary)',
                        }}
                      >
                        <FolderOpen className="w-3.5 h-3.5 shrink-0" />
                        <span>Mở Thư Mục Sao Lưu</span>
                      </button>
                    </div>

                    {/* Local Snapshots List with 1-Click Restore */}
                    <div
                      data-testid="local-backup-snapshots-list"
                      className="space-y-1.5 max-h-44 overflow-y-auto tv-scroll pt-1"
                    >
                      {localBackupSnapshots.length === 0 ? (
                        <div className="py-2 text-center" style={{ color: 'var(--tv-text-secondary)' }}>
                          Chưa có bản sao lưu thủ công nào trên máy ({syncStatus?.preSyncBackupCount ?? 0} bản tự động trước đồng bộ).
                        </div>
                      ) : (
                        localBackupSnapshots.map((snap) => {
                          const tagVi =
                            snap.tag === 'auto_daily'
                              ? 'Tự động (7 ngày)'
                              : snap.tag === 'manual'
                                ? 'Thủ công'
                                : snap.tag === 'pre_restore'
                                  ? 'Trước khôi phục'
                                  : 'Trước đồng bộ'
                          const isConfirming = confirmRestoreId === snap.snapshotId
                          return (
                            <div
                              key={snap.snapshotId}
                              className="p-2 rounded space-y-1 tabular-nums"
                              style={{
                                backgroundColor: 'var(--tv-bg-elevated)',
                                border: '1px solid var(--tv-border)',
                              }}
                            >
                              <div className="flex items-center justify-between gap-1.5">
                                <span className="font-semibold truncate">
                                  {new Date(snap.createdAtMs).toLocaleString('vi-VN')} ·{' '}
                                  <span style={{ color: 'var(--tv-accent-text)' }}>{tagVi}</span>
                                  {snap.osFamily ? ` · ${snap.osFamily}` : ''}
                                </span>
                                <span className="shrink-0" style={{ color: 'var(--tv-up-text)' }}>
                                  {(snap.totalBytes / 1_048_576).toFixed(1)} MB · SHA ✓
                                </span>
                              </div>
                              <div className="flex items-center justify-between gap-1.5" style={{ color: 'var(--tv-text-secondary)' }}>
                                <span className="truncate">
                                  {snap.stats.drawingsCount} vẽ · {snap.stats.watchlistsCount} WL ·{' '}
                                  {snap.stats.agentLessonsCount} bài học · {snap.stats.chatMessagesCount} chat
                                </span>
                                {!isConfirming ? (
                                  <button
                                    type="button"
                                    disabled={backupBusy || !snap.integrityOk}
                                    onClick={() => setConfirmRestoreId(snap.snapshotId)}
                                    className="px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0 inline-flex items-center gap-1"
                                    style={{
                                      backgroundColor: 'var(--tv-bg-panel)',
                                      borderColor: 'var(--tv-border)',
                                      color: 'var(--tv-text-primary)',
                                    }}
                                    title="Khôi phục nguyên vẹn 2 kho SQLite (tự động chụp bản an toàn .pre_restore trước khi khôi phục)"
                                  >
                                    <RotateCcw className="w-3 h-3" />
                                    <span>Khôi phục</span>
                                  </button>
                                ) : (
                                  <div className="flex items-center gap-1 shrink-0">
                                    <button
                                      type="button"
                                      disabled={backupBusy}
                                      onClick={() => {
                                        setBackupBusy(true)
                                        void restoreLocalBackupNow(snap.snapshotId).finally(() => {
                                          setBackupBusy(false)
                                          setConfirmRestoreId(null)
                                        })
                                      }}
                                      className="min-h-[26px] px-2 py-0.5 rounded text-[11px] font-bold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer"
                                    >
                                      Xác nhận
                                    </button>
                                    <button
                                      type="button"
                                      disabled={backupBusy}
                                      onClick={() => setConfirmRestoreId(null)}
                                      className="px-1.5 py-0.5 rounded text-[11px] border bg-transparent cursor-pointer"
                                      style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                                    >
                                      Hủy
                                    </button>
                                  </div>
                                )}
                              </div>
                            </div>
                          )
                        })
                      )}
                    </div>
                  </div>

                  {/* SECTION B: DORAEMI CLOUD SYNC (Mac <-> Windows PC) */}
                  {syncStatus?.doraemiTransport && (
                    <div
                      className="p-2.5 rounded space-y-2"
                      style={{
                        backgroundColor: 'var(--tv-bg-panel)',
                        border: '1px solid var(--tv-border)',
                        color: 'var(--tv-text-secondary)',
                      }}
                    >
                      <div className="flex items-center justify-between gap-1 font-semibold">
                        <span className="inline-flex items-center gap-1 text-[var(--tv-text-primary)]">
                          <Cloud className="w-3.5 h-3.5 text-[var(--tv-up-text)]" />
                          <span>Đồng Bộ Đa Máy (Mac ↔ Windows PC)</span>
                        </span>
                        <span
                          className="px-1.5 py-0.5 rounded text-[11px]"
                          style={{
                            backgroundColor: syncStatus.doraemiTransport.readyForCloudPush
                              ? 'rgba(8, 153, 129, 0.16)'
                              : 'rgba(251, 192, 45, 0.16)',
                            color: syncStatus.doraemiTransport.readyForCloudPush
                              ? 'var(--tv-up-text)'
                              : 'var(--tv-warn-text)',
                          }}
                        >
                          {syncStatus.doraemiTransport.readyForCloudPush
                            ? syncStatus.doraemiTransport.borrowedFromYumeko
                              ? '0-Login · Vault Yumeko ✓'
                              : 'Đã kết nối Sumi SSO ✓'
                            : 'Chưa đăng nhập'}
                        </span>
                      </div>
                      <div className="leading-snug">
                        {syncStatus.doraemiTransport.readyForCloudPush
                          ? `Thiết bị ${syncStatus.deviceId} sẵn sàng đồng bộ Bố cục, Hình vẽ, Watchlist, Bài học & Kỹ năng AI qua Doraemi.`
                          : 'Đăng nhập 1 lần trên Yumeko.app (0-Login) hoặc kết nối Google SSO bên dưới để đồng bộ giữa Mac và Windows PC.'}
                      </div>

                      {syncStatus.doraemiTransport.readyForCloudPush ? (
                        <div className="space-y-1.5 pt-0.5">
                          <div className="grid grid-cols-2 gap-1.5">
                            <button
                              type="button"
                              disabled={syncBusy}
                              onClick={() => {
                                setSyncBusy(true)
                                useWorkspaceStore.setState({ cloudSyncActivity: 'syncing' })
                                void api
                                  .syncDoraemiPushNow()
                                  .then(async (res) => {
                                    await refreshSyncStatus()
                                    await refreshBackupSnapshots()
                                    if (res.pulledAndMergedBeforePush) {
                                      useWorkspaceStore.getState().bumpChatHydrationNonce()
                                      await bootstrap({ skipStartupTimers: true })
                                    } else {
                                      await useWorkspaceStore.getState().refreshCompanionData(false)
                                    }
                                    useWorkspaceStore.setState({
                                      cloudSyncActivity: 'synced',
                                      lastCloudAutoSyncedAtMs: res.syncedAtMs || Date.now(),
                                    })
                                    pushToast(
                                      'success',
                                      `${res.pulledAndMergedBeforePush ? 'Đã kéo gộp & đẩy' : 'Đã đẩy'} lên Doraemi (rev #${res.headRevisionSeq} · ${res.verdictsPushed} KT01 · SHA ${res.pushedSha256.slice(0, 8)})`,
                                    )
                                  })
                                  .catch((err) => {
                                    useWorkspaceStore.setState({ cloudSyncActivity: 'error' })
                                    pushToast('error', String(err))
                                  })
                                  .finally(() => setSyncBusy(false))
                              }}
                              className="min-h-[30px] flex items-center justify-center gap-1 py-1.5 rounded text-[11px] font-semibold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer disabled:opacity-50"
                            >
                              <Upload className="w-3 h-3" />
                              <span>Đẩy lên Doraemi</span>
                            </button>
                            <button
                              type="button"
                              disabled={syncBusy}
                              onClick={() => {
                                setSyncBusy(true)
                                useWorkspaceStore.setState({ cloudSyncActivity: 'syncing' })
                                void api
                                  .syncDoraemiPullNow()
                                  .then(async (res) => {
                                    await refreshSyncStatus()
                                    await refreshBackupSnapshots()
                                    if (res.merged) {
                                      useWorkspaceStore.getState().bumpChatHydrationNonce()
                                      await bootstrap({ skipStartupTimers: true })
                                    } else {
                                      await Promise.all([
                                        useWorkspaceStore.getState().refreshCompanionData(false),
                                        api
                                          .getDataStatus()
                                          .then((st) => useWorkspaceStore.setState({ dataStatus: st }))
                                          .catch(() => {}),
                                      ])
                                    }
                                    useWorkspaceStore.setState({
                                      cloudSyncActivity: 'synced',
                                      lastCloudAutoSyncedAtMs: res.syncedAtMs || Date.now(),
                                    })
                                    pushToast(
                                      'success',
                                      res.merged
                                        ? `Đã kéo & gộp LWW từ Doraemi (rev #${res.headRevisionSeq}, ${res.mergeReport?.mergedDrawings ?? 0} hình vẽ, ${res.mergeReport?.mergedWatchlists ?? 0} WL)`
                                        : `Doraemi chưa có bản đồng bộ mới hơn (rev #${res.headRevisionSeq})`,
                                    )
                                  })
                                  .catch((err) => {
                                    useWorkspaceStore.setState({ cloudSyncActivity: 'error' })
                                    pushToast('error', String(err))
                                  })
                                  .finally(() => setSyncBusy(false))
                              }}
                              className="flex items-center justify-center gap-1 py-1.5 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50"
                            >
                              <Download className="w-3 h-3" />
                              <span>Kéo từ Doraemi</span>
                            </button>
                          </div>
                          {!syncStatus.doraemiTransport.borrowedFromYumeko && (
                            <button
                              type="button"
                              disabled={syncBusy}
                              onClick={() => {
                                setSyncBusy(true)
                                void api
                                  .syncDoraemiLogout()
                                  .then(() => refreshSyncStatus())
                                  .then(() => pushToast('info', 'Đã đăng xuất phiên Sumi độc lập'))
                                  .catch((err) => pushToast('error', String(err)))
                                  .finally(() => setSyncBusy(false))
                              }}
                              className="w-full flex items-center justify-center gap-1 py-1 rounded text-[11px] border cursor-pointer bg-transparent"
                              style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                            >
                              <LogOut className="w-3 h-3" />
                              <span>Đăng xuất phiên Sumi riêng</span>
                            </button>
                          )}
                        </div>
                      ) : (
                        <div className="space-y-1.5 pt-0.5">
                          <input
                            type="text"
                            aria-label="Địa chỉ máy chủ đồng bộ Doraemi"
                            value={doraemiUrlInput}
                            onChange={(e) => setDoraemiUrlInput(e.target.value)}
                            placeholder="https://ai.hieupb.io.vn"
                            className="w-full px-2 py-1 rounded text-[11px]"
                            style={{
                              backgroundColor: 'var(--tv-bg-input)',
                              border: '1px solid var(--tv-border)',
                              color: 'var(--tv-text-primary)',
                            }}
                          />
                          <button
                            type="button"
                            disabled={syncBusy}
                            onClick={() => {
                              setSyncBusy(true)
                              void api
                                .syncDoraemiLoginOauth(doraemiUrlInput.trim() || null)
                                .then(() => refreshSyncStatus())
                                .then(() => pushToast('success', 'Đã đăng nhập Google SSO Doraemi thành công!'))
                                .catch((err) => pushToast('error', String(err)))
                                .finally(() => setSyncBusy(false))
                            }}
                            className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50"
                          >
                            <LogIn className="w-3.5 h-3.5" />
                            <span>Đăng nhập Google SSO Doraemi</span>
                          </button>
                        </div>
                      )}
                    </div>
                  )}

                  {/* SECTION C: Advanced Folder Sync & Manual .sumi.json tucked inside <details> */}
                  <details
                    className="rounded p-2"
                    style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
                  >
                    <summary className="font-semibold cursor-pointer select-none text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      Đồng bộ Thư mục iCloud / OneDrive &amp; Gói .sumi.json (Nâng cao)
                    </summary>
                    <div className="mt-2 space-y-2">
                      <div className="flex gap-1">
                        <input
                          type="text"
                          aria-label="Đường dẫn thư mục đồng bộ SumiSync"
                          value={syncFolderInput}
                          onChange={(e) => setSyncFolderInput(e.target.value)}
                          placeholder="VD: ~/Library/Mobile Documents/.../SumiSync"
                          className="flex-1 px-2 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            border: '1px solid var(--tv-border)',
                            color: 'var(--tv-text-primary)',
                          }}
                        />
                        <button
                          type="button"
                          disabled={syncBusy}
                          onClick={() => {
                            setSyncBusy(true)
                            void api
                              .syncConfigureFolder(syncFolderInput.trim() || null, syncStatus?.autoSyncOnLaunch ?? false)
                              .then(() => refreshSyncStatus())
                              .then(() => pushToast('success', 'Đã lưu cấu hình thư mục đồng bộ đám mây'))
                              .catch((err) => pushToast('error', String(err)))
                              .finally(() => setSyncBusy(false))
                          }}
                          className="px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer"
                          style={{ backgroundColor: 'var(--tv-bg-elevated)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                        >
                          Lưu
                        </button>
                      </div>
                      <label
                        className="flex items-center gap-1.5 cursor-pointer select-none"
                        style={{ color: 'var(--tv-text-secondary)' }}
                      >
                        <input
                          type="checkbox"
                          checked={Boolean(syncStatus?.autoSyncOnLaunch)}
                          disabled={syncBusy}
                          onChange={(e) => {
                            const nextVal = e.target.checked
                            setSyncBusy(true)
                            void api
                              .syncConfigureFolder(syncFolderInput.trim() || null, nextVal)
                              .then(() => refreshSyncStatus())
                              .then(() =>
                                pushToast(
                                  'success',
                                  nextVal
                                    ? 'Đã bật tự động đồng bộ 2 chiều khi mở Sumi'
                                    : 'Đã tắt tự động đồng bộ khi khởi động',
                                ),
                              )
                              .catch((err) => pushToast('error', String(err)))
                              .finally(() => setSyncBusy(false))
                          }}
                        />
                        <span>Tự động đồng bộ thư mục khi mở ứng dụng</span>
                      </label>
                      <button
                        type="button"
                        disabled={syncBusy || !syncStatus?.syncFolder}
                        onClick={() => {
                          setSyncBusy(true)
                          void api
                            .syncFolderNow()
                            .then(async (res) => {
                              await refreshSyncStatus()
                              await refreshBackupSnapshots()
                              if (res.pulledAndMerged) {
                                useWorkspaceStore.getState().bumpChatHydrationNonce()
                                await bootstrap({ skipStartupTimers: true })
                              }
                              pushToast(
                                'success',
                                `${res.pulledAndMerged ? 'Đã kéo gộp & đẩy' : 'Đã đẩy'} thành công tới ${res.bundlePath} (SHA ${res.pushedSha256.slice(0, 8)})`,
                              )
                            })
                            .catch((err) => pushToast('error', String(err)))
                            .finally(() => setSyncBusy(false))
                        }}
                        className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer disabled:opacity-50"
                      >
                        <FolderSync className="w-3.5 h-3.5" />
                        <span>{syncBusy ? 'Đang đồng bộ 2 chiều...' : 'Đồng bộ thư mục 2 chiều ngay'}</span>
                      </button>

                      <div className="space-y-1.5 border-t pt-2" style={{ borderColor: 'var(--tv-border)' }}>
                        <button
                          type="button"
                          disabled={syncBusy}
                          onClick={() => {
                            setSyncBusy(true)
                            void api
                              .syncExportBundle(null)
                              .then((res) => {
                                void refreshSyncStatus()
                                pushToast(
                                  'success',
                                  `Đã xuất ${res.path} (${res.drawingsCount} hình vẽ · ${res.watchlistsCount} danh mục · SHA ${res.payloadSha256.slice(0, 8)})`,
                                )
                              })
                              .catch((err) => pushToast('error', String(err)))
                              .finally(() => setSyncBusy(false))
                          }}
                          className="w-full flex items-center justify-center gap-1 py-1.5 rounded text-[11px] font-semibold border cursor-pointer"
                          style={{ backgroundColor: 'var(--tv-bg-elevated)', borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                        >
                          <Download className="w-3 h-3" />
                          <span>Xuất gói .sumi.json thủ công</span>
                        </button>
                        <div className="flex gap-1">
                          <input
                            type="text"
                            aria-label="Đường dẫn tệp gói dữ liệu .sumi.json cần gộp"
                            value={importBundlePath}
                            onChange={(e) => setImportBundlePath(e.target.value)}
                            placeholder="Đường dẫn tệp .sumi.json để gộp..."
                            className="flex-1 px-2 py-1 rounded text-[11px]"
                            style={{
                              backgroundColor: 'var(--tv-bg-input)',
                              border: '1px solid var(--tv-border)',
                              color: 'var(--tv-text-primary)',
                            }}
                          />
                          <button
                            type="button"
                            disabled={syncBusy || !importBundlePath.trim()}
                            onClick={() => {
                              setSyncBusy(true)
                              void api
                                .syncImportBundle(importBundlePath.trim())
                                .then(async (rep) => {
                                  await refreshSyncStatus()
                                  await refreshBackupSnapshots()
                                  useWorkspaceStore.getState().bumpChatHydrationNonce()
                                  await bootstrap({ skipStartupTimers: true })
                                  pushToast(
                                    'success',
                                    `Đã gộp bundle (SHA ${rep.bundleSha256.slice(0, 8)}): ${rep.mergedDrawings} hình vẽ, ${rep.mergedWatchlists} WL`,
                                  )
                                  setImportBundlePath('')
                                })
                                .catch((err) => pushToast('error', String(err)))
                                .finally(() => setSyncBusy(false))
                            }}
                            className="min-h-[28px] flex items-center gap-1 px-2 py-1 rounded text-[11px] font-semibold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer disabled:opacity-50"
                          >
                            <Upload className="w-3 h-3" />
                            <span>Nhập</span>
                          </button>
                        </div>
                      </div>
                    </div>
                  </details>
                </div>
              )}
            </div>
          )}
        </div>

        {/* `? Cẩm Nang (F1)` Button (grouped into `[⋯]` below 1440px) */}
        <button
          type="button"
          aria-label="Cẩm Nang (F1)"
          onClick={() => setHelpGuideModalOpen(true)}
          data-testid="open-help-guide-btn"
          className="hidden min-[1440px]:flex min-w-[28px] min-h-[28px] items-center justify-center gap-1 px-[6px] min-[2200px]:px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer bg-transparent hover:opacity-90 shrink-0"
          style={{
            borderColor: 'var(--tv-border)',
            color: 'var(--tv-text-primary)',
          }}
          title="Mở Cẩm nang hướng dẫn sử dụng Sumi 5 tập bằng tiếng Việt đời thường (Phím tắt F1)"
        >
          <HelpCircle className="w-3.5 h-3.5" style={{ color: 'var(--tv-up-text)' }} />
          <span className="hidden min-[2200px]:inline">Cẩm Nang (F1)</span>
        </button>

        {/* Dark / Light Theme Toggle (grouped into `[⋯]` below 1440px) */}
        <button
          type="button"
          className="tv-icon-btn hidden min-[1440px]:inline-flex"
          onClick={toggleTheme}
          title={theme === 'dark' ? 'Chuyển sang Giao diện Sáng (Light)' : 'Chuyển sang Giao diện Tối (Dark)'}
        >
          {theme === 'dark' ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
        </button>

        {/* Dock & Right Panel Visibility Toggles (Pro Mode) */}
        {uiMode === 'pro' && (
          <>
            <div className="tv-divider-v" />
            <button
              type="button"
              data-testid="pro-zen-toggle-btn"
              className="tv-icon-btn"
              data-active={proZenMode}
              aria-pressed={proZenMode}
              onClick={toggleZenChartMode}
              title={`Chế độ Zen Chart toàn màn hình (${formatShortcut('Z', { alt: true })} / Shift+F)`}
            >
              <Maximize2 className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              className="tv-icon-btn"
              data-active={bottomDockOpen}
              onClick={() => setBottomDockOpen(!bottomDockOpen)}
              title="Ẩn/Hiện Thanh phân tích dưới (Danh mục & 141 Chiến dịch / Bộ lọc QMV / Bản đồ RRG)"
            >
              <PanelBottom className="w-4 h-4" />
            </button>
            <button
              type="button"
              className="tv-icon-btn hidden min-[1440px]:inline-flex"
              data-active={rightPanelOpen}
              onClick={() => setRightPanelOpen(!rightPanelOpen)}
              title="Ẩn/Hiện Bảng Theo dõi & Chẩn đoán Nhanh bên phải"
            >
              <PanelRight className="w-4 h-4" />
            </button>
          </>
        )}

        {/* Compact `[⋯]` Secondary Tools Menu on `< 1560px` (`1280px–1536px`) ensuring `0px` TopHeader overflow (`[P0-06]`) */}
        <div className="relative min-[1560px]:hidden shrink-0">
          <button
            type="button"
            data-testid="topheader-more-tools-btn"
            aria-label="Công cụ khác"
            aria-expanded={openMenu === 'more'}
            data-active={openMenu === 'more'}
            onClick={() => setOpenMenu(openMenu === 'more' ? null : 'more')}
            className="tv-icon-btn min-w-[28px] min-h-[28px] !w-[28px] !h-[28px]"
            title="Công cụ bổ sung (So sánh mã · Trục giá & Phiên · Chụp ảnh PNG · Giao diện · Cẩm nang F1)"
          >
            <MoreHorizontal className="w-4 h-4" />
          </button>
          {openMenu === 'more' && (
            <div
              data-testid="topheader-more-tools-popover"
              className="absolute right-0 top-[34px] w-[320px] rounded-md p-2 shadow-2xl z-50 space-y-1 text-[11.5px]"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <div className="px-2 py-0.5 text-[11px] font-semibold uppercase tracking-wide" style={{ color: 'var(--tv-text-secondary)' }}>
                Công cụ &amp; Cài đặt nhanh
              </div>
              <button
                type="button"
                onClick={() => setOpenMenu('compare')}
                className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
              >
                <span className="inline-flex items-center gap-2">
                  <PlusCircle className="w-3.5 h-3.5 shrink-0" />
                  <span>So sánh đa mã &amp; Công thức tỷ số</span>
                </span>
                {activeCompares.length > 0 && (
                  <span className="text-[11px] font-bold" style={{ color: 'var(--tv-accent-text)' }}>
                    {activeCompares.length} mã
                  </span>
                )}
              </button>
              <button
                type="button"
                onClick={() => setOpenMenu('axis')}
                className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
              >
                <span className="inline-flex items-center gap-2">
                  <SlidersHorizontal className="w-3.5 h-3.5 shrink-0" />
                  <span>Trục giá Y, Biên độ Trần/Sàn &amp; Múi giờ</span>
                </span>
                <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  {activePane.priceScale}
                </span>
              </button>
              {uiMode === 'pro' && (
                <button
                  type="button"
                  onClick={() => setOpenMenu('saved')}
                  className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
                >
                  <span className="inline-flex items-center gap-2">
                    <Save className="w-3.5 h-3.5 shrink-0" />
                    <span>Lưu &amp; Khôi phục Bố cục</span>
                  </span>
                  <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                    {layouts.length}
                  </span>
                </button>
              )}
              <button
                type="button"
                disabled={askingYumeko || isBlindMasked}
                onClick={() => {
                  if (askingYumeko || isBlindMasked) return
                  setOpenMenu(null)
                  setAskingYumeko(true)
                  void api
                    .yumekoAskAi(activePane.ticker, activePane.interval, yumekoAsOf)
                    .then((res) => {
                      if (res.verdictReceipt) {
                        useWorkspaceStore.setState({ lastExportedReceipt: res.verdictReceipt })
                        void useWorkspaceStore.getState().refreshExportedVerdicts()
                      }
                      pushToast('success', res.launch.message)
                    })
                    .catch((err) => pushToast('error', `Không thể mở Yumeko AI: ${String(err)}`))
                    .finally(() => setAskingYumeko(false))
                }}
                className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)] disabled:opacity-45"
              >
                <span className="inline-flex items-center gap-2" style={{ color: 'var(--tv-up-text)' }}>
                  <ExternalLink className="w-3.5 h-3.5 shrink-0" />
                  <span>Hỏi Yumeko AI (Xuất KT01)</span>
                </span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setOpenMenu(null)
                  triggerExportPng()
                }}
                className="w-full min-h-[28px] flex items-center gap-2 px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
              >
                <Camera className="w-3.5 h-3.5 shrink-0" />
                <span>Chụp ảnh biểu đồ PNG</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setOpenMenu(null)
                  void toggleOfflineMode()
                }}
                className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
              >
                <span className="inline-flex items-center gap-2">
                  {dataStatus?.offlineMode ? (
                    <WifiOff className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-warn-text)' }} />
                  ) : (
                    <Wifi className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-up-text)' }} />
                  )}
                  <span>Chế độ kết nối dữ liệu</span>
                </span>
                <span
                  className="text-[11px] font-semibold"
                  style={{ color: dataStatus?.offlineMode ? 'var(--tv-warn-text)' : 'var(--tv-up-text)' }}
                >
                  {dataStatus?.offlineMode ? 'Ngoại tuyến' : 'Trực tuyến'}
                </span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setOpenMenu(null)
                  toggleTheme()
                }}
                className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
              >
                <span className="inline-flex items-center gap-2">
                  {theme === 'dark' ? <Sun className="w-3.5 h-3.5 shrink-0" /> : <Moon className="w-3.5 h-3.5 shrink-0" />}
                  <span>Đổi giao diện Sáng / Tối</span>
                </span>
                <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  {theme === 'dark' ? 'Tối (Dark)' : 'Sáng (Light)'}
                </span>
              </button>
              {uiMode === 'pro' && (
                <button
                  type="button"
                  onClick={() => {
                    setOpenMenu(null)
                    setRightPanelOpen(!rightPanelOpen)
                  }}
                  className="w-full min-h-[28px] flex items-center justify-between px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
                >
                  <span className="inline-flex items-center gap-2">
                    <PanelRight className="w-3.5 h-3.5 shrink-0" />
                    <span>Bảng Theo dõi bên phải</span>
                  </span>
                  <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                    {rightPanelOpen ? 'Đang mở' : 'Đã thu'}
                  </span>
                </button>
              )}
              <button
                type="button"
                onClick={() => {
                  setOpenMenu(null)
                  setHelpGuideModalOpen(true)
                }}
                className="w-full min-h-[28px] flex items-center gap-2 px-2 py-1 rounded text-left border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-primary)]"
              >
                <HelpCircle className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-up-text)' }} />
                <span>Cẩm Nang Hướng Dẫn 5 Tập (F1)</span>
              </button>
            </div>
          )}
        </div>

        <div className="tv-divider-v" />
        <button
          type="button"
          data-testid="topheader-toggle-sumi-ai-btn"
          onClick={toggleSumiAgentDrawer}
          data-active={sumiAgentOpen}
          className="min-h-[28px] h-[28px] flex items-center gap-1 px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer shrink-0"
          style={{
            backgroundColor: sumiAgentOpen ? '#2962FF' : 'rgba(41, 98, 255, 0.14)',
            borderColor: 'rgba(41, 98, 255, 0.45)',
            color: sumiAgentOpen ? '#FFFFFF' : 'var(--tv-accent-text)',
          }}
          title={`Mở/Thu gọn Hộp Chat Sumi AI (${formatShortcut('J', { mod: true })} · Toàn màn hình ${formatShortcut('J', { mod: true, shift: true })} / ${formatShortcut('C', { alt: true })})`}
        >
          <Bot className="w-3.5 h-3.5 shrink-0" />
          <span className="hidden min-[2200px]:inline">Sumi&nbsp;</span>
          <span>AI</span>
        </button>
      </div>
    </header>
  )
}
