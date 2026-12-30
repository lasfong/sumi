import { create } from 'zustand'
import type {
  ActiveAutonomousCampaignOverlay,
  AutonomousArmedOrderDto,
  AutonomousCampaignDto,
  AutonomousJournalRowDto,
  BacktestChartOverlayState,
  BottomDockTab,
  BrokerStateSnapshot,
  ChartPaneConfig,
  ChartStyleKind,
  CloudSyncActivityState,
  CompanionFocusCard,
  CompanionFocusCardInput,
  CompanionChatSessionSummaryDto,
  CompanionPortfolioOverviewDto,
  CompanionRenderedChatItem,
  CompanionRoutineStatusDto,
  DataStatusResponse,
  DeepLinkPayload,
  ExportedVerdictListItem,
  ExportedVerdictReceipt,
  GridLayoutKind,
  IndicatorTemplateRecord,
  IntervalKey,
  LabToolKey,
  MagnetMode,
  OhlcvBar,
  PersonalForensicsFullReportDto,
  PriceAlertRecord,
  PriceScaleKind,
  PriorityMiniSyncReportDto,
  QmvRealChartSeriesDto,
  RealTradeCampaignDto,
  ReplaySnapshotResponse,
  SavedDrawingRecord,
  SavedIndicatorSpec,
  SavedLayoutRecord,
  SavedReplaySessionRecord,
  SavedScreenRecord,
  StrategyBacktestResponse,
  StrategyPresetSlug,
  SumiAgentViewMode,
  SumiBackupSnapshotSummaryDto,
  SymbolFundamentalsResponse,
  SymbolPlanNoteV1,
  SyncProgressPayload,
  SyncStatusDto,
  ThemeMode,
  TopDownSymbolContextDto,
  UiMode,
  WatchlistGroup,
  WatchlistQuoteSnapshot,
  WeeklyScenarioPlanV1,
  YumekoBridgeStatus,
} from '../types/market'
import * as api from '../api/tauri'
import {
  clampFundamentalsToCausalAsOf,
  fetchQmvRealSeriesSingleFlight,
  normalizeAsOfKey,
  resolveEffectiveCausalAsOf,
  setActiveCausalAsOf,
  setFundamentalsCache,
} from '../utils/indicatorSeriesCache'
import { notifyAlertTriggered, setOsNotificationEnabled } from '../utils/alertSound'
import {
  isSyntheticFormulaTicker,
  resolveCanonicalPlanNoteTicker,
  resolveEffectiveShowVnBands,
  snapPriceToVenueTick,
  timestampMsToIctYmd,
} from '../utils/vnMarket'
import {
  clampVnQuoteTimestampMs,
  isVnExchangeTradingDayYmd,
  lastCompletedVnEodSessionYmd,
} from '../utils/vnSessionClock'
import {
  BUILTIN_SUMI_V4_INDICATOR_TEMPLATES,
  DEFAULT_PANES,
  DEFAULT_SYNC,
  INDICATOR_COLOR_PALETTE,
  LEGACY_SEEDED_V22_TEMPLATE_IDS,
  SETTINGS_SCHEMA_VERSION,
  applyPaneSubIndicatorCustomHeight,
  buildNewPaneIndicatorSpec,
  filterActiveUserIndicatorTemplates,
  instantiateTemplateIndicators,
  normalizeBootstrappedPanes,
  reorderPaneSubIndicator,
  togglePaneSubIndicatorCollapsedState,
  togglePaneSubIndicatorMaximizedState,
  type BuiltinSumiV4IndicatorTemplateSpec,
  type SyncOptions,
} from './indicatorTemplatesCatalog'
import {
  AUTO_EOD_SETTLE_STORAGE_KEY,
  AUTO_SCORECARD_SEAL_STORAGE_KEY,
  DEFAULT_COMPANION_TOP_CARD_HEIGHT,
  DEFAULT_SUMI_AGENT_WIDTH,
  LAYOUT_GEOMETRY_STORAGE_KEY,
  RRG_SCOPE_STORAGE_KEY,
  SCREENER_LAST_FILTER_STORAGE_KEY,
  UI_MODE_CACHE_STORAGE_KEY,
  VN_BOARD_LOT_SHARES,
  applyThemeToDocument,
  buildWorkspaceSettingsPayload,
  clampCompanionLeftWidth,
  clampCompanionTopCardHeight,
  clampSumiAgentDrawerWidth,
  currentViewportSize,
  defaultCompanionLeftWidth,
  defaultSplitBottomDockHeight,
  isCompactViewport,
  mergeIncomingLiveQuoteSnapshot,
  mergeWatchlistSnapshotPreservingLiveQuote,
  parseIctMinutesSinceMidnight,
  persistDeviceLayoutGeometry,
  readCachedRrgScope,
  readCachedScreenerLastFilter,
  readCachedUiMode,
  readDeviceLayoutGeometry,
  readPersistedAutoSettleYmd,
  reconcileQuotesMapWithVnSessionClock,
  resolveEffectiveSplitBottomDockHeight,
  sanitizeRrgScopeCode,
  sanitizeScreenerLastFilterRecord,
  sanitizeSettingsFieldUpdatedAtMs,
  scaleArmedOrderForUserCapital,
  snapQuickLimitOrderToVenue,
  stampSettingsFieldTimestamps,
  writeCachedRrgScope,
  writeCachedScreenerLastFilter,
  writeCachedUiMode,
  writePersistedAutoSettleYmd,
  type CompanionLayoutPreset,
  type DeviceLayoutGeometryV433,
  type ScaledArmedOrderLot,
  type TimezoneMode,
} from './layoutGeometryPersistence'
import {
  DEFAULT_COMPANION_SESSION_KEY,
  computeDeletedSymbolPlanNotes,
  computeUpsertedSymbolPlanNotes,
  isBlindDrillUnrevealedState,
  mergeCompanionRoutineWithUnacknowledgedReminders,
  normalizeCompanionFocusCard,
  normalizeCompanionSessionKey,
  normalizePlanNoteTickerKey,
  resolveBottomDockTabLabRoute,
  resolveDeepLinkTabRoute,
  resolveSymbolPlanNote,
  restorePanesExitingBlindDrill,
  sanitizeSymbolPlanNoteTombstonesMap,
  sanitizeSymbolPlanNotesMap,
} from './companionChatHelpers'

export {
  AUTO_EOD_SETTLE_STORAGE_KEY,
  AUTO_SCORECARD_SEAL_STORAGE_KEY,
  BUILTIN_SUMI_V4_INDICATOR_TEMPLATES,
  DEFAULT_COMPANION_SESSION_KEY,
  DEFAULT_COMPANION_TOP_CARD_HEIGHT,
  DEFAULT_PANES,
  DEFAULT_SUMI_AGENT_WIDTH,
  DEFAULT_SYNC,
  INDICATOR_COLOR_PALETTE,
  LAYOUT_GEOMETRY_STORAGE_KEY,
  LEGACY_SEEDED_V22_TEMPLATE_IDS,
  RRG_SCOPE_STORAGE_KEY,
  SCREENER_LAST_FILTER_STORAGE_KEY,
  UI_MODE_CACHE_STORAGE_KEY,
  buildWorkspaceSettingsPayload,
  clampCompanionLeftWidth,
  clampCompanionTopCardHeight,
  clampSumiAgentDrawerWidth,
  defaultCompanionLeftWidth,
  filterActiveUserIndicatorTemplates,
  isBlindDrillUnrevealedState,
  mergeWatchlistSnapshotPreservingLiveQuote,
  normalizeCompanionFocusCard,
  normalizeCompanionSessionKey,
  normalizePlanNoteTickerKey,
  parseIctMinutesSinceMidnight,
  persistDeviceLayoutGeometry,
  readCachedRrgScope,
  readCachedScreenerLastFilter,
  readCachedUiMode,
  readDeviceLayoutGeometry,
  readPersistedAutoSettleYmd,
  reconcileQuotesMapWithVnSessionClock,
  resolveSymbolPlanNote,
  sanitizeRrgScopeCode,
  sanitizeScreenerLastFilterRecord,
  sanitizeSettingsFieldUpdatedAtMs,
  sanitizeSymbolPlanNoteTombstonesMap,
  sanitizeSymbolPlanNotesMap,
  scaleArmedOrderForUserCapital,
  stampSettingsFieldTimestamps,
  writeCachedRrgScope,
  writeCachedScreenerLastFilter,
  writeCachedUiMode,
  writePersistedAutoSettleYmd,
}
export type {
  BuiltinSumiV4IndicatorTemplateSpec,
  CompanionLayoutPreset,
  DeviceLayoutGeometryV433,
  ScaledArmedOrderLot,
  SyncOptions,
  TimezoneMode,
}

export interface ToastNotice {
  id: string
  kind: 'info' | 'success' | 'warning' | 'error'
  message: string
}

export interface TradePlannerDraft {
  ticker?: string
  side?: 'LONG' | 'SHORT'
  entryPrice?: number
  stopLoss?: number
  targetPrice?: number
  accountEquity?: number
}

export interface PaperBrokerDraft {
  nonce: number
  ticker: string
  side: 'BUY' | 'SELL'
  quantity: number
  price: number
  stopLoss: number | null
  takeProfit: number | null
}

export interface WorkspaceState {
  initialized: boolean
  theme: ThemeMode
  timezoneMode: TimezoneMode
  gridLayout: GridLayoutKind
  sync: SyncOptions
  activeSlotId: string
  panes: ChartPaneConfig[]

  // Drawing rail state
  activeDrawingTool: string | null
  magnetMode: MagnetMode
  drawingsLocked: boolean
  drawingsHidden: boolean
  showVnSessionBreaks: boolean
  drawingsVersion: number
  clearDrawingsNonce: number
  exportPngNonce: number

  // Jump-to-timestamp command & Strategy Backtest / 16-Year Autonomous Inspector chart overlays
  scrollToTimestampCmd: {
    slotId: string
    timestampMs: number
    ticker?: string
    requiredHistoryBars?: number
    nonce: number
  } | null
  backtestOverlay: BacktestChartOverlayState | null
  inspectedAutonomousCampaign: ActiveAutonomousCampaignOverlay | null
  agentBacktestSync: { preset: StrategyPresetSlug; result: StrategyBacktestResponse; nonce: number } | null

  // Panels layout
  rightPanelOpen: boolean
  rightPanelWidth: number
  rightTab: 'watchlist' | 'alerts' | 'objects' | 'copilot' | 'yumeko'
  restoreRightPanelAfterAgent: boolean
  userForcedRightPanelOnZoom: boolean
  autoCollapsedRightPanelForZoom: boolean
  bottomDockOpen: boolean
  bottomDockMaximized: boolean
  bottomDockFullTableMode: boolean
  bottomDockHeight: number
  bottomDockResizedInSession: boolean
  bottomDockTab: BottomDockTab
  userPickedDockTab: boolean

  // Yumeko v3.0 Read-Only Top-Down Bridge & KT01 Evidence (Wave 2)
  yumekoStatus: YumekoBridgeStatus | null
  yumekoAsOf: string | null
  yumekoContext: TopDownSymbolContextDto | null
  yumekoQmvSeries: QmvRealChartSeriesDto | null
  yumekoSeriesVersion: number
  yumekoLoading: boolean
  exportingKt01: boolean
  exportedVerdicts: ExportedVerdictListItem[]
  lastExportedReceipt: ExportedVerdictReceipt | null

  // Wave 4: Compare (+), Fundamentals (DN01/TV) & Saved Screener Presets
  compareTickersBySlot: Record<string, string[]>
  compareVersion: number
  fundamentalsByTicker: Record<string, SymbolFundamentalsResponse>
  fundamentalsVersion: number
  savedScreens: SavedScreenRecord[]

  // Wave 5: Workspace UX Pro (Maximize Pane, Command Palette, Symbol Flags, Indicator Undo/Redo)
  maximizedSlotId: string | null
  commandPaletteOpen: boolean
  symbolFlags: Record<string, string>
  indicatorUndoStack: Array<{ slotId: string; indicators: SavedIndicatorSpec[] }>
  indicatorRedoStack: Array<{ slotId: string; indicators: SavedIndicatorSpec[] }>

  // Modals & Sumi Agent Drawer (M6–M7)
  symbolSearchOpen: boolean
  symbolSearchInitialQuery: string
  indicatorsModalOpen: boolean
  editingIndicator: { slotId: string; indicatorId: string } | null
  tradePlannerOpen: boolean
  tradePlannerDraft: TradePlannerDraft | null
  paperBrokerDraft: PaperBrokerDraft | null
  debriefModalOpen: boolean
  sumiAgentOpen: boolean
  sumiAgentWidth: number
  sumiAgentViewMode: SumiAgentViewMode
  sumiAgentOnboardingOpen: boolean
  activeCompanionSessionKey: string
  companionSessions: CompanionChatSessionSummaryDto[]

  // Watchlists, live quotes, alerts, layouts, data status
  watchlists: WatchlistGroup[]
  activeWatchlistId: string
  quotesMap: Record<string, WatchlistQuoteSnapshot>
  quoteFlashMap: Record<string, { dir: 'up' | 'down'; nonce: number }>
  alerts: PriceAlertRecord[]
  layouts: SavedLayoutRecord[]
  indicatorTemplates: IndicatorTemplateRecord[]
  replaySessions: SavedReplaySessionRecord[]
  dataStatus: DataStatusResponse | null
  syncStatus: SyncStatusDto | null
  cloudSyncActivity: CloudSyncActivityState
  lastCloudAutoSyncedAtMs: number | null
  importingCafeF: boolean
  syncingCatalog: boolean
  syncingEod: boolean
  miniSyncingPriority: boolean
  syncingAllOneClick: boolean
  localBackupSnapshots: SumiBackupSnapshotSummaryDto[]
  chatHydrationNonce: number
  eodSyncProgress: SyncProgressPayload | null
  eodSyncCompletedNonce: number
  eodSyncIncludePitBctc: boolean
  inspectorUseYumekoQmvReal: boolean
  userActualCapitalVnd: number | null
  lastInspectorSimNavVnd: number
  screenerLastFilter: Record<string, unknown> | null
  rrgScope: string
  settingsFieldUpdatedAtMs: Record<string, number>

  // Causal Bar Replay state
  replay: ReplaySnapshotResponse | null
  preBlindDrillState: { slotId: string; ticker: string; interval: IntervalKey; showVnBands: boolean } | null
  replaySelectingCut: boolean
  replayPlaying: boolean
  replayBlindMode: boolean
  replayResetNonce: number
  replaySteppedBar: { bar: ReplaySnapshotResponse['steppedBar']; nonce: number } | null
  replayStepEvent: { ticker: string; barsByInterval: Record<string, OhlcvBar>; nonce: number } | null
  revealedBlindDrawings: {
    slotId: string
    ticker: string
    records: SavedDrawingRecord[]
    nonce: number
  } | null

  // Paper Broker state (synced with active chart & replay)
  broker: BrokerStateSnapshot | null

  // Toast notifications
  toasts: ToastNotice[]

  // Sumi v3.4.0..v4.4.0 Personal Trading Coach, 3-Workspace IA & Lab state
  uiMode: UiMode
  activeLabTool: LabToolKey
  companionWeeklyPlan: WeeklyScenarioPlanV1 | null
  companionCard: CompanionFocusCard
  companionCardExpanded: boolean
  companionLeftWidth: number | null
  companionTopCardHeight: number
  companionPreset: CompanionLayoutPreset
  companionPrePresetSnapshot: {
    leftWidth: number | null
    topCardHeight: number
    cardExpanded: boolean
  } | null
  leftRailCollapsed: boolean
  proZenMode: boolean
  proZenRestoreSnapshot: {
    leftRailCollapsed: boolean
    bottomDockOpen: boolean
    rightPanelOpen: boolean
    sumiAgentOpen: boolean
  } | null
  sumiAgentPreWideWidth: number | null
  helpGuideModalOpen: boolean
  activeGuideId: string
  realPortfolioOverview: CompanionPortfolioOverviewDto | null
  personalForensics: PersonalForensicsFullReportDto | null
  companionRoutineStatus: CompanionRoutineStatusDto | null
  companionHydrating: boolean
  inspectedRealCampaign: RealTradeCampaignDto | null
  syncingRealPortfolio: boolean
  lastPostAtcPersonalSyncDate: string | null
  lastAutonomousEodSettleDate: string | null
  lastAutonomousScorecardSealDate: string | null
  lastAutoDailyBackupCheckAtMs: number
  companionChatMessages: CompanionRenderedChatItem[]
  symbolPlanNotes: Record<string, SymbolPlanNoteV1>
  symbolPlanNoteTombstones: Record<string, number>
  pendingAgentQuickPrompt: { prompt: string; nonce: number } | null

  // Actions
  bootstrap: (options?: { skipStartupTimers?: boolean }) => Promise<void>
  setTheme: (theme: ThemeMode) => void
  toggleTheme: () => void
  setTimezoneMode: (tz: TimezoneMode) => void
  setGridLayout: (layout: GridLayoutKind) => void
  setSyncOption: (key: keyof SyncOptions, value: boolean) => void
  setActiveSlotId: (slotId: string) => void

  setActiveTicker: (ticker: string, slotId?: string) => void
  setActiveInterval: (interval: IntervalKey, slotId?: string) => void
  setActiveChartStyle: (style: ChartStyleKind) => void
  setActivePriceScale: (scale: PriceScaleKind) => void
  togglePaneAdjustment: (slotId?: string) => void
  toggleActiveVnBands: () => void
  togglePaneVnBands: (paneId: string) => void
  togglePanePositionPlanLines: (paneId: string) => void
  toggleSubPaneCollapsed: (paneId: string, specId: string) => void
  toggleChartSubPaneMaximized: (paneId: string, targetKLinePaneId: string) => void
  moveSubPaneIndicator: (paneId: string, specId: string, dir: 'up' | 'down') => void
  setSubPaneCustomHeight: (paneId: string, specId: string, heightPx: number) => void
  toggleActiveCountdown: () => void

  addIndicatorToActivePane: (spec: Omit<SavedIndicatorSpec, 'id'>, slotId?: string) => void
  updateIndicatorInActivePane: (id: string, patch: Partial<SavedIndicatorSpec>, slotId?: string) => void
  removeIndicatorFromActivePane: (id: string, slotId?: string) => void
  undoIndicatorChange: () => boolean
  redoIndicatorChange: () => boolean
  openIndicatorSettings: (slotId: string, indicatorId: string) => void
  closeIndicatorSettings: () => void
  toggleMaximizeSlot: (slotId?: string) => void
  setCommandPaletteOpen: (open: boolean) => void

  setActiveDrawingTool: (tool: string | null) => void
  setMagnetMode: (mode: MagnetMode) => void
  toggleDrawingsLocked: () => void
  toggleDrawingsHidden: () => void
  toggleVnSessionBreaks: () => void
  bumpDrawingsVersion: () => void
  triggerClearDrawings: () => void
  triggerExportPng: () => void

  scrollActiveChartToTimestamp: (timestampMs: number, requiredHistoryBars?: number) => void
  setBacktestOverlay: (overlay: BacktestChartOverlayState | null) => void
  inspectAutonomousJournalEntry: (
    entry: AutonomousJournalRowDto,
    campaign: AutonomousCampaignDto,
    events: AutonomousJournalRowDto[],
    profileId?: string,
  ) => void
  stepAutonomousCampaignEvent: (delta: -1 | 1, preferredSlotId?: string) => void
  clearAutonomousCampaignOverlay: () => void
  setAgentBacktestSync: (preset: StrategyPresetSlug, result: StrategyBacktestResponse) => void
  toggleBacktestOverlayVisible: () => void
  submitQuickLimitOrder: (
    ticker: string,
    interval: IntervalKey,
    side: 'BUY' | 'SELL',
    price: number,
  ) => Promise<void>
  handoffArmedOrderToPaperBroker: (
    ord: AutonomousArmedOrderDto,
    simNavOverrideVnd?: number,
  ) => Promise<void>
  setEodSyncIncludePitBctc: (enabled: boolean) => void
  setInspectorUseYumekoQmvReal: (enabled: boolean) => void
  setUserActualCapitalVnd: (vnd: number | null) => void
  setLastInspectorSimNavVnd: (navVnd: number) => void
  setScreenerLastFilter: (filter: Record<string, unknown>) => void
  setRrgScope: (scope: string) => void
  scheduleCloudAutoPush: () => void
  checkAndAutoPullCloudIfNewer: (options?: { force?: boolean }) => Promise<boolean>
  handleBackendCloudSyncPulledEvent: (
    payload?: { merged?: boolean; syncedAtMs?: number } | null,
  ) => Promise<void>
  flushPendingWritesBeforeUnload: () => Promise<boolean>
  submitQuickBracket: (kind: 'sl' | 'tp', rawPrice: number) => Promise<void>

  setRightPanelOpen: (open: boolean) => void
  setRightPanelWidth: (width: number) => void
  setRightTab: (tab: 'watchlist' | 'alerts' | 'objects' | 'copilot' | 'yumeko') => void
  setBottomDockOpen: (open: boolean) => void
  toggleBottomDock: () => void
  setBottomDockMaximized: (max: boolean) => void
  toggleBottomDockMaximized: () => void
  setBottomDockFullTableMode: (full: boolean) => void
  toggleBottomDockFullTableMode: () => void
  setBottomDockHeight: (height: number) => void
  setBottomDockTab: (tab: BottomDockTab) => void
  setSumiAgentOpen: (open: boolean) => void
  toggleSumiAgentDrawer: () => void
  setSumiAgentWidth: (width: number) => void
  setSumiAgentViewMode: (mode: SumiAgentViewMode) => void
  toggleSumiAgentFullscreen: () => void
  setSumiAgentOnboardingOpen: (open: boolean) => void
  openSumiAgentOnboarding: () => void
  setActiveCompanionSessionKey: (sessionKey: string) => void
  setCompanionSessions: (sessions: CompanionChatSessionSummaryDto[]) => void
  submitQuickAskToSumiAgent: (prompt?: string, openFullscreen?: boolean) => void
  consumePendingAgentQuickPrompt: () => { prompt: string; nonce: number } | null
  upsertSymbolPlanNote: (
    input: Omit<SymbolPlanNoteV1, 'updatedAtMs'> & { updatedAtMs?: number },
  ) => void
  deleteSymbolPlanNote: (ticker: string) => void

  // Yumeko Top-Down Bridge & Deep-Link actions (Wave 2)
  refreshYumekoStatus: () => Promise<void>
  setYumekoAsOf: (asOf: string | null) => void
  loadYumekoForActiveTicker: () => Promise<void>
  exportActiveKt01Verdict: (copyToYumekoDropzone?: boolean) => Promise<ExportedVerdictReceipt | null>
  refreshExportedVerdicts: () => Promise<void>
  applyDeepLink: (payload: DeepLinkPayload) => void

  openSymbolSearch: (initialQuery?: string) => void
  closeSymbolSearch: () => void
  setIndicatorsModalOpen: (open: boolean) => void
  openTradePlanner: (draft?: TradePlannerDraft) => void
  closeTradePlanner: () => void
  setDebriefModalOpen: (open: boolean) => void

  setActiveWatchlistId: (id: string) => void
  refreshWatchlistQuotes: (pullOnline?: boolean) => Promise<void>
  notifySymbolBarsRefreshed: (tickers: string[]) => Promise<void>
  runPriorityMiniSync: (
    onlyIfStale?: boolean,
    silent?: boolean,
  ) => Promise<PriorityMiniSyncReportDto | null>
  syncAllDataOneClick: () => Promise<void>
  refreshBackupSnapshots: () => Promise<void>
  createFullLocalBackupNow: () => Promise<SumiBackupSnapshotSummaryDto | null>
  restoreLocalBackupNow: (snapshotId: string) => Promise<boolean>
  bumpChatHydrationNonce: () => void
  applyLiveQuote: (quote: {
    ticker: string
    exchange: string
    symbol: string
    last_price: number | null
    prev_close: number | null
    change: number | null
    change_percent: number | null
    volume: number | null
    open?: number | null
    high?: number | null
    low?: number | null
    bid?: number | null
    ask?: number | null
    timestamp_ms: number
  }) => void
  addSymbolToWatchlist: (ticker: string) => Promise<void>
  removeSymbolFromWatchlist: (ticker: string) => Promise<void>
  createNewWatchlist: (name: string) => Promise<void>
  createWatchlistWithSymbols: (name: string, tickers: string[]) => Promise<void>
  renameWatchlist: (id: string, name: string) => Promise<void>
  deleteWatchlistById: (id: string) => Promise<void>
  reorderWatchlistSymbols: (watchlistId: string, tickers: string[]) => Promise<void>
  setSymbolFlag: (ticker: string, color: string | null) => Promise<void>

  // Wave 4 actions: Compare (+), Fundamentals & Saved Screener Presets
  addCompareTicker: (ticker: string, slotId?: string) => void
  removeCompareTicker: (ticker: string, slotId?: string) => void
  clearCompareTickers: (slotId?: string) => void
  loadFundamentalsForTicker: (
    ticker: string,
    asOf?: string | null,
  ) => Promise<SymbolFundamentalsResponse | null>
  refreshSavedScreens: () => Promise<void>
  saveScreenerPreset: (name: string, filterJson: Record<string, unknown>, id?: string) => Promise<void>
  deleteScreenerPreset: (id: string) => Promise<void>

  createNewAlert: (
    ticker: string,
    condition: string,
    targetPrice: number,
    message: string,
    opts?: {
      alertKind?: 'price' | 'drawing' | 'indicator'
      interval?: IntervalKey | null
      paramsJson?: Record<string, unknown> | null
      soundEnabled?: boolean
      frequency?: 'once' | 'once_per_bar_close'
      cooldownBars?: number
    },
  ) => Promise<void>
  updateExistingAlert: (params: {
    id: string
    condition?: string
    targetPrice?: number
    message?: string
    frequency?: 'once' | 'once_per_bar_close'
    cooldownBars?: number
    rearm?: boolean
  }) => Promise<void>
  toggleAlert: (id: string, status: string) => Promise<void>
  removeAlert: (id: string) => Promise<void>
  checkLiveBarAlerts: (ticker: string, interval: IntervalKey) => Promise<void>
  scanAllWatchlistAlerts: (silent?: boolean) => Promise<PriceAlertRecord[]>

  saveCurrentIndicatorTemplate: (name: string, description?: string) => Promise<void>
  applyIndicatorTemplate: (tpl: IndicatorTemplateRecord) => void
  deleteIndicatorTemplate: (id: string) => Promise<void>

  saveCurrentLayout: (name: string) => Promise<void>
  applySavedLayout: (layout: SavedLayoutRecord) => void
  deleteSavedLayout: (id: string) => Promise<void>

  toggleOfflineMode: () => Promise<void>
  importCafeFDirectory: (dir: string, includeRaw?: boolean) => Promise<void>
  refreshSyncStatus: () => Promise<void>
  syncVnUniverseCatalog: () => Promise<void>
  syncUniverseEod: (
    scope?: string,
    maxSymbols?: number,
    syncPitBctc?: boolean | null,
  ) => Promise<void>

  // Replay actions
  setReplaySelectingCut: (selecting: boolean) => void
  setReplayBlindMode: (blind: boolean) => void
  startReplay: (cutTimestampMs?: number | null) => Promise<void>
  startRandomBlindDrill: (theme?: string) => Promise<void>
  startCampaignDojoBlindDrill: (
    campaign: AutonomousCampaignDto,
    signalTimestampMs?: number | null,
  ) => Promise<void>
  revealBlindDrill: () => Promise<void>
  stepReplay: (delta: number) => Promise<void>
  jumpReplay: (targetTimestampMs: number) => Promise<void>
  setReplaySpeed: (mult: number) => Promise<void>
  setReplayPlaying: (playing: boolean) => void
  stopReplay: () => Promise<void>
  saveCurrentReplaySession: (name: string) => Promise<void>
  resumeSavedReplaySession: (id: string) => Promise<void>
  deleteSavedReplaySession: (id: string) => Promise<void>
  applyRemoteReplaySync: (payload: {
    action: 'start' | 'step' | 'jump' | 'stop'
    snapshot?: ReplaySnapshotResponse | null
  }) => void

  // Broker actions
  refreshBroker: () => Promise<void>
  setBrokerSnapshot: (snap: BrokerStateSnapshot) => void

  // Toast helpers
  pushToast: (kind: ToastNotice['kind'], message: string) => void
  dismissToast: (id: string) => void

  // Sumi v3.4.0..v4.4.0 Personal Coach, 3-Workspace IA & Lab actions
  setUiMode: (mode: UiMode) => void
  setActiveLabTool: (tool: LabToolKey) => void
  openLabTool: (tool: LabToolKey) => void
  setCompanionCard: (card: CompanionFocusCardInput) => void
  setCompanionCardExpanded: (expanded: boolean) => void
  setCompanionLeftWidth: (width: number | null) => void
  resetCompanionLeftWidth: () => void
  setCompanionTopCardHeight: (height: number) => void
  resetCompanionTopCardHeight: () => void
  setCompanionPreset: (preset: CompanionLayoutPreset) => void
  toggleCompanionFocusAi: () => void
  toggleZenChartMode: () => void
  setLeftRailCollapsed: (collapsed: boolean) => void
  toggleSumiAgentWideReader: () => void
  clampGeometryToViewport: (viewportW: number, viewportH: number) => void
  setHelpGuideModalOpen: (open: boolean, guideId?: string) => void
  setCompanionChatMessages: (
    updater:
      | CompanionRenderedChatItem[]
      | ((prev: CompanionRenderedChatItem[]) => CompanionRenderedChatItem[]),
  ) => void
  refreshCompanionData: (dispatchDueNotifications?: boolean) => Promise<boolean>
  dismissDueCompanionReminder: (reminderId: string) => Promise<void>
  syncRealPortfolioNow: (forceFull?: boolean) => Promise<void>
  maybeRunPostAtcPersonalFillSync: () => Promise<boolean>
  maybeRunAutonomousPostAtcSettle: (reason: 'startup' | 'interval_60s') => Promise<boolean>
  completeDojoPracticeSession: () => Promise<void>
  inspectRealCampaignOnChart: (campaign: RealTradeCampaignDto | null) => void
  startRealCampaignDojoReplay: (canonicalTicker: string, entryDate: string) => Promise<void>
}

export const CLOUD_AUTO_PUSH_DEBOUNCE_MS = 2_500
export const CLOUD_REMOTE_CHECK_COOLDOWN_MS = 45_000

let persistTimer: number | null = null
let pendingSettingsDirty = false
let pendingCloudAutoPushTimer: ReturnType<typeof setTimeout> | null = null
let pendingCloudAutoPushQueuedAfterInFlight = false
let cloudSyncInFlight = false
let lastCloudRemoteCheckAtMs = 0
let startupCloudSyncTimer: number | null = null
const lastFlashTsByTicker = new Map<string, number>()
const announcedDueReminderKeys = new Set<string>()
const dismissedDueReminderIds = new Set<string>()

function isDetachedAuxWindow(): boolean {
  return typeof window !== 'undefined' && Boolean(window.location?.search?.includes('detached=1'))
}

function cancelPendingPersistSettings(): void {
  pendingSettingsDirty = false
  if (persistTimer !== null) {
    if (typeof window !== 'undefined' && typeof window.clearTimeout === 'function') {
      window.clearTimeout(persistTimer)
    } else {
      clearTimeout(persistTimer)
    }
    persistTimer = null
  }
}

async function flushPendingPersistSettings(state: WorkspaceState): Promise<void> {
  if (persistTimer === null && !pendingSettingsDirty) return
  cancelPendingPersistSettings()
  if (isDetachedAuxWindow()) return
  await api.saveWorkspaceSettings(buildWorkspaceSettingsPayload(state)).catch(() => {})
}

function schedulePersistSettings(state: WorkspaceState): void {
  // Detached auxiliary monitor windows don't overwrite the main workstation layout
  if (isDetachedAuxWindow()) return
  cancelPendingPersistSettings()
  pendingSettingsDirty = true
  if (typeof window === 'undefined' || typeof window.setTimeout !== 'function') return
  persistTimer = window.setTimeout(() => {
    persistTimer = null
    pendingSettingsDirty = false
    const latestState = useWorkspaceStore?.getState ? useWorkspaceStore.getState() : state
    void api.saveWorkspaceSettings(buildWorkspaceSettingsPayload(latestState))
  }, 350)
}

function cancelPendingCloudAutoPushTimer(): void {
  if (pendingCloudAutoPushTimer !== null) {
    clearTimeout(pendingCloudAutoPushTimer)
    pendingCloudAutoPushTimer = null
  }
}

function canAutoPushCloudNow(state: {
  dataStatus: DataStatusResponse | null
  syncStatus: SyncStatusDto | null
  replay: ReplaySnapshotResponse | null
}): boolean {
  if (isDetachedAuxWindow()) return false
  if (!api.isTauriRuntime()) return false
  if (state.dataStatus?.offlineMode) return false
  if (state.syncStatus?.doraemiTransport?.readyForCloudPush !== true) return false
  if (isBlindDrillUnrevealedState(state.replay)) return false
  return true
}

export function resetCloudAutoSyncRuntimeForTests(): void {
  cancelPendingPersistSettings()
  cancelPendingCloudAutoPushTimer()
  pendingCloudAutoPushQueuedAfterInFlight = false
  cloudSyncInFlight = false
  lastCloudRemoteCheckAtMs = 0
  if (startupCloudSyncTimer !== null) {
    if (typeof window !== 'undefined' && typeof window.clearTimeout === 'function') {
      window.clearTimeout(startupCloudSyncTimer)
    } else {
      clearTimeout(startupCloudSyncTimer)
    }
    startupCloudSyncTimer = null
  }
}

let inFlightBrokerKey: string | null = null
let inFlightBrokerPromise: Promise<void> | null = null
const inFlightFundamentalsByKey = new Map<string, Promise<SymbolFundamentalsResponse | null>>()
let yumekoRequestSeq = 0
let brokerRequestSeq = 0
let pendingBarsRefreshedTimer: ReturnType<typeof setTimeout> | null = null
let pendingActiveTickerEnrichTimer: ReturnType<typeof setTimeout> | null = null
let pendingActiveTickerEnrichTargetKey: string | null = null
let startupMiniSyncTimer: number | null = null
let startupScreenerPrewarmTimer: number | null = null
let autonomousPostAtcSettleInFlight = false
const pendingBarsRefreshedTickers = new Set<string>()
const pendingBarsRefreshedResolvers: Array<() => void> = []

export function cancelPendingActiveTickerEnrichment(): void {
  if (pendingActiveTickerEnrichTimer !== null) {
    clearTimeout(pendingActiveTickerEnrichTimer)
    pendingActiveTickerEnrichTimer = null
  }
  pendingActiveTickerEnrichTargetKey = null
}

export function hasPendingActiveTickerEnrich(targetKey?: string | null): boolean {
  if (pendingActiveTickerEnrichTimer === null) return false
  if (!targetKey) return true
  return pendingActiveTickerEnrichTargetKey === targetKey
}

/**
 * Resolves the effective active chart slot across all 3 workspaces (`🧭 Hôm Nay`, `📈 Phân Tích`, `🧪 Luyện Tập`)
 * and `Blind Dojo`: whenever `uiMode !== 'pro'` (single-pane `panes[0]` rendered) OR an active `Blind Dojo` drill
 * is running, strictly locks to `'pane-0'` so TopHeader, Modals, and PaperBroker never mutate a hidden slot (`[P0-03]`).
 */
export function resolveEffectiveActiveSlotId(state: {
  uiMode: UiMode
  activeSlotId: string
  replay?: ReplaySnapshotResponse | null
}): string {
  if (state.uiMode !== 'pro') {
    return 'pane-0'
  }
  if (state.replay?.active && state.replay.blindDrill?.enabled) {
    return 'pane-0'
  }
  return state.activeSlotId || 'pane-0'
}

const OFFLINE_MODE_REFRESH_TOAST_VI =
  'Đang ở chế độ Ngoại tuyến — hãy tắt Ngoại tuyến trên thanh trên cùng để làm mới dữ liệu'

function isViewportUnder1600(): boolean {
  return typeof window !== 'undefined' && window.innerWidth > 0 && window.innerWidth < 1600
}

function isZoomCompactViewport(viewportW: number, viewportH: number): boolean {
  return (viewportW > 0 && viewportW < 800) || (viewportH > 0 && viewportH < 460)
}

function isZoomCompactCurrentViewport(): boolean {
  if (typeof window === 'undefined') return false
  return isZoomCompactViewport(window.innerWidth, window.innerHeight)
}

const initialDeviceGeom = readDeviceLayoutGeometry()
const initialZoomCompact = isZoomCompactCurrentViewport()

export const useWorkspaceStore = create<WorkspaceState>((set, get) => ({
  initialized: false,
  theme: 'dark',
  timezoneMode: 'auto',
  gridLayout: '1',
  sync: DEFAULT_SYNC,
  activeSlotId: 'pane-0',
  panes: DEFAULT_PANES,

  activeDrawingTool: null,
  magnetMode: 'weak_magnet',
  drawingsLocked: false,
  drawingsHidden: false,
  showVnSessionBreaks: true,
  drawingsVersion: 0,
  clearDrawingsNonce: 0,
  exportPngNonce: 0,

  scrollToTimestampCmd: null,
  backtestOverlay: null,
  inspectedAutonomousCampaign: null,
  agentBacktestSync: null,

  rightPanelOpen: !initialZoomCompact,
  rightPanelWidth: 288,
  rightTab: 'watchlist',
  restoreRightPanelAfterAgent: false,
  userForcedRightPanelOnZoom: false,
  autoCollapsedRightPanelForZoom: initialZoomCompact,
  bottomDockOpen: true,
  bottomDockMaximized: false,
  bottomDockFullTableMode: false,
  bottomDockHeight: defaultSplitBottomDockHeight(
    typeof window !== 'undefined' && window.innerHeight > 0 ? window.innerHeight : 900,
  ),
  bottomDockResizedInSession: false,
  bottomDockTab: 'real_portfolio',
  userPickedDockTab: false,

  yumekoStatus: null,
  yumekoAsOf: null,
  yumekoContext: null,
  yumekoQmvSeries: null,
  yumekoSeriesVersion: 0,
  yumekoLoading: false,
  exportingKt01: false,
  exportedVerdicts: [],
  lastExportedReceipt: null,

  compareTickersBySlot: {},
  compareVersion: 0,
  fundamentalsByTicker: {},
  fundamentalsVersion: 0,
  savedScreens: [],

  maximizedSlotId: null,
  commandPaletteOpen: false,
  symbolFlags: {},
  indicatorUndoStack: [],
  indicatorRedoStack: [],

  symbolSearchOpen: false,
  symbolSearchInitialQuery: '',
  indicatorsModalOpen: false,
  editingIndicator: null,
  tradePlannerOpen: false,
  tradePlannerDraft: null,
  paperBrokerDraft: null,
  debriefModalOpen: false,
  sumiAgentOpen: false,
  sumiAgentWidth: initialDeviceGeom.sumiAgentWidth,
  sumiAgentViewMode: 'drawer',
  sumiAgentOnboardingOpen: false,
  activeCompanionSessionKey: DEFAULT_COMPANION_SESSION_KEY,
  companionSessions: [],

  watchlists: [],
  activeWatchlistId: 'wl_qmv30',
  quotesMap: {},
  quoteFlashMap: {},
  alerts: [],
  layouts: [],
  indicatorTemplates: [],
  replaySessions: [],
  dataStatus: null,
  syncStatus: null,
  cloudSyncActivity: 'idle',
  lastCloudAutoSyncedAtMs: null,
  importingCafeF: false,
  syncingCatalog: false,
  syncingEod: false,
  miniSyncingPriority: false,
  syncingAllOneClick: false,
  localBackupSnapshots: [],
  chatHydrationNonce: 0,
  eodSyncProgress: null,
  eodSyncCompletedNonce: 0,
  eodSyncIncludePitBctc: false,
  inspectorUseYumekoQmvReal: true,
  userActualCapitalVnd: null,
  lastInspectorSimNavVnd: 8_245_778_217,
  screenerLastFilter: readCachedScreenerLastFilter(),
  rrgScope: readCachedRrgScope(),
  settingsFieldUpdatedAtMs: {},

  replay: null,
  preBlindDrillState: null,
  replaySelectingCut: false,
  replayPlaying: false,
  replayBlindMode: true,
  replayResetNonce: 0,
  replaySteppedBar: null,
  replayStepEvent: null,
  revealedBlindDrawings: null,

  broker: null,
  toasts: [],

  uiMode: readCachedUiMode(),
  activeLabTool: 'dojo_t2',
  companionWeeklyPlan: null,
  companionCard: 'plan',
  companionCardExpanded: true,
  companionLeftWidth: initialDeviceGeom.companionLeftWidth,
  companionTopCardHeight: initialDeviceGeom.companionTopCardHeight,
  companionPreset: 'balanced',
  companionPrePresetSnapshot: null,
  leftRailCollapsed: initialDeviceGeom.leftRailCollapsed,
  proZenMode: false,
  proZenRestoreSnapshot: null,
  sumiAgentPreWideWidth: null,
  helpGuideModalOpen: false,
  activeGuideId: 'guide_01',
  realPortfolioOverview: null,
  personalForensics: null,
  companionRoutineStatus: null,
  companionHydrating: false,
  inspectedRealCampaign: null,
  syncingRealPortfolio: false,
  lastPostAtcPersonalSyncDate: null,
  lastAutonomousEodSettleDate: readPersistedAutoSettleYmd(AUTO_EOD_SETTLE_STORAGE_KEY),
  lastAutonomousScorecardSealDate: readPersistedAutoSettleYmd(AUTO_SCORECARD_SEAL_STORAGE_KEY),
  lastAutoDailyBackupCheckAtMs: 0,
  companionChatMessages: [],
  symbolPlanNotes: {},
  symbolPlanNoteTombstones: {},
  pendingAgentQuickPrompt: null,

  bootstrap: async (options) => {
    try {
      const [boot, status, activeReplay, syncStatus] = await Promise.all([
        api.loadWorkspaceBootstrap(),
        api.getDataStatus(),
        api.replayGetState().catch(() => null),
        api.syncGetStatus().catch(() => null),
      ])
      const saved = boot.settings ?? {}
      const theme: ThemeMode = saved.theme === 'light' ? 'light' : 'dark'
      applyThemeToDocument(theme)
      const timezoneMode: TimezoneMode =
        saved.timezoneMode === 'Asia/Ho_Chi_Minh' || saved.timezoneMode === 'Etc/UTC'
          ? saved.timezoneMode
          : 'auto'

      const savedVersion = typeof saved.settingsVersion === 'number' ? saved.settingsVersion : 1
      const rawPanes: ChartPaneConfig[] =
        Array.isArray(saved.panes) && saved.panes.length === 4
          ? (saved.panes as ChartPaneConfig[])
          : DEFAULT_PANES
      const hydratedInds = await Promise.all(
        rawPanes.map((p) => api.getPaneIndicators(p.slotId).catch(() => [])),
      )
      const { panes, sync, gridLayout, rightPanelOpen, bottomDockOpen } =
        normalizeBootstrappedPanes({
          savedPanes: saved.panes,
          savedSync: saved.sync,
          savedVersion,
          savedGridLayout: saved.gridLayout,
          savedRightPanelOpen: saved.rightPanelOpen,
          savedBottomDockOpen: saved.bottomDockOpen,
          hydratedInds,
          activeReplay,
          locationSearch: typeof window !== 'undefined' ? window.location.search : '',
        })

      const watchlists = boot.watchlists
      const activeWatchlistId =
        typeof saved.activeWatchlistId === 'string' && watchlists.some((w) => w.id === saved.activeWatchlistId)
          ? saved.activeWatchlistId
          : (watchlists[0]?.id ?? 'wl_vn30')

      const zoomCompactBoot = isZoomCompactCurrentViewport() && !get().userForcedRightPanelOnZoom
      set({
        initialized: true,
        theme,
        timezoneMode,
        gridLayout,
        sync,
        activeSlotId: typeof saved.activeSlotId === 'string' ? saved.activeSlotId : 'pane-0',
        panes,
        rightPanelOpen: zoomCompactBoot ? false : rightPanelOpen,
        autoCollapsedRightPanelForZoom: zoomCompactBoot && rightPanelOpen,
        rightPanelWidth: typeof saved.rightPanelWidth === 'number' ? saved.rightPanelWidth : 288,
        bottomDockOpen,
        bottomDockHeight: resolveEffectiveSplitBottomDockHeight({
          persistedOrCurrentHeight:
            typeof saved.bottomDockHeight === 'number' ? saved.bottomDockHeight : null,
          viewportH:
            typeof window !== 'undefined' && window.innerHeight > 0 ? window.innerHeight : 900,
          userResizedInCurrentSession: get().bottomDockResizedInSession,
        }),
        bottomDockTab: (() => {
          const rawTab = saved.bottomDockTab as BottomDockTab | undefined
          if (rawTab === 'real_portfolio' || rawTab === 'screener' || rawTab === 'breadth') {
            return rawTab
          }
          if (rawTab === 'paper' && activeReplay?.active) {
            return 'paper'
          }
          return 'real_portfolio'
        })(),
        watchlists,
        activeWatchlistId,
        alerts: boot.alerts,
        layouts: boot.layouts,
        indicatorTemplates: filterActiveUserIndicatorTemplates(boot.indicatorTemplates),
        replaySessions: boot.replaySessions ?? [],
        symbolFlags: Object.fromEntries(
          (boot.symbolFlags ?? []).map((f) => [f.ticker.trim().toUpperCase(), f.color]),
        ),
        showVnSessionBreaks:
          typeof saved.showVnSessionBreaks === 'boolean' ? saved.showVnSessionBreaks : true,
        userActualCapitalVnd:
          typeof saved.userActualCapitalVnd === 'number' &&
          Number.isFinite(saved.userActualCapitalVnd) &&
          saved.userActualCapitalVnd > 0
            ? Math.round(saved.userActualCapitalVnd)
            : null,
        eodSyncIncludePitBctc:
          typeof saved.eodSyncIncludePitBctc === 'boolean' ? saved.eodSyncIncludePitBctc : false,
        inspectorUseYumekoQmvReal:
          typeof saved.inspectorUseYumekoQmvReal === 'boolean'
            ? saved.inspectorUseYumekoQmvReal
            : true,
        uiMode: (() => {
          const nextMode: UiMode =
            saved.uiMode === 'pro' || saved.uiMode === 'lab' ? saved.uiMode : 'companion'
          writeCachedUiMode(nextMode)
          return nextMode
        })(),
        activeLabTool: (() => {
          const rawLab = saved.activeLabTool as LabToolKey | undefined
          return rawLab === 'dojo_t2' ||
            rawLab === 'arena' ||
            rawLab === 'wfo' ||
            rawLab === 'autonomous_16y' ||
            rawLab === 'scorecard' ||
            rawLab === 'ai_skill_lab'
            ? rawLab
            : 'dojo_t2'
        })(),
        companionCard: normalizeCompanionFocusCard(saved.companionCard),
        symbolPlanNotes: sanitizeSymbolPlanNotesMap(saved.symbolPlanNotes),
        symbolPlanNoteTombstones: sanitizeSymbolPlanNoteTombstonesMap(
          saved.symbolPlanNoteTombstones,
        ),
        screenerLastFilter: (() => {
          const fromSaved = sanitizeScreenerLastFilterRecord(saved.screenerLastFilter)
          if (fromSaved) {
            writeCachedScreenerLastFilter(fromSaved)
            return fromSaved
          }
          return readCachedScreenerLastFilter()
        })(),
        rrgScope: (() => {
          const fromSaved = sanitizeRrgScopeCode(saved.rrgScope)
          if (fromSaved) {
            writeCachedRrgScope(fromSaved)
            return fromSaved
          }
          return readCachedRrgScope()
        })(),
        settingsFieldUpdatedAtMs: sanitizeSettingsFieldUpdatedAtMs(saved.settingsFieldUpdatedAtMs),
        dataStatus: status,
        syncStatus,
        cloudSyncActivity: status.offlineMode
          ? 'offline'
          : syncStatus?.doraemiTransport?.readyForCloudPush &&
              (syncStatus.lastSyncedAtMs || get().lastCloudAutoSyncedAtMs)
            ? 'synced'
            : get().cloudSyncActivity === 'syncing' || get().cloudSyncActivity === 'checking'
              ? get().cloudSyncActivity
              : 'idle',
        lastCloudAutoSyncedAtMs: get().lastCloudAutoSyncedAtMs ?? syncStatus?.lastSyncedAtMs ?? null,
        replay: activeReplay?.active ? activeReplay : null,
      })

      if (savedVersion < SETTINGS_SCHEMA_VERSION) {
        schedulePersistSettings(get())
      }

      await Promise.all([
        get().refreshWatchlistQuotes(false),
        get().refreshBroker(),
        get().refreshYumekoStatus(),
        get().loadYumekoForActiveTicker(),
        get().refreshExportedVerdicts(),
        get().refreshCompanionData(false),
        get().refreshBackupSnapshots(),
        api
          .getAlertDeliveryConfig()
          .then((cfg) => setOsNotificationEnabled(Boolean(cfg.osNotificationEnabled)))
          .catch(() => {}),
      ])

      if (typeof window !== 'undefined' && !options?.skipStartupTimers) {
        if (startupCloudSyncTimer !== null) {
          window.clearTimeout(startupCloudSyncTimer)
        }
        if (startupMiniSyncTimer !== null) {
          window.clearTimeout(startupMiniSyncTimer)
        }
        if (startupScreenerPrewarmTimer !== null) {
          window.clearTimeout(startupScreenerPrewarmTimer)
        }
        startupCloudSyncTimer = window.setTimeout(() => {
          startupCloudSyncTimer = null
          const cur = get()
          const blindActive = isBlindDrillUnrevealedState(cur.replay)
          if (!cur.dataStatus?.offlineMode && !cur.replay?.active && !blindActive) {
            void cur.checkAndAutoPullCloudIfNewer({ force: true })
          }
        }, 350)
        startupMiniSyncTimer = window.setTimeout(() => {
          startupMiniSyncTimer = null
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.dataStatus?.offlineMode && !cur.replay?.active && !blindActive) {
            void cur.runPriorityMiniSync(true, true)
          }
        }, 800)
        startupScreenerPrewarmTimer = window.setTimeout(() => {
          startupScreenerPrewarmTimer = null
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.replay?.active && !blindActive) {
            void api
              .runStockScreener({
                exchangeFilter: 'ALL_VN',
                autoRefreshStale: false,
                respectReplayCursor: true,
                maxSymbols: 1500,
              })
              .catch(() => {})
          }
        }, 1800)
      }
    } catch (err) {
      set({ initialized: true })
      get().pushToast('error', `Khởi tạo workspace lỗi: ${String(err)}`)
    }
  },

  setTheme: (theme) => {
    applyThemeToDocument(theme)
    set((s) => ({
      theme,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, ['theme']),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  toggleTheme: () => {
    const next: ThemeMode = get().theme === 'dark' ? 'light' : 'dark'
    get().setTheme(next)
  },

  setTimezoneMode: (timezoneMode) => {
    set((s) => ({
      timezoneMode,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'timezoneMode',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  setGridLayout: (gridLayout) => {
    const visibleCount =
      gridLayout === '1' ? 1 : gridLayout === '2v' || gridLayout === '2h' ? 2 : gridLayout === '3' ? 3 : 4
    const curActive = get().activeSlotId
    const visibleIds = get().panes.slice(0, visibleCount).map((p) => p.slotId)
    const nextActive = visibleIds.includes(curActive) ? curActive : (visibleIds[0] ?? 'pane-0')
    const isTwoRowGrid = gridLayout === '2h' || gridLayout === '3' || gridLayout === '4'
    const compactScreen = typeof window !== 'undefined' ? window.innerHeight < 920 : false
    set((s) => ({
      gridLayout,
      activeSlotId: nextActive,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
      bottomDockOpen: isTwoRowGrid && compactScreen ? false : s.bottomDockOpen,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'gridLayout',
        'activeSlotId',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  setSyncOption: (key, value) => {
    set((s) => ({
      sync: { ...s.sync, [key]: value },
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, ['sync']),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  setActiveSlotId: (activeSlotId) => {
    const prev = get().activeSlotId
    if (prev === activeSlotId) return
    set((s) => ({
      activeSlotId,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'activeSlotId',
      ]),
    }))
    schedulePersistSettings(get())
    const nextPane = get().panes.find((p) => p.slotId === activeSlotId)
    const activeRep = get().replay
    // During Multi-Timeframe Replay on the same ticker, clicking Pane 2 (e.g. `4h` while replaying `1h`)
    // MUST NOT clobber or desync the isolated Replay Broker (`BUG-040`)!
    if (activeRep?.active && nextPane && nextPane.ticker.toUpperCase() === activeRep.ticker.toUpperCase()) {
      return
    }
    if (nextPane) {
      cancelPendingActiveTickerEnrichment()
      const cleanExpected = nextPane.ticker.trim().toUpperCase()
      const bareExpected = (cleanExpected.split(':').pop() ?? cleanExpected).trim()
      const effAsOf = resolveEffectiveCausalAsOf(get().yumekoAsOf, get().replay)
      pendingActiveTickerEnrichTargetKey = `${bareExpected}|${effAsOf ?? 'LIVE'}`
      ++yumekoRequestSeq
      ++brokerRequestSeq
      pendingActiveTickerEnrichTimer = setTimeout(() => {
        pendingActiveTickerEnrichTimer = null
        pendingActiveTickerEnrichTargetKey = null
        const live = get()
        const effSlot = resolveEffectiveActiveSlotId(live)
        const curPane = live.panes.find((p) => p.slotId === effSlot) ?? live.panes[0]
        if (!curPane || curPane.ticker.trim().toUpperCase() !== cleanExpected) return
        void live.refreshBroker()
        void live.loadYumekoForActiveTicker()
      }, 16)
    }
  },

  setActiveTicker: (ticker, slotId) => {
    const targetSlot = slotId ?? resolveEffectiveActiveSlotId(get())
    const syncSymbol = get().sync.symbol
    const activeRep = get().replay
    if (activeRep?.active && activeRep.ticker.toUpperCase() !== ticker.toUpperCase()) {
      void get().stopReplay()
    }
    set((s) => ({
      activeSlotId: slotId === undefined && s.uiMode !== 'pro' ? 'pane-0' : s.activeSlotId,
      replaySelectingCut: false,
      inspectedRealCampaign: null,
      panes: s.panes.map((p) =>
        syncSymbol || p.slotId === targetSlot
          ? {
              ...p,
              ticker,
              showVnBands: resolveEffectiveShowVnBands(
                p.interval,
                ticker,
                p.vnBandsMode,
                p.showVnBands,
              ),
            }
          : p,
      ),
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'panes',
        ...(slotId === undefined && s.uiMode !== 'pro' ? ['activeSlotId'] : []),
      ]),
    }))
    schedulePersistSettings(get())
    if (syncSymbol) {
      void api.broadcastSyncEvent('sumi:sync_symbol', { ticker })
    }
    const effActiveSlotAfter = resolveEffectiveActiveSlotId(get())
    if (syncSymbol || targetSlot === effActiveSlotAfter) {
      cancelPendingActiveTickerEnrichment()
      const cleanExpected = ticker.trim().toUpperCase()
      const bareExpected = (cleanExpected.split(':').pop() ?? cleanExpected).trim()
      const effAsOf = resolveEffectiveCausalAsOf(get().yumekoAsOf, get().replay)
      pendingActiveTickerEnrichTargetKey = `${bareExpected}|${effAsOf ?? 'LIVE'}`
      ++yumekoRequestSeq
      ++brokerRequestSeq
      pendingActiveTickerEnrichTimer = setTimeout(() => {
        pendingActiveTickerEnrichTimer = null
        pendingActiveTickerEnrichTargetKey = null
        const live = get()
        const effSlot = resolveEffectiveActiveSlotId(live)
        const curPane = live.panes.find((p) => p.slotId === effSlot) ?? live.panes[0]
        if (!curPane || curPane.ticker.trim().toUpperCase() !== cleanExpected) return
        void live.refreshBroker()
        void live.loadYumekoForActiveTicker()
      }, 16)
    }
  },

  setActiveInterval: (interval, slotId) => {
    const targetSlot = slotId ?? resolveEffectiveActiveSlotId(get())
    const syncIv = get().sync.interval
    const activeRep = get().replay
    const targetPane = get().panes.find((p) => p.slotId === targetSlot)
    // Multi-Timeframe Bar Replay (`BUG-040`): changing timeframe on a pane sharing `replay.ticker`
    // MUST keep Bar Replay active and causally aggregate via `get_bars` instead of stopping Replay!
    const keepReplayAlive = Boolean(
      activeRep?.active &&
        targetPane &&
        targetPane.ticker.toUpperCase() === activeRep.ticker.toUpperCase(),
    )
    set((s) => ({
      activeSlotId: slotId === undefined && s.uiMode !== 'pro' ? 'pane-0' : s.activeSlotId,
      replaySelectingCut: false,
      panes: s.panes.map((p) =>
        syncIv || p.slotId === targetSlot
          ? {
              ...p,
              interval,
              showVnBands: resolveEffectiveShowVnBands(
                interval,
                p.ticker,
                p.vnBandsMode,
                p.showVnBands,
              ),
            }
          : p,
      ),
    }))
    schedulePersistSettings(get())
    if (!keepReplayAlive) {
      void get().refreshBroker()
    }
  },

  setActiveChartStyle: (chartStyle) => {
    const slot = resolveEffectiveActiveSlotId(get())
    set((s) => ({
      panes: s.panes.map((p) => (p.slotId === slot ? { ...p, chartStyle } : p)),
    }))
    schedulePersistSettings(get())
  },

  setActivePriceScale: (priceScale) => {
    const slot = resolveEffectiveActiveSlotId(get())
    set((s) => ({
      panes: s.panes.map((p) => (p.slotId === slot ? { ...p, priceScale } : p)),
    }))
    schedulePersistSettings(get())
  },

  togglePaneAdjustment: (slotId) => {
    const slot = slotId ?? resolveEffectiveActiveSlotId(get())
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? { ...p, adjustment: (p.adjustment ?? 'splits') === 'splits' ? 'unadjusted' : 'splits' }
          : p,
      ),
    }))
    schedulePersistSettings(get())
  },

  toggleActiveVnBands: () => {
    const slot = resolveEffectiveActiveSlotId(get())
    get().togglePaneVnBands(slot)
  },

  togglePaneVnBands: (paneId) => {
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        const curOn = resolveEffectiveShowVnBands(
          p.interval,
          p.ticker,
          p.vnBandsMode,
          p.showVnBands,
        )
        const nextOn = !curOn
        return {
          ...p,
          vnBandsMode: nextOn ? 'on' : 'off',
          showVnBands: nextOn,
        }
      }),
    }))
    schedulePersistSettings(get())
  },

  togglePanePositionPlanLines: (paneId) => {
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === paneId
          ? { ...p, showPositionPlanLines: !(p.showPositionPlanLines ?? true) }
          : p,
      ),
    }))
    schedulePersistSettings(get())
  },

  toggleSubPaneCollapsed: (paneId, specId) => {
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === paneId ? togglePaneSubIndicatorCollapsedState(p, specId) : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === paneId)
    if (pane) {
      void api.savePaneIndicators(paneId, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  toggleChartSubPaneMaximized: (paneId, targetKLinePaneId) => {
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === paneId ? togglePaneSubIndicatorMaximizedState(p, targetKLinePaneId) : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === paneId)
    if (pane) {
      void api.savePaneIndicators(paneId, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  moveSubPaneIndicator: (paneId, specId, dir) => {
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === paneId ? reorderPaneSubIndicator(p, specId, dir) : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === paneId)
    if (pane) {
      void api.savePaneIndicators(paneId, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  setSubPaneCustomHeight: (paneId, specId, heightPx) => {
    let changed = false
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        const res = applyPaneSubIndicatorCustomHeight(p, specId, heightPx)
        if (res.changed) changed = true
        return res.pane
      }),
    }))
    if (changed) {
      const pane = get().panes.find((p) => p.slotId === paneId)
      if (pane) {
        void api.savePaneIndicators(paneId, pane.indicators)
      }
      schedulePersistSettings(get())
    }
  },

  toggleActiveCountdown: () => {
    const slot = resolveEffectiveActiveSlotId(get())
    set((s) => ({
      panes: s.panes.map((p) => (p.slotId === slot ? { ...p, showCountdown: !p.showCountdown } : p)),
    }))
    schedulePersistSettings(get())
  },

  addIndicatorToActivePane: (spec, slotId) => {
    const slot = slotId ?? resolveEffectiveActiveSlotId(get())
    const targetPane = get().panes.find((p) => p.slotId === slot)
    const newItem = buildNewPaneIndicatorSpec(targetPane, spec)
    const prevIndicators = targetPane ? targetPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot ? { ...p, indicators: [...p.indicators, newItem] } : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === slot)
    if (pane) {
      void api.savePaneIndicators(slot, pane.indicators)
    }
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  updateIndicatorInActivePane: (id, patch, slotId) => {
    const slot = slotId ?? resolveEffectiveActiveSlotId(get())
    const targetPane = get().panes.find((p) => p.slotId === slot)
    const prevIndicators = targetPane ? targetPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? {
              ...p,
              indicators: p.indicators.map((ind) => {
                if (ind.id !== id) return ind
                const clearCollapsed =
                  patch.visible === true && patch.collapsed === undefined ? { collapsed: false } : {}
                return { ...ind, ...clearCollapsed, ...patch }
              }),
            }
          : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === slot)
    if (pane) {
      void api.savePaneIndicators(slot, pane.indicators)
    }
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  removeIndicatorFromActivePane: (id, slotId) => {
    const slot = slotId ?? resolveEffectiveActiveSlotId(get())
    const targetPane = get().panes.find((p) => p.slotId === slot)
    const prevIndicators = targetPane ? targetPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? {
              ...p,
              maximizedPaneId:
                p.maximizedPaneId === `pane_${id}` ? null : (p.maximizedPaneId ?? null),
              indicators: p.indicators.filter((ind) => ind.id !== id),
            }
          : p,
      ),
      editingIndicator:
        s.editingIndicator?.slotId === slot && s.editingIndicator?.indicatorId === id
          ? null
          : s.editingIndicator,
    }))
    const pane = get().panes.find((p) => p.slotId === slot)
    if (pane) {
      void api.savePaneIndicators(slot, pane.indicators)
    }
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  undoIndicatorChange: () => {
    const stack = get().indicatorUndoStack
    if (stack.length === 0) return false
    const entry = stack[stack.length - 1]
    const curPane = get().panes.find((p) => p.slotId === entry.slotId)
    const curSnapshot = curPane ? curPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: s.indicatorUndoStack.slice(0, -1),
      indicatorRedoStack: [...s.indicatorRedoStack.slice(-24), { slotId: entry.slotId, indicators: curSnapshot }],
      panes: s.panes.map((p) =>
        p.slotId === entry.slotId ? { ...p, indicators: entry.indicators } : p,
      ),
    }))
    void api.savePaneIndicators(entry.slotId, entry.indicators)
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
    get().pushToast('info', 'Đã hoàn tác thay đổi chỉ báo (Undo)')
    return true
  },

  redoIndicatorChange: () => {
    const stack = get().indicatorRedoStack
    if (stack.length === 0) return false
    const entry = stack[stack.length - 1]
    const curPane = get().panes.find((p) => p.slotId === entry.slotId)
    const curSnapshot = curPane ? curPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorRedoStack: s.indicatorRedoStack.slice(0, -1),
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: entry.slotId, indicators: curSnapshot }],
      panes: s.panes.map((p) =>
        p.slotId === entry.slotId ? { ...p, indicators: entry.indicators } : p,
      ),
    }))
    void api.savePaneIndicators(entry.slotId, entry.indicators)
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
    get().pushToast('info', 'Đã làm lại thay đổi chỉ báo (Redo)')
    return true
  },

  openIndicatorSettings: (slotId, indicatorId) =>
    set({ editingIndicator: { slotId, indicatorId } }),
  closeIndicatorSettings: () => set({ editingIndicator: null }),

  toggleMaximizeSlot: (slotId) => {
    const state = get()
    if (state.gridLayout === '1') {
      if (state.maximizedSlotId !== null || state.bottomDockFullTableMode || state.bottomDockMaximized) {
        set({ maximizedSlotId: null, bottomDockMaximized: false, bottomDockFullTableMode: false })
      }
      return
    }
    const target = slotId ?? state.activeSlotId
    set((s) => ({
      maximizedSlotId: s.maximizedSlotId === target ? null : target,
      activeSlotId: target,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
    }))
  },

  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),

  setActiveDrawingTool: (activeDrawingTool) => set({ activeDrawingTool }),
  setMagnetMode: (magnetMode) => set({ magnetMode }),
  toggleDrawingsLocked: () => set((s) => ({ drawingsLocked: !s.drawingsLocked })),
  toggleDrawingsHidden: () => set((s) => ({ drawingsHidden: !s.drawingsHidden })),
  toggleVnSessionBreaks: () => {
    set((s) => ({
      showVnSessionBreaks: !s.showVnSessionBreaks,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'showVnSessionBreaks',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },
  bumpDrawingsVersion: () => set((s) => ({ drawingsVersion: s.drawingsVersion + 1 })),
  triggerClearDrawings: () => {
    set((s) => ({ clearDrawingsNonce: s.clearDrawingsNonce + 1 }))
    get().scheduleCloudAutoPush()
  },
  triggerExportPng: () => set((s) => ({ exportPngNonce: s.exportPngNonce + 1 })),

  scrollActiveChartToTimestamp: (timestampMs, requiredHistoryBars) => {
    const slotId = resolveEffectiveActiveSlotId(get())
    set((s) => ({
      scrollToTimestampCmd: {
        slotId,
        timestampMs,
        requiredHistoryBars,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
  },

  setBacktestOverlay: (backtestOverlay) => set({ backtestOverlay }),

  inspectAutonomousJournalEntry: (entry, campaign, events, profileId = 'winning_unified') => {
    const state = get()
    if (state.replay?.active) {
      void state.stopReplay()
      state.pushToast('info', 'Đã tự động tắt Bar Replay để soi trọn vẹn chiến dịch lịch sử 16 năm')
    }
    const maxEventDate = campaign.exitDate ?? entry.date
    const unlockYumeko = Boolean(state.yumekoAsOf && state.yumekoAsOf < maxEventDate)
    if (unlockYumeko) {
      state.pushToast(
        'info',
        `Đã gỡ khóa mốc Yumeko As-Of (${state.yumekoAsOf}) để tải đủ nến chiến dịch ${entry.ticker}`,
      )
    }

    const visibleCount =
      state.gridLayout === '1'
        ? 1
        : state.gridLayout === '2v' || state.gridLayout === '2h'
          ? 2
          : state.gridLayout === '3'
            ? 3
            : 4
    const visiblePanes = state.panes.slice(0, visibleCount)
    const activePane = visiblePanes.find((p) => p.slotId === state.activeSlotId) ?? visiblePanes[0] ?? state.panes[0]
    const targetPane =
      activePane.interval === '1D'
        ? activePane
        : visiblePanes.find((p) => p.interval === '1D') ?? activePane
    const targetSlotId = targetPane.slotId
    const upperTicker = entry.ticker.toUpperCase()
    const syncSymbol = state.sync.symbol
    const sortedEvents = [...events].sort((a, b) => a.seq - b.seq)

    set((s) => ({
      activeSlotId: targetSlotId,
      replaySelectingCut: false,
      yumekoAsOf: unlockYumeko ? null : s.yumekoAsOf,
      panes: s.panes.map((p) => {
        if (p.slotId === targetSlotId) {
          return {
            ...p,
            ticker: upperTicker,
            interval: '1D' as IntervalKey,
            showVnBands: resolveEffectiveShowVnBands(
              '1D',
              upperTicker,
              p.vnBandsMode,
              p.showVnBands,
            ),
          }
        }
        if (syncSymbol) {
          return {
            ...p,
            ticker: upperTicker,
            showVnBands: resolveEffectiveShowVnBands(
              p.interval,
              upperTicker,
              p.vnBandsMode,
              p.showVnBands,
            ),
          }
        }
        return p
      }),
      inspectedAutonomousCampaign: {
        profileId,
        focusedSeq: entry.seq,
        campaign,
        events: sortedEvents,
      },
      scrollToTimestampCmd: {
        slotId: targetSlotId,
        timestampMs: entry.timestampMs,
        ticker: upperTicker,
        requiredHistoryBars: 7500,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
    schedulePersistSettings(get())
    if (syncSymbol) {
      void api.broadcastSyncEvent('sumi:sync_symbol', { ticker: upperTicker })
    }
    void get().refreshBroker()
    void get().loadYumekoForActiveTicker()
  },

  stepAutonomousCampaignEvent: (delta, preferredSlotId) => {
    const state = get()
    const cur = state.inspectedAutonomousCampaign
    if (!cur || cur.events.length === 0) return
    const curIdx = cur.events.findIndex((e) => e.seq === cur.focusedSeq)
    const nextIdx = Math.max(0, Math.min(cur.events.length - 1, (curIdx >= 0 ? curIdx : 0) + delta))
    const nextEv = cur.events[nextIdx]
    if (!nextEv) return
    const campTickerUpper = cur.campaign.ticker.toUpperCase()
    const resolvedSlotId =
      preferredSlotId ??
      (state.panes.find(
        (p) =>
          p.slotId === state.activeSlotId &&
          p.ticker.toUpperCase() === campTickerUpper &&
          p.interval === '1D',
      )?.slotId ??
        state.panes.find(
          (p) => p.ticker.toUpperCase() === campTickerUpper && p.interval === '1D',
        )?.slotId ??
        state.activeSlotId)
    set((s) => ({
      activeSlotId: resolvedSlotId,
      inspectedAutonomousCampaign: s.inspectedAutonomousCampaign
        ? { ...s.inspectedAutonomousCampaign, focusedSeq: nextEv.seq }
        : null,
      scrollToTimestampCmd: {
        slotId: resolvedSlotId,
        timestampMs: nextEv.timestampMs,
        ticker: nextEv.ticker,
        requiredHistoryBars: 7500,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
  },

  clearAutonomousCampaignOverlay: () =>
    set((s) => ({
      inspectedAutonomousCampaign: null,
      scrollToTimestampCmd:
        s.scrollToTimestampCmd?.requiredHistoryBars && s.scrollToTimestampCmd.requiredHistoryBars >= 7000
          ? null
          : s.scrollToTimestampCmd,
    })),
  setAgentBacktestSync: (preset, result) =>
    set((s) => ({
      agentBacktestSync: {
        preset,
        result,
        nonce: (s.agentBacktestSync?.nonce ?? 0) + 1,
      },
    })),
  toggleBacktestOverlayVisible: () =>
    set((s) =>
      s.backtestOverlay
        ? { backtestOverlay: { ...s.backtestOverlay, visible: !s.backtestOverlay.visible } }
        : s,
    ),

  submitQuickLimitOrder: async (ticker, interval, side, price) => {
    const { snapped, qty } = snapQuickLimitOrderToVenue(ticker, price)
    try {
      const snap = await api.brokerSubmitOrder({
        ticker,
        interval,
        side,
        vnOrderType: 'LO',
        quantity: qty,
        price: snapped,
      })
      set({ broker: snap, bottomDockOpen: true, bottomDockTab: 'paper' })
      get().pushToast(
        'success',
        `Đã đặt lệnh LO ${side === 'BUY' ? 'MUA' : 'BÁN'} ${qty.toLocaleString('en-US')} ${ticker} @ ${snapped.toLocaleString('en-US')}`,
      )
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },

  setEodSyncIncludePitBctc: (enabled) => {
    set((s) => ({
      eodSyncIncludePitBctc: Boolean(enabled),
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'eodSyncIncludePitBctc',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },
  setInspectorUseYumekoQmvReal: (enabled) => {
    set((s) => ({
      inspectorUseYumekoQmvReal: Boolean(enabled),
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'inspectorUseYumekoQmvReal',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },
  setUserActualCapitalVnd: (vnd) => {
    const nextCap = vnd !== null && Number.isFinite(vnd) && vnd > 0 ? Math.round(vnd) : null
    set((s) => ({
      userActualCapitalVnd: nextCap,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'userActualCapitalVnd',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },
  setLastInspectorSimNavVnd: (navVnd) => {
    if (Number.isFinite(navVnd) && navVnd > 0) {
      set({ lastInspectorSimNavVnd: navVnd })
    }
  },
  setScreenerLastFilter: (filter) => {
    const clean = sanitizeScreenerLastFilterRecord(filter)
    if (!clean) return
    writeCachedScreenerLastFilter(clean)
    const prev = get().screenerLastFilter
    if (prev && JSON.stringify(prev) === JSON.stringify(clean)) {
      return
    }
    set((s) => ({
      screenerLastFilter: clean,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'screenerLastFilter',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },
  setRrgScope: (scope) => {
    const clean = sanitizeRrgScopeCode(scope)
    if (!clean) return
    writeCachedRrgScope(clean)
    if (get().rrgScope === clean) {
      return
    }
    set((s) => ({
      rrgScope: clean,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'rrgScope',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },
  scheduleCloudAutoPush: () => {
    if (!canAutoPushCloudNow(get())) return
    cancelPendingCloudAutoPushTimer()
    pendingCloudAutoPushTimer = setTimeout(() => {
      pendingCloudAutoPushTimer = null
      const stateNow = get()
      if (!canAutoPushCloudNow(stateNow)) {
        if (stateNow.dataStatus?.offlineMode) {
          set({ cloudSyncActivity: 'offline' })
        }
        return
      }
      if (cloudSyncInFlight || stateNow.syncingAllOneClick) {
        pendingCloudAutoPushQueuedAfterInFlight = true
        return
      }
      cloudSyncInFlight = true
      set({ cloudSyncActivity: 'syncing' })
      void (async () => {
        try {
          await flushPendingPersistSettings(get())
          const latest = get()
          if (!canAutoPushCloudNow(latest)) {
            set({
              cloudSyncActivity: latest.dataStatus?.offlineMode ? 'offline' : 'idle',
            })
            return
          }
          const res = await api.syncDoraemiPushNow()
          const syncedAt = res.syncedAtMs || Date.now()
          lastCloudRemoteCheckAtMs = Date.now()
          if (res.pulledAndMergedBeforePush) {
            cancelPendingPersistSettings()
            get().bumpChatHydrationNonce()
            await get().bootstrap({ skipStartupTimers: true })
          } else {
            await get().refreshSyncStatus()
          }
          set({
            cloudSyncActivity: 'synced',
            lastCloudAutoSyncedAtMs: syncedAt,
          })
        } catch {
          set((s) => ({
            cloudSyncActivity: s.dataStatus?.offlineMode ? 'offline' : 'error',
          }))
        } finally {
          cloudSyncInFlight = false
          if (pendingCloudAutoPushQueuedAfterInFlight) {
            pendingCloudAutoPushQueuedAfterInFlight = false
            get().scheduleCloudAutoPush()
          }
        }
      })()
    }, CLOUD_AUTO_PUSH_DEBOUNCE_MS)
  },
  checkAndAutoPullCloudIfNewer: async (options) => {
    if (isDetachedAuxWindow() || !api.isTauriRuntime()) return false
    const cur = get()
    if (cur.dataStatus?.offlineMode) {
      set({ cloudSyncActivity: 'offline' })
      return false
    }
    if (cur.replay?.active || isBlindDrillUnrevealedState(cur.replay)) {
      return false
    }
    if (
      cloudSyncInFlight ||
      cur.syncingAllOneClick ||
      (!options?.force && pendingCloudAutoPushTimer !== null)
    ) {
      return false
    }
    const nowMs = Date.now()
    if (
      !options?.force &&
      lastCloudRemoteCheckAtMs > 0 &&
      nowMs - lastCloudRemoteCheckAtMs < CLOUD_REMOTE_CHECK_COOLDOWN_MS
    ) {
      return false
    }
    cloudSyncInFlight = true
    lastCloudRemoteCheckAtMs = nowMs
    set({ cloudSyncActivity: 'checking' })
    try {
      const remote = await api.syncDoraemiCheckRemoteStatus()
      if (!remote.configured || !remote.readyForCloudSync) {
        set((s) => ({
          cloudSyncActivity: s.dataStatus?.offlineMode ? 'offline' : 'idle',
        }))
        return false
      }
      if (!remote.needsPull) {
        set((s) => ({
          cloudSyncActivity: s.dataStatus?.offlineMode ? 'offline' : 'synced',
          lastCloudAutoSyncedAtMs: s.lastCloudAutoSyncedAtMs ?? remote.checkedAtMs,
        }))
        return false
      }
      set({ cloudSyncActivity: 'syncing' })
      await flushPendingPersistSettings(get())
      const pulled = await api.syncDoraemiPullNow()
      const syncedAt = pulled.syncedAtMs || Date.now()
      lastCloudRemoteCheckAtMs = Date.now()
      if (pulled.merged) {
        cancelPendingPersistSettings()
        get().bumpChatHydrationNonce()
        await get().bootstrap({ skipStartupTimers: true })
      } else {
        await get().refreshSyncStatus()
      }
      set({
        cloudSyncActivity: 'synced',
        lastCloudAutoSyncedAtMs: syncedAt,
      })
      return Boolean(pulled.merged)
    } catch {
      set((s) => ({
        cloudSyncActivity: s.dataStatus?.offlineMode ? 'offline' : 'error',
      }))
      return false
    } finally {
      cloudSyncInFlight = false
      if (pendingCloudAutoPushQueuedAfterInFlight) {
        pendingCloudAutoPushQueuedAfterInFlight = false
        get().scheduleCloudAutoPush()
      }
    }
  },
  handleBackendCloudSyncPulledEvent: async (payload) => {
    const syncedAt = payload?.syncedAtMs || Date.now()
    lastCloudRemoteCheckAtMs = Date.now()
    const cur = get()
    if (
      !cur.replay?.active &&
      !isBlindDrillUnrevealedState(cur.replay) &&
      !cloudSyncInFlight &&
      !cur.syncingAllOneClick
    ) {
      if (payload?.merged !== false) {
        cloudSyncInFlight = true
        try {
          cancelPendingPersistSettings()
          get().bumpChatHydrationNonce()
          await get().bootstrap({ skipStartupTimers: true })
        } finally {
          cloudSyncInFlight = false
          if (pendingCloudAutoPushQueuedAfterInFlight) {
            pendingCloudAutoPushQueuedAfterInFlight = false
            get().scheduleCloudAutoPush()
          }
        }
      } else {
        await get().refreshSyncStatus()
      }
    }
    set((s) => ({
      cloudSyncActivity: s.dataStatus?.offlineMode ? 'offline' : 'synced',
      lastCloudAutoSyncedAtMs: syncedAt,
    }))
  },
  flushPendingWritesBeforeUnload: async () => {
    const hadPendingAutoPush = pendingCloudAutoPushTimer !== null
    cancelPendingCloudAutoPushTimer()
    await flushPendingPersistSettings(get())
    if (hadPendingAutoPush && canAutoPushCloudNow(get()) && !cloudSyncInFlight) {
      cloudSyncInFlight = true
      try {
        const res = await api.syncDoraemiPushNow()
        const syncedAt = res.syncedAtMs || Date.now()
        lastCloudRemoteCheckAtMs = Date.now()
        set({
          cloudSyncActivity: 'synced',
          lastCloudAutoSyncedAtMs: syncedAt,
        })
        return true
      } catch {
        return false
      } finally {
        cloudSyncInFlight = false
      }
    }
    return false
  },

  handoffArmedOrderToPaperBroker: async (ord, simNavOverrideVnd) => {
    get().setActiveTicker(ord.ticker)
    get().setActiveInterval('1D')
    const snappedPrice = snapPriceToVenueTick(ord.ticker, ord.rawOrderPriceVnd)
    const snappedSl = ord.rawStopLossVnd > 0 ? snapPriceToVenueTick(ord.ticker, ord.rawStopLossVnd) : null
    const snappedTp =
      ord.rawTargetPriceVnd > 0 ? snapPriceToVenueTick(ord.ticker, ord.rawTargetPriceVnd) : null
    const refSimNav =
      simNavOverrideVnd && Number.isFinite(simNavOverrideVnd) && simNavOverrideVnd > 0
        ? simNavOverrideVnd
        : get().lastInspectorSimNavVnd
    const scaled = scaleArmedOrderForUserCapital(ord, refSimNav, get().userActualCapitalVnd)
    const lotQty =
      scaled.lotShares >= VN_BOARD_LOT_SHARES ? scaled.lotShares : VN_BOARD_LOT_SHARES
    const draftSide: 'BUY' | 'SELL' = ord.side === 'SELL' ? 'SELL' : 'BUY'
    const draft: PaperBrokerDraft = {
      nonce: Date.now(),
      ticker: ord.ticker,
      side: draftSide,
      quantity: lotQty,
      price: snappedPrice,
      stopLoss: snappedSl,
      takeProfit: snappedTp,
    }
    set({ paperBrokerDraft: draft, bottomDockOpen: true, bottomDockTab: 'paper' })

    if (scaled.isCustomCapital && scaled.belowMinBoardLot && (ord.side === 'BUY' || ord.side === 'SELL')) {
      get().pushToast(
        'warning',
        `Vốn thực tế hiện tại không đủ 1 lô chẵn ${VN_BOARD_LOT_SHARES} CP ${ord.ticker} @ ${snappedPrice.toLocaleString('en-US')}đ — đã nạp lệnh nháp tối thiểu ${VN_BOARD_LOT_SHARES} CP để bạn cân nhắc.`,
      )
      return
    }

    if ((ord.side === 'BUY' || ord.side === 'SELL') && scaled.lotShares >= VN_BOARD_LOT_SHARES) {
      try {
        const userCap = get().userActualCapitalVnd
        const curBroker = await api.brokerGetState(ord.ticker, '1D')
        const isBlankBroker =
          !curBroker.openPosition &&
          curBroker.orders.length === 0 &&
          curBroker.closedTrades.length === 0
        if (isBlankBroker) {
          const requiredOrderCash = lotQty * snappedPrice * 1.002
          const targetCash =
            userCap !== null && userCap > 0
              ? userCap
              : ord.side === 'BUY' && requiredOrderCash > curBroker.metrics.cash_balance
                ? Math.round(Math.max(refSimNav, requiredOrderCash * 1.05))
                : null
          if (
            targetCash !== null &&
            Math.abs(curBroker.config.initial_cash - targetCash) > 1
          ) {
            const resetSnap = await api.brokerResetAccount(ord.ticker, '1D', targetCash)
            set({ broker: resetSnap })
          }
        }
        const snap = await api.brokerSubmitOrder({
          ticker: ord.ticker,
          interval: '1D',
          side: ord.side,
          vnOrderType: 'LO',
          quantity: lotQty,
          price: snappedPrice,
          stopLoss: ord.side === 'BUY' ? snappedSl : null,
          takeProfit: ord.side === 'BUY' ? snappedTp : null,
        })
        set({ broker: snap, bottomDockOpen: true, bottomDockTab: 'paper' })
        const capTag = scaled.isCustomCapital
          ? ` (Quy đổi vốn thực tế ${(get().userActualCapitalVnd! / 1_000_000_000).toFixed(2)} tỷ)`
          : ''
        get().pushToast(
          'success',
          `Đã đẩy Tờ Lệnh T+1 sang Paper Broker${capTag}: LO ${ord.side === 'BUY' ? 'MUA' : 'BÁN'} ${lotQty.toLocaleString('en-US')} CP ${ord.ticker} @ ${snappedPrice.toLocaleString('en-US')}đ${snappedSl ? ` (SL ${snappedSl.toLocaleString('en-US')}đ)` : ''}`,
        )
      } catch (err) {
        get().pushToast('error', String(err))
      }
    } else {
      get().pushToast(
        'info',
        `Đã nạp mức chặn SL ${snappedSl ? `${snappedSl.toLocaleString('en-US')}đ` : '—'} / TP ${snappedTp ? `${snappedTp.toLocaleString('en-US')}đ` : '—'} của ${ord.ticker} vào Sổ Lệnh Nháp T+2`,
      )
    }
  },

  submitQuickBracket: async (kind, rawPrice) => {
    const state = get()
    const broker = state.broker
    const effSlot = resolveEffectiveActiveSlotId(state)
    const activePane = state.panes.find((p) => p.slotId === effSlot) ?? state.panes[0]
    if (!broker?.openPosition) {
      state.pushToast('warning', 'Chưa có vị thế mở để đặt Cắt lỗ (SL) / Chốt lời (TP)')
      return
    }
    const snapped = snapPriceToVenueTick(broker.ticker, rawPrice)
    const nextSl = kind === 'sl' ? snapped : (broker.openPosition.stop_loss ?? null)
    const nextTp = kind === 'tp' ? snapped : (broker.openPosition.take_profit ?? null)
    try {
      const updated = await api.brokerUpdateBrackets(
        broker.ticker,
        (broker.interval as IntervalKey) || activePane.interval,
        nextSl,
        nextTp,
      )
      set({ broker: updated })
      state.pushToast(
        'success',
        `Đã cập nhật ${kind === 'sl' ? 'Cắt lỗ (SL)' : 'Chốt lời (TP)'} @ ${snapped.toLocaleString('en-US')}`,
      )
    } catch (err) {
      state.pushToast('error', String(err))
    }
  },

  setRightPanelOpen: (rightPanelOpen) => {
    const zoomCompact = isZoomCompactCurrentViewport()
    set((s) => ({
      rightPanelOpen,
      proZenMode: rightPanelOpen ? false : s.proZenMode,
      proZenRestoreSnapshot: rightPanelOpen ? null : s.proZenRestoreSnapshot,
      sumiAgentOpen:
        rightPanelOpen && (isViewportUnder1600() || isCompactViewport()) ? false : s.sumiAgentOpen,
      restoreRightPanelAfterAgent: false,
      userForcedRightPanelOnZoom: rightPanelOpen && zoomCompact,
      autoCollapsedRightPanelForZoom: false,
    }))
    schedulePersistSettings(get())
  },
  setRightPanelWidth: (width) => {
    set({ rightPanelWidth: Math.max(220, Math.min(460, Math.round(width))) })
    schedulePersistSettings(get())
  },
  setRightTab: (rightTab) => {
    const zoomCompact = isZoomCompactCurrentViewport()
    set((s) => ({
      rightTab,
      rightPanelOpen: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
      sumiAgentOpen: isViewportUnder1600() || isCompactViewport() ? false : s.sumiAgentOpen,
      sumiAgentViewMode: 'drawer',
      restoreRightPanelAfterAgent: false,
      userForcedRightPanelOnZoom: zoomCompact ? true : s.userForcedRightPanelOnZoom,
      autoCollapsedRightPanelForZoom: false,
    }))
  },

  refreshYumekoStatus: async () => {
    try {
      const yumekoStatus = await api.yumekoGetBridgeStatus()
      set({ yumekoStatus })
    } catch {
      // ignore on Clean-Slate machines
    }
  },

  setYumekoAsOf: (asOf) => {
    const clean = asOf && asOf.trim().length === 10 ? asOf.trim() : null
    set({ yumekoAsOf: clean })
    void get().loadYumekoForActiveTicker()
    void get().refreshCompanionData(false)
    if (clean) {
      get().pushToast('info', `Đã khóa mốc Point-in-Time as_of = ${clean}`)
    } else {
      get().pushToast('info', 'Đã mở khóa mốc thời gian — hiển thị dữ liệu mới nhất')
    }
  },

  loadYumekoForActiveTicker: async () => {
    cancelPendingActiveTickerEnrichment()
    const state = get()
    const effSlot = resolveEffectiveActiveSlotId(state)
    const activePane = state.panes.find((p) => p.slotId === effSlot) ?? state.panes[0]
    if (!activePane) return
    const ticker = activePane.ticker
    if (isSyntheticFormulaTicker(ticker)) {
      ++yumekoRequestSeq
      set({ yumekoContext: null, yumekoQmvSeries: null, yumekoLoading: false })
      return
    }
    if (ticker.startsWith('MÃ ẨN') && !state.replay?.active) return
    if (state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed) return
    const asOf = resolveEffectiveCausalAsOf(state.yumekoAsOf, state.replay)
    setActiveCausalAsOf(asOf)
    const reqSeq = ++yumekoRequestSeq
    set({ yumekoLoading: true })
    try {
      const [ctx, series] = await Promise.all([
        api.yumekoGetTopdownContext(ticker, asOf),
        fetchQmvRealSeriesSingleFlight(ticker, asOf, (tk, eff) => api.yumekoGetQmvSeries(tk, eff)),
      ])
      if (reqSeq !== yumekoRequestSeq) return
      set((s) => ({
        yumekoContext: ctx,
        yumekoQmvSeries: series,
        yumekoSeriesVersion: s.yumekoSeriesVersion + 1,
        yumekoLoading: false,
      }))
    } catch {
      if (reqSeq === yumekoRequestSeq) {
        set({ yumekoLoading: false })
      }
    }
  },

  exportActiveKt01Verdict: async (copyToYumekoDropzone = true) => {
    if (get().exportingKt01) return null
    const state = get()
    const effSlot = resolveEffectiveActiveSlotId(state)
    const activePane = state.panes.find((p) => p.slotId === effSlot) ?? state.panes[0]
    if (!activePane) return null
    set({ exportingKt01: true })
    try {
      const receipt = await api.yumekoExportKt01Verdict(
        activePane.ticker,
        state.yumekoAsOf,
        copyToYumekoDropzone,
      )
      set({
        exportingKt01: false,
        lastExportedReceipt: receipt,
        rightPanelOpen: true,
        rightTab: 'yumeko',
      })
      void get().refreshExportedVerdicts()
      if (api.isTauriRuntime() && !get().dataStatus?.offlineMode) {
        void api
          .syncDoraemiPushNow()
          .then((res) => {
            if (res.pulledAndMergedBeforePush) {
              return get().bootstrap()
            }
          })
          .catch(() => {})
      }
      get().pushToast(
        'success',
        `Đã xuất KT01 (${receipt.verdict.verdict} · ${receipt.verdict.confidenceScore.toFixed(0)}/100) cho ${receipt.verdict.symbol} [SHA-256 ${receipt.verdict.verdictSha256.slice(0, 8)}]`,
      )
      return receipt
    } catch (err) {
      set({ exportingKt01: false })
      get().pushToast('error', `Không thể xuất KT01: ${String(err)}`)
      return null
    }
  },

  refreshExportedVerdicts: async () => {
    try {
      const exportedVerdicts = await api.yumekoListExportedVerdicts(20)
      set({ exportedVerdicts })
    } catch {
      // ignore
    }
  },

  applyDeepLink: (payload) => {
    if (!payload?.ticker) return
    if (get().sumiAgentViewMode === 'fullscreen') {
      set({ sumiAgentViewMode: 'drawer' })
    }
    const curSlot = get().activeSlotId
    const prevPane = get().panes.find((p) => p.slotId === curSlot)
    const tickerUnchanged = prevPane?.ticker.toUpperCase() === payload.ticker.trim().toUpperCase()
    // Set `yumekoAsOf` BEFORE `setActiveTicker` / `setActiveInterval` to eliminate PIT race condition (`W6-04`)
    if (payload.asOf !== undefined) {
      set({ yumekoAsOf: payload.asOf ?? null })
    }
    get().setActiveTicker(payload.ticker, curSlot)
    if (payload.interval) {
      get().setActiveInterval(payload.interval, curSlot)
    }
    if (tickerUnchanged && payload.asOf !== undefined) {
      void get().loadYumekoForActiveTicker()
    }
    const route = resolveDeepLinkTabRoute(payload.tab, get().uiMode, Boolean(get().replay?.active))
    if (route.kind === 'open_lab') {
      get().openLabTool(route.labTool)
    } else {
      if (route.cachedUiMode) {
        writeCachedUiMode(route.cachedUiMode)
      }
      set((s) => ({
        uiMode: route.uiMode ?? s.uiMode,
        rightPanelOpen: route.rightPanelOpen ?? s.rightPanelOpen,
        rightTab: route.rightTab ?? s.rightTab,
        bottomDockOpen: route.bottomDockOpen ?? s.bottomDockOpen,
        bottomDockTab: route.bottomDockTab ?? s.bottomDockTab,
        userPickedDockTab: route.userPickedDockTab ?? s.userPickedDockTab,
        companionCard: route.companionCard ?? s.companionCard,
        companionCardExpanded: route.companionCardExpanded ?? s.companionCardExpanded,
        activeSlotId: route.activeSlotId ?? s.activeSlotId,
        proZenMode: false,
        proZenRestoreSnapshot: null,
      }))
    }
    schedulePersistSettings(get())
    get().pushToast(
      'info',
      `Yumeko Deep-Link -> ${payload.ticker}${payload.interval ? ` (${payload.interval})` : ''}${payload.asOf ? ` · as_of=${payload.asOf}` : ''}`,
    )
  },
  setBottomDockOpen: (bottomDockOpen) => {
    set((s) => {
      const forceFullTable =
        bottomDockOpen &&
        s.uiMode === 'pro' &&
        (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
        !s.maximizedSlotId &&
        typeof window !== 'undefined' &&
        window.innerHeight > 0 &&
        window.innerHeight < 900
      return {
        bottomDockOpen,
        bottomDockMaximized: bottomDockOpen ? forceFullTable || s.bottomDockMaximized : false,
        bottomDockFullTableMode: bottomDockOpen
          ? forceFullTable || s.bottomDockFullTableMode
          : false,
        proZenMode: bottomDockOpen ? false : s.proZenMode,
        proZenRestoreSnapshot: bottomDockOpen ? null : s.proZenRestoreSnapshot,
      }
    })
    schedulePersistSettings(get())
  },
  toggleBottomDock: () => {
    get().setBottomDockOpen(!get().bottomDockOpen)
  },
  setBottomDockMaximized: (bottomDockMaximized) => {
    set((s) => {
      const closeTwoRowDock =
        !bottomDockMaximized &&
        s.uiMode === 'pro' &&
        (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
        !s.maximizedSlotId &&
        typeof window !== 'undefined' &&
        window.innerHeight > 0 &&
        window.innerHeight < 900
      return {
        bottomDockMaximized,
        bottomDockFullTableMode: bottomDockMaximized,
        bottomDockOpen: closeTwoRowDock ? false : true,
        proZenMode: false,
        proZenRestoreSnapshot: null,
      }
    })
  },
  toggleBottomDockMaximized: () => {
    const s = get()
    const next = !(s.bottomDockOpen && (s.bottomDockMaximized || s.bottomDockFullTableMode))
    const closeTwoRowDock =
      !next &&
      s.uiMode === 'pro' &&
      (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
      !s.maximizedSlotId &&
      typeof window !== 'undefined' &&
      window.innerHeight > 0 &&
      window.innerHeight < 900
    set({
      bottomDockMaximized: next,
      bottomDockFullTableMode: next,
      bottomDockOpen: closeTwoRowDock ? false : true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
    })
  },
  setBottomDockFullTableMode: (bottomDockFullTableMode) => {
    set((s) => {
      const closeTwoRowDock =
        !bottomDockFullTableMode &&
        s.uiMode === 'pro' &&
        (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
        !s.maximizedSlotId &&
        typeof window !== 'undefined' &&
        window.innerHeight > 0 &&
        window.innerHeight < 900
      return {
        bottomDockFullTableMode,
        bottomDockMaximized: bottomDockFullTableMode,
        bottomDockOpen: closeTwoRowDock ? false : true,
        proZenMode: false,
        proZenRestoreSnapshot: null,
      }
    })
  },
  toggleBottomDockFullTableMode: () => {
    const s = get()
    const next = !(s.bottomDockOpen && (s.bottomDockMaximized || s.bottomDockFullTableMode))
    const closeTwoRowDock =
      !next &&
      s.uiMode === 'pro' &&
      (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
      !s.maximizedSlotId &&
      typeof window !== 'undefined' &&
      window.innerHeight > 0 &&
      window.innerHeight < 900
    set({
      bottomDockFullTableMode: next,
      bottomDockMaximized: next,
      bottomDockOpen: closeTwoRowDock ? false : true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
    })
  },
  setBottomDockHeight: (height) => {
    const maxAllowed =
      typeof window !== 'undefined' && window.innerHeight > 0
        ? Math.max(180, Math.min(540, window.innerHeight - 300))
        : 540
    set({
      bottomDockHeight: Math.max(150, Math.min(maxAllowed, Math.round(height))),
      bottomDockResizedInSession: true,
    })
    schedulePersistSettings(get())
  },
  setBottomDockTab: (bottomDockTab) => {
    const mappedLab = resolveBottomDockTabLabRoute(bottomDockTab, Boolean(get().replay?.active))
    if (mappedLab) {
      writeCachedUiMode('lab')
      set({
        bottomDockTab,
        uiMode: 'lab',
        activeLabTool: mappedLab,
        proZenMode: false,
        proZenRestoreSnapshot: null,
      })
      schedulePersistSettings(get())
      return
    }
    set((s) => {
      const forceFullTable =
        s.uiMode === 'pro' &&
        (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
        !s.maximizedSlotId &&
        typeof window !== 'undefined' &&
        window.innerHeight > 0 &&
        window.innerHeight < 900
      return {
        bottomDockTab,
        bottomDockOpen: true,
        bottomDockMaximized: forceFullTable ? true : s.bottomDockMaximized,
        bottomDockFullTableMode: forceFullTable ? true : s.bottomDockFullTableMode,
        userPickedDockTab: true,
        proZenMode: false,
        proZenRestoreSnapshot: null,
        sumiAgentViewMode: 'drawer',
      }
    })
    schedulePersistSettings(get())
  },

  openSymbolSearch: (initialQuery = '') =>
    set({ symbolSearchOpen: true, symbolSearchInitialQuery: initialQuery }),
  closeSymbolSearch: () => set({ symbolSearchOpen: false, symbolSearchInitialQuery: '' }),
  setIndicatorsModalOpen: (indicatorsModalOpen) => set({ indicatorsModalOpen }),
  openTradePlanner: (draft) => set({ tradePlannerOpen: true, tradePlannerDraft: draft ?? null }),
  closeTradePlanner: () => set({ tradePlannerOpen: false, tradePlannerDraft: null }),
  setDebriefModalOpen: (debriefModalOpen) => set({ debriefModalOpen }),

  setActiveWatchlistId: (activeWatchlistId) => {
    set((s) => ({
      activeWatchlistId,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'activeWatchlistId',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
    void get().refreshWatchlistQuotes()
  },

  refreshWatchlistQuotes: async (pullOnline = false) => {
    const state = get()
    const isBlind = Boolean(
      state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed,
    )
    if (pullOnline && state.dataStatus?.offlineMode) {
      get().pushToast('info', OFFLINE_MODE_REFRESH_TOAST_VI)
    } else if (pullOnline && !state.dataStatus?.offlineMode && !state.replay?.active && !isBlind) {
      const rep = await get().runPriorityMiniSync(false, false)
      if (rep && !rep.skippedFresh) {
        return
      }
    }
    const freshState = get()
    const freshBlind = Boolean(
      freshState.replay?.active &&
        freshState.replay.blindDrill?.enabled &&
        !freshState.replay.blindDrill.revealed,
    )
    const holdingTickers = !freshBlind
      ? (freshState.realPortfolioOverview?.shield.holdings ?? [])
          .map((h) => h.canonicalTicker)
          .filter(Boolean)
      : []
    const planNoteTickers = !freshBlind
      ? Object.values(freshState.symbolPlanNotes)
          .map((n) =>
            resolveCanonicalPlanNoteTicker(n.ticker, {
              holdings: freshState.realPortfolioOverview?.shield.holdings,
              watchlists: freshState.watchlists,
              quotesMap: freshState.quotesMap,
            }),
          )
          .filter((t) => t.includes(':'))
      : []
    const baseTickers = Array.from(
      new Set([
        ...freshState.watchlists.flatMap((w) => w.tickers),
        ...freshState.panes.map((p) => p.ticker),
        ...holdingTickers,
        ...planNoteTickers,
        ...(!freshBlind ? ['HOSE:VNINDEX'] : []),
      ]),
    ).filter(
      (t) =>
        Boolean(t) &&
        !t.trim().startsWith('###') &&
        !t.trim().startsWith('MÃ ẨN') &&
        !isSyntheticFormulaTicker(t),
    )
    if (baseTickers.length === 0) return
    const allTickers =
      freshBlind || baseTickers.some((t) => t.toUpperCase() === 'HOSE:VNINDEX')
        ? baseTickers
        : [...baseTickers, 'HOSE:VNINDEX']
    try {
      const snaps = await api.getWatchlistSnapshots(allTickers)
      set((s) => {
        const nextMap: Record<string, WatchlistQuoteSnapshot> = { ...s.quotesMap }
        for (const snap of snaps) {
          nextMap[snap.ticker] = mergeWatchlistSnapshotPreservingLiveQuote(
            nextMap[snap.ticker],
            snap,
          )
        }
        return { quotesMap: nextMap }
      })
    } catch {
      // ignore transient error
    }
  },

  notifySymbolBarsRefreshed: async (tickers) => {
    const state = get()
    const isBlind = Boolean(
      state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed,
    )
    if (state.replay?.active || isBlind) return
    const incoming = tickers
      .map((t) => t.trim().toUpperCase())
      .filter(
        (t) =>
          Boolean(t) &&
          !t.startsWith('###') &&
          !t.startsWith('MÃ ẨN') &&
          !isSyntheticFormulaTicker(t),
      )
    if (incoming.length === 0) return

    for (const tk of incoming) {
      pendingBarsRefreshedTickers.add(tk)
    }

    return new Promise<void>((resolve) => {
      pendingBarsRefreshedResolvers.push(resolve)
      if (pendingBarsRefreshedTimer !== null) {
        clearTimeout(pendingBarsRefreshedTimer)
      }
      pendingBarsRefreshedTimer = setTimeout(async () => {
        pendingBarsRefreshedTimer = null
        const cleaned = Array.from(pendingBarsRefreshedTickers)
        pendingBarsRefreshedTickers.clear()
        const resolvers = pendingBarsRefreshedResolvers.splice(
          0,
          pendingBarsRefreshedResolvers.length,
        )
        try {
          const stNow = get()
          const blindNow = Boolean(
            stNow.replay?.active &&
              stNow.replay.blindDrill?.enabled &&
              !stNow.replay.blindDrill.revealed,
          )
          if (cleaned.length === 0 || stNow.replay?.active || blindNow) {
            return
          }

          try {
            const snaps = await api.getWatchlistSnapshots(cleaned)
            set((s) => {
              const nextMap = { ...s.quotesMap }
              for (const snap of snaps) {
                nextMap[snap.ticker] = mergeWatchlistSnapshotPreservingLiveQuote(
                  nextMap[snap.ticker],
                  snap,
                )
              }
              return { quotesMap: nextMap }
            })
          } catch {
            // non-fatal
          }

          const cur = get()
          const holdings = cur.realPortfolioOverview?.shield.holdings ?? []
          const touchesPortfolioOrClock =
            !cur.realPortfolioOverview?.shield.synced ||
            cleaned.some((tk) => {
              const plain = tk.includes(':') ? tk.split(':')[1] : tk
              if (plain === 'VNINDEX') return true
              return holdings.some(
                (h) =>
                  h.symbol.toUpperCase() === plain || h.canonicalTicker.toUpperCase() === tk,
              )
            })
          const asOf = api.resolveReplayClampedCompanionAsOf(cur.yumekoAsOf, cur.replay)
          const [pf, status] = await Promise.all([
            touchesPortfolioOrClock
              ? api.companionGetRealPortfolioShield(asOf).catch(() => null)
              : Promise.resolve(null),
            api.getDataStatus().catch(() => null),
          ])
          set((s) => ({
            realPortfolioOverview: pf ?? s.realPortfolioOverview,
            dataStatus: status ?? s.dataStatus,
          }))
        } finally {
          for (const done of resolvers) {
            done()
          }
        }
      }, 220)
    })
  },

  runPriorityMiniSync: async (onlyIfStale = false, silent = false) => {
    const state = get()
    const isBlind = Boolean(
      state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed,
    )
    if (
      state.miniSyncingPriority ||
      state.syncingEod ||
      state.dataStatus?.offlineMode ||
      state.replay?.active ||
      isBlind
    ) {
      return null
    }
    const activeWl =
      state.watchlists.find((w) => w.id === state.activeWatchlistId) ?? state.watchlists[0]
    const holdingTickers = (state.realPortfolioOverview?.shield.holdings ?? []).map(
      (h) => h.canonicalTicker || h.symbol,
    )
    const priorityList = Array.from(
      new Set([
        'HOSE:VNINDEX',
        'HNX:VN30F1!',
        ...holdingTickers,
        ...state.panes.map((p) => p.ticker),
        ...(activeWl?.tickers ?? []),
      ]),
    )
      .filter(
        (t) =>
          Boolean(t) &&
          !t.trim().startsWith('###') &&
          !t.trim().startsWith('MÃ ẨN') &&
          !isSyntheticFormulaTicker(t),
      )
      .slice(0, 45)

    const syncStartedAtMs = Date.now()
    set({ miniSyncingPriority: true })
    try {
      const rep = await api.refreshPrioritySymbolsEod(priorityList, onlyIfStale)
      set({ miniSyncingPriority: false })
      const didChange =
        !rep.skippedFresh &&
        (rep.updatedBars > 0 ||
          rep.updatedSplitsSymbols > 0 ||
          rep.updatedUnadjustedSymbols > 0 ||
          rep.healedPostDividendBars > 0 ||
          rep.updatedTickers.length > 0)
      if (didChange) {
        set((s) => {
          const updatedSet = new Set(rep.updatedTickers.map((t) => t.toUpperCase()))
          const baseReconciled = reconcileQuotesMapWithVnSessionClock(s.quotesMap)
          const nextQuotesMap: Record<string, WatchlistQuoteSnapshot> = {}
          for (const [k, v] of Object.entries(baseReconciled)) {
            const touched =
              updatedSet.size === 0 || updatedSet.has(k.toUpperCase())
            nextQuotesMap[k] =
              touched && v.isLiveQuote && (v.timestampMs ?? 0) < syncStartedAtMs
                ? { ...v, isLiveQuote: false }
                : v
          }
          return {
            eodSyncCompletedNonce: s.eodSyncCompletedNonce + 1,
            quotesMap: nextQuotesMap,
          }
        })
        const [status] = await Promise.all([
          api.getDataStatus().catch(() => null),
          get().refreshWatchlistQuotes(false),
          get().refreshCompanionData(false),
          get().loadYumekoForActiveTicker(),
        ])
        if (status) {
          set({ dataStatus: status })
        }
        if (!silent) {
          get().pushToast(
            'success',
            `Đã cập nhật ${Math.max(1, rep.updatedTickers.length || rep.updatedSplitsSymbols)} mã ưu tiên (Splits + Raw · VNINDEX ${rep.vnindexLatestDate ?? 'mới nhất'})`,
          )
        }
      } else {
        set((s) => ({
          quotesMap: reconcileQuotesMapWithVnSessionClock(s.quotesMap),
        }))
        if (!onlyIfStale) {
          const [status] = await Promise.all([
            api.getDataStatus().catch(() => null),
            get().refreshWatchlistQuotes(false),
          ])
          if (status) {
            set({ dataStatus: status })
          }
          if (!silent) {
            get().pushToast(
              'info',
              `Bảng giá & Danh mục đã đồng bộ phiên mới nhất (${rep.vnindexLatestDate ?? 'hiện tại'})`,
            )
          }
        }
      }
      return rep
    } catch (err) {
      set({ miniSyncingPriority: false })
      if (!silent) {
        get().pushToast('error', `Làm mới nhanh nhóm mã ưu tiên lỗi: ${String(err)}`)
      }
      return null
    }
  },

  syncAllDataOneClick: async () => {
    const state = get()
    if (
      state.syncingAllOneClick ||
      state.syncingEod ||
      state.dataStatus?.offlineMode ||
      state.replay?.active
    ) {
      return
    }
    cancelPendingCloudAutoPushTimer()
    set({ syncingAllOneClick: true })
    try {
      const latestSync = await api.syncGetStatus().catch(() => state.syncStatus)
      if (latestSync) {
        set({ syncStatus: latestSync })
      }
      if (latestSync?.doraemiTransport?.readyForCloudPush) {
        set({ cloudSyncActivity: 'syncing' })
        await flushPendingPersistSettings(get())
        const pushed = await api.syncDoraemiPushNow().catch(() => null)
        if (pushed) {
          const syncedAt = pushed.syncedAtMs || Date.now()
          lastCloudRemoteCheckAtMs = Date.now()
          if (pushed.pulledAndMergedBeforePush) {
            cancelPendingPersistSettings()
            get().bumpChatHydrationNonce()
            await get().bootstrap({ skipStartupTimers: true })
          }
          set({
            cloudSyncActivity: 'synced',
            lastCloudAutoSyncedAtMs: syncedAt,
          })
        } else {
          set((s) => ({
            cloudSyncActivity: s.dataStatus?.offlineMode ? 'offline' : 'error',
          }))
        }
        if (latestSync.doraemiTransport.hasPersonalRead) {
          await api
            .companionSyncRealPortfolio({ forceFull: false, backfillCandles: false })
            .catch(() => null)
        }
      }
      await get().syncUniverseEod('ALL_VN', 1500)
      const [status] = await Promise.all([
        api.getDataStatus().catch(() => null),
        get().refreshSyncStatus(),
        get().refreshBackupSnapshots(),
      ])
      if (status) {
        set({ dataStatus: status })
      }
    } finally {
      set({ syncingAllOneClick: false })
    }
  },

  refreshBackupSnapshots: async () => {
    try {
      const localBackupSnapshots = await api.backupListSnapshots()
      set({ localBackupSnapshots })
    } catch {
      // ignore on web preview
    }
  },

  createFullLocalBackupNow: async () => {
    try {
      await flushPendingPersistSettings(get())
      const snap = await api.backupCreateFullSnapshot('manual')
      await Promise.all([get().refreshBackupSnapshots(), get().refreshSyncStatus()])
      get().pushToast(
        'success',
        `💾 Đã sao lưu toàn bộ trên máy (${(snap.totalBytes / 1_048_576).toFixed(2)} MB · ${snap.stats.drawingsCount} hình vẽ · ${snap.stats.watchlistsCount} WL · ${snap.stats.agentLessonsCount} bài học AI · SHA-256 ✓)`,
      )
      return snap
    } catch (err) {
      get().pushToast('error', `Không thể tạo bản sao lưu cục bộ: ${String(err)}`)
      return null
    }
  },

  restoreLocalBackupNow: async (snapshotId) => {
    try {
      cancelPendingPersistSettings()
      await api.agentCancelChatTurn(null).catch(() => false)
      if (get().replay?.active) {
        await get().stopReplay()
      }
      cancelPendingPersistSettings()
      const rep = await api.backupRestoreSnapshot(snapshotId)
      cancelPendingPersistSettings()
      set((s) => ({
        companionChatMessages: [],
        chatHydrationNonce: s.chatHydrationNonce + 1,
        drawingsVersion: s.drawingsVersion + 1,
      }))
      await get().bootstrap({ skipStartupTimers: true })
      await Promise.all([get().refreshBackupSnapshots(), get().refreshSyncStatus()])
      get().pushToast(
        'success',
        `⏪ Đã khôi phục nguyên vẹn bản sao lưu ${rep.restoredSnapshotId} (${rep.stats.drawingsCount} hình vẽ · ${rep.stats.watchlistsCount} WL · ${rep.stats.agentLessonsCount} bài học AI)!`,
      )
      return true
    } catch (err) {
      get().pushToast('error', `Khôi phục bản sao lưu thất bại: ${String(err)}`)
      return false
    }
  },

  bumpChatHydrationNonce: () =>
    set((s) => ({
      chatHydrationNonce: s.chatHydrationNonce + 1,
      drawingsVersion: s.drawingsVersion + 1,
    })),

  applyLiveQuote: (quote) => {
    const prevSnap = get().quotesMap[quote.ticker]
    const rawIncomingMs =
      quote.timestamp_ms != null && Number.isFinite(quote.timestamp_ms) && quote.timestamp_ms > 0
        ? quote.timestamp_ms < 1e11
          ? quote.timestamp_ms * 1000
          : quote.timestamp_ms
        : 0
    const incomingRefMs = rawIncomingMs > 0 ? rawIncomingMs : Date.now()
    const clampedIncomingTsMs = clampVnQuoteTimestampMs(
      quote.ticker,
      rawIncomingMs,
      incomingRefMs,
    )
    const clampedPrevTsMs =
      prevSnap?.timestampMs != null && prevSnap.timestampMs > 0
        ? clampVnQuoteTimestampMs(
            quote.ticker,
            prevSnap.timestampMs,
            prevSnap.timestampMs < 1e11 ? prevSnap.timestampMs * 1000 : prevSnap.timestampMs,
          )
        : null
    const prevYmd = timestampMsToIctYmd(clampedPrevTsMs)
    const incomingYmd = timestampMsToIctYmd(clampedIncomingTsMs)
    if (prevSnap && prevYmd && incomingYmd && incomingYmd < prevYmd) {
      return
    }
    const hasIncomingPrice =
      typeof quote.last_price === 'number' &&
      Number.isFinite(quote.last_price) &&
      quote.last_price > 0
    const prevPrice = prevSnap?.lastPrice
    const nextPrice = hasIncomingPrice ? quote.last_price! : (prevPrice ?? null)
    const flashDir: 'up' | 'down' | null =
      hasIncomingPrice &&
      prevPrice !== null &&
      prevPrice !== undefined &&
      nextPrice !== null &&
      nextPrice !== prevPrice
        ? nextPrice > prevPrice
          ? 'up'
          : 'down'
        : null

    set((s) => {
      const updated = mergeIncomingLiveQuoteSnapshot(
        s.quotesMap[quote.ticker],
        quote,
        clampedIncomingTsMs,
        incomingYmd,
        hasIncomingPrice,
      )
      if (!updated) return s
      const nextFlash = { ...s.quoteFlashMap }
      const nowMs = Date.now()
      const lastFlash = lastFlashTsByTicker.get(quote.ticker) ?? 0
      // Throttle flash triggers to >= 400ms per symbol (<= 2.5Hz, WCAG 2.3.1 safe, `BUG-030`).
      if (flashDir && nowMs - lastFlash >= 400) {
        lastFlashTsByTicker.set(quote.ticker, nowMs)
        nextFlash[quote.ticker] = {
          dir: flashDir,
          nonce: (nextFlash[quote.ticker]?.nonce ?? 0) + 1,
        }
      }
      return {
        quotesMap: { ...s.quotesMap, [quote.ticker]: updated },
        quoteFlashMap: nextFlash,
      }
    })

    // Evaluate armed price alerts when live price ticks across target
    if (prevPrice !== null && prevPrice !== undefined && nextPrice !== null && nextPrice !== prevPrice) {
      void api.checkPriceAlerts(quote.ticker, prevPrice, nextPrice).then((fired) => {
        if (fired.length > 0) {
          set((s) => ({
            alerts: s.alerts.map((a) => fired.find((f) => f.id === a.id) ?? a),
          }))
          for (const f of fired) {
            notifyAlertTriggered(f)
            get().pushToast('warning', `🔔 Cảnh báo ${f.ticker}: ${f.message || `Chạm mốc ${f.targetPrice}`}`)
          }
        }
      })
    }
  },

  addSymbolToWatchlist: async (ticker) => {
    const wlId = get().activeWatchlistId
    await api.addWatchlistSymbol(wlId, ticker)
    set((s) => ({
      watchlists: s.watchlists.map((w) =>
        w.id === wlId && !w.tickers.includes(ticker) ? { ...w, tickers: [...w.tickers, ticker] } : w,
      ),
    }))
    get().scheduleCloudAutoPush()
    await get().refreshWatchlistQuotes()
  },

  removeSymbolFromWatchlist: async (ticker) => {
    const wlId = get().activeWatchlistId
    await api.removeWatchlistSymbol(wlId, ticker)
    set((s) => ({
      watchlists: s.watchlists.map((w) =>
        w.id === wlId ? { ...w, tickers: w.tickers.filter((t) => t !== ticker) } : w,
      ),
    }))
    get().scheduleCloudAutoPush()
  },

  createNewWatchlist: async (name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    const id = `wl_${Date.now()}`
    const group = await api.createWatchlist(id, trimmed)
    set((s) => ({
      watchlists: [...s.watchlists, group],
      activeWatchlistId: group.id,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'activeWatchlistId',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
  },

  renameWatchlist: async (id, name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    await api.renameWatchlist(id, trimmed)
    set((s) => ({
      watchlists: s.watchlists.map((w) => (w.id === id ? { ...w, name: trimmed } : w)),
    }))
    get().scheduleCloudAutoPush()
    get().pushToast('success', `Đã đổi tên danh mục → "${trimmed}"`)
  },

  deleteWatchlistById: async (id) => {
    const lists = get().watchlists
    if (lists.length <= 1) {
      get().pushToast('warning', 'Cần giữ lại tối thiểu 1 danh mục theo dõi')
      return
    }
    await api.deleteWatchlist(id)
    const remaining = lists.filter((w) => w.id !== id)
    set((s) => ({
      watchlists: remaining,
      activeWatchlistId: s.activeWatchlistId === id ? (remaining[0]?.id ?? '') : s.activeWatchlistId,
      settingsFieldUpdatedAtMs:
        s.activeWatchlistId === id
          ? stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, ['activeWatchlistId'])
          : s.settingsFieldUpdatedAtMs,
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
    get().pushToast('info', 'Đã xóa danh mục theo dõi')
  },

  reorderWatchlistSymbols: async (watchlistId, tickers) => {
    set((s) => ({
      watchlists: s.watchlists.map((w) => (w.id === watchlistId ? { ...w, tickers } : w)),
    }))
    await api.reorderWatchlistSymbols(watchlistId, tickers)
    get().scheduleCloudAutoPush()
  },

  setSymbolFlag: async (ticker, color) => {
    const up = ticker.trim().toUpperCase()
    if (!up) return
    if (!color) {
      await api.clearSymbolFlag(up)
      set((s) => {
        const next = { ...s.symbolFlags }
        delete next[up]
        return { symbolFlags: next }
      })
    } else {
      const rec = await api.setSymbolFlag(up, color)
      set((s) => ({ symbolFlags: { ...s.symbolFlags, [rec.ticker]: rec.color } }))
    }
    get().scheduleCloudAutoPush()
  },

  createNewAlert: async (ticker, condition, targetPrice, message, opts) => {
    const rec = await api.createAlert(ticker, condition, targetPrice, message, opts)
    set((s) => ({ alerts: [rec, ...s.alerts] }))
    get().scheduleCloudAutoPush()
    const kindLabel =
      opts?.alertKind === 'drawing'
        ? 'đường vẽ'
        : opts?.alertKind === 'indicator'
          ? 'chỉ báo / tín hiệu'
          : `@ ${targetPrice.toLocaleString('en-US')}`
    get().pushToast('success', `Đã tạo cảnh báo ${ticker} (${kindLabel})`)
  },

  updateExistingAlert: async (params) => {
    const updated = await api.updateAlert(params)
    set((s) => ({ alerts: s.alerts.map((a) => (a.id === updated.id ? updated : a)) }))
    get().scheduleCloudAutoPush()
    get().pushToast('success', `Đã cập nhật cảnh báo ${updated.ticker}`)
  },

  toggleAlert: async (id, status) => {
    await api.toggleAlertStatus(id, status)
    set((s) => ({ alerts: s.alerts.map((a) => (a.id === id ? { ...a, status } : a)) }))
    get().scheduleCloudAutoPush()
  },

  removeAlert: async (id) => {
    await api.deleteAlert(id)
    set((s) => ({ alerts: s.alerts.filter((a) => a.id !== id) }))
    get().scheduleCloudAutoPush()
  },

  scanAllWatchlistAlerts: async (silent = false) => {
    try {
      const fired = await api.scanWatchlistAlerts()
      if (fired.length > 0) {
        set((s) => ({
          alerts: s.alerts.map((a) => fired.find((f) => f.id === a.id) ?? a),
        }))
        for (const f of fired) {
          notifyAlertTriggered(f)
          get().pushToast('warning', `🔔 Watchlist Alert ${f.ticker}: ${f.message || `Khớp mốc ${f.targetPrice}`}`)
        }
      } else if (!silent) {
        get().pushToast('info', 'Quét xong toàn bộ cảnh báo đang chờ — chưa có mã nào kích hoạt')
      }
      return fired
    } catch (err) {
      if (!silent) get().pushToast('error', `Lỗi quét cảnh báo: ${String(err)}`)
      return []
    }
  },

  checkLiveBarAlerts: async (ticker, interval) => {
    const hasArmed = get().alerts.some(
      (a) =>
        a.status === 'armed' &&
        a.ticker.toUpperCase() === ticker.toUpperCase() &&
        (a.alertKind === 'drawing' || a.alertKind === 'indicator'),
    )
    if (!hasArmed) return
    try {
      const fired = await api.checkBarAlerts(ticker, interval)
      if (fired.length > 0) {
        set((s) => ({
          alerts: s.alerts.map((a) => fired.find((f) => f.id === a.id) ?? a),
        }))
        for (const f of fired) {
          notifyAlertTriggered(f)
          get().pushToast('warning', `🔔 Cảnh báo ${f.ticker}: ${f.message || f.condition}`)
        }
      }
    } catch {
      // ignore transient eval failures
    }
  },

  saveCurrentIndicatorTemplate: async (name, description) => {
    const effSlot = resolveEffectiveActiveSlotId(get())
    const activePane = get().panes.find((p) => p.slotId === effSlot) ?? get().panes[0]
    try {
      const saved = await api.saveIndicatorTemplate(name, activePane.indicators, description)
      set((s) => ({
        indicatorTemplates: [saved, ...s.indicatorTemplates.filter((t) => t.id !== saved.id)],
      }))
      get().scheduleCloudAutoPush()
      get().pushToast('success', `Đã lưu mẫu chỉ báo "${saved.name}"`)
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  applyIndicatorTemplate: (tpl) => {
    const slot = resolveEffectiveActiveSlotId(get())
    const curPane = get().panes.find((p) => p.slotId === slot)
    const prevIndicators = curPane ? curPane.indicators.map((i) => ({ ...i })) : []
    const freshIndicators = instantiateTemplateIndicators(tpl)
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? { ...p, maximizedPaneId: null, indicators: freshIndicators }
          : p,
      ),
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, ['panes']),
    }))
    void api.savePaneIndicators(slot, freshIndicators)
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
    get().pushToast('info', `Đã áp dụng mẫu chỉ báo "${tpl.name}" (${freshIndicators.length} chỉ báo)`)
  },

  deleteIndicatorTemplate: async (id) => {
    await api.deleteIndicatorTemplate(id)
    set((s) => ({ indicatorTemplates: s.indicatorTemplates.filter((t) => t.id !== id) }))
    get().scheduleCloudAutoPush()
  },

  saveCurrentLayout: async (name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    const s = get()
    const id = `layout_${Date.now()}`
    const rec = await api.saveLayout(id, trimmed, {
      gridLayout: s.gridLayout,
      sync: s.sync,
      panes: s.panes,
    })
    set((st) => ({ layouts: [rec, ...st.layouts.filter((l) => l.id !== rec.id)] }))
    get().scheduleCloudAutoPush()
    get().pushToast('success', `Đã lưu bố cục "${trimmed}" vào SQLite`)
  },

  applySavedLayout: (layout) => {
    const json = layout.layoutJson
    const gridLayout = (json.gridLayout as GridLayoutKind) ?? '1'
    const sync = (json.sync as SyncOptions) ?? get().sync
    const panes = Array.isArray(json.panes) ? (json.panes as ChartPaneConfig[]) : get().panes
    set((s) => ({
      gridLayout,
      sync,
      panes,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'gridLayout',
        'sync',
        'panes',
      ]),
    }))
    schedulePersistSettings(get())
    get().scheduleCloudAutoPush()
    get().pushToast('info', `Đã nạp bố cục "${layout.name}"`)
  },

  deleteSavedLayout: async (id) => {
    await api.deleteLayout(id)
    set((s) => ({ layouts: s.layouts.filter((l) => l.id !== id) }))
    get().scheduleCloudAutoPush()
  },

  toggleOfflineMode: async () => {
    const next = !(get().dataStatus?.offlineMode ?? false)
    if (next) {
      cancelPendingCloudAutoPushTimer()
    }
    const status = await api.setOfflineMode(next)
    set((s) => ({
      dataStatus: status,
      cloudSyncActivity: status.offlineMode
        ? 'offline'
        : s.syncStatus?.doraemiTransport?.readyForCloudPush && s.lastCloudAutoSyncedAtMs
          ? 'synced'
          : 'idle',
    }))
    if (!status.offlineMode) {
      void get().checkAndAutoPullCloudIfNewer({ force: true })
    }
    get().pushToast('info', next ? 'Đã chuyển sang chế độ Offline (SQLite cục bộ)' : 'Đã bật kết nối Online Realtime')
  },

  importCafeFDirectory: async (dir, includeRaw = true) => {
    const trimmed = dir.trim()
    if (!trimmed || get().importingCafeF) return
    set({ importingCafeF: true })
    try {
      const summary = await api.importCafeFDir(trimmed, includeRaw)
      const status = await api.getDataStatus()
      set({ dataStatus: status, importingCafeF: false })
      await Promise.all([
        get().refreshWatchlistQuotes(false),
        get().refreshBroker(),
        get().refreshYumekoStatus(),
        get().loadYumekoForActiveTicker(),
        get().refreshExportedVerdicts(),
        get().refreshCompanionData(false),
        get().refreshBackupSnapshots(),
        api
          .getAlertDeliveryConfig()
          .then((cfg) => setOsNotificationEnabled(Boolean(cfg.osNotificationEnabled)))
          .catch(() => {}),
      ])

      if (typeof window !== 'undefined') {
        window.setTimeout(() => {
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.replay?.active && !blindActive) {
            void api
              .runStockScreener({
                exchangeFilter: 'ALL_VN',
                autoRefreshStale: false,
                respectReplayCursor: true,
                maxSymbols: 1500,
              })
              .catch(() => {})
          }
        }, 1800)
      }
      get().pushToast(
        'success',
        `Đã nạp ${summary.distinct_symbols.toLocaleString('en-US')} mã (${summary.total_bars_written.toLocaleString('en-US')} nến${includeRaw ? ', kèm RAW' : ''}) vào SQLite trong ${summary.elapsed_ms}ms`,
      )
    } catch (err) {
      set({ importingCafeF: false })
      get().pushToast('error', `Không thể nạp thư mục CafeF: ${String(err)}`)
    }
  },

  refreshSyncStatus: async () => {
    try {
      const syncStatus = await api.syncGetStatus()
      set((s) => ({
        syncStatus,
        cloudSyncActivity: s.dataStatus?.offlineMode
          ? 'offline'
          : s.cloudSyncActivity === 'syncing' || s.cloudSyncActivity === 'checking'
            ? s.cloudSyncActivity
            : syncStatus.doraemiTransport?.readyForCloudPush &&
                (syncStatus.lastSyncedAtMs || s.lastCloudAutoSyncedAtMs)
              ? 'synced'
              : s.cloudSyncActivity === 'error'
                ? 'error'
                : 'idle',
        lastCloudAutoSyncedAtMs: s.lastCloudAutoSyncedAtMs ?? syncStatus.lastSyncedAtMs ?? null,
      }))
    } catch {
      // ignore
    }
  },

  syncVnUniverseCatalog: async () => {
    if (get().syncingCatalog) return
    set({ syncingCatalog: true })
    try {
      const res = await api.syncVnUniverseCatalog()
      const status = await api.getDataStatus()
      set({ dataStatus: status, syncingCatalog: false })
      get().pushToast(
        'success',
        `Đã đồng bộ danh mục ${res.discoveredSymbols.toLocaleString('en-US')} mã VN (cập nhật ${res.upsertedSymbols.toLocaleString('en-US')} mã trong ${res.elapsedMs}ms)`,
      )
    } catch (err) {
      set({ syncingCatalog: false })
      get().pushToast('error', `Lỗi đồng bộ danh mục VN: ${String(err)}`)
    }
  },

  syncUniverseEod: async (scope = 'ALL_VN', maxSymbols = 1500, syncPitBctc) => {
    if (get().dataStatus?.offlineMode) {
      get().pushToast('info', OFFLINE_MODE_REFRESH_TOAST_VI)
      return
    }
    if (get().syncingEod) return
    const explicitOrChecked =
      syncPitBctc !== undefined ? syncPitBctc : get().eodSyncIncludePitBctc ? true : null
    const effectiveSyncPitBctc: boolean | null = explicitOrChecked === true ? true : null
    set({
      syncingEod: true,
      eodSyncProgress: {
        scope,
        completed: 0,
        total: 0,
        currentTicker: '',
        updatedSymbols: 0,
        updatedBars: 0,
        failedSymbols: 0,
        done: false,
      },
    })
    try {
      const syncStartedAtMs = Date.now()
      const wl = get().watchlists.find((w) => w.id === get().activeWatchlistId)
      const summary = await api.syncUniverseEod(
        {
          scope,
          tickers: scope === 'WATCHLIST' ? (wl?.tickers ?? []) : undefined,
          maxSymbols,
          syncPitBctc: effectiveSyncPitBctc,
        },
        (progress) => set({ eodSyncProgress: progress }),
      )
      const status = await api.getDataStatus()
      set((s) => {
        const resetLiveFlagsMap = reconcileQuotesMapWithVnSessionClock(
          s.quotesMap,
          summary.updatedBars > 0 ? syncStartedAtMs : undefined,
        )
        return {
          dataStatus: status,
          syncingEod: false,
          eodSyncProgress: summary,
          eodSyncCompletedNonce: s.eodSyncCompletedNonce + 1,
          quotesMap: resetLiveFlagsMap,
        }
      })
      await Promise.all([
        get().refreshWatchlistQuotes(false),
        get().refreshBroker(),
        get().refreshYumekoStatus(),
        get().loadYumekoForActiveTicker(),
        get().refreshExportedVerdicts(),
        get().refreshCompanionData(false),
        get().refreshBackupSnapshots(),
        api
          .getAlertDeliveryConfig()
          .then((cfg) => setOsNotificationEnabled(Boolean(cfg.osNotificationEnabled)))
          .catch(() => {}),
      ])

      if (typeof window !== 'undefined') {
        window.setTimeout(() => {
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.replay?.active && !blindActive) {
            void api
              .runStockScreener({
                exchangeFilter: 'ALL_VN',
                autoRefreshStale: false,
                respectReplayCursor: true,
                maxSymbols: 1500,
              })
              .catch(() => {})
          }
        }, 1800)
      }
      const stale = status.freshness?.staleSeries ?? 0
      const vniDate =
        summary.vnindexLatestDate ?? status.freshness?.expectedSessionDate ?? 'phiên mới nhất'
      const rawNote = summary.syncedUnadjustedSymbols
        ? `, +${summary.syncedUnadjustedSymbols} mã Raw VND`
        : ''
      get().pushToast(
        'success',
        stale === 0
          ? `Đồng Bộ Chốt Phiên 15:10 xong (+${summary.updatedBars.toLocaleString('en-US')} nến / ${summary.updatedSymbols} mã Splits${rawNote}) — VNINDEX ${vniDate}, Tờ Lệnh Sáng T+1 đã làm mới!`
          : `Đồng Bộ Chốt Phiên 15:10 xong (+${summary.updatedBars.toLocaleString('en-US')} nến / ${summary.updatedSymbols} mã Splits${rawNote}) — VNINDEX ${vniDate}`,
      )
    } catch (err) {
      set({ syncingEod: false })
      get().pushToast('error', `Lỗi đồng bộ EOD: ${String(err)}`)
    }
  },

  // ─── Causal Multi-Timeframe Bar Replay ─────────────────────────────────────

  setReplaySelectingCut: (replaySelectingCut) => set({ replaySelectingCut }),
  setReplayBlindMode: (replayBlindMode) => set({ replayBlindMode }),

  startReplay: async (cutTimestampMs) => {
    const state = get()
    const effSlot = resolveEffectiveActiveSlotId(state)
    const activePane = state.panes.find((p) => p.slotId === effSlot) ?? state.panes[0]
    const visibleCount =
      state.gridLayout === '1' ? 1 : state.gridLayout === '2v' || state.gridLayout === '2h' ? 2 : state.gridLayout === '3' ? 3 : 4
    // Collect ALL open visible panes sharing `activePane.ticker` so backend picks the finest TF (e.g. `1h` for `1h`+`4h` MTF Replay, `BUG-040`)!
    const siblingIntervals = Array.from(
      new Set(
        state.panes
          .slice(0, visibleCount)
          .filter((p) => p.ticker.toUpperCase() === activePane.ticker.toUpperCase())
          .map((p) => p.interval),
      ),
    )
    if (!siblingIntervals.includes(activePane.interval)) {
      siblingIntervals.push(activePane.interval)
    }

    try {
      const snap = await api.replayStart(activePane.ticker, activePane.interval, cutTimestampMs, siblingIntervals)
      setActiveCausalAsOf(resolveEffectiveCausalAsOf(state.yumekoAsOf, snap))
      set((s) => ({
        activeSlotId:
          s.uiMode !== 'pro' ||
          s.gridLayout === '1' ||
          (s.panes[0]?.ticker.toUpperCase() ?? '') === activePane.ticker.toUpperCase()
            ? 'pane-0'
            : activePane.slotId,
        replay: snap,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'start', snapshot: snap })
      const tfList = (snap.trackedIntervals ?? [snap.interval]).join(' + ')
      get().pushToast(
        'info',
        `Bar Replay nhân quả kích hoạt (${tfList} · nến ${snap.cursorIndex + 1}/${snap.totalBars})`,
      )
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },

  startRandomBlindDrill: async (theme) => {
    try {
      const slot = 'pane-0'
      const curPane = get().panes.find((p) => p.slotId === slot) ?? get().panes[0]
      const savedOrigin =
        curPane && !curPane.ticker.startsWith('MÃ ẨN')
          ? {
              slotId: curPane.slotId,
              ticker: curPane.ticker,
              interval: curPane.interval,
              showVnBands: curPane.showVnBands,
            }
          : get().preBlindDrillState
      const snap = await api.replayStartRandomBlindDrill('1D', null, theme ?? null)
      set((s) => ({
        activeSlotId: slot,
        preBlindDrillState: savedOrigin ?? s.preBlindDrillState,
        revealedBlindDrawings: null,
        sumiAgentViewMode: 'drawer',
        panes: s.panes.map((p) =>
          p.slotId === slot
            ? { ...p, ticker: snap.ticker, interval: '1D', showVnBands: false }
            : p,
        ),
        replay: snap,
        replayBlindMode: true,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      get().pushToast(
        'success',
        `🎲 Bắt đầu Luyện Mù Ngẫu Nhiên (${snap.ticker} · Giá chuẩn hóa về 100.00 · Trục X chỉ hiện Phiên #N)`,
      )
    } catch (err) {
      get().pushToast('error', `Không thể khởi động Blind Drill: ${String(err)}`)
    }
  },

  startCampaignDojoBlindDrill: async (campaign, signalTimestampMs) => {
    try {
      const slot = 'pane-0'
      const curPane = get().panes.find((p) => p.slotId === slot) ?? get().panes[0]
      const savedOrigin =
        curPane && !curPane.ticker.startsWith('MÃ ẨN')
          ? {
              slotId: curPane.slotId,
              ticker: curPane.ticker,
              interval: curPane.interval,
              showVnBands: curPane.showVnBands,
            }
          : get().preBlindDrillState
      const hasDirectSignalBar = Boolean(
        signalTimestampMs && signalTimestampMs > 0 && signalTimestampMs < campaign.entryTimestampMs,
      )
      const anchorMs = hasDirectSignalBar ? (signalTimestampMs as number) : campaign.entryTimestampMs
      const snap = await api.replayStartCampaignBlindDrill(
        campaign.ticker,
        anchorMs,
        !hasDirectSignalBar,
        '1D',
      )
      set((s) => ({
        activeSlotId: slot,
        inspectedAutonomousCampaign: null,
        bottomDockMaximized: false,
        bottomDockFullTableMode: false,
        sumiAgentViewMode: 'drawer',
        preBlindDrillState: savedOrigin ?? s.preBlindDrillState,
        revealedBlindDrawings: null,
        panes: s.panes.map((p) =>
          p.slotId === slot
            ? { ...p, ticker: snap.ticker, interval: '1D', showVnBands: false }
            : p,
        ),
        replay: snap,
        replayBlindMode: true,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      get().pushToast(
        'success',
        `🥋 Luyện Tập Mù Chiến Dịch #${campaign.campaignId} (${snap.ticker} · Chuẩn hóa 100.00 ngay trước nến BUY_LO_1)`,
      )
    } catch (err) {
      get().pushToast('error', `Không thể mở Dojo Replay chiến dịch: ${String(err)}`)
    }
  },

  revealBlindDrill: async () => {
    try {
      const snap = await api.replayRevealBlindDrill()
      const bd = snap.blindDrill
      const realTicker =
        bd?.realTicker || (!snap.ticker.startsWith('MÃ ẨN') ? snap.ticker : '')
      const slot = 'pane-0'
      setActiveCausalAsOf(resolveEffectiveCausalAsOf(get().yumekoAsOf, snap))
      const migratedDrawings = realTicker
        ? await api.getDrawings(realTicker).catch(() => [] as SavedDrawingRecord[])
        : ([] as SavedDrawingRecord[])
      set((s) => ({
        activeSlotId: slot,
        preBlindDrillState: null,
        replay: snap,
        replayPlaying: false,
        replayBlindMode: false,
        debriefModalOpen: true,
        broker: snap.broker ?? s.broker,
        panes: realTicker
          ? s.panes.map((p) =>
              p.slotId === slot
                ? {
                    ...p,
                    ticker: realTicker,
                    showVnBands: resolveEffectiveShowVnBands(
                      p.interval,
                      realTicker,
                      p.vnBandsMode,
                      p.showVnBands,
                    ),
                  }
                : p,
            )
          : s.panes,
        replayResetNonce: s.replayResetNonce + 1,
        drawingsVersion: s.drawingsVersion + 1,
        revealedBlindDrawings: realTicker
          ? {
              slotId: slot,
              ticker: realTicker,
              records: migratedDrawings,
              nonce: (s.revealedBlindDrawings?.nonce ?? 0) + 1,
            }
          : null,
      }))
      if (realTicker) {
        get().pushToast(
          'info',
          `👁 Đã lật mở đề — Mã gốc: ${realTicker} (Mốc cắt lịch sử: ${bd?.cutDate ?? 'PIT'})`,
        )
      }
      await get().completeDojoPracticeSession()
      get().scheduleCloudAutoPush()
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  stepReplay: async (delta) => {
    try {
      const snap = await api.replayStep(delta)
      const barsMap: Record<string, OhlcvBar> = { ...(snap.steppedBarsByInterval ?? {}) }
      if (snap.steppedBar && !barsMap[snap.interval]) {
        barsMap[snap.interval] = snap.steppedBar
      }
      const hasSteppedMap = Object.keys(barsMap).length > 0
      const firedAlerts = snap.triggeredAlerts ?? []

      const prevStatus = get().replay?.status
      set((s) => ({
        replay: snap,
        replayPlaying: snap.status === 'Completed' ? false : s.replayPlaying,
        debriefModalOpen:
          snap.status === 'Completed' && prevStatus !== 'Completed' ? true : s.debriefModalOpen,
        broker: snap.broker ?? s.broker,
        replayResetNonce: hasSteppedMap ? s.replayResetNonce : s.replayResetNonce + 1,
        replaySteppedBar: snap.steppedBar
          ? { bar: snap.steppedBar, nonce: (s.replaySteppedBar?.nonce ?? 0) + 1 }
          : null,
        replayStepEvent: hasSteppedMap
          ? {
              ticker: snap.ticker,
              barsByInterval: barsMap,
              nonce: (s.replayStepEvent?.nonce ?? 0) + 1,
            }
          : null,
      }))

      for (const f of firedAlerts) {
        notifyAlertTriggered(f)
        get().pushToast(
          'warning',
          `🔔 Cảnh báo [Giả lập Replay] ${f.ticker}: ${f.message || `Chạm mốc ${f.targetPrice}`}`,
        )
      }
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'step', snapshot: snap })
      if (snap.status === 'Completed' && prevStatus !== 'Completed') {
        await get().completeDojoPracticeSession()
      }
    } catch (err) {
      set({ replayPlaying: false })
      get().pushToast('error', String(err))
    }
  },

  jumpReplay: async (targetTimestampMs) => {
    try {
      const snap = await api.replayJump(targetTimestampMs)
      set((s) => ({
        replay: snap,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'jump', snapshot: snap })
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  setReplaySpeed: async (mult) => {
    const clamped = await api.replaySetSpeed(mult)
    set((s) => (s.replay ? { replay: { ...s.replay, speedMultiplier: clamped } } : s))
  },

  setReplayPlaying: (replayPlaying) => set({ replayPlaying }),

  stopReplay: async () => {
    await api.replayStop()
    setActiveCausalAsOf(resolveEffectiveCausalAsOf(get().yumekoAsOf, null))
    set((s) => ({
      replay: null,
      preBlindDrillState: null,
      revealedBlindDrawings: null,
      panes: restorePanesExitingBlindDrill(s.panes, s.preBlindDrillState, true),
      replaySelectingCut: false,
      replayPlaying: false,
      replaySteppedBar: null,
      replayStepEvent: null,
      replayResetNonce: s.replayResetNonce + 1,
      bottomDockTab: s.bottomDockTab === 'paper' ? 'real_portfolio' : s.bottomDockTab,
    }))
    void api.broadcastSyncEvent('sumi:sync_replay', { action: 'stop', snapshot: null })
    await Promise.all([
      get().refreshBroker(),
      get().refreshCompanionData(false),
      api
        .getDataStatus()
        .then((st) => {
          if (st) set({ dataStatus: st })
        })
        .catch(() => {}),
    ])
    void get().loadYumekoForActiveTicker()
    get().pushToast('info', 'Đã thoát Bar Replay — khôi phục dữ liệu đầy đủ & sổ lệnh Live nguyên vẹn')
  },

  saveCurrentReplaySession: async (name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    try {
      const saved = await api.saveReplaySession(trimmed, get().replayBlindMode)
      set((s) => ({
        replaySessions: [saved, ...s.replaySessions.filter((r) => r.id !== saved.id)],
      }))
      get().scheduleCloudAutoPush()
      get().pushToast('success', `Đã lưu phiên Bar Replay "${saved.name}" (kèm sổ lệnh luyện tập)`)
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  resumeSavedReplaySession: async (id) => {
    try {
      const savedMeta = get().replaySessions.find((r) => r.id === id)
      const snap = await api.resumeReplaySession(id)
      const tracked = (snap.trackedIntervals ?? [snap.interval]) as IntervalKey[]
      const isVn =
        snap.ticker.startsWith('HOSE:') || snap.ticker.startsWith('HNX:') || snap.ticker.startsWith('UPCOM:')
      set((s) => {
        // Auto-configure 2v layout if the saved session tracked 2+ timeframes (e.g. `1h + 4h`)!
        let nextLayout = s.gridLayout
        let nextPanes = s.panes
        if (tracked.length >= 2) {
          nextLayout = s.gridLayout === '1' ? '2v' : s.gridLayout
          nextPanes = s.panes.map((p, idx) =>
            idx < tracked.length
              ? { ...p, ticker: snap.ticker, interval: tracked[idx], showVnBands: isVn }
              : p,
          )
        } else {
          nextPanes = s.panes.map((p) =>
            p.slotId === s.activeSlotId
              ? { ...p, ticker: snap.ticker, interval: snap.interval as IntervalKey, showVnBands: isVn }
              : p,
          )
        }
        return {
          gridLayout: nextLayout,
          panes: nextPanes,
          replay: snap,
          replayBlindMode: savedMeta?.blindMode ?? true,
          replaySelectingCut: false,
          replayPlaying: false,
          replaySteppedBar: null,
          replayStepEvent: null,
          replayResetNonce: s.replayResetNonce + 1,
          broker: snap.broker ?? s.broker,
        }
      })
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'start', snapshot: snap })
      get().pushToast(
        'success',
        `Đã khôi phục phiên "${savedMeta?.name ?? snap.ticker}" (${tracked.join(' + ')} · nến ${snap.cursorIndex + 1}/${snap.totalBars})`,
      )
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  deleteSavedReplaySession: async (id) => {
    await api.deleteReplaySession(id)
    set((s) => ({ replaySessions: s.replaySessions.filter((r) => r.id !== id) }))
    get().scheduleCloudAutoPush()
  },

  applyRemoteReplaySync: (payload) => {
    if (payload.action === 'stop' || !payload.snapshot) {
      set((s) => ({
        replay: null,
        preBlindDrillState: null,
        panes: restorePanesExitingBlindDrill(s.panes, s.preBlindDrillState, false),
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        bottomDockTab: s.bottomDockTab === 'paper' ? 'real_portfolio' : s.bottomDockTab,
      }))
      return
    }
    const snap = payload.snapshot
    const barsMap: Record<string, OhlcvBar> = { ...(snap.steppedBarsByInterval ?? {}) }
    if (snap.steppedBar && !barsMap[snap.interval]) {
      barsMap[snap.interval] = snap.steppedBar
    }
    const isStep = payload.action === 'step' && Object.keys(barsMap).length > 0
    set((s) => ({
      replay: snap,
      replaySelectingCut: false,
      replayResetNonce: isStep ? s.replayResetNonce : s.replayResetNonce + 1,
      replayStepEvent: isStep
        ? { ticker: snap.ticker, barsByInterval: barsMap, nonce: (s.replayStepEvent?.nonce ?? 0) + 1 }
        : null,
      broker: snap.broker ?? s.broker,
    }))
  },

  // ─── Paper Broker ──────────────────────────────────────────────────────────

  refreshBroker: async () => {
    const state = get()
    const effSlot = resolveEffectiveActiveSlotId(state)
    const activePane = state.panes.find((p) => p.slotId === effSlot) ?? state.panes[0]
    if (activePane.ticker.startsWith('MÃ ẨN') && !state.replay?.active) return
    if (isSyntheticFormulaTicker(activePane.ticker)) {
      ++brokerRequestSeq
      return
    }
    const key = `${activePane.ticker.toUpperCase()}|${activePane.interval}`
    if (inFlightBrokerKey === key && inFlightBrokerPromise) {
      return inFlightBrokerPromise
    }
    inFlightBrokerKey = key
    const reqSeq = ++brokerRequestSeq
    const p = (async () => {
      try {
        const snap = await api.brokerGetState(activePane.ticker, activePane.interval)
        if (reqSeq === brokerRequestSeq) {
          set({ broker: snap })
        }
      } catch {
        // ignore if chart has no cached bars yet
      } finally {
        if (inFlightBrokerKey === key) {
          inFlightBrokerKey = null
          inFlightBrokerPromise = null
        }
      }
    })()
    inFlightBrokerPromise = p
    return p
  },

  setBrokerSnapshot: (broker) => set({ broker }),

  // ─── Wave 4: Compare (+), Fundamentals (DN01/TV) & Saved Screener Presets ──

  addCompareTicker: (rawTicker, slotId) => {
    const clean = rawTicker.trim().toUpperCase()
    if (!clean) return
    const targetSlot = slotId ?? resolveEffectiveActiveSlotId(get())
    const pane = get().panes.find((p) => p.slotId === targetSlot)
    const normalized =
      clean.includes(':') || /[/*+()-]/.test(clean) ? clean : `HOSE:${clean}`
    if (pane && normalized === pane.ticker.toUpperCase()) return
    set((s) => {
      const existing = s.compareTickersBySlot[targetSlot] ?? []
      if (existing.includes(normalized) || existing.length >= 6) return s
      return {
        compareTickersBySlot: {
          ...s.compareTickersBySlot,
          [targetSlot]: [...existing, normalized],
        },
        compareVersion: s.compareVersion + 1,
      }
    })
  },

  removeCompareTicker: (ticker, slotId) => {
    const targetSlot = slotId ?? resolveEffectiveActiveSlotId(get())
    const up = ticker.trim().toUpperCase()
    set((s) => {
      const existing = s.compareTickersBySlot[targetSlot] ?? []
      const next = existing.filter((t) => t.toUpperCase() !== up)
      return {
        compareTickersBySlot: { ...s.compareTickersBySlot, [targetSlot]: next },
        compareVersion: s.compareVersion + 1,
      }
    })
  },

  clearCompareTickers: (slotId) => {
    const targetSlot = slotId ?? resolveEffectiveActiveSlotId(get())
    set((s) => ({
      compareTickersBySlot: { ...s.compareTickersBySlot, [targetSlot]: [] },
      compareVersion: s.compareVersion + 1,
    }))
  },

  loadFundamentalsForTicker: async (ticker, explicitAsOf) => {
    const key = ticker.trim().toUpperCase()
    if (!key) return null
    const state = get()
    const effectiveAsOf =
      explicitAsOf !== undefined
        ? explicitAsOf
        : resolveEffectiveCausalAsOf(state.yumekoAsOf, state.replay)
    setActiveCausalAsOf(effectiveAsOf)
    const normAsOf = normalizeAsOfKey(effectiveAsOf)
    const scopedKey = `${key}|${normAsOf}`
    const inFlight = inFlightFundamentalsByKey.get(scopedKey)
    if (inFlight) return inFlight

    const promise: Promise<SymbolFundamentalsResponse | null> = (async () => {
      try {
        const rawData = await api.getSymbolFundamentals(
          key,
          normAsOf === 'LIVE' ? null : normAsOf,
        )
        const data =
          normAsOf === 'LIVE' ? rawData : clampFundamentalsToCausalAsOf(rawData, normAsOf)
        setFundamentalsCache(key, data, normAsOf === 'LIVE' ? null : normAsOf)
        set((s) => ({
          fundamentalsByTicker: {
            ...s.fundamentalsByTicker,
            [scopedKey]: data,
            ...(normAsOf === 'LIVE' ? { [key]: data } : {}),
          },
          fundamentalsVersion: s.fundamentalsVersion + 1,
        }))
        return data
      } catch {
        return null
      }
    })().finally(() => {
      if (inFlightFundamentalsByKey.get(scopedKey) === promise) {
        inFlightFundamentalsByKey.delete(scopedKey)
      }
    })
    inFlightFundamentalsByKey.set(scopedKey, promise)
    return promise
  },

  refreshSavedScreens: async () => {
    try {
      const screens = await api.listSavedScreens()
      set({ savedScreens: screens })
    } catch {
      // ignore
    }
  },

  saveScreenerPreset: async (name, filterJson, id) => {
    const trimmed = name.trim()
    if (!trimmed) return
    try {
      const rec = await api.saveScreen(trimmed, filterJson, id ?? null)
      set((s) => ({
        savedScreens: [rec, ...s.savedScreens.filter((x) => x.id !== rec.id)],
      }))
      get().scheduleCloudAutoPush()
      get().pushToast('success', `Đã lưu bộ lọc "${rec.name}"`)
    } catch (err) {
      get().pushToast('error', `Lỗi lưu bộ lọc: ${String(err)}`)
    }
  },

  deleteScreenerPreset: async (id) => {
    try {
      await api.deleteScreen(id)
      set((s) => ({ savedScreens: s.savedScreens.filter((x) => x.id !== id) }))
      get().scheduleCloudAutoPush()
      get().pushToast('info', 'Đã xóa bộ lọc đã lưu')
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },

  createWatchlistWithSymbols: async (name, tickers) => {
    const trimmed = name.trim()
    if (!trimmed || tickers.length === 0) return
    const id = `wl_${Date.now()}`
    const unique = Array.from(new Set(tickers.map((t) => t.trim().toUpperCase()).filter(Boolean)))
    try {
      const created = await api.createWatchlist(id, trimmed)
      for (const tk of unique) {
        await api.addWatchlistSymbol(created.id, tk)
      }
      const populated: WatchlistGroup = { ...created, tickers: unique }
      set((s) => ({
        watchlists: [...s.watchlists, populated],
        activeWatchlistId: populated.id,
        settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
          'activeWatchlistId',
        ]),
      }))
      schedulePersistSettings(get())
      get().scheduleCloudAutoPush()
      void get().refreshWatchlistQuotes()
      get().pushToast('success', `Đã tạo danh mục "${trimmed}" (${unique.length} mã)`)
    } catch (err) {
      get().pushToast('error', `Lỗi tạo danh mục: ${String(err)}`)
    }
  },

  pushToast: (kind, message) => {
    const id = `toast_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`
    set((s) => ({ toasts: [...s.toasts.slice(-3), { id, kind, message }] }))
    if (typeof window !== 'undefined' && typeof window.setTimeout === 'function') {
      window.setTimeout(() => get().dismissToast(id), 4200)
    }
  },

  dismissToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  setSumiAgentOpen: (open) =>
    set((s) => {
      if (open) {
        const collapseRightForChartSpace =
          s.uiMode === 'pro' && s.rightPanelOpen && isViewportUnder1600()
        return {
          sumiAgentOpen: true,
          proZenMode: false,
          proZenRestoreSnapshot: null,
          companionPreset: s.companionPreset === 'zen_chart' ? 'balanced' : s.companionPreset,
          rightPanelOpen: collapseRightForChartSpace ? false : s.rightPanelOpen,
          restoreRightPanelAfterAgent: false,
        }
      }
      return {
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
        rightPanelOpen: s.restoreRightPanelAfterAgent ? true : s.rightPanelOpen,
        restoreRightPanelAfterAgent: false,
      }
    }),
  toggleSumiAgentDrawer: () =>
    set((s) => {
      const nextOpen = !s.sumiAgentOpen
      if (nextOpen) {
        const collapseRightForChartSpace =
          s.uiMode === 'pro' && s.rightPanelOpen && isViewportUnder1600()
        return {
          sumiAgentOpen: true,
          proZenMode: false,
          proZenRestoreSnapshot: null,
          companionPreset: s.companionPreset === 'zen_chart' ? 'balanced' : s.companionPreset,
          rightPanelOpen: collapseRightForChartSpace ? false : s.rightPanelOpen,
          restoreRightPanelAfterAgent: false,
        }
      }
      return {
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
        rightPanelOpen: s.restoreRightPanelAfterAgent ? true : s.rightPanelOpen,
        restoreRightPanelAfterAgent: false,
      }
    }),
  setSumiAgentViewMode: (sumiAgentViewMode) =>
    set({
      sumiAgentViewMode,
      sumiAgentOpen: true,
    }),
  toggleSumiAgentFullscreen: () =>
    set((s) => {
      if (!s.sumiAgentOpen) {
        return { sumiAgentOpen: true, sumiAgentViewMode: 'fullscreen' }
      }
      return {
        sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : 'fullscreen',
      }
    }),
  setSumiAgentOnboardingOpen: (sumiAgentOnboardingOpen) => set({ sumiAgentOnboardingOpen }),
  openSumiAgentOnboarding: () =>
    set({
      sumiAgentOpen: true,
      sumiAgentOnboardingOpen: true,
    }),
  setActiveCompanionSessionKey: (sessionKey) => {
    set({ activeCompanionSessionKey: normalizeCompanionSessionKey(sessionKey) })
  },
  setCompanionSessions: (companionSessions) => set({ companionSessions }),
  setSumiAgentWidth: (width) => {
    const { w } = currentViewportSize()
    const clamped = clampSumiAgentDrawerWidth(width, w)
    set({ sumiAgentWidth: clamped, sumiAgentPreWideWidth: null })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: clamped,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  toggleSumiAgentWideReader: () => {
    const { w } = currentViewportSize()
    const s = get()
    const wideTarget = clampSumiAgentDrawerWidth(Math.round(w * 0.52), w)
    if (s.sumiAgentPreWideWidth !== null || s.sumiAgentWidth >= wideTarget - 16) {
      const restored = clampSumiAgentDrawerWidth(
        s.sumiAgentPreWideWidth ?? DEFAULT_SUMI_AGENT_WIDTH,
        w,
      )
      set({ sumiAgentWidth: restored, sumiAgentPreWideWidth: null, sumiAgentOpen: true })
    } else {
      set({
        sumiAgentPreWideWidth: s.sumiAgentWidth,
        sumiAgentWidth: wideTarget,
        sumiAgentOpen: true,
      })
    }
  },

  setLeftRailCollapsed: (leftRailCollapsed) => {
    set((s) => ({
      leftRailCollapsed,
      proZenMode: !leftRailCollapsed ? false : s.proZenMode,
      proZenRestoreSnapshot: !leftRailCollapsed ? null : s.proZenRestoreSnapshot,
    }))
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed,
    })
  },

  // ─── Sumi v3.4.0 Personal Trading Coach & Daily Companion Actions ───────────
  setUiMode: (mode) => {
    writeCachedUiMode(mode)
    set((s) => ({
      uiMode: mode,
      activeSlotId: mode === 'companion' || mode === 'lab' ? 'pane-0' : s.activeSlotId,
      // Pause active Bar Replay playback when switching workspaces (`[P2-08]`) so unmount/remount never leaves a zombie timer!
      replayPlaying: s.uiMode !== mode ? false : s.replayPlaying,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'uiMode',
      ]),
    }))
    schedulePersistSettings(get())
  },

  setActiveLabTool: (activeLabTool) => {
    set((s) => ({
      activeLabTool,
      replayPlaying: activeLabTool !== 'dojo_t2' ? false : s.replayPlaying,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'activeLabTool',
      ]),
    }))
    schedulePersistSettings(get())
  },

  openLabTool: (activeLabTool) => {
    writeCachedUiMode('lab')
    set((s) => ({
      uiMode: 'lab',
      activeLabTool,
      activeSlotId: 'pane-0',
      replayPlaying: activeLabTool !== 'dojo_t2' ? false : s.replayPlaying,
      proZenMode: false,
      proZenRestoreSnapshot: null,
      sumiAgentViewMode: 'drawer',
      settingsFieldUpdatedAtMs: stampSettingsFieldTimestamps(s.settingsFieldUpdatedAtMs, [
        'uiMode',
        'activeLabTool',
      ]),
    }))
    schedulePersistSettings(get())
  },

  submitQuickAskToSumiAgent: (prompt, openFullscreen) => {
    const clean = (prompt ?? '').trim()
    set((s) => ({
      sumiAgentOpen: true,
      sumiAgentViewMode: openFullscreen ? 'fullscreen' : s.sumiAgentViewMode,
      pendingAgentQuickPrompt: clean
        ? { prompt: clean, nonce: (s.pendingAgentQuickPrompt?.nonce ?? 0) + 1 }
        : s.pendingAgentQuickPrompt,
    }))
  },

  consumePendingAgentQuickPrompt: () => {
    const cur = get().pendingAgentQuickPrompt
    if (!cur) return null
    set({ pendingAgentQuickPrompt: null })
    return cur
  },

  upsertSymbolPlanNote: (input) => {
    let changed = false
    set((s) => {
      const nextPatch = computeUpsertedSymbolPlanNotes(
        s.symbolPlanNotes,
        s.symbolPlanNoteTombstones,
        input,
      )
      if (!nextPatch) return s
      changed = true
      return nextPatch
    })
    if (changed) {
      schedulePersistSettings(get())
      get().scheduleCloudAutoPush()
    }
  },

  deleteSymbolPlanNote: (ticker) => {
    let changed = false
    set((s) => {
      const nextPatch = computeDeletedSymbolPlanNotes(
        s.symbolPlanNotes,
        s.symbolPlanNoteTombstones,
        ticker,
      )
      if (!nextPatch) return s
      changed = true
      return nextPatch
    })
    if (changed) {
      schedulePersistSettings(get())
      get().scheduleCloudAutoPush()
    }
  },

  setCompanionCard: (card) =>
    set((s) => ({
      companionCard: normalizeCompanionFocusCard(card),
      companionCardExpanded: true,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
    })),

  setCompanionCardExpanded: (companionCardExpanded) =>
    set({
      companionCardExpanded,
    }),

  setCompanionLeftWidth: (width) => {
    const { w } = currentViewportSize()
    const clamped = width === null ? null : clampCompanionLeftWidth(width, w)
    set({
      companionLeftWidth: clamped,
      companionPreset: 'balanced',
      companionPrePresetSnapshot: null,
    })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: clamped,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  resetCompanionLeftWidth: () => {
    set({
      companionLeftWidth: null,
      companionPreset: 'balanced',
      companionPrePresetSnapshot: null,
    })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: null,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  setCompanionTopCardHeight: (height) => {
    const { h } = currentViewportSize()
    const clamped = clampCompanionTopCardHeight(height, Math.max(240, h - 38))
    set({ companionTopCardHeight: clamped })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: clamped,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  resetCompanionTopCardHeight: () => {
    set({ companionTopCardHeight: DEFAULT_COMPANION_TOP_CARD_HEIGHT, companionCardExpanded: true })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: DEFAULT_COMPANION_TOP_CARD_HEIGHT,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  setCompanionPreset: (preset) => {
    const { w } = currentViewportSize()
    const s = get()
    if (preset === 'balanced') {
      const snap = s.companionPrePresetSnapshot
      const restoredLeft =
        snap !== null
          ? snap.leftWidth === null
            ? null
            : clampCompanionLeftWidth(snap.leftWidth, w)
          : s.companionPreset === 'focus_ai'
            ? null
            : s.companionLeftWidth
      set({
        companionPreset: 'balanced',
        companionCardExpanded: snap ? snap.cardExpanded : true,
        companionLeftWidth: restoredLeft,
        companionTopCardHeight: snap ? snap.topCardHeight : s.companionTopCardHeight,
        companionPrePresetSnapshot: null,
      })
      return
    }
    if (preset === 'focus_ai') {
      const wideTarget = clampSumiAgentDrawerWidth(Math.round(w * 0.52), w)
      set({
        sumiAgentOpen: true,
        sumiAgentViewMode: 'fullscreen',
        sumiAgentPreWideWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
        sumiAgentWidth: wideTarget,
      })
      return
    }
    // zen_chart
    const snap =
      s.companionPreset === 'balanced'
        ? {
            leftWidth: s.companionLeftWidth,
            topCardHeight: s.companionTopCardHeight,
            cardExpanded: s.companionCardExpanded,
          }
        : s.companionPrePresetSnapshot
    set({
      companionPreset: 'zen_chart',
      companionPrePresetSnapshot: snap,
      sumiAgentOpen: false,
      sumiAgentViewMode: 'drawer',
    })
  },

  toggleCompanionFocusAi: () => {
    const { w } = currentViewportSize()
    const s = get()
    const wideTarget = clampSumiAgentDrawerWidth(Math.round(w * 0.52), w)
    if (!s.sumiAgentOpen) {
      set({
        sumiAgentOpen: true,
        sumiAgentViewMode: 'fullscreen',
        sumiAgentPreWideWidth: s.sumiAgentWidth,
        sumiAgentWidth: wideTarget,
      })
      return
    }
    if (s.sumiAgentViewMode !== 'fullscreen') {
      set({ sumiAgentViewMode: 'fullscreen' })
      return
    }
    if (s.sumiAgentPreWideWidth !== null && s.uiMode !== 'pro') {
      const restored = clampSumiAgentDrawerWidth(
        s.sumiAgentPreWideWidth ?? DEFAULT_SUMI_AGENT_WIDTH,
        w,
      )
      set({
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
        sumiAgentWidth: restored,
        sumiAgentPreWideWidth: null,
      })
      return
    }
    const restored =
      s.sumiAgentPreWideWidth !== null
        ? clampSumiAgentDrawerWidth(s.sumiAgentPreWideWidth, w)
        : s.sumiAgentWidth
    set({
      sumiAgentViewMode: 'drawer',
      sumiAgentWidth: restored,
      sumiAgentPreWideWidth: null,
    })
  },

  toggleZenChartMode: () => {
    const s = get()
    if (s.uiMode === 'companion') {
      s.setCompanionPreset(s.companionPreset === 'zen_chart' ? 'balanced' : 'zen_chart')
      return
    }
    if (s.proZenMode) {
      const snap = s.proZenRestoreSnapshot
      set({
        proZenMode: false,
        proZenRestoreSnapshot: null,
        leftRailCollapsed: snap ? snap.leftRailCollapsed : false,
        bottomDockOpen: snap ? snap.bottomDockOpen : true,
        rightPanelOpen: snap ? snap.rightPanelOpen : true,
        sumiAgentOpen: snap ? snap.sumiAgentOpen : false,
      })
    } else {
      set({
        proZenMode: true,
        proZenRestoreSnapshot: {
          leftRailCollapsed: s.leftRailCollapsed,
          bottomDockOpen: s.bottomDockOpen,
          rightPanelOpen: s.rightPanelOpen,
          sumiAgentOpen: s.sumiAgentOpen,
        },
        leftRailCollapsed: true,
        bottomDockOpen: false,
        rightPanelOpen: false,
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
      })
    }
  },

  clampGeometryToViewport: (viewportW, viewportH) => {
    const zoomCompact = isZoomCompactViewport(viewportW, viewportH)
    set((s) => {
      const shouldCollapseRight =
        zoomCompact && s.rightPanelOpen && !s.userForcedRightPanelOnZoom
      const shouldRestoreRight = !zoomCompact && s.autoCollapsedRightPanelForZoom
      return {
        companionLeftWidth:
          s.companionLeftWidth === null
            ? null
            : clampCompanionLeftWidth(s.companionLeftWidth, viewportW),
        companionTopCardHeight: clampCompanionTopCardHeight(
          s.companionTopCardHeight,
          Math.max(240, viewportH - 38),
        ),
        sumiAgentWidth: clampSumiAgentDrawerWidth(s.sumiAgentWidth, viewportW),
        rightPanelOpen: shouldCollapseRight
          ? false
          : shouldRestoreRight
            ? true
            : s.rightPanelOpen,
        autoCollapsedRightPanelForZoom: shouldCollapseRight
          ? true
          : !zoomCompact
            ? false
            : s.autoCollapsedRightPanelForZoom,
        userForcedRightPanelOnZoom: !zoomCompact ? false : s.userForcedRightPanelOnZoom,
        bottomDockHeight:
          viewportH > 0 && viewportH < 460
            ? Math.min(s.bottomDockHeight, Math.max(150, Math.round(viewportH * 0.42)))
            : viewportH > 0
              ? resolveEffectiveSplitBottomDockHeight({
                  persistedOrCurrentHeight: s.bottomDockHeight,
                  viewportH,
                  userResizedInCurrentSession: s.bottomDockResizedInSession,
                })
              : s.bottomDockHeight,
      }
    })
  },

  setHelpGuideModalOpen: (open, guideId) =>
    set((s) => ({
      helpGuideModalOpen: open,
      activeGuideId: guideId ?? s.activeGuideId,
    })),

  setCompanionChatMessages: (updater) =>
    set((s) => ({
      companionChatMessages:
        typeof updater === 'function' ? updater(s.companionChatMessages) : updater,
    })),

  refreshCompanionData: async (dispatchDueNotifications = false) => {
    try {
      const stateNow = get()
      if (!stateNow.realPortfolioOverview) {
        set({ companionHydrating: true })
      }
      const asOf = api.resolveReplayClampedCompanionAsOf(stateNow.yumekoAsOf, stateNow.replay)
      let pfOk = false
      let routineOk = false
      const pfPromise = api
        .companionGetRealPortfolioShield(asOf)
        .then((pf) => {
          pfOk = true
          set((s) => ({
            realPortfolioOverview: pf,
            companionHydrating: false,
            bottomDockTab:
              !s.userPickedDockTab && s.bottomDockTab === 'paper' && pf.shield.synced
                ? 'real_portfolio'
                : s.bottomDockTab,
            userActualCapitalVnd:
              s.userActualCapitalVnd !== null
                ? s.userActualCapitalVnd
                : pf.shield.synced && pf.shield.navVnd > 0
                  ? Math.round(pf.shield.navVnd)
                  : null,
          }))
          return pf
        })
        .catch(() => {
          set({ companionHydrating: false })
          return null
        })
      const forensicsPromise = api
        .companionGetForensicsReport({ asOf })
        .then((forensics) => {
          set({ personalForensics: forensics })
          return forensics
        })
        .catch(() => null)
      const routinePromise = api
        .companionGetRoutineStatus({
          dispatchDueNotifications,
        })
        .then((v) => {
          routineOk = true
          return v
        })
        .catch(() => null)
      const weeklyPlanPromise = api
        .companionGetWeeklyScenarioPlan(asOf)
        .catch(() => null)

      const [pf, forensics, routine, weeklyPlan] = await Promise.all([
        pfPromise,
        forensicsPromise,
        routinePromise,
        weeklyPlanPromise,
      ])
      set((s) => ({
        realPortfolioOverview: pf ?? s.realPortfolioOverview,
        personalForensics: forensics ?? s.personalForensics,
        companionRoutineStatus: mergeCompanionRoutineWithUnacknowledgedReminders(
          routine,
          s.companionRoutineStatus,
          dismissedDueReminderIds,
        ),
        companionWeeklyPlan: weeklyPlan ?? null,
        companionHydrating: false,
        bottomDockTab:
          !s.userPickedDockTab && s.bottomDockTab === 'paper' && pf?.shield.synced
            ? 'real_portfolio'
            : s.bottomDockTab,
        userActualCapitalVnd:
          s.userActualCapitalVnd !== null
            ? s.userActualCapitalVnd
            : pf?.shield.synced && pf.shield.navVnd > 0
              ? Math.round(pf.shield.navVnd)
              : null,
      }))
      const cur = get()
      const blindUnrevealed = Boolean(
        cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
      )
      const hasBlockingModal = Boolean(
        cur.symbolSearchOpen ||
          cur.commandPaletteOpen ||
          cur.helpGuideModalOpen ||
          cur.indicatorsModalOpen ||
          cur.editingIndicator ||
          cur.tradePlannerOpen ||
          cur.debriefModalOpen,
      )
      const activeDueList = cur.companionRoutineStatus?.dueReminders ?? []
      if (!blindUnrevealed && activeDueList.length > 0) {
        for (const rem of activeDueList) {
          const dedupeKey = `${rem.reminderId}:${rem.scheduledEpochMs}`
          if (!announcedDueReminderKeys.has(dedupeKey) && !hasBlockingModal) {
            announcedDueReminderKeys.add(dedupeKey)
            const timeShort = rem.scheduledAtIct.slice(11, 16) || rem.scheduledAtIct
            cur.pushToast('warning', `⏰ Lịch nhắc đến hạn (${timeShort}): ${rem.title}`)
          }
        }
      }
      return pfOk && routineOk
    } catch {
      // ignore transient companion load errors
      return false
    }
  },

  dismissDueCompanionReminder: async (reminderId) => {
    const cleanId = reminderId.trim()
    if (!cleanId) return
    dismissedDueReminderIds.add(cleanId)
    set((s) => ({
      companionRoutineStatus: s.companionRoutineStatus
        ? {
            ...s.companionRoutineStatus,
            dueReminders: s.companionRoutineStatus.dueReminders.filter(
              (r) => r.reminderId !== cleanId,
            ),
          }
        : null,
    }))
    try {
      await api.companionDismissReminder(cleanId)
      await get().refreshCompanionData(false)
    } catch {
      // ignore transient IPC error
    }
  },

  maybeRunPostAtcPersonalFillSync: async () => {
    const st = get()
    if (st.dataStatus?.offlineMode || st.syncingRealPortfolio) return false
    if (st.replay?.active) return false
    const hasPersonalRead = Boolean(
      st.realPortfolioOverview?.doraemiConnected && st.realPortfolioOverview?.hasPersonalReadScope,
    )
    if (!hasPersonalRead) return false
    const routine = st.companionRoutineStatus
    const parsedRoutineMs = routine?.nowIctIso ? Date.parse(routine.nowIctIso) : Number.NaN
    const refNowMs = Number.isFinite(parsedRoutineMs) ? parsedRoutineMs : Date.now()
    const targetCompletedYmd =
      routine?.phaseCode === 'post_close_1510' &&
      routine.tradingDate &&
      isVnExchangeTradingDayYmd(routine.tradingDate)
        ? routine.tradingDate
        : lastCompletedVnEodSessionYmd(refNowMs)
    if (st.lastPostAtcPersonalSyncDate && st.lastPostAtcPersonalSyncDate >= targetCompletedYmd) {
      return false
    }

    set({ syncingRealPortfolio: true })
    try {
      await api.companionSyncRealPortfolio({
        forceFull: false,
        backfillCandles: false,
      })
      const refreshedOk = await get().refreshCompanionData(false)
      if (!refreshedOk) {
        return false
      }
      set({ lastPostAtcPersonalSyncDate: targetCompletedYmd })
      const afterChk = get().companionRoutineStatus?.checklist
      if (afterChk && afterChk.todayNewFillsCount > 0 && !afterChk.eod5sChoice) {
        set({ companionCard: 'plan' })
        get().pushToast(
          'info',
          `⚡ Phát hiện ${afterChk.todayNewFillsCount} lệnh khớp mới hôm nay — mời bạn chọn thẻ Phản tư 5 giây (A/B/C)!`,
        )
      }
      return true
    } catch {
      return false
    } finally {
      set({ syncingRealPortfolio: false })
    }
  },

  maybeRunAutonomousPostAtcSettle: async (reason) => {
    const st = get()
    const isBlindDrillUnrevealed = Boolean(
      st.replay?.active && st.replay.blindDrill?.enabled && !st.replay.blindDrill.revealed,
    )
    if (
      autonomousPostAtcSettleInFlight ||
      st.dataStatus?.offlineMode ||
      st.replay?.active ||
      isBlindDrillUnrevealed ||
      st.syncingEod
    ) {
      return false
    }

    autonomousPostAtcSettleInFlight = true
    try {
      const nowMs = Date.now()
      // 1. Trigger `< 150ms` rolling 7-day `auto_daily` Dual-DB local backup check on startup & hourly
      if (
        reason === 'startup' ||
        nowMs - get().lastAutoDailyBackupCheckAtMs >= 3_600_000
      ) {
        set({ lastAutoDailyBackupCheckAtMs: nowMs })
        void api
          .backupMaybeRunAutoDaily()
          .then((snap) => {
            if (snap) {
              void get().refreshBackupSnapshots()
            }
          })
          .catch(() => {})
      }

      // 2. Reconcile any lingering weekend/pre-open live quote flags
      set((s) => ({
        quotesMap: reconcileQuotesMapWithVnSessionClock(s.quotesMap),
      }))

      // 3. Settle full VN EOD universe once per completed EOD session (`>= 15:10 ICT`) when stale
      let ds = get().dataStatus
      if (!ds) {
        ds = await api.getDataStatus().catch(() => null)
        if (ds) set({ dataStatus: ds })
      }
      if (!ds || ds.offlineMode) return false

      const targetCompletedYmd = lastCompletedVnEodSessionYmd(Date.now())
      const hasDesyncedHoldings = (ds.desyncedHoldingSymbols?.length ?? 0) > 0
      const vniLatest = ds.vnindexLatestDate ?? ds.freshness?.newestCachedDate ?? ''
      // Note: `ds.freshness.staleSeries` permanently includes ~900 historical delisted `U1`
      // survivorship-audit stocks and zero-trade UPCOM shells; only trigger autonomous full-universe
      // EOD sync when the Master Clock (`HOSE:VNINDEX`) lags `targetCompletedYmd` or an open holding
      // has Split/Raw desync!
      const needsEodSettle =
        get().lastAutonomousEodSettleDate !== targetCompletedYmd &&
        (vniLatest < targetCompletedYmd || hasDesyncedHoldings)

      let didSettle = false
      let effectiveVniLatest = vniLatest
      if (needsEodSettle && !get().syncingEod && !get().replay?.active) {
        set({ lastAutonomousEodSettleDate: targetCompletedYmd })
        await get().syncUniverseEod('ALL_VN', 1500)
        const afterDs = get().dataStatus
        const afterVni = afterDs?.vnindexLatestDate ?? afterDs?.freshness?.newestCachedDate ?? ''
        if (afterVni) {
          effectiveVniLatest = afterVni
        }
        const afterHasDesynced = (afterDs?.desyncedHoldingSymbols?.length ?? 0) > 0
        if (afterVni < targetCompletedYmd || afterHasDesynced) {
          // Allow retry on a subsequent tick if network was transiently unreachable
          set({ lastAutonomousEodSettleDate: null })
        } else {
          didSettle = true
          writePersistedAutoSettleYmd(AUTO_EOD_SETTLE_STORAGE_KEY, targetCompletedYmd)
        }
      } else if (Boolean(targetCompletedYmd) && vniLatest >= targetCompletedYmd) {
        if (get().lastAutonomousEodSettleDate !== targetCompletedYmd) {
          set({ lastAutonomousEodSettleDate: targetCompletedYmd })
        }
        writePersistedAutoSettleYmd(AUTO_EOD_SETTLE_STORAGE_KEY, targetCompletedYmd)
      }

      // 3b. Autonomous `Sổ Tiền Kiểm SHA-256` Post-ATC Seal & Matured `T+3 / T+10 / T+20` Outcome Settle
      const postEodState = get()
      const postEodBlind = Boolean(
        postEodState.replay?.active &&
          postEodState.replay.blindDrill?.enabled &&
          !postEodState.replay.blindDrill.revealed,
      )
      if (
        Boolean(targetCompletedYmd) &&
        effectiveVniLatest >= targetCompletedYmd &&
        !postEodState.dataStatus?.offlineMode &&
        !postEodState.replay?.active &&
        !postEodBlind &&
        postEodState.lastAutonomousScorecardSealDate !== targetCompletedYmd
      ) {
        set({ lastAutonomousScorecardSealDate: targetCompletedYmd })
        try {
          await api.forwardScorecardSealBatch({ sealMode: 'live_eod' })
          writePersistedAutoSettleYmd(AUTO_SCORECARD_SEAL_STORAGE_KEY, targetCompletedYmd)
        } catch {
          // Allow retry on next heartbeat if brain DB was transiently busy
          set({ lastAutonomousScorecardSealDate: null })
        }
      }

      // 4. Also catch up post-ATC portfolio fills (including Friday fills when opened on Saturday!)
      void get().maybeRunPostAtcPersonalFillSync()
      return didSettle
    } finally {
      autonomousPostAtcSettleInFlight = false
    }
  },

  completeDojoPracticeSession: async () => {
    try {
      await api.companionRecordChecklistAction({ actionStep: 'dojo_done' })
      await get().refreshCompanionData(false)
    } catch {
      // ignore transient IPC error
    }
  },

  syncRealPortfolioNow: async (forceFull = false) => {
    if (get().dataStatus?.offlineMode) {
      get().pushToast('info', OFFLINE_MODE_REFRESH_TOAST_VI)
      return
    }
    if (get().syncingRealPortfolio) return
    set({ syncingRealPortfolio: true })
    try {
      const summary = await api.companionSyncRealPortfolio({
        forceFull,
        backfillCandles: true,
      })
      await get().refreshCompanionData(false)
      get().pushToast(
        'success',
        `Đã đồng bộ Read-Only danh mục (${summary.openHoldingsCount} mã · ${summary.totalTransactionsStored} giao dịch 2021–2026)!`,
      )
    } catch (err) {
      get().pushToast('error', `Đồng bộ Danh mục lỗi: ${String(err)}`)
    } finally {
      set({ syncingRealPortfolio: false })
    }
  },

  inspectRealCampaignOnChart: (campaign) => {
    if (!campaign) {
      set({ inspectedRealCampaign: null })
      return
    }
    const slot = resolveEffectiveActiveSlotId(get())
    const tk = campaign.canonicalTicker || `HOSE:${campaign.symbol}`
    const isDeepHistory = campaign.entryTimestampMs < Date.now() - 3 * 365 * 86_400_000
    set((s) => {
      const closeTwoRowDock =
        s.uiMode === 'pro' &&
        (s.gridLayout === '2h' || s.gridLayout === '3' || s.gridLayout === '4') &&
        !s.maximizedSlotId &&
        typeof window !== 'undefined' &&
        window.innerHeight > 0 &&
        window.innerHeight < 900
      return {
        yumekoAsOf: null,
        bottomDockMaximized: false,
        bottomDockFullTableMode: false,
        bottomDockOpen: closeTwoRowDock ? false : s.bottomDockOpen,
        sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
        inspectedAutonomousCampaign: null,
        inspectedRealCampaign: campaign,
        panes: s.panes.map((p) =>
          p.slotId === slot || (s.uiMode === 'companion' && p.slotId === 'pane-0')
            ? {
                ...p,
                ticker: tk,
                interval: '1D',
                showVnBands: resolveEffectiveShowVnBands('1D', tk, p.vnBandsMode, p.showVnBands),
              }
            : p,
        ),
        scrollToTimestampCmd: {
          slotId: s.uiMode === 'companion' ? 'pane-0' : slot,
          timestampMs: campaign.entryTimestampMs,
          ticker: tk,
          requiredHistoryBars: isDeepHistory ? 5000 : 1800,
          nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
        },
      }
    })
    void get().refreshBroker()
    void get().loadYumekoForActiveTicker()
  },

  startRealCampaignDojoReplay: async (canonicalTicker, entryDate) => {
    try {
      const slot = 'pane-0'
      const curPane = get().panes.find((p) => p.slotId === slot) ?? get().panes[0]
      const savedOrigin =
        curPane && !curPane.ticker.startsWith('MÃ ẨN')
          ? {
              slotId: curPane.slotId,
              ticker: curPane.ticker,
              interval: curPane.interval,
              showVnBands: curPane.showVnBands,
            }
          : get().preBlindDrillState
      const parsedMs = Date.parse(`${entryDate}T00:00:00Z`)
      const anchorMs = Number.isFinite(parsedMs) ? parsedMs : Date.now() - 180 * 86_400_000
      const snap = await api.replayStartCampaignBlindDrill(canonicalTicker, anchorMs, true, '1D')
      set((s) => ({
        activeSlotId: slot,
        inspectedAutonomousCampaign: null,
        inspectedRealCampaign: null,
        bottomDockMaximized: false,
        bottomDockFullTableMode: false,
        sumiAgentViewMode: 'drawer',
        preBlindDrillState: savedOrigin ?? s.preBlindDrillState,
        panes: s.panes.map((p) =>
          p.slotId === slot
            ? { ...p, ticker: snap.ticker, interval: '1D', showVnBands: false }
            : p,
        ),
        replay: snap,
        replayBlindMode: true,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      get().pushToast(
        'success',
        `🥋 Đã mở Phòng Tập Mù Dojo (${snap.ticker} · Chuẩn hóa 100.00 — 0% lộ mã gốc)! Hoàn tất & Lật Mở Đề để ghi nhận tiến độ Dojo.`,
      )
    } catch (err) {
      get().pushToast('error', `Không thể mở Dojo Replay: ${String(err)}`)
    }
  },
}))
