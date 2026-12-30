import { Channel, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type {
  AblationStudyReport,
  AgentChatTurnInputDto,
  AgentChatTurnResponseDto,
  AgentSkillLabSnapshotDto,
  AlertDeliveryConfig,
  AlertTriggerLogRecord,
  AnalogConeQueryParams,
  AnalogConeResponseDto,
  AskYumekoResponseDto,
  AutonomousDojoSparringReportDto,
  AutonomousInspectorBundleDto,
  BarsPageResponse,
  BidirectionalFolderSyncResult,
  BlackboxCalibrationReportDto,
  BrokerStateSnapshot,
  CafeFImportSummary,
  ChecklistState,
  CompanionChatMessageDto,
  CompanionChatSessionSummaryDto,
  CompanionGuideChapterDto,
  CompanionPortfolioOverviewDto,
  CompanionReminderItemDto,
  CompanionRoutinePrefsDto,
  CompanionRoutineStatusDto,
  CompareSeriesResponse,
  CorporateEventMarker,
  CorporateSafetyAuditDto,
  DataStatusResponse,
  DeepLinkPayload,
  DivisionSymbolEntryDto,
  DojoDisciplineScorecardDto,
  DojoScenarioThemeMetaDto,
  DojoStaticSampleTagDto,
  DomLadderSnapshot,
  DoraemiCloudPullResultDto,
  DoraemiCloudPushResultDto,
  DoraemiRemoteSyncCheckDto,
  DoraemiTransportStatusDto,
  ExportBacktestHtmlResponse,
  ExportBundleResponse,
  ExportedVerdictListItem,
  ExportedVerdictReceipt,
  ForwardScorecardDashboardDto,
  ForwardShadowEntryDto,
  HumanVsAgentArenaReportDto,
  IndicatorTemplateRecord,
  IntervalKey,
  JournalAnalyticsResponseDto,
  LiveBarPayload,
  LiveQuote,
  MarketBreadthRrgResponse,
  MonteCarloResponse,
  NukidaFactorAuditRecordDto,
  ParameterSweepResponseDto,
  PersonalForensicsFullReportDto,
  PersonalPortfolioSyncSummaryDto,
  PortfolioBacktestInput,
  PortfolioBacktestResponse,
  PresetsBattleResponseDto,
  PreTradeDejaVuGuardVerdictDto,
  PreTradeGuardQueryDto,
  PrewarmReportDto,
  PriceAlertRecord,
  PriorityMiniSyncReportDto,
  QmvPaCopilotResponseDto,
  QmvRealChartSeriesDto,
  ReplaySnapshotResponse,
  ResearchExportVerificationDto,
  ResolvedSymbolResponse,
  SavedDrawingRecord,
  SavedIndicatorSpec,
  SavedLayoutRecord,
  SavedReplaySessionRecord,
  SavedScreenRecord,
  SealBatchReceiptDto,
  SessionDebriefReport,
  SignalCatalogItemDto,
  SixPartInventoryInputDto,
  SixPartInventoryReport,
  SkillEvolutionProposalDto,
  SkillLedgerEventDto,
  SkillViewDto,
  StockScreenerInput,
  StockScreenerResponse,
  StrategyBacktestInput,
  StrategyBacktestResponse,
  SubmitPaperOrderInput,
  SumiAgentStatusDto,
  SumiBackupRestoreReportDto,
  SumiBackupSnapshotSummaryDto,
  SumiSkillCuratorTelemetryDto,
  SymbolFlagRecord,
  SymbolFundamentalsResponse,
  SymbolSearchResult,
  SyncProgressPayload,
  SyncStatusDto,
  TopDownSymbolContextDto,
  TradePlanRequestDto,
  TradePlanResponseDto,
  TwoWayDerivativesInputDto,
  TwoWayDerivativesReport,
  VnUniverseSyncSummary,
  WalkForwardResponse,
  WatchlistGroup,
  WatchlistQuoteSnapshot,
  WeeklyScenarioPlanV1,
  WorkspaceBootstrapResponse,
  WorkspaceMergeReport,
  YumekoBridgeStatus,
} from '../types/market'
import { webFallbackApi } from './webFallback'

export function isTauriRuntime(): boolean {
  if (typeof window !== 'undefined') {
    const win = window as unknown as Record<string, unknown>
    if ('__TAURI_INTERNALS__' in window) {
      win.__SUMI_QA_REAL_IPC_CALLS__ = Number(win.__SUMI_QA_REAL_IPC_CALLS__ ?? 0) + 1
      return true
    }
    win.__SUMI_QA_FALLBACK_CALLS__ = Number(win.__SUMI_QA_FALLBACK_CALLS__ ?? 0) + 1
    if (win.__SUMI_QA_FORBID_WEB_FALLBACK__ === true) {
      throw new Error(
        '[QA_POISON_PILL] Phát hiện gọi nhầm sang webFallback.ts (mock data)! Môi trường QA bắt buộc định tuyến 100% qua Real Rust Tauri IPC.',
      )
    }
  }
  return false
}

// ─── Single-Flight In-Flight Read IPC Coalescer (`[P0-09]` & `[P1-15]` / `Wave B F2`) ───

const inFlightReadCalls = new Map<string, Promise<unknown>>()

function normalizeReadTickerKey(ticker: string): string {
  return ticker.trim().toUpperCase()
}

function normalizeReadAsOfKey(asOf?: string | null): string {
  const trimmed = typeof asOf === 'string' ? asOf.trim() : ''
  return trimmed || 'LIVE'
}

function coalesceInFlightRead<T>(key: string, runner: () => Promise<T>): Promise<T> {
  const existing = inFlightReadCalls.get(key)
  if (existing !== undefined) {
    return existing as Promise<T>
  }
  let rawPromise: Promise<T>
  try {
    rawPromise = Promise.resolve(runner())
  } catch (err) {
    return Promise.reject(err)
  }
  const tracked = rawPromise.finally(() => {
    if (inFlightReadCalls.get(key) === tracked) {
      inFlightReadCalls.delete(key)
    }
  })
  inFlightReadCalls.set(key, tracked)
  return tracked
}

// ─── Market Data & Real-Time Channels ────────────────────────────────────────

export async function searchSymbols(
  query: string,
  category?: string,
  limit = 40,
): Promise<SymbolSearchResult[]> {
  const key = `search_symbols:${query.trim().toUpperCase()}:${(category ?? '').trim().toUpperCase()}:${limit}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.searchSymbols(query, category)
    return invoke<SymbolSearchResult[]>('search_symbols', { query, category: category ?? null, limit })
  })
}

export async function resolveSymbol(ticker: string): Promise<ResolvedSymbolResponse> {
  if (!isTauriRuntime()) return webFallbackApi.resolveSymbol(ticker)
  return invoke<ResolvedSymbolResponse>('resolve_symbol', { ticker })
}

export async function getBars(params: {
  ticker: string
  interval: IntervalKey
  mode: 'init' | 'forward' | 'backward'
  timestamp?: number | null
  limit?: number
  adjustment?: string
  asOfDate?: string | null
}): Promise<BarsPageResponse> {
  if (!isTauriRuntime()) {
    return webFallbackApi.getBars(params.ticker, params.interval, params.mode, params.timestamp, params.limit)
  }
  return invoke<BarsPageResponse>('get_bars', {
    ticker: params.ticker,
    interval: params.interval,
    mode: params.mode,
    timestamp: params.timestamp ?? null,
    limit: params.limit ?? 300,
    adjustment: params.adjustment ?? 'splits',
    asOfDate: params.asOfDate ?? null,
  })
}

// Track active Tauri Channel instances per stream so callbacks can be detached cleanly on unsubscribe (`BUG-012`).
const activeBarChannels = new Map<string, Channel<LiveBarPayload>>()
let activeQuoteChannel: Channel<LiveQuote> | null = null

function cleanupTauriChannelCallback(ch: { id?: number }): void {
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__?: { unregisterCallback?: (id: number) => void }
    }
  ).__TAURI_INTERNALS__
  if (typeof ch.id === 'number' && typeof internals?.unregisterCallback === 'function') {
    try {
      internals.unregisterCallback(ch.id)
    } catch {
      // ignore if already released
    }
  }
}

const barStreamClientGens = new Map<string, number>()

export async function subscribeBars(
  streamId: string,
  ticker: string,
  interval: IntervalKey,
  onBar: (payload: LiveBarPayload) => void,
  adjustment?: string,
): Promise<boolean> {
  if (!isTauriRuntime()) return false
  const myGen = (barStreamClientGens.get(streamId) ?? 0) + 1
  barStreamClientGens.set(streamId, myGen)
  const prev = activeBarChannels.get(streamId)
  if (prev) {
    prev.onmessage = () => {}
    cleanupTauriChannelCallback(prev as unknown as { id?: number })
    activeBarChannels.delete(streamId)
  }
  const channel = new Channel<LiveBarPayload>()
  channel.onmessage = onBar
  activeBarChannels.set(streamId, channel)
  const ok = await invoke<boolean>('subscribe_bars', {
    streamId,
    ticker,
    interval,
    adjustment: adjustment ?? 'splits',
    onBar: channel,
  })
  // If `unsubscribeBars` or a newer `subscribeBars` ran while this invoke was in flight, tear down immediately (`BUG-012`)!
  if (barStreamClientGens.get(streamId) !== myGen) {
    channel.onmessage = () => {}
    cleanupTauriChannelCallback(channel as unknown as { id?: number })
    if (activeBarChannels.get(streamId) === channel) {
      activeBarChannels.delete(streamId)
    }
    if (barStreamClientGens.get(streamId) === myGen + 1 && !activeBarChannels.has(streamId)) {
      void invoke<void>('unsubscribe_bars', { streamId })
    }
    return false
  }
  return ok
}

export async function unsubscribeBars(streamId: string): Promise<void> {
  if (!isTauriRuntime()) return
  barStreamClientGens.set(streamId, (barStreamClientGens.get(streamId) ?? 0) + 1)
  const prev = activeBarChannels.get(streamId)
  if (prev) {
    prev.onmessage = () => {}
    cleanupTauriChannelCallback(prev as unknown as { id?: number })
    activeBarChannels.delete(streamId)
  }
  await invoke<void>('unsubscribe_bars', { streamId })
}

export async function subscribeQuotes(
  tickers: string[],
  onQuote: (quote: LiveQuote) => void,
): Promise<boolean> {
  if (!isTauriRuntime()) return false
  if (activeQuoteChannel) {
    activeQuoteChannel.onmessage = () => {}
    cleanupTauriChannelCallback(activeQuoteChannel as unknown as { id?: number })
    activeQuoteChannel = null
  }
  const channel = new Channel<LiveQuote>()
  channel.onmessage = onQuote
  activeQuoteChannel = channel
  return invoke<boolean>('subscribe_quotes', { tickers, onQuote: channel })
}

export async function unsubscribeQuotes(): Promise<void> {
  if (!isTauriRuntime()) return
  if (activeQuoteChannel) {
    activeQuoteChannel.onmessage = () => {}
    cleanupTauriChannelCallback(activeQuoteChannel as unknown as { id?: number })
    activeQuoteChannel = null
  }
  await invoke<void>('unsubscribe_quotes')
}

export async function getWatchlistSnapshots(tickers: string[]): Promise<WatchlistQuoteSnapshot[]> {
  const key = `get_watchlist_snapshots:${tickers.map(normalizeReadTickerKey).join(',')}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.getWatchlistSnapshots(tickers)
    return invoke<WatchlistQuoteSnapshot[]>('get_watchlist_snapshots', { tickers })
  })
}

export async function getDataStatus(): Promise<DataStatusResponse> {
  return coalesceInFlightRead('get_data_status', async () => {
    if (!isTauriRuntime()) return webFallbackApi.getDataStatus()
    return invoke<DataStatusResponse>('get_data_status')
  })
}

export async function setOfflineMode(offline: boolean): Promise<DataStatusResponse> {
  if (!isTauriRuntime()) {
    const s = webFallbackApi.getDataStatus()
    return { ...s, offlineMode: offline }
  }
  return invoke<DataStatusResponse>('set_offline_mode', { offline })
}

export async function importCafeFDir(dir: string, includeRaw = true): Promise<CafeFImportSummary> {
  if (!isTauriRuntime()) {
    return {
      files_processed: [`${dir}/CafeF.SolieuGD.Adjusted.csv`],
      distinct_symbols: 473,
      total_series: includeRaw ? 946 : 473,
      total_bars_written: 950996,
      quarantined_rows: 0,
      elapsed_ms: 420,
    }
  }
  return invoke<CafeFImportSummary>('import_cafef_dir', { dir, includeRaw })
}

export async function syncVnUniverseCatalog(): Promise<VnUniverseSyncSummary> {
  if (!isTauriRuntime()) {
    return { discoveredSymbols: 1620, upsertedSymbols: 1620, elapsedMs: 120 }
  }
  return invoke<VnUniverseSyncSummary>('sync_vn_universe_catalog')
}

export async function syncUniverseEod(
  opts: {
    scope?: string
    tickers?: string[]
    maxSymbols?: number
    syncPitBctc?: boolean | null
  },
  onProgress: (payload: SyncProgressPayload) => void,
): Promise<SyncProgressPayload> {
  if (!isTauriRuntime()) {
    const done: SyncProgressPayload = {
      scope: opts.scope ?? 'ALL_VN',
      completed: 10,
      total: 10,
      currentTicker: '',
      updatedSymbols: 10,
      updatedBars: 100,
      failedSymbols: 0,
      done: true,
      vnindexLatestDate: '2026-12-01',
      syncedUnadjustedSymbols: 10,
      healedPostDividendBars: 0,
      pitBctcRowsInStore: 76674,
    }
    onProgress(done)
    return done
  }
  const channel = new Channel<SyncProgressPayload>()
  channel.onmessage = onProgress
  try {
    return await invoke<SyncProgressPayload>('sync_universe_eod', {
      scope: opts.scope ?? 'ALL_VN',
      tickers: opts.tickers ?? null,
      maxSymbols: opts.maxSymbols ?? 1500,
      syncPitBctc: opts.syncPitBctc ?? null,
      onProgress: channel,
    })
  } finally {
    channel.onmessage = () => {}
    cleanupTauriChannelCallback(channel as unknown as { id?: number })
  }
}

export async function refreshPrioritySymbolsEod(
  tickers: string[],
  onlyIfStale = false,
): Promise<PriorityMiniSyncReportDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.refreshPrioritySymbolsEod(tickers, onlyIfStale)
  }
  return invoke<PriorityMiniSyncReportDto>('refresh_priority_symbols_eod_cmd', {
    tickers,
    onlyIfStale,
  })
}

export async function getCorporateEvents(ticker: string): Promise<CorporateEventMarker[]> {
  const key = `get_corporate_events:${normalizeReadTickerKey(ticker)}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.getCorporateEvents(ticker)
    return invoke<CorporateEventMarker[]>('get_corporate_events', { ticker })
  })
}

// ─── Cross-Device Workspace Sync v1 ──────────────────────────────────────────

export async function syncGetStatus(): Promise<SyncStatusDto> {
  if (!isTauriRuntime()) return webFallbackApi.syncGetStatus()
  return invoke<SyncStatusDto>('sync_get_status')
}

export async function syncExportBundle(outPath?: string | null): Promise<ExportBundleResponse> {
  if (!isTauriRuntime()) {
    throw new Error('Xuất gói đồng bộ .sumi.json yêu cầu Sumi Desktop runtime')
  }
  return invoke<ExportBundleResponse>('sync_export_bundle', { outPath: outPath ?? null })
}

export async function syncImportBundle(bundlePath: string): Promise<WorkspaceMergeReport> {
  if (!isTauriRuntime()) {
    throw new Error('Nhập gói đồng bộ .sumi.json yêu cầu Sumi Desktop runtime')
  }
  return invoke<WorkspaceMergeReport>('sync_import_bundle', { bundlePath })
}

export async function syncConfigureFolder(
  folderPath: string | null,
  autoSyncOnLaunch?: boolean | null,
): Promise<SyncStatusDto> {
  if (!isTauriRuntime()) return webFallbackApi.syncGetStatus()
  return invoke<SyncStatusDto>('sync_configure_folder', {
    folderPath: folderPath ?? '',
    deviceId: null,
    autoSyncOnLaunch: autoSyncOnLaunch ?? null,
  })
}

export async function takePendingDeepLink(): Promise<DeepLinkPayload | null> {
  if (!isTauriRuntime()) return null
  return invoke<DeepLinkPayload | null>('take_pending_deeplink')
}

export async function syncFolderNow(folderPath?: string | null): Promise<BidirectionalFolderSyncResult> {
  if (!isTauriRuntime()) {
    throw new Error('Đồng bộ thư mục 2 chiều yêu cầu Sumi Desktop runtime')
  }
  return invoke<BidirectionalFolderSyncResult>('sync_folder_now', { folderPath: folderPath ?? null })
}

export async function syncGetDoraemiStatus(): Promise<DoraemiTransportStatusDto> {
  if (!isTauriRuntime()) return webFallbackApi.syncGetStatus().doraemiTransport
  return invoke<DoraemiTransportStatusDto>('sync_get_doraemi_status')
}

export async function syncDoraemiCheckRemoteStatus(): Promise<DoraemiRemoteSyncCheckDto> {
  return coalesceInFlightRead('sync_doraemi_check_remote_status', async () => {
    if (!isTauriRuntime()) return webFallbackApi.syncDoraemiCheckRemoteStatus()
    return invoke<DoraemiRemoteSyncCheckDto>('sync_doraemi_check_remote_status')
  })
}

export async function syncDoraemiPushNow(): Promise<DoraemiCloudPushResultDto> {
  if (!isTauriRuntime()) {
    throw new Error('Đồng bộ đám mây Doraemi yêu cầu Sumi Desktop runtime')
  }
  return invoke<DoraemiCloudPushResultDto>('sync_doraemi_push_now')
}

export async function syncDoraemiPullNow(): Promise<DoraemiCloudPullResultDto> {
  if (!isTauriRuntime()) {
    throw new Error('Đồng bộ đám mây Doraemi yêu cầu Sumi Desktop runtime')
  }
  return invoke<DoraemiCloudPullResultDto>('sync_doraemi_pull_now')
}

export async function syncDoraemiLoginOauth(baseUrl?: string | null): Promise<DoraemiTransportStatusDto> {
  if (!isTauriRuntime()) {
    throw new Error('Đăng nhập Google SSO Doraemi yêu cầu Sumi Desktop runtime')
  }
  return invoke<DoraemiTransportStatusDto>('sync_doraemi_login_oauth', { baseUrl: baseUrl ?? null })
}

export async function syncDoraemiLogout(): Promise<DoraemiTransportStatusDto> {
  if (!isTauriRuntime()) return webFallbackApi.syncGetStatus().doraemiTransport
  return invoke<DoraemiTransportStatusDto>('sync_doraemi_logout')
}

export async function backupCreateFullSnapshot(
  tag?: string | null,
): Promise<SumiBackupSnapshotSummaryDto> {
  if (!isTauriRuntime()) return webFallbackApi.backupCreateFullSnapshot(tag ?? 'manual')
  return invoke<SumiBackupSnapshotSummaryDto>('backup_create_full_snapshot_cmd', {
    tag: tag ?? null,
  })
}

export async function backupListSnapshots(): Promise<SumiBackupSnapshotSummaryDto[]> {
  if (!isTauriRuntime()) return webFallbackApi.backupListSnapshots()
  return invoke<SumiBackupSnapshotSummaryDto[]>('backup_list_snapshots_cmd')
}

export async function backupMaybeRunAutoDaily(): Promise<SumiBackupSnapshotSummaryDto | null> {
  if (!isTauriRuntime()) return webFallbackApi.backupMaybeRunAutoDaily()
  return invoke<SumiBackupSnapshotSummaryDto | null>('backup_maybe_run_auto_daily_cmd')
}

export async function backupRestoreSnapshot(
  snapshotId: string,
): Promise<SumiBackupRestoreReportDto> {
  if (!isTauriRuntime()) return webFallbackApi.backupRestoreSnapshot(snapshotId)
  return invoke<SumiBackupRestoreReportDto>('backup_restore_snapshot_cmd', { snapshotId })
}

export async function backupRevealFolder(snapshotId?: string | null): Promise<string> {
  if (!isTauriRuntime()) return '~/.local/share/sumi/backups'
  return invoke<string>('backup_reveal_folder_cmd', { snapshotId: snapshotId ?? null })
}

// ─── Workspace, Drawings, Indicators, Watchlists, Alerts ─────────────────────

export async function loadWorkspaceBootstrap(): Promise<WorkspaceBootstrapResponse> {
  if (!isTauriRuntime()) return webFallbackApi.loadBootstrap()
  return invoke<WorkspaceBootstrapResponse>('load_workspace_bootstrap')
}

export async function saveWorkspaceSettings(settings: Record<string, unknown>): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.saveSettings(settings)
    return
  }
  await invoke<void>('save_workspace_settings', { settings })
}

export async function getDrawings(ticker: string): Promise<SavedDrawingRecord[]> {
  if (!isTauriRuntime()) return webFallbackApi.getDrawings(ticker)
  return invoke<SavedDrawingRecord[]>('get_drawings', { ticker })
}

export async function upsertDrawing(drawing: SavedDrawingRecord): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.upsertDrawing(drawing)
    return
  }
  await invoke<void>('upsert_drawing', { drawing })
}

export async function deleteDrawing(ticker: string, id: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.deleteDrawing(ticker, id)
    return
  }
  await invoke<void>('delete_drawing', { ticker, id })
}

export async function clearDrawings(ticker: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.clearDrawings(ticker)
    return
  }
  await invoke<void>('clear_drawings', { ticker })
}

export async function getPaneIndicators(slotId: string): Promise<SavedIndicatorSpec[]> {
  const key = `get_pane_indicators:${slotId.trim()}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.getPaneIndicators(slotId)
    return invoke<SavedIndicatorSpec[]>('get_pane_indicators', { slotId })
  })
}

export async function savePaneIndicators(slotId: string, indicators: SavedIndicatorSpec[]): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.savePaneIndicators(slotId, indicators)
    return
  }
  await invoke<void>('save_pane_indicators', { slotId, indicators })
}

export async function saveLayout(
  id: string,
  name: string,
  layoutJson: Record<string, unknown>,
): Promise<SavedLayoutRecord> {
  if (!isTauriRuntime()) return webFallbackApi.saveLayout(id, name, layoutJson)
  return invoke<SavedLayoutRecord>('save_layout', { id, name, layoutJson })
}

export async function deleteLayout(id: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.deleteLayout(id)
    return
  }
  await invoke<void>('delete_layout', { id })
}

export async function createWatchlist(id: string, name: string): Promise<WatchlistGroup> {
  if (!isTauriRuntime()) return webFallbackApi.createWatchlist(id, name)
  return invoke<WatchlistGroup>('create_watchlist', { id, name })
}

export async function deleteWatchlist(id: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.deleteWatchlist(id)
    return
  }
  await invoke<void>('delete_watchlist', { id })
}

export async function addWatchlistSymbol(watchlistId: string, ticker: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.addWatchlistSymbol(watchlistId, ticker)
    return
  }
  await invoke<void>('add_watchlist_symbol', { watchlistId, ticker })
}

export async function removeWatchlistSymbol(watchlistId: string, ticker: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.removeWatchlistSymbol(watchlistId, ticker)
    return
  }
  await invoke<void>('remove_watchlist_symbol', { watchlistId, ticker })
}

export async function renameWatchlist(id: string, name: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.renameWatchlist(id, name)
    return
  }
  await invoke<void>('rename_watchlist', { id, name })
}

export async function reorderWatchlistSymbols(watchlistId: string, tickers: string[]): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.reorderWatchlistSymbols(watchlistId, tickers)
    return
  }
  await invoke<void>('reorder_watchlist_symbols', { watchlistId, tickers })
}

export async function listSymbolFlags(): Promise<SymbolFlagRecord[]> {
  if (!isTauriRuntime()) return webFallbackApi.listSymbolFlags()
  return invoke<SymbolFlagRecord[]>('list_symbol_flags')
}

export async function setSymbolFlag(ticker: string, color: string): Promise<SymbolFlagRecord> {
  if (!isTauriRuntime()) return webFallbackApi.setSymbolFlag(ticker, color)
  return invoke<SymbolFlagRecord>('set_symbol_flag', { ticker, color })
}

export async function clearSymbolFlag(ticker: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.clearSymbolFlag(ticker)
    return
  }
  await invoke<void>('clear_symbol_flag', { ticker })
}

export async function createAlert(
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
): Promise<PriceAlertRecord> {
  if (!isTauriRuntime()) return webFallbackApi.createAlert(ticker, condition, targetPrice, message)
  return invoke<PriceAlertRecord>('create_alert', {
    ticker,
    condition,
    targetPrice,
    message,
    alertKind: opts?.alertKind ?? null,
    interval: opts?.interval ?? null,
    paramsJson: opts?.paramsJson ?? null,
    soundEnabled: opts?.soundEnabled ?? true,
    frequency: opts?.frequency ?? 'once',
    cooldownBars: opts?.cooldownBars ?? 0,
  })
}

export async function updateAlert(params: {
  id: string
  condition?: string
  targetPrice?: number
  message?: string
  interval?: IntervalKey | null
  paramsJson?: Record<string, unknown> | null
  soundEnabled?: boolean
  frequency?: 'once' | 'once_per_bar_close'
  cooldownBars?: number
  rearm?: boolean
}): Promise<PriceAlertRecord> {
  if (!isTauriRuntime()) {
    return webFallbackApi.updateAlert(params)
  }
  return invoke<PriceAlertRecord>('update_alert', {
    id: params.id,
    condition: params.condition ?? null,
    targetPrice: params.targetPrice ?? null,
    message: params.message ?? null,
    interval: params.interval ?? null,
    paramsJson: params.paramsJson ?? null,
    soundEnabled: params.soundEnabled ?? null,
    frequency: params.frequency ?? null,
    cooldownBars: params.cooldownBars ?? null,
    rearm: params.rearm ?? false,
  })
}

export async function listAlertLogs(limit = 100): Promise<AlertTriggerLogRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<AlertTriggerLogRecord[]>('list_alert_logs', { limit })
}

export async function clearAlertLogs(): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke<void>('clear_alert_logs')
}

export async function scanWatchlistAlerts(): Promise<PriceAlertRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<PriceAlertRecord[]>('scan_watchlist_alerts')
}

export async function getAlertDeliveryConfig(): Promise<AlertDeliveryConfig> {
  if (!isTauriRuntime()) {
    return {
      osNotificationEnabled: true,
      telegramBotToken: '',
      telegramChatId: '',
      webhookUrl: '',
      watchlistBackgroundScanEnabled: true,
    }
  }
  return invoke<AlertDeliveryConfig>('get_alert_delivery_config')
}

export async function saveAlertDeliveryConfig(config: AlertDeliveryConfig): Promise<AlertDeliveryConfig> {
  if (!isTauriRuntime()) return config
  return invoke<AlertDeliveryConfig>('save_alert_delivery_config', { config })
}

export async function testAlertDelivery(): Promise<string[]> {
  if (!isTauriRuntime()) return ['in_app']
  return invoke<string[]>('test_alert_delivery')
}

export async function toggleAlertStatus(id: string, status: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.toggleAlert(id, status)
    return
  }
  await invoke<void>('toggle_alert_status', { id, status })
}

export async function deleteAlert(id: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.deleteAlert(id)
    return
  }
  await invoke<void>('delete_alert', { id })
}

export async function checkPriceAlerts(
  ticker: string,
  prevPrice: number,
  currentPrice: number,
): Promise<PriceAlertRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<PriceAlertRecord[]>('check_price_alerts', { ticker, prevPrice, currentPrice })
}

export async function checkBarAlerts(
  ticker: string,
  interval: IntervalKey,
): Promise<PriceAlertRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<PriceAlertRecord[]>('check_bar_alerts', { ticker, interval })
}

// ─── Indicator Templates (v2.2) ──────────────────────────────────────────────

export async function listIndicatorTemplates(): Promise<IndicatorTemplateRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<IndicatorTemplateRecord[]>('list_indicator_templates')
}

export async function saveIndicatorTemplate(
  name: string,
  indicators: SavedIndicatorSpec[],
  description?: string,
  id?: string,
): Promise<IndicatorTemplateRecord> {
  if (!isTauriRuntime()) {
    return { id: id ?? `tpl_${Date.now()}`, name, description: description ?? '', indicators, updatedAtMs: Date.now() }
  }
  return invoke<IndicatorTemplateRecord>('save_indicator_template', {
    id: id ?? null,
    name,
    description: description ?? null,
    indicators,
  })
}

export async function deleteIndicatorTemplate(id: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke<void>('delete_indicator_template', { id })
}

export async function openDetachedWindow(ticker: string, interval: IntervalKey): Promise<string | null> {
  if (!isTauriRuntime()) return null
  return invoke<string>('open_detached_window', { ticker, interval })
}

export async function broadcastSyncEvent(
  eventName: 'sumi:sync_replay' | 'sumi:sync_drawing' | 'sumi:sync_symbol' | 'sumi:sync_range',
  payload: Record<string, unknown>,
): Promise<void> {
  if (!isTauriRuntime()) return
  try {
    await invoke<void>('broadcast_sync_event', { eventName, payload })
  } catch {
    // ignore if running outside multi-window Tauri host
  }
}

// ─── Causal Bar Replay ───────────────────────────────────────────────────────

export async function replayStart(
  ticker: string,
  interval: IntervalKey,
  cutTimestampMs?: number | null,
  activeIntervals?: IntervalKey[],
): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) return webFallbackApi.replayStart(ticker, interval, cutTimestampMs)
  return invoke<ReplaySnapshotResponse>('replay_start', {
    ticker,
    interval,
    cutTimestampMs: cutTimestampMs ?? null,
    activeIntervals: activeIntervals && activeIntervals.length > 0 ? activeIntervals : null,
  })
}

export async function replayStartRandomBlindDrill(
  interval: IntervalKey = '1D',
  seed?: number | null,
  theme?: string | null,
): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) return webFallbackApi.replayStartRandomBlindDrill(interval)
  return invoke<ReplaySnapshotResponse>('replay_start_random_blind_drill', {
    interval,
    seed: seed ?? null,
    theme: theme ?? null,
  })
}

export async function replayStartCampaignBlindDrill(
  ticker: string,
  anchorTimestampMs: number,
  stepBackOneBar = true,
  interval: IntervalKey = '1D',
): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) {
    return webFallbackApi.replayStartCampaignBlindDrill(
      ticker,
      anchorTimestampMs,
      stepBackOneBar,
      interval,
    )
  }
  return invoke<ReplaySnapshotResponse>('replay_start_campaign_blind_drill', {
    ticker,
    interval,
    anchorTimestampMs,
    stepBackOneBar,
  })
}

export async function replayRevealBlindDrill(): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) return webFallbackApi.replayRevealBlindDrill()
  return invoke<ReplaySnapshotResponse>('replay_reveal_blind_drill')
}

export async function replayGetState(): Promise<ReplaySnapshotResponse | null> {
  if (!isTauriRuntime()) return null
  return invoke<ReplaySnapshotResponse>('replay_get_state')
}

export async function replayStep(delta: number): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) return webFallbackApi.replayStep(delta)
  return invoke<ReplaySnapshotResponse>('replay_step', { delta })
}

export async function replayJump(targetTimestampMs: number): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) return webFallbackApi.replayJump(targetTimestampMs)
  return invoke<ReplaySnapshotResponse>('replay_jump', { targetTimestampMs })
}

export async function replaySetSpeed(speedMultiplier: number): Promise<number> {
  if (!isTauriRuntime()) return speedMultiplier
  return invoke<number>('replay_set_speed', { speedMultiplier })
}

export async function replayStop(): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.replayStop()
    return
  }
  await invoke<void>('replay_stop')
}

export async function listReplaySessions(): Promise<SavedReplaySessionRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<SavedReplaySessionRecord[]>('list_replay_sessions')
}

export async function saveReplaySession(
  name: string,
  blindMode = true,
  id?: string,
): Promise<SavedReplaySessionRecord> {
  if (!isTauriRuntime()) {
    throw new Error('Lưu phiên Bar Replay yêu cầu Sumi Desktop runtime')
  }
  return invoke<SavedReplaySessionRecord>('save_replay_session', {
    id: id ?? null,
    name,
    blindMode,
  })
}

export async function resumeReplaySession(id: string): Promise<ReplaySnapshotResponse> {
  if (!isTauriRuntime()) {
    throw new Error('Khôi phục phiên Bar Replay yêu cầu Sumi Desktop runtime')
  }
  return invoke<ReplaySnapshotResponse>('resume_replay_session', { id })
}

export async function deleteReplaySession(id: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke<void>('delete_replay_session', { id })
}

// ─── Paper Broker (VN VSD T+2 FIFO) ──────────────────────────────────────────

export async function brokerGetState(ticker: string, interval: IntervalKey): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.brokerState(ticker, interval)
  return invoke<BrokerStateSnapshot>('broker_get_state', { ticker, interval })
}

export async function brokerSubmitOrder(input: SubmitPaperOrderInput): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.submitPaperOrder(input)
  return invoke<BrokerStateSnapshot>('broker_submit_order', { input })
}

export async function brokerCancelOrder(
  ticker: string,
  interval: IntervalKey,
  orderId: number,
): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.cancelPaperOrder(ticker, interval, orderId)
  return invoke<BrokerStateSnapshot>('broker_cancel_order', { ticker, interval, orderId })
}

export async function brokerModifyOrder(
  ticker: string,
  interval: IntervalKey,
  orderId: number,
  newPrice: number,
): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.modifyPaperOrder(ticker, interval, orderId, newPrice)
  return invoke<BrokerStateSnapshot>('broker_modify_order', { ticker, interval, orderId, newPrice })
}

export async function brokerUpdateBrackets(
  ticker: string,
  interval: IntervalKey,
  stopLoss: number | null,
  takeProfit: number | null,
): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) {
    return webFallbackApi.updatePositionBrackets(ticker, interval, stopLoss, takeProfit)
  }
  return invoke<BrokerStateSnapshot>('broker_update_brackets', { ticker, interval, stopLoss, takeProfit })
}

export async function brokerFlattenPosition(
  ticker: string,
  interval: IntervalKey,
): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.flattenPaperPosition(ticker, interval)
  return invoke<BrokerStateSnapshot>('broker_flatten_position', { ticker, interval })
}

export async function brokerResetAccount(
  ticker: string,
  interval: IntervalKey,
  initialCash?: number,
  enforceT2?: boolean,
): Promise<BrokerStateSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.resetPaperAccount(ticker, interval, initialCash)
  return invoke<BrokerStateSnapshot>('broker_reset_account', {
    ticker,
    interval,
    initialCash: initialCash ?? null,
    enforceT2: enforceT2 ?? null,
  })
}

export async function brokerUpdateJournalNote(
  ticker: string,
  tradeId: number,
  setupTag: string,
  mistakeTag: string,
  note: string,
  checklistJson?: ChecklistState | null,
): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('broker_update_journal_note', {
    ticker,
    tradeId,
    setupTag,
    mistakeTag,
    note,
    checklistJson: checklistJson ?? null,
  })
}

export async function brokerGetJournalAnalytics(
  ticker: string,
  interval: IntervalKey,
): Promise<JournalAnalyticsResponseDto> {
  if (!isTauriRuntime()) return webFallbackApi.brokerGetJournalAnalytics(ticker)
  return invoke<JournalAnalyticsResponseDto>('broker_get_journal_analytics', { ticker, interval })
}

export async function computeDomLadder(
  ticker: string,
  interval: IntervalKey,
  halfRows = 8,
  lookbackBars = 100,
): Promise<DomLadderSnapshot> {
  if (!isTauriRuntime()) return webFallbackApi.computeDomLadder(ticker)
  return invoke<DomLadderSnapshot>('compute_dom_ladder_cmd', { ticker, interval, halfRows, lookbackBars })
}

export async function computeTradePlan(input: TradePlanRequestDto): Promise<TradePlanResponseDto> {
  if (!isTauriRuntime()) return webFallbackApi.computeTradePlan(input)
  return invoke<TradePlanResponseDto>('compute_trade_plan_cmd', { input })
}

export async function computeReplayDebrief(
  ticker: string,
  interval: IntervalKey,
): Promise<SessionDebriefReport> {
  if (!isTauriRuntime()) return webFallbackApi.computeReplayDebrief(ticker, interval)
  return invoke<SessionDebriefReport>('compute_replay_debrief_cmd', { ticker, interval })
}

// ─── Strategy Tester (Backtest / WFO / Monte Carlo) ──────────────────────────

export async function runStrategyBacktest(
  input: StrategyBacktestInput,
): Promise<StrategyBacktestResponse> {
  if (!isTauriRuntime()) return webFallbackApi.runBacktest(input)
  return invoke<StrategyBacktestResponse>('run_strategy_backtest', { input })
}

export async function runStrategyPortfolio(
  input: PortfolioBacktestInput,
): Promise<PortfolioBacktestResponse> {
  if (!isTauriRuntime()) {
    throw new Error('Portfolio Backtest yêu cầu lõi Rust Sumi Desktop')
  }
  return invoke<PortfolioBacktestResponse>('run_strategy_portfolio', { input })
}

export async function runStrategyWfo(
  backtest: StrategyBacktestInput,
  foldCount: number,
  inSampleRatio: number,
  anchored: boolean,
): Promise<WalkForwardResponse> {
  if (!isTauriRuntime()) return webFallbackApi.runWfo(backtest)
  return invoke<WalkForwardResponse>('run_strategy_wfo', {
    input: { backtest, foldCount, inSampleRatio, anchored },
  })
}

export async function runStrategyMonteCarlo(
  backtest: StrategyBacktestInput,
  simulations: number,
  ruinDrawdownPct: number,
  seed?: number,
): Promise<MonteCarloResponse> {
  if (!isTauriRuntime()) return webFallbackApi.runMonteCarlo(backtest)
  return invoke<MonteCarloResponse>('run_strategy_monte_carlo', {
    input: { backtest, simulations, seed: seed ?? null, ruinDrawdownPct },
  })
}

// ─── Stock Screener (101 Signals) ────────────────────────────────────────────

export async function getSignalCatalog(): Promise<SignalCatalogItemDto[]> {
  return coalesceInFlightRead('get_signal_catalog', async () => {
    if (!isTauriRuntime()) return webFallbackApi.getSignalCatalog()
    return invoke<SignalCatalogItemDto[]>('get_signal_catalog')
  })
}

export async function runStockScreener(input: StockScreenerInput): Promise<StockScreenerResponse> {
  if (!isTauriRuntime()) return webFallbackApi.runScreener(input)
  return invoke<StockScreenerResponse>('run_stock_screener', { input })
}

// ─── AFC — Analog Forecast Cone (Dual-Horizon PIT Probability Fan) ───────────

export async function computeAnalogCone(
  params: AnalogConeQueryParams,
): Promise<AnalogConeResponseDto> {
  if (!isTauriRuntime()) return webFallbackApi.computeAnalogCone(params)
  return invoke<AnalogConeResponseDto>('compute_analog_cone', {
    ticker: params.ticker,
    interval: params.interval,
    horizon: params.horizon ?? null,
    topK: params.topK ?? null,
    useMarketContext: params.useMarketContext ?? null,
    asOfTimestampMs: params.asOfTimestampMs ?? null,
  })
}

// ─── Yumeko v3.0 Read-Only Top-Down Bridge & KT01 Evidence (Wave 2) ──────────

export async function yumekoGetBridgeStatus(): Promise<YumekoBridgeStatus> {
  return coalesceInFlightRead('yumeko_get_bridge_status', async () => {
    if (!isTauriRuntime()) return webFallbackApi.yumekoGetBridgeStatus()
    return invoke<YumekoBridgeStatus>('yumeko_get_bridge_status')
  })
}

export async function yumekoGetTopdownContext(
  ticker: string,
  asOf?: string | null,
): Promise<TopDownSymbolContextDto> {
  const normAsOf = asOf?.trim() || null
  const key = `yumeko_get_topdown_context:${normalizeReadTickerKey(ticker)}:${normalizeReadAsOfKey(normAsOf)}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.yumekoGetTopdownContext(ticker, normAsOf)
    return invoke<TopDownSymbolContextDto>('yumeko_get_topdown_context', {
      ticker,
      asOf: normAsOf,
    })
  })
}

export async function yumekoGetQmvSeries(
  ticker: string,
  asOf?: string | null,
): Promise<QmvRealChartSeriesDto> {
  const normAsOf = asOf?.trim() || null
  const key = `yumeko_get_qmv_series:${normalizeReadTickerKey(ticker)}:${normalizeReadAsOfKey(normAsOf)}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.yumekoGetQmvSeries(ticker, normAsOf)
    return invoke<QmvRealChartSeriesDto>('yumeko_get_qmv_series', {
      ticker,
      asOf: normAsOf,
    })
  })
}

export async function yumekoExportKt01Verdict(
  ticker: string,
  asOf?: string | null,
  copyToYumekoDropzone = true,
): Promise<ExportedVerdictReceipt> {
  if (!isTauriRuntime()) {
    throw new Error('Xuất gói bằng chứng KT01 (SHA-256) yêu cầu Sumi Desktop runtime')
  }
  return invoke<ExportedVerdictReceipt>('yumeko_export_kt01_verdict', {
    ticker,
    asOf: asOf ?? null,
    copyToYumekoDropzone,
  })
}

export async function yumekoListExportedVerdicts(limit = 20): Promise<ExportedVerdictListItem[]> {
  if (!isTauriRuntime()) return []
  return invoke<ExportedVerdictListItem[]>('yumeko_list_exported_verdicts', { limit })
}

export async function yumekoVerifyResearchExport(dir: string): Promise<ResearchExportVerificationDto> {
  if (!isTauriRuntime()) {
    return {
      exportDir: dir,
      manifestFound: false,
      verifiedFiles: 0,
      failedFiles: ['Yêu cầu Sumi Desktop runtime'],
      asOf: null,
      valid: false,
    }
  }
  return invoke<ResearchExportVerificationDto>('yumeko_verify_research_export', { dir })
}

export async function yumekoAskAi(
  ticker: string,
  interval?: string | null,
  asOf?: string | null,
): Promise<AskYumekoResponseDto> {
  if (!isTauriRuntime()) {
    throw new Error('Tính năng Hỏi Yumeko AI yêu cầu Sumi Desktop runtime')
  }
  return invoke<AskYumekoResponseDto>('yumeko_ask_ai', {
    ticker,
    interval: interval ?? '1D',
    asOf: asOf ?? null,
  })
}

// ─── Wave 3: Market Breadth/RRG, Backtest Export, Sweep & Presets Battle ────

export async function getMarketBreadthAndRrg(
  scope = 'ALL_VN',
  asOfDate?: string | null,
): Promise<MarketBreadthRrgResponse> {
  if (!isTauriRuntime()) return webFallbackApi.getMarketBreadthAndRrg(scope, asOfDate ?? null)
  return invoke<MarketBreadthRrgResponse>('get_market_breadth_and_rrg', {
    scope,
    asOfDate: asOfDate ?? null,
  })
}

export async function exportBacktestReportHtml(
  input: StrategyBacktestInput,
): Promise<ExportBacktestHtmlResponse> {
  if (!isTauriRuntime()) {
    throw new Error('Xuất báo cáo Backtest HTML/PDF yêu cầu Sumi Desktop runtime')
  }
  return invoke<ExportBacktestHtmlResponse>('export_backtest_report_html', { input })
}

export async function runStrategyParameterSweep(
  input: StrategyBacktestInput,
  rankingMetric = 'sharpe',
): Promise<ParameterSweepResponseDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.runParameterSweep(input, rankingMetric)
  }
  return invoke<ParameterSweepResponseDto>('run_strategy_parameter_sweep', {
    input,
    rankingMetric,
  })
}

export async function runStrategyPresetsBattle(
  input: StrategyBacktestInput,
  rankingMetric = 'sharpe',
): Promise<PresetsBattleResponseDto> {
  if (!isTauriRuntime()) {
    throw new Error('Đấu trường Chiến lược (All-Presets Battle) yêu cầu Sumi Desktop runtime')
  }
  return invoke<PresetsBattleResponseDto>('run_strategy_presets_battle', {
    input,
    rankingMetric,
  })
}

// ─── Wave 4: Fundamentals (DN01/TV), Multi-Symbol Compare & Saved Screens ───

export async function getSymbolFundamentals(
  ticker: string,
  asOf?: string | null,
): Promise<SymbolFundamentalsResponse> {
  const normAsOf = asOf?.trim() || null
  const key = `get_symbol_fundamentals:${normalizeReadTickerKey(ticker)}:${normalizeReadAsOfKey(normAsOf)}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.getSymbolFundamentals(ticker)
    return invoke<SymbolFundamentalsResponse>('get_symbol_fundamentals', {
      ticker,
      asOf: normAsOf,
    })
  })
}

export async function getCompareSeries(params: {
  baseTicker: string
  compareTickers: string[]
  interval: IntervalKey
  limit?: number
  asOfDate?: string | null
}): Promise<CompareSeriesResponse> {
  if (!isTauriRuntime()) {
    return webFallbackApi.getCompareSeries(params.baseTicker, params.compareTickers, params.interval)
  }
  return invoke<CompareSeriesResponse>('get_compare_series', {
    baseTicker: params.baseTicker,
    compareTickers: params.compareTickers,
    interval: params.interval,
    limit: params.limit ?? 400,
    asOfDate: params.asOfDate ?? null,
  })
}

export async function listSavedScreens(): Promise<SavedScreenRecord[]> {
  if (!isTauriRuntime()) return webFallbackApi.listSavedScreens()
  return invoke<SavedScreenRecord[]>('list_saved_screens')
}

export async function saveScreen(
  name: string,
  filterJson: Record<string, unknown>,
  id?: string | null,
): Promise<SavedScreenRecord> {
  if (!isTauriRuntime()) return webFallbackApi.saveScreen(name, filterJson, id ?? undefined)
  return invoke<SavedScreenRecord>('save_screen', {
    id: id ?? null,
    name,
    filterJson,
  })
}

export async function deleteScreen(id: string): Promise<void> {
  if (!isTauriRuntime()) {
    webFallbackApi.deleteScreen(id)
    return
  }
  await invoke<void>('delete_screen', { id })
}

// ─── Milestone M1: Intraday Pre-warm, Corporate Safety & Division Map ───────

export async function prewarmPriorityIntraday(opts?: {
  intervals?: string[]
  maxTickers?: number
  minBars?: number
}): Promise<PrewarmReportDto> {
  if (!isTauriRuntime()) return webFallbackApi.prewarmPriorityIntraday()
  return invoke<PrewarmReportDto>('prewarm_priority_intraday', {
    intervals: opts?.intervals ?? null,
    maxTickers: opts?.maxTickers ?? null,
    minBars: opts?.minBars ?? null,
  })
}

export async function yumekoGetCorporateSafety(
  ticker: string,
  asOf?: string | null,
): Promise<CorporateSafetyAuditDto> {
  if (!isTauriRuntime()) return webFallbackApi.yumekoGetCorporateSafety(ticker, asOf ?? null)
  return invoke<CorporateSafetyAuditDto>('yumeko_get_corporate_safety', {
    ticker,
    asOf: asOf ?? null,
  })
}

export async function yumekoGetDivisionMap(
  asOf?: string | null,
): Promise<Record<string, DivisionSymbolEntryDto>> {
  if (!isTauriRuntime()) return webFallbackApi.yumekoGetDivisionMap(asOf ?? null)
  return invoke<Record<string, DivisionSymbolEntryDto>>('yumeko_get_division_map', {
    asOf: asOf ?? null,
  })
}

export async function yumekoCalibrateBlackboxProxy(
  ticker: string,
  asOf?: string | null,
): Promise<BlackboxCalibrationReportDto> {
  if (!isTauriRuntime()) return webFallbackApi.yumekoCalibrateBlackboxProxy(ticker, asOf ?? null)
  return invoke<BlackboxCalibrationReportDto>('yumeko_calibrate_blackbox_proxy', {
    ticker,
    asOf: asOf ?? null,
  })
}

export async function computeQmvPaCopilot(
  ticker: string,
  interval: IntervalKey | string,
  asOfDate?: string | null,
): Promise<QmvPaCopilotResponseDto> {
  if (!isTauriRuntime()) return webFallbackApi.computeQmvPaCopilot(ticker, String(interval))
  return invoke<QmvPaCopilotResponseDto>('compute_qmv_pa_copilot_cmd', {
    ticker,
    interval: String(interval),
    asOfDate: asOfDate ?? null,
  })
}

export async function runSixPartInventory(
  input: SixPartInventoryInputDto,
): Promise<SixPartInventoryReport> {
  if (!isTauriRuntime()) return webFallbackApi.runSixPartInventory(input)
  return invoke<SixPartInventoryReport>('run_six_part_inventory_cmd', { input })
}

export async function runStrategyAblation(
  input: StrategyBacktestInput,
): Promise<AblationStudyReport> {
  if (!isTauriRuntime()) return webFallbackApi.runStrategyAblation(input)
  return invoke<AblationStudyReport>('run_strategy_ablation_cmd', { input })
}

export async function runTwoWayDerivatives(
  input: TwoWayDerivativesInputDto,
): Promise<TwoWayDerivativesReport> {
  if (!isTauriRuntime()) return webFallbackApi.runTwoWayDerivatives(input)
  return invoke<TwoWayDerivativesReport>('run_two_way_derivatives_cmd', { input })
}

export async function upsertNukidaJournalAudit(input: {
  ticker: string
  tradeId: number
  entryTrigger?: string
  internalFactorsMask?: number
  externalFactorsMask?: number
  mfeMaxRBeforeSl?: number
  realizedR?: number
  netPnl?: number
  isRuleViolationQuarantined: boolean
  violationReason?: string
}): Promise<NukidaFactorAuditRecordDto> {
  if (!isTauriRuntime()) return webFallbackApi.upsertNukidaJournalAudit(input)
  return invoke<NukidaFactorAuditRecordDto>('upsert_nukida_journal_audit_cmd', { input })
}

export async function evaluateDojoScorecard(
  ticker: string,
  interval: IntervalKey,
): Promise<DojoDisciplineScorecardDto> {
  if (!isTauriRuntime()) return webFallbackApi.evaluateDojoScorecard()
  return invoke<DojoDisciplineScorecardDto>('evaluate_dojo_scorecard_cmd', { ticker, interval })
}

export async function listDojoThemes(): Promise<DojoScenarioThemeMetaDto[]> {
  if (!isTauriRuntime()) return webFallbackApi.listDojoThemes()
  return invoke<DojoScenarioThemeMetaDto[]>('list_dojo_themes_cmd')
}

export async function saveDojoStaticSample(params: {
  aliasOrTicker: string
  cursorBarIndex: number
  patternTag: string
  entryMode: string
  estimatedRr: number
  note?: string
}): Promise<DojoStaticSampleTagDto> {
  if (!isTauriRuntime()) return webFallbackApi.saveDojoStaticSample(params)
  return invoke<DojoStaticSampleTagDto>('save_dojo_static_sample_cmd', {
    aliasOrTicker: params.aliasOrTicker,
    cursorBarIndex: params.cursorBarIndex,
    patternTag: params.patternTag,
    entryMode: params.entryMode,
    estimatedRr: params.estimatedRr,
    note: params.note ?? null,
  })
}

export async function listDojoStaticSamples(limit = 100): Promise<DojoStaticSampleTagDto[]> {
  if (!isTauriRuntime()) return webFallbackApi.listDojoStaticSamples()
  return invoke<DojoStaticSampleTagDto[]>('list_dojo_static_samples_cmd', { limit })
}

// ─── Sumi Agent v3.2 (Milestones M6 & M7: ACP Co-Pilot, Dojo Sparring, Arena & WFO Skill Lab) ─

export async function agentGetStatus(): Promise<SumiAgentStatusDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentGetStatus()
  return invoke<SumiAgentStatusDto>('agent_get_status_cmd')
}

export interface SumiAgentStreamEventDto {
  sessionKey: string
  kind: 'thought' | 'tool_call' | 'message_chunk' | 'status' | string
  text: string
  toolName?: string | null
}

export async function agentChatTurn(input: AgentChatTurnInputDto): Promise<AgentChatTurnResponseDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentChatTurn(input)
  return invoke<AgentChatTurnResponseDto>('agent_chat_turn_cmd', { input })
}

export async function agentCancelChatTurn(sessionKey?: string | null): Promise<boolean> {
  if (!isTauriRuntime()) return webFallbackApi.agentCancelChatTurn(sessionKey ?? null)
  return invoke<boolean>('agent_cancel_chat_turn_cmd', {
    sessionKey: sessionKey ?? null,
  })
}

export async function listenSumiAgentStream(
  handler: (ev: SumiAgentStreamEventDto) => void,
): Promise<() => void> {
  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
    return () => {}
  }
  const unlisten = await listen<SumiAgentStreamEventDto>('sumi://agent-stream', (event) => {
    if (event?.payload) {
      handler(event.payload)
    }
  })
  return () => {
    unlisten()
  }
}

export async function agentRunDojoSparring(params?: {
  ticker?: string | null
  theme?: string | null
  scenarios?: number
}): Promise<AutonomousDojoSparringReportDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentRunDojoSparring(params?.scenarios ?? 3)
  return invoke<AutonomousDojoSparringReportDto>('agent_run_dojo_sparring_cmd', {
    ticker: params?.ticker ?? null,
    theme: params?.theme ?? null,
    scenarios: params?.scenarios ?? 5,
  })
}

export async function agentRunArenaDuel(params: {
  ticker: string
  interval: IntervalKey | string
  useJournalTrades?: boolean
  useRealHistory?: boolean | null
  userPlaybook?: string | null
  agentPlaybook?: string | null
  asOfDate?: string | null
}): Promise<HumanVsAgentArenaReportDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentRunArenaDuel(params.ticker, String(params.interval))
  return invoke<HumanVsAgentArenaReportDto>('agent_run_arena_duel_cmd', {
    ticker: params.ticker,
    interval: String(params.interval),
    useJournalTrades: Boolean(params.useJournalTrades),
    useRealHistory: params.useRealHistory ?? null,
    userPlaybook: params.userPlaybook ?? null,
    agentPlaybook: params.agentPlaybook ?? null,
    asOfDate: params.asOfDate ?? null,
  })
}

export async function agentListSkillsAndProposals(): Promise<AgentSkillLabSnapshotDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentListSkillsAndProposals()
  return invoke<AgentSkillLabSnapshotDto>('agent_list_skills_and_proposals_cmd')
}

export async function agentViewSkill(skillName: string): Promise<SkillViewDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentViewSkill(skillName)
  return invoke<SkillViewDto>('agent_view_skill_cmd', { skillName })
}

export async function agentProposeWfoSkill(params: {
  skillName: string
  ticker: string
  playbook: string
  patchMarkdown: string
}): Promise<SkillEvolutionProposalDto> {
  if (!isTauriRuntime()) {
    throw new Error('Kiểm định WFO 5-Fold cho kỹ năng mới yêu cầu Sumi Desktop runtime')
  }
  return invoke<SkillEvolutionProposalDto>('agent_propose_wfo_skill_cmd', params)
}

export async function agentReviewSkillProposal(
  proposalId: string,
  approve: boolean,
): Promise<SkillLedgerEventDto | null> {
  if (!isTauriRuntime()) return null
  return invoke<SkillLedgerEventDto | null>('agent_review_skill_proposal_cmd', { proposalId, approve })
}

export async function agentRollbackLearnedSkill(skillName: string): Promise<SkillLedgerEventDto> {
  if (!isTauriRuntime()) {
    throw new Error('Hoàn tác SHA-256 yêu cầu Sumi Desktop runtime')
  }
  return invoke<SkillLedgerEventDto>('agent_rollback_learned_skill_cmd', { skillName })
}

export async function agentPinLearnedSkill(
  skillName: string,
  pinned: boolean,
  asOfDate?: string | null,
): Promise<SumiSkillCuratorTelemetryDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.agentPinLearnedSkill(skillName, pinned, asOfDate ?? null)
  }
  return invoke<SumiSkillCuratorTelemetryDto>('agent_pin_learned_skill_cmd', {
    skillName,
    pinned,
    asOfDate: asOfDate ?? null,
  })
}

export async function agentRestoreLearnedSkill(
  skillName: string,
  asOfDate?: string | null,
): Promise<SumiSkillCuratorTelemetryDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.agentRestoreLearnedSkill(skillName, asOfDate ?? null)
  }
  return invoke<SumiSkillCuratorTelemetryDto>('agent_restore_learned_skill_cmd', {
    skillName,
    asOfDate: asOfDate ?? null,
  })
}

// ─── v3.2.1: Immutable SHA-256 Forward Shadow Scorecard (Sổ Tiền Kiểm Hàng Ngày) ───

export async function forwardScorecardGetDashboard(
  sealMode: 'live_eod' | 'replay_60d_audit' | string = 'live_eod',
): Promise<ForwardScorecardDashboardDto> {
  if (!isTauriRuntime()) return webFallbackApi.forwardScorecardGetDashboard(sealMode)
  return invoke<ForwardScorecardDashboardDto>('forward_scorecard_get_dashboard_cmd', {
    sealMode,
  })
}

export async function forwardScorecardSealBatch(params?: {
  asOfDate?: string | null
  sealMode?: 'live_eod' | 'replay_60d_audit' | string
}): Promise<SealBatchReceiptDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.forwardScorecardSealBatch(params?.asOfDate ?? null, params?.sealMode ?? 'live_eod')
  }
  return invoke<SealBatchReceiptDto>('forward_scorecard_seal_batch_cmd', {
    asOfDate: params?.asOfDate ?? null,
    sealMode: params?.sealMode ?? 'live_eod',
  })
}

export async function forwardScorecardSealSingle(params: {
  ticker: string
  sourceActor?: string
  asOfDate?: string | null
}): Promise<ForwardShadowEntryDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.forwardScorecardSealSingle(params.ticker, params.sourceActor ?? 'copilot_manual')
  }
  return invoke<ForwardShadowEntryDto>('forward_scorecard_seal_single_cmd', {
    ticker: params.ticker,
    sourceActor: params.sourceActor ?? 'copilot_manual',
    asOfDate: params.asOfDate ?? null,
  })
}

export async function forwardScorecardSettleNow(
  sealMode: 'live_eod' | 'replay_60d_audit' | string = 'live_eod',
): Promise<number> {
  if (!isTauriRuntime()) return webFallbackApi.forwardScorecardSettleNow(sealMode)
  return invoke<number>('forward_scorecard_settle_now_cmd', { sealMode })
}

export async function forwardScorecardRun60dAudit(): Promise<ForwardScorecardDashboardDto> {
  if (!isTauriRuntime()) return webFallbackApi.forwardScorecardRun60dAudit()
  return invoke<ForwardScorecardDashboardDto>('forward_scorecard_run_60d_audit_cmd')
}

export async function autonomousInspectorLoad(
  profile?: string | null,
  useYumekoQmvReal?: boolean | null,
): Promise<AutonomousInspectorBundleDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.autonomousInspectorLoad(profile ?? null, useYumekoQmvReal ?? null)
  }
  return invoke<AutonomousInspectorBundleDto>('autonomous_inspector_load_cmd', {
    profile: profile ?? null,
    useYumekoQmvReal: useYumekoQmvReal ?? null,
  })
}

export async function autonomousInspectorRunLive(
  dialect?: string | null,
  useYumekoQmvReal?: boolean | null,
): Promise<AutonomousInspectorBundleDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.autonomousInspectorRunLive(dialect ?? null, useYumekoQmvReal ?? null)
  }
  return invoke<AutonomousInspectorBundleDto>('autonomous_inspector_run_live_cmd', {
    dialect: dialect ?? null,
    useYumekoQmvReal: useYumekoQmvReal ?? null,
  })
}

// ─── Sumi v3.4.0: Personal Trading Coach & Daily Companion ───────────────────

export async function agentListCompanionChat(
  limit = 120,
  sessionKey?: string | null,
): Promise<CompanionChatMessageDto[]> {
  if (!isTauriRuntime()) return webFallbackApi.agentListCompanionChat(sessionKey ?? null, limit)
  return invoke<CompanionChatMessageDto[]>('agent_list_companion_chat_cmd', {
    sessionKey: sessionKey ?? null,
    limit,
  })
}

export async function agentClearCompanionChat(sessionKey?: string | null): Promise<number> {
  if (!isTauriRuntime()) return webFallbackApi.agentClearCompanionChat(sessionKey ?? null)
  return invoke<number>('agent_clear_companion_chat_cmd', {
    sessionKey: sessionKey ?? null,
  })
}

export async function agentListCompanionChatSessions(
  limit = 60,
): Promise<CompanionChatSessionSummaryDto[]> {
  if (!isTauriRuntime()) return webFallbackApi.agentListCompanionChatSessions(limit)
  return invoke<CompanionChatSessionSummaryDto[]>('agent_list_companion_chat_sessions_cmd', {
    limit,
  })
}

export async function agentCreateCompanionChatSession(
  title?: string | null,
): Promise<CompanionChatSessionSummaryDto> {
  if (!isTauriRuntime()) return webFallbackApi.agentCreateCompanionChatSession(title ?? null)
  return invoke<CompanionChatSessionSummaryDto>('agent_create_companion_chat_session_cmd', {
    title: title ?? null,
  })
}

export async function agentRenameCompanionChatSession(
  sessionKey: string,
  title: string,
): Promise<CompanionChatSessionSummaryDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.agentRenameCompanionChatSession(sessionKey, title)
  }
  return invoke<CompanionChatSessionSummaryDto>('agent_rename_companion_chat_session_cmd', {
    sessionKey,
    title,
  })
}

export async function companionSyncRealPortfolio(params?: {
  forceFull?: boolean
  backfillCandles?: boolean
}): Promise<PersonalPortfolioSyncSummaryDto> {
  if (!isTauriRuntime()) return webFallbackApi.companionSyncRealPortfolio()
  return invoke<PersonalPortfolioSyncSummaryDto>('companion_sync_real_portfolio_cmd', {
    forceFull: params?.forceFull ?? false,
    backfillCandles: params?.backfillCandles ?? true,
  })
}

export async function companionGetRealPortfolioShield(
  asOf?: string | null,
): Promise<CompanionPortfolioOverviewDto> {
  const normAsOf = asOf?.trim() || null
  const key = `companion_get_real_portfolio_shield:${normalizeReadAsOfKey(normAsOf)}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.companionGetRealPortfolioShield()
    return invoke<CompanionPortfolioOverviewDto>('companion_get_real_portfolio_shield_cmd', {
      asOf: normAsOf,
    })
  })
}

export async function companionGetForensicsReport(params?: {
  asOf?: string | null
  yearFilter?: number | null
  mistakeCodeFilter?: string | null
}): Promise<PersonalForensicsFullReportDto> {
  const normAsOf = params?.asOf?.trim() || null
  const yearFilter = params?.yearFilter ?? null
  const mistakeCodeFilter = params?.mistakeCodeFilter?.trim() || null
  const key = `companion_get_forensics_report:${normalizeReadAsOfKey(normAsOf)}:${yearFilter ?? 'ALL'}:${mistakeCodeFilter ?? 'ALL'}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.companionGetForensicsReport()
    return invoke<PersonalForensicsFullReportDto>('companion_get_forensics_report_cmd', {
      asOf: normAsOf,
      yearFilter,
      mistakeCodeFilter,
    })
  })
}

export function resolveReplayClampedCompanionAsOf(
  yumekoAsOf: string | null | undefined,
  replay:
    | {
        active?: boolean
        cutoffTimestampMs?: number | null
        blindDrill?: { enabled?: boolean; revealed?: boolean } | null
      }
    | null
    | undefined,
): string | null {
  const baseAsOf = yumekoAsOf?.trim() || null
  if (!replay?.active) {
    return baseAsOf
  }
  if (replay.blindDrill?.enabled && !replay.blindDrill.revealed) {
    return null
  }
  const cutoffMs = replay.cutoffTimestampMs
  if (typeof cutoffMs !== 'number' || !Number.isFinite(cutoffMs) || cutoffMs <= 0) {
    return baseAsOf
  }
  const ictDate = new Date(cutoffMs + 7 * 3_600_000)
  const replayIctYmd = ictDate.toISOString().slice(0, 10)
  if (!baseAsOf) {
    return replayIctYmd
  }
  return baseAsOf <= replayIctYmd ? baseAsOf : replayIctYmd
}

export function resolvePretradeRoutineMacroOverrides(
  routineStatus:
    | Pick<CompanionRoutineStatusDto, 'tradingDate' | 'nineBallCeilingCode' | 'guardChangeAlert'>
    | null
    | undefined,
  yumekoAsOf: string | null | undefined,
): { nineBallCeiling?: string; guardChangeAlert?: boolean } {
  const trimmedAsOf = yumekoAsOf?.trim() || null
  if (!routineStatus) {
    return { nineBallCeiling: undefined, guardChangeAlert: undefined }
  }
  if (trimmedAsOf && trimmedAsOf !== routineStatus.tradingDate) {
    return { nineBallCeiling: undefined, guardChangeAlert: undefined }
  }
  return {
    nineBallCeiling: routineStatus.nineBallCeilingCode || undefined,
    guardChangeAlert: routineStatus.guardChangeAlert,
  }
}

export async function companionEvaluatePretradeGuard(
  query: PreTradeGuardQueryDto,
): Promise<PreTradeDejaVuGuardVerdictDto> {
  const key = [
    'companion_evaluate_pretrade_guard',
    normalizeReadTickerKey(query.symbol),
    (query.side ?? 'BUY').trim().toUpperCase(),
    query.entryPrice ?? '',
    query.stopLoss ?? '',
    query.targetPrice ?? '',
    query.quantity ?? '',
    query.accountEquityVnd ?? '',
    query.maxPositionPct ?? '',
    query.pricePlane ?? '',
    query.nineBallCeiling ?? '',
    String(query.guardChangeAlert ?? ''),
    normalizeReadAsOfKey(query.asOf),
  ].join(':')
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.companionEvaluatePretradeGuard(query)
    return invoke<PreTradeDejaVuGuardVerdictDto>('companion_evaluate_pretrade_guard_cmd', { query })
  })
}

export async function companionGetRoutineStatus(params?: {
  nineBallCeiling?: string | null
  guardChangeAlert?: boolean
  dispatchDueNotifications?: boolean
}): Promise<CompanionRoutineStatusDto> {
  const dispatchDue = params?.dispatchDueNotifications ?? false
  const run = async (): Promise<CompanionRoutineStatusDto> => {
    if (!isTauriRuntime()) return webFallbackApi.companionGetRoutineStatus()
    return invoke<CompanionRoutineStatusDto>('companion_get_routine_status_cmd', {
      nineBallCeiling: params?.nineBallCeiling ?? null,
      guardChangeAlert: params?.guardChangeAlert ?? null,
      dispatchDueNotifications: dispatchDue,
    })
  }
  if (dispatchDue) {
    return run()
  }
  const key = `companion_get_routine_status:${params?.nineBallCeiling ?? ''}:${String(params?.guardChangeAlert ?? '')}`
  return coalesceInFlightRead(key, run)
}

export async function companionRecordChecklistAction(params: {
  actionStep: string
  eod5sChoice?: string | null
  topMistakeCode?: string | null
  tradingDate?: string | null
}): Promise<CompanionRoutinePrefsDto> {
  if (!isTauriRuntime()) return webFallbackApi.companionRecordChecklistAction()
  return invoke<CompanionRoutinePrefsDto>('companion_record_checklist_action_cmd', {
    actionStep: params.actionStep,
    eod5sChoice: params.eod5sChoice ?? null,
    topMistakeCode: params.topMistakeCode ?? null,
    tradingDate: params.tradingDate ?? null,
  })
}

export async function companionScheduleNaturalReminder(params: {
  prompt: string
  symbol?: string | null
  whenIct?: string | null
}): Promise<CompanionReminderItemDto> {
  if (!isTauriRuntime()) {
    return webFallbackApi.companionScheduleNaturalReminder(params.prompt, params.symbol)
  }
  return invoke<CompanionReminderItemDto>('companion_schedule_natural_reminder_cmd', {
    prompt: params.prompt,
    symbol: params.symbol ?? null,
    whenIct: params.whenIct ?? null,
  })
}

export async function companionDismissReminder(reminderId: string): Promise<boolean> {
  if (!isTauriRuntime()) return true
  return invoke<boolean>('companion_dismiss_reminder_cmd', { reminderId })
}

export async function companionUpdateRoutinePrefs(params: {
  calmModeIntraday?: boolean | null
  macosNotificationsEnabled?: boolean | null
  telegramNotificationsEnabled?: boolean | null
}): Promise<CompanionRoutinePrefsDto> {
  if (!isTauriRuntime()) return webFallbackApi.companionRecordChecklistAction()
  return invoke<CompanionRoutinePrefsDto>('companion_update_routine_prefs_cmd', {
    calmModeIntraday: params.calmModeIntraday ?? null,
    macosNotificationsEnabled: params.macosNotificationsEnabled ?? null,
    telegramNotificationsEnabled: params.telegramNotificationsEnabled ?? null,
  })
}

export async function companionListGuides(): Promise<CompanionGuideChapterDto[]> {
  if (!isTauriRuntime()) return webFallbackApi.companionListGuides()
  return invoke<CompanionGuideChapterDto[]>('companion_list_guides_cmd')
}

export async function companionGetWeeklyScenarioPlan(
  asOf?: string | null,
): Promise<WeeklyScenarioPlanV1 | null> {
  const normAsOf = asOf?.trim() || null
  const key = `companion_get_weekly_scenario_plan:${normalizeReadAsOfKey(normAsOf)}`
  return coalesceInFlightRead(key, async () => {
    if (!isTauriRuntime()) return webFallbackApi.companionGetWeeklyScenarioPlan(normAsOf)
    return invoke<WeeklyScenarioPlanV1 | null>('companion_get_weekly_scenario_plan_cmd', {
      asOf: normAsOf,
    })
  })
}
