import type {
  ChartPaneConfig,
  GridLayoutKind,
  IndicatorTemplateRecord,
  IntervalKey,
  ReplaySnapshotResponse,
  SavedIndicatorSpec,
} from '../types/market'
import { resolveEffectiveShowVnBands } from '../utils/vnMarket'

export const SETTINGS_SCHEMA_VERSION = 2

export const INDICATOR_COLOR_PALETTE = [
  '#2962FF',
  '#FF9800',
  '#E040FB',
  '#00BCD4',
  '#FBC02D',
  '#26A69A',
  '#EF5350',
  '#AB47BC',
] as const

export interface SyncOptions {
  symbol: boolean
  interval: boolean
  crosshair: boolean
  dateRange: boolean
  drawings: boolean
}

export const DEFAULT_SYNC: SyncOptions = {
  symbol: true,
  interval: false,
  crosshair: true,
  dateRange: false,
  drawings: true,
}

export const LEGACY_SEEDED_V22_TEMPLATE_IDS: ReadonlySet<string> = new Set([
  'tpl_qmv_safe_bottom',
  'tpl_qmv_core_vpa',
  'tpl_qmv_ichimoku_v7',
  'tpl_pa_medio_nukida',
])

export function filterActiveUserIndicatorTemplates(
  templates: ReadonlyArray<IndicatorTemplateRecord> | null | undefined,
): IndicatorTemplateRecord[] {
  return (templates ?? []).filter((tpl) => !LEGACY_SEEDED_V22_TEMPLATE_IDS.has(tpl.id))
}

export type BuiltinSumiV4IndicatorTemplateSpec = Omit<IndicatorTemplateRecord, 'updatedAtMs'>

export const BUILTIN_SUMI_V4_INDICATOR_TEMPLATES: readonly BuiltinSumiV4IndicatorTemplateSpec[] = [
  {
    id: 'builtin_sumi_v4_t0',
    name: '★ T0 · Chuẩn Sumi v4',
    description:
      'Cấu trúc PA × VP60 (M2/M3) & Dòng tiền Hộp đen × Hộp số Slot (Zero-Config)',
    indicators: [
      {
        id: 't0_pa',
        name: 'SUMI_V4_PA_STRUCTURE',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [],
        visible: true,
      },
      {
        id: 't0_fp',
        name: 'SUMI_V4_FLOW_PULSE',
        paneId: 'pane_sumi_v4_flow',
        isMain: false,
        calcParams: [],
        visible: true,
      },
    ],
  },
  {
    id: 'builtin_sumi_v4_t1',
    name: 'T1 · Nến Thuần & Khối Lượng',
    description:
      'Biểu đồ nến sạch chuẩn Price Action kèm Đường MA(20, 50, 200) & Khối lượng MA(5, 20)',
    indicators: [
      {
        id: 't1_ma',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50, 200],
        visible: true,
      },
      {
        id: 't1_vl',
        name: 'VOL',
        paneId: 'pane_vol',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
    ],
  },
  {
    id: 'builtin_sumi_v4_t2',
    name: 'T2 · Mây Ichimoku QMV V7 & RS',
    description:
      'Mây Kumo QMV V7 (6-18-36) + Sức mạnh tương đối vs VNINDEX + Khối lượng',
    indicators: [
      {
        id: 't2_ic',
        name: 'ICHIMOKU',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [6, 18, 36, 18],
        visible: true,
      },
      {
        id: 't2_vl',
        name: 'VOL',
        paneId: 'pane_vol',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
      {
        id: 't2_rs',
        name: 'RS_VNINDEX',
        paneId: 'pane_rs',
        isMain: false,
        calcParams: [20],
        visible: true,
      },
    ],
  },
  {
    id: 'builtin_sumi_v4_t3',
    name: 'T3 · Hộp Đen QMV & Định Giá PIT',
    description:
      'Cấu trúc Sumi v4 PA + Hộp đen QMV Gốc + Cáo–Sói–Thỏ + Định giá P/E PIT 59 cột',
    indicators: [
      {
        id: 't3_pa',
        name: 'SUMI_V4_PA_STRUCTURE',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [],
        visible: true,
      },
      {
        id: 't3_bb',
        name: 'QMV_STOCK_BB',
        paneId: 'pane_qmv_bb',
        isMain: false,
        calcParams: [],
        visible: true,
      },
      {
        id: 't3_am',
        name: 'QMV_ACTIVE_MONEY',
        paneId: 'pane_qmv_am',
        isMain: false,
        calcParams: [],
        visible: true,
      },
      {
        id: 't3_pe',
        name: 'FIN_PE',
        paneId: 'pane_fin_pe',
        isMain: false,
        calcParams: [],
        visible: true,
      },
    ],
  },
  {
    id: 'builtin_sumi_v4_t4',
    name: 'T4 · Intraday & Phái Sinh VN30F1!',
    description:
      'VWAP (±1σ/±2σ) + Cấu trúc Medio Keylevel & Nukida 123BO + Khối lượng phiên',
    indicators: [
      {
        id: 't4_vw',
        name: 'VWAP',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [1, 2],
        visible: true,
      },
      {
        id: 't4_md',
        name: 'PA_MEDIO_KEYLEVEL',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [],
        visible: true,
      },
      {
        id: 't4_nk',
        name: 'PA_NUKIDA_123BO',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [],
        visible: true,
      },
      {
        id: 't4_vl',
        name: 'VOL',
        paneId: 'pane_vol',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
    ],
  },
]

export const DEFAULT_PANES: ChartPaneConfig[] = [
  {
    slotId: 'pane-0',
    ticker: 'HOSE:FPT',
    interval: '1D',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: false,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      {
        id: 'ind_vol_0',
        name: 'VOL',
        paneId: 'pane_vol_0',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
      {
        id: 'ind_ma_qmv_0',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50, 200],
        visible: true,
      },
    ],
  },
  {
    slotId: 'pane-1',
    ticker: 'HOSE:FPT',
    interval: '4h',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: true,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      {
        id: 'ind_vol_1',
        name: 'VOL',
        paneId: 'pane_vol_1',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
      {
        id: 'ind_ma_qmv_1',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50],
        visible: true,
      },
    ],
  },
  {
    slotId: 'pane-2',
    ticker: 'HOSE:FPT',
    interval: '1h',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: true,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      {
        id: 'ind_vol_2',
        name: 'VOL',
        paneId: 'pane_vol_2',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
      {
        id: 'ind_ma_qmv_2',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50],
        visible: true,
      },
    ],
  },
  {
    slotId: 'pane-3',
    ticker: 'HOSE:FPT',
    interval: '15m',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: true,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      {
        id: 'ind_vol_3',
        name: 'VOL',
        paneId: 'pane_vol_3',
        isMain: false,
        calcParams: [5, 20],
        visible: true,
      },
      {
        id: 'ind_ma_qmv_3',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50],
        visible: true,
      },
    ],
  },
]

export function normalizeBootstrappedPanes(params: {
  savedPanes: unknown
  savedSync: unknown
  savedVersion: number
  savedGridLayout: unknown
  savedRightPanelOpen: unknown
  savedBottomDockOpen: unknown
  hydratedInds: SavedIndicatorSpec[][]
  activeReplay: ReplaySnapshotResponse | null
  locationSearch?: string
}): {
  panes: ChartPaneConfig[]
  sync: SyncOptions
  gridLayout: GridLayoutKind
  rightPanelOpen: boolean
  bottomDockOpen: boolean
} {
  const {
    savedPanes,
    savedSync,
    savedVersion,
    savedGridLayout,
    savedRightPanelOpen,
    savedBottomDockOpen,
    hydratedInds,
    activeReplay,
    locationSearch = '',
  } = params

  let panes: ChartPaneConfig[] =
    Array.isArray(savedPanes) && savedPanes.length === 4
      ? (savedPanes as ChartPaneConfig[])
      : DEFAULT_PANES

  panes = panes.map((p, idx) =>
    hydratedInds[idx] && hydratedInds[idx]!.length > 0
      ? { ...p, indicators: hydratedInds[idx]! }
      : p,
  )

  if (!activeReplay?.active) {
    const cleanFallback = panes.find((p) => !p.ticker.startsWith('MÃ ẨN'))?.ticker ?? 'HOSE:FPT'
    panes = panes.map((p) =>
      p.ticker.startsWith('MÃ ẨN')
        ? {
            ...p,
            ticker: cleanFallback,
            showVnBands: resolveEffectiveShowVnBands(
              p.interval,
              cleanFallback,
              p.vnBandsMode,
              p.showVnBands,
            ),
          }
        : p,
    )
  }

  panes = panes.map((p) => {
    const mode = p.vnBandsMode ?? (p.showVnBands === false ? 'off' : 'auto')
    return {
      ...p,
      vnBandsMode: mode,
      showPositionPlanLines: p.showPositionPlanLines ?? true,
      maximizedPaneId: p.maximizedPaneId ?? null,
      showVnBands: resolveEffectiveShowVnBands(p.interval, p.ticker, mode, p.showVnBands),
    }
  })

  let sync: SyncOptions =
    savedVersion >= SETTINGS_SCHEMA_VERSION && savedSync && typeof savedSync === 'object'
      ? { ...DEFAULT_SYNC, ...(savedSync as Partial<SyncOptions>) }
      : DEFAULT_SYNC

  if (savedVersion < SETTINGS_SCHEMA_VERSION) {
    const primaryTicker = panes[0]?.ticker ?? 'HOSE:FPT'
    const mtfIntervals: IntervalKey[] = ['1D', '4h', '1h', '15m']
    panes = panes.map((p, idx) => {
      const nextIv = mtfIntervals[idx] ?? p.interval
      return {
        ...p,
        ticker: primaryTicker,
        interval: nextIv,
        vnBandsMode: 'auto',
        showVnBands: resolveEffectiveShowVnBands(nextIv, primaryTicker, 'auto', true),
      }
    })
    sync = DEFAULT_SYNC
  }

  let gridLayout: GridLayoutKind = (savedGridLayout as GridLayoutKind) ?? '1'
  let rightPanelOpen = typeof savedRightPanelOpen === 'boolean' ? savedRightPanelOpen : true
  let bottomDockOpen = typeof savedBottomDockOpen === 'boolean' ? savedBottomDockOpen : true
  if (locationSearch.includes('detached=1')) {
    const urlParams = new URLSearchParams(locationSearch)
    const dTicker = urlParams.get('ticker')
    const dInterval = urlParams.get('interval') as IntervalKey | null
    gridLayout = '1'
    rightPanelOpen = false
    bottomDockOpen = false
    if (dTicker || dInterval) {
      const t = dTicker || panes[0]!.ticker
      panes = panes.map((p, idx) => {
        if (idx !== 0) return p
        const nextIv = dInterval || p.interval
        return {
          ...p,
          ticker: t,
          interval: nextIv,
          showVnBands: resolveEffectiveShowVnBands(nextIv, t, p.vnBandsMode, p.showVnBands),
        }
      })
    }
  }

  return { panes, sync, gridLayout, rightPanelOpen, bottomDockOpen }
}

export function buildNewPaneIndicatorSpec(
  targetPane: ChartPaneConfig | undefined,
  spec: Omit<SavedIndicatorSpec, 'id'>,
  nowMs = Date.now(),
): SavedIndicatorSpec {
  const sameCount = targetPane ? targetPane.indicators.filter((i) => i.name === spec.name).length : 0
  const nextColor = INDICATOR_COLOR_PALETTE[sameCount % INDICATOR_COLOR_PALETTE.length]

  let calcParams = [...spec.calcParams]
  if ((spec.name === 'EMA' || spec.name === 'MA') && sameCount > 0) {
    const presetPeriods = [20, 50, 200, 10, 100]
    calcParams = [presetPeriods[sameCount % presetPeriods.length]!]
  }

  const styles =
    spec.styles ??
    (spec.isMain
      ? {
          lines: (calcParams.length > 0 ? calcParams : [1]).map((_, idx) => ({
            color: INDICATOR_COLOR_PALETTE[(sameCount + idx) % INDICATOR_COLOR_PALETTE.length],
            size: 1.6,
          })),
        }
      : {
          lines: [
            { color: nextColor, size: 1.5 },
            {
              color: INDICATOR_COLOR_PALETTE[(sameCount + 1) % INDICATOR_COLOR_PALETTE.length],
              size: 1.5,
            },
            {
              color: INDICATOR_COLOR_PALETTE[(sameCount + 2) % INDICATOR_COLOR_PALETTE.length],
              size: 1.5,
            },
          ],
        })

  return {
    ...spec,
    calcParams,
    styles,
    id: `ind_${spec.name}_${nowMs}_${Math.floor(Math.random() * 1000)}`,
  }
}

export function instantiateTemplateIndicators(
  tpl: IndicatorTemplateRecord,
  nowTag = Date.now(),
): SavedIndicatorSpec[] {
  return tpl.indicators.map((ind, idx) => ({
    ...ind,
    collapsed: false,
    visible: true,
    id: `${ind.name.toLowerCase()}_${nowTag}_${idx}`,
    paneId: ind.isMain ? 'candle_pane' : `pane_${ind.name.toLowerCase()}_${nowTag}_${idx}`,
  }))
}

export function togglePaneSubIndicatorCollapsedState(
  pane: ChartPaneConfig,
  specId: string,
): ChartPaneConfig {
  let nextMaximized = pane.maximizedPaneId ?? null
  const nextIndicators = pane.indicators.map((ind) => {
    if (ind.id !== specId || ind.isMain) return ind
    const currentlyCollapsed = Boolean(ind.collapsed) || ind.visible === false
    if (currentlyCollapsed) {
      if (nextMaximized === 'candle_pane') {
        nextMaximized = null
      }
      return { ...ind, collapsed: false, visible: true }
    }
    if (nextMaximized === `pane_${ind.id}`) {
      nextMaximized = null
    }
    return { ...ind, collapsed: true }
  })
  return {
    ...pane,
    maximizedPaneId: nextMaximized,
    indicators: nextIndicators,
  }
}

export function togglePaneSubIndicatorMaximizedState(
  pane: ChartPaneConfig,
  targetKLinePaneId: string,
): ChartPaneConfig {
  const nextMax = pane.maximizedPaneId === targetKLinePaneId ? null : targetKLinePaneId
  const nextIndicators =
    nextMax && nextMax !== 'candle_pane'
      ? pane.indicators.map((ind) =>
          `pane_${ind.id}` === nextMax ? { ...ind, collapsed: false, visible: true } : ind,
        )
      : pane.indicators
  return {
    ...pane,
    maximizedPaneId: nextMax,
    indicators: nextIndicators,
  }
}

export function reorderPaneSubIndicator(
  pane: ChartPaneConfig,
  specId: string,
  dir: 'up' | 'down',
): ChartPaneConfig {
  const subIndices: number[] = []
  pane.indicators.forEach((ind, idx) => {
    if (!ind.isMain && ind.paneId !== 'candle_pane') {
      subIndices.push(idx)
    }
  })
  const subPos = subIndices.findIndex((i) => pane.indicators[i]?.id === specId)
  if (subPos < 0) return pane
  const swapPos = dir === 'up' ? subPos - 1 : subPos + 1
  if (swapPos < 0 || swapPos >= subIndices.length) return pane
  const idxA = subIndices[subPos]!
  const idxB = subIndices[swapPos]!
  const nextIndicators = [...pane.indicators]
  const tmp = nextIndicators[idxA]!
  nextIndicators[idxA] = nextIndicators[idxB]!
  nextIndicators[idxB] = tmp
  return {
    ...pane,
    indicators: nextIndicators,
  }
}

export function applyPaneSubIndicatorCustomHeight(
  pane: ChartPaneConfig,
  specId: string,
  heightPx: number,
): { pane: ChartPaneConfig; changed: boolean } {
  const clamped = Math.max(36, Math.min(480, Math.round(heightPx)))
  if (!Number.isFinite(clamped)) return { pane, changed: false }
  let changed = false
  const nextIndicators = pane.indicators.map((ind) => {
    if (ind.id !== specId || ind.isMain) return ind
    if (ind.paneHeightPx === clamped) return ind
    changed = true
    return { ...ind, paneHeightPx: clamped }
  })
  return {
    pane: changed ? { ...pane, indicators: nextIndicators } : pane,
    changed,
  }
}
