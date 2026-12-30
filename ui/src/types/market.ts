export type ThemeMode = 'dark' | 'light'

export type IntervalKey = '1m' | '5m' | '15m' | '30m' | '1h' | '4h' | '1D' | '1W' | '1M'

export function intervalToDurationMs(interval: IntervalKey): number {
  switch (interval) {
    case '1m':
      return 60_000
    case '5m':
      return 300_000
    case '15m':
      return 900_000
    case '30m':
      return 1_800_000
    case '1h':
      return 3_600_000
    case '4h':
      return 14_400_000
    case '1D':
      return 86_400_000
    case '1W':
      return 604_800_000
    case '1M':
      return 2_592_000_000
  }
}

export type ChartStyleKind = 'candle_solid' | 'candle_stroke' | 'heikin_ashi' | 'ohlc' | 'line' | 'area'

export type PriceScaleKind = 'normal' | 'percentage' | 'logarithm'

export type GridLayoutKind = '1' | '2v' | '2h' | '3' | '4'

export type MagnetMode = 'normal' | 'weak_magnet' | 'strong_magnet'

export type BottomDockTab =
  | 'real_portfolio'
  | 'paper'
  | 'strategy'
  | 'screener'
  | 'breadth'
  | 'scorecard'
  | 'autonomous'

export type UiMode = 'companion' | 'pro' | 'lab'
export type SumiAgentViewMode = 'drawer' | 'fullscreen'
export type LabToolKey =
  | 'dojo_t2'
  | 'arena'
  | 'wfo'
  | 'autonomous_16y'
  | 'scorecard'
  | 'ai_skill_lab'
export type CompanionFocusCard = 'plan' | 'portfolio' | 'opportunities'
export type CompanionFocusCardInput =
  | CompanionFocusCard
  | 'checklist'
  | 'forensics'
  | 'discipline'

export type SymbolPlanNoteStance = 'BUY_WATCH' | 'HOLD' | 'TRIM_WATCH' | 'OBSERVE'

export interface SymbolPlanNoteV1 {
  ticker: string
  stance: SymbolPlanNoteStance
  triggerPriceVnd: number | null
  stopLossVnd: number | null
  targetPriceVnd: number | null
  noteVi: string
  updatedAtMs: number
}

export interface OhlcvBar {
  timestamp: number
  open: number
  high: number
  low: number
  close: number
  volume: number
  turnover: number
  [key: string]: unknown
}

export interface VnBandLevels {
  venue: string
  label: string
  reference: number
  ceiling: number
  floor: number
  tickSize: number | null
}

export interface VariableTickTier {
  tick: number
  upper_bound: number | null
}

export interface VariableTickTable {
  raw: string
  tiers: VariableTickTier[]
}

export interface ResolvedSymbol {
  ticker: string
  exchange: string
  listed_exchange: string
  symbol: string
  description: string
  market_type: string
  currency: string
  timezone: string
  session: string
  price_precision: number
  volume_precision: number
  pricescale: number
  minmov: number
  minmove2: number
  tick_size: number | null
  variable_tick_size: string
  variable_tick_table: VariableTickTable | null
  point_value: number
  delay_secs: number
  isin: string
}

export interface SymbolSearchResult {
  ticker: string
  exchange: string
  prefix: string
  symbol: string
  description: string
  market_type: string
  currency_code: string
  country_code: string
  provider_id: string
  type_specs: string[]
}

export interface ResolvedSymbolResponse {
  symbolInfo: ResolvedSymbol
  lastPrice: number | null
  prevClose: number | null
  change: number | null
  changePercent: number | null
  volume: number | null
  vnBand: VnBandLevels | null
}

export interface BarsPageResponse {
  bars: OhlcvBar[]
  hasOlder: boolean
  hasNewer: boolean
  source:
    | 'cache_hit'
    | 'cache_hit_dnse_fresh'
    | 'cache_with_gap_fill'
    | 'remote_live'
    | 'offline_cache'
    | 'yumeko_dnse_pit'
    | 'yumeko_dnse_pit_stitched'
  symbolInfo: ResolvedSymbol | null
  vnBand: VnBandLevels | null
  replayActive: boolean
}

export interface LiveBarPayload {
  ticker: string
  interval: string
  bar: OhlcvBar
  isUpdate: boolean
}

export interface LiveQuote {
  ticker: string
  exchange: string
  symbol: string
  timestamp_ms: number
  last_price: number | null
  bid: number | null
  bid_size: number | null
  ask: number | null
  ask_size: number | null
  open: number | null
  high: number | null
  low: number | null
  prev_close: number | null
  change: number | null
  change_percent: number | null
  volume: number | null
  currency: string | null
}

export interface WatchlistQuoteSnapshot {
  ticker: string
  exchange: string
  symbol: string
  description: string
  lastPrice: number | null
  prevClose: number | null
  change: number | null
  changePercent: number | null
  volume: number | null
  rvol20?: number | null
  avgVol20?: number | null
  isLiveQuote?: boolean
  open?: number | null
  high?: number | null
  low?: number | null
  bid?: number | null
  ask?: number | null
  pricePrecision: number
  vnBand: VnBandLevels | null
  timestampMs: number | null
}

export interface StoreStats {
  db_path: string
  total_symbols: number
  total_series: number
  total_bars: number
}

export interface VnFreshnessSummary {
  expectedSessionMs: number
  expectedSessionDate: string
  totalVnD1Series: number
  freshSeries: number
  staleSeries: number
  newestCachedDate: string | null
  medianCachedDate: string | null
  maxMissingSessions: usizeOrNum
}

type usizeOrNum = number

export interface DataStatusResponse {
  stats: StoreStats
  offlineMode: boolean
  freshness?: VnFreshnessSummary | null
  dataDir?: string
  configDir?: string
  yumekoDbDetected?: boolean
  marketDbBytes?: number
  workspaceDbBytes?: number
  agentMemoryDbBytes?: number
  vnindexLatestDate?: string | null
  pitBctcRows?: number
  pitBctcLatestPeriod?: string | null
  realHoldingsTotal?: number
  realHoldingsDualFresh?: number
  desyncedHoldingSymbols?: string[]
  realTransactionsCount?: number
  realPortfolioSyncedAtMs?: number | null
  realPortfolioBorrowedFromYumeko?: boolean
  yumekoQmvLatestDate?: string | null
  weeklyPlanWeekId?: string | null
  weeklyPlanStatus?: string | null
}

export interface PriorityMiniSyncReportDto {
  checkedSymbols: number
  updatedSplitsSymbols: number
  updatedUnadjustedSymbols: number
  updatedBars: number
  vnindexLatestDate: string | null
  healedPostDividendBars: number
  elapsedMs: number
  skippedFresh: boolean
  updatedTickers: string[]
}

export interface SumiBackupStatsDto {
  watchlistsCount: number
  drawingsCount: number
  layoutsCount: number
  alertsCount: number
  agentLessonsCount: number
  chatMessagesCount: number
  learnedSkillsCount: number
  realTransactionsCount: number
  weeklyPlansCount: number
  kt01VerdictsCount: number
}

export interface SumiBackupSnapshotSummaryDto {
  snapshotId: string
  tag: 'manual' | 'auto_daily' | 'pre_sync' | 'pre_restore' | string
  createdAtMs: number
  createdAtUtc?: string
  deviceId: string
  osFamily?: string
  path: string
  totalBytes: number
  manifestSha256: string
  hasWorkspaceDb: boolean
  hasAgentMemoryDb: boolean
  integrityOk: boolean
  stats: SumiBackupStatsDto
}

export interface SumiBackupRestoreReportDto {
  restoredSnapshotId: string
  preRestoreSnapshotId: string | null
  restoredWorkspaceDb: boolean
  restoredAgentMemoryDb: boolean
  restoredFilesCount: number
  manifestSha256: string
  stats: SumiBackupStatsDto
}

export interface CorporateEventMarker {
  timestampMs?: number
  timestamp_ms?: number
  date: string
  kind: 'D' | 'S' | 'E' | 'dividend' | 'split' | 'earnings' | string
  factor?: number | null
  ratio?: number
  label: string
  detail: string
}

export type CorporateEventDto = CorporateEventMarker

export interface SyncProgressPayload {
  scope: string
  completed: number
  total: number
  currentTicker: string
  updatedSymbols: number
  updatedBars: number
  failedSymbols: number
  done: boolean
  vnindexLatestDate?: string | null
  syncedUnadjustedSymbols?: number
  healedPostDividendBars?: number
  pitBctcRowsInStore?: number
  noteVi?: string | null
}

export interface VnUniverseSyncSummary {
  discoveredSymbols: number
  upsertedSymbols: number
  elapsedMs: number
}

export interface DoraemiTransportStatusDto {
  configured: boolean
  sourceFile: string | null
  baseUrl: string | null
  migration0006RequiredNote: string
  readyForCloudPush: boolean
  borrowedFromYumeko?: boolean
  vaultEncrypted?: boolean
  hasRefreshToken?: boolean
  authMode?: string | null
  expiresAt?: string | null
  grantedScopes?: string[]
  hasPortfolioRead?: boolean
  hasPersonalRead?: boolean
  personalScopeUpgradeRequired?: boolean
}

export interface DoraemiCloudPushResultDto {
  ok: boolean
  baseUrl: string
  borrowedFromYumeko: boolean
  headRevisionSeq: number
  inserted: number
  updated: number
  skippedIdentical: number
  verdictsPushed: number
  pushedSha256: string
  syncedAtMs: number
  pulledAndMergedBeforePush?: boolean
  mergeReport?: WorkspaceMergeReport | null
}

export interface DoraemiCloudPullResultDto {
  ok: boolean
  baseUrl: string
  borrowedFromYumeko: boolean
  headRevisionSeq: number
  pulledItems: number
  merged: boolean
  mergeReport: WorkspaceMergeReport | null
  syncedAtMs: number
}

export interface DoraemiRemoteSyncCheckDto {
  configured: boolean
  readyForCloudSync: boolean
  remoteHeadRevisionSeq: number
  localLastRevisionSeq: number
  needsPull: boolean
  checkedAtMs: number
}

export type CloudSyncActivityState =
  | 'idle'
  | 'checking'
  | 'syncing'
  | 'synced'
  | 'offline'
  | 'error'

export interface YumekoLaunchResultDto {
  launched: boolean
  delivery: string
  url: string
  symbol: string
  timeframe: string
  asOf: string | null
  evidencePath: string | null
  message: string
}

export interface AskYumekoResponseDto {
  launch: YumekoLaunchResultDto
  verdictReceipt: ExportedVerdictReceipt | null
}

export interface SyncStatusDto {
  deviceId: string
  syncFolder: string | null
  syncBundleExists: boolean
  autoSyncOnLaunch: boolean
  lastSyncedAtMs: number | null
  lastSyncedSha256: string | null
  dataDir: string
  configDir: string
  preSyncBackupCount: number
  manualBackupCount?: number
  doraemiTransport: DoraemiTransportStatusDto
}

export interface ExportBundleResponse {
  path: string
  payloadSha256: string
  exportedAtMs: number
  watchlistsCount: number
  drawingsCount: number
  layoutsCount: number
  alertsCount: number
}

export interface WorkspaceMergeReport {
  bundleSha256: string
  sourceDeviceId: string
  backupPath: string | null
  mergedKv: number
  mergedWatchlists: number
  mergedLayouts: number
  mergedPaneIndicators: number
  mergedTemplates: number
  mergedDrawings: number
  mergedAlerts: number
  mergedJournal: number
  mergedReplaySessions: number
  mergedAgentLessons?: number
  mergedCompanionChat?: number
  mergedLearnedSkills?: number
  updatedTraderProfile?: boolean
  appliedTombstones: number
}

export interface BidirectionalFolderSyncResult {
  bundlePath: string
  pulledAndMerged: boolean
  mergeReport: WorkspaceMergeReport | null
  pushedSha256: string
  syncedAtMs: number
}

export interface CafeFImportSummary {
  files_processed: string[]
  distinct_symbols: number
  total_series: number
  total_bars_written: number
  quarantined_rows: number
  elapsed_ms: number
}

export interface SavedDrawingRecord {
  id: string
  ticker: string
  name: string
  paneId: string
  groupId: string
  points: Array<{ timestamp?: number; dataIndex?: number; value?: number }>
  styles: Record<string, unknown> | null
  extendData: unknown
  lock: boolean
  visible: boolean
  mode: string
  updatedAtMs: number
}

export interface SavedIndicatorSpec {
  id: string
  name: string
  paneId: string
  isMain: boolean
  calcParams: number[]
  visible: boolean
  collapsed?: boolean
  paneHeightPx?: number
  styles?: Record<string, unknown> | null
}

export interface SavedLayoutRecord {
  id: string
  name: string
  layoutJson: Record<string, unknown>
  updatedAtMs: number
}

export interface WatchlistGroup {
  id: string
  name: string
  tickers: string[]
  sortOrder: number
  updatedAtMs?: number
}

export interface PriceAlertRecord {
  id: string
  ticker: string
  alertKind?: 'price' | 'drawing' | 'indicator' | string
  condition: 'cross_above' | 'cross_below' | 'cross_any' | string
  targetPrice: number
  interval?: string | null
  paramsJson?: Record<string, unknown> | null
  soundEnabled?: boolean
  message: string
  status: 'armed' | 'triggered' | 'paused' | string
  frequency?: 'once' | 'once_per_bar_close' | string
  cooldownBars?: number
  lastFiredBarTs?: number | null
  createdAtMs: number
  triggeredAtMs: number | null
}

export interface IndicatorTemplateRecord {
  id: string
  name: string
  description: string
  indicators: SavedIndicatorSpec[]
  updatedAtMs: number
}

export interface SavedReplaySessionRecord {
  id: string
  name: string
  ticker: string
  baseInterval: IntervalKey
  trackedIntervals: IntervalKey[]
  cursorTimestampMs: number
  speedMultiplier: number
  blindMode: boolean
  brokerSnapshotJson: Record<string, unknown> | null
  updatedAtMs: number
}

export interface SymbolFlagRecord {
  ticker: string
  color: string
  updatedAtMs: number
}

export interface WorkspaceBootstrapResponse {
  settings: Record<string, unknown> | null
  layouts: SavedLayoutRecord[]
  watchlists: WatchlistGroup[]
  alerts: PriceAlertRecord[]
  indicatorTemplates?: IndicatorTemplateRecord[]
  replaySessions?: SavedReplaySessionRecord[]
  symbolFlags?: SymbolFlagRecord[]
}

// ─── Paper Broker Types ────────────────────────────────────────────────────

export interface AccountConfig {
  initial_cash: number
  commission_bps: number
  tax_sell_bps: number
  slippage_bps: number
  contract_multiplier: number
  initial_margin_pct: number
  max_leverage: number
  allow_short: boolean
  enforce_vn_t2_lot_lock: boolean
  venue: string
  base_timeframe_secs: number
}

export interface PortfolioMetrics {
  cash_balance: number
  unrealized_pnl: number
  equity: number
  net_pnl: number
  return_pct: number
  max_drawdown_pct: number
  pending_order_count: number
  fill_count: number
  closed_trade_count: number
  win_count: number
  loss_count: number
  breakeven_count: number
  win_rate_pct: number
  avg_return_pct: number
  profit_factor: number | null
  net_r_multiple: number
  avg_r_multiple: number | null
  expectancy_pnl: number | null
}

export interface Position {
  side: 'Long' | 'Short'
  quantity: number
  avg_entry_price: number
  contract_multiplier: number
  opened_timestamp: number
  opened_base_index: number
  stop_loss: number | null
  take_profit: number | null
  initial_stop_loss: number | null
  initial_risk_amount: number | null
  had_initial_sl_at_open: boolean
}

export type OrderKind = 'Market' | { Limit: { limit_price: number } } | { Stop: { stop_price: number } }

export type OrderStatus = 'Pending' | 'Filled' | 'Cancelled' | { Rejected: { reason: string } }

export interface Order {
  id: number
  side: 'Buy' | 'Sell'
  kind: OrderKind
  quantity: number
  stop_loss: number | null
  take_profit: number | null
  submitted_base_index: number
  submitted_timestamp: number
  status: OrderStatus
  filled_price: number | null
  filled_timestamp: number | null
}

export interface EnrichedOrder {
  order: Order
  vnOrderType: string
  submittedTimestampMs: number
  filledTimestampMs: number | null
}

export interface HoldingLot {
  lot_id: number
  buy_fill_id: number
  buy_base_index: number
  buy_timestamp: number
  buy_price: number
  initial_qty: number
  remaining_qty: number
  sellable_at_timestamp: number
}

export interface FifoSettlementSummary {
  venue: string
  as_of_timestamp: number
  lots: HoldingLot[]
  total_held_qty: number
  sellable_qty: number
  locked_t2_qty: number
  earliest_unlock_timestamp: number | null
  unsettled_sell_violation_qty: number
}

export interface ClosedTrade {
  trade_id: number
  side: 'Long' | 'Short'
  quantity: number
  entry_price: number
  exit_price: number
  entry_base_index: number
  exit_base_index: number
  entry_timestamp: number
  exit_timestamp: number
  exit_reason: string
  initial_stop_loss: number | null
  had_initial_sl_at_open: boolean
  gross_pnl: number
  total_fees: number
  net_pnl: number
  return_pct: number
  r_multiple: number | null
}

export interface ChecklistState {
  trend_aligned: boolean
  level_confirmed: boolean
  catalyst_or_volume_ok: boolean
  stop_and_lot_sized: boolean
  band_and_t2_checked: boolean
  calm_state: boolean
}

export interface EnrichedClosedTrade {
  trade: ClosedTrade
  entryTimestampMs: number
  exitTimestampMs: number
  maePct: number
  mfePct: number
  setupTag: string
  mistakeTag: string
  note: string
  checklistJson?: ChecklistState | null
}

export interface ExecutionFill {
  fill_id: number
  order_id: number
  side: 'Buy' | 'Sell'
  reason: string
  quantity: number
  price: number
  fee: number
  realized_net_pnl: number | null
  base_index: number
  timestamp: number
}

export interface BrokerStateSnapshot {
  ticker: string
  interval: string
  venue: string
  boardLot: number
  contractMultiplier?: number
  allowsShort: boolean
  enforceVnT2LotLock: boolean
  markPrice: number
  markTimestampMs: number
  vnBand: VnBandLevels | null
  config: AccountConfig
  metrics: PortfolioMetrics
  openPosition: Position | null
  orders: EnrichedOrder[]
  fills?: ExecutionFill[]
  fifoSummary: FifoSettlementSummary
  closedTrades: EnrichedClosedTrade[]
  replayLinked: boolean
}

export interface SubmitPaperOrderInput {
  ticker: string
  interval: string
  side: 'BUY' | 'SELL'
  vnOrderType: 'LO' | 'MP' | 'ATO' | 'ATC' | 'STOP'
  quantity: number
  price?: number | null
  stopLoss?: number | null
  takeProfit?: number | null
}

// ─── Bar Replay Types ──────────────────────────────────────────────────────

export interface BlindDrillMeta {
  enabled: boolean
  aliasCode: string
  priceScale: number
  revealed: boolean
  realTicker: string
  cutDate: string
}

export interface ReplaySnapshotResponse {
  active: boolean
  status: 'Inactive' | 'Paused' | 'Playing' | 'Completed'
  ticker: string
  interval: string
  trackedIntervals?: string[]
  cursorIndex: number
  totalBars: number
  cutoffTimestampMs: number | null
  speedMultiplier: number
  visibleBars: OhlcvBar[]
  steppedBar: OhlcvBar | null
  steppedBarsByInterval?: Record<string, OhlcvBar>
  cutoffBar?: OhlcvBar | null
  prevCutoffClose?: number | null
  vnBand?: VnBandLevels | null
  triggeredAlerts?: PriceAlertRecord[]
  broker: BrokerStateSnapshot | null
  blindDrill?: BlindDrillMeta | null
}

// ─── Strategy Tester Types ─────────────────────────────────────────────────

export interface CustomClauseInput {
  catalogId: string
  op?: '>' | '>=' | '<' | '<=' | 'cross_above' | 'cross_below'
  threshold?: number
  boolExpected?: boolean
}

export interface RuleGroupInput {
  combinator?: 'and' | 'or'
  clauses: CustomClauseInput[]
}

export interface CustomRulesInput {
  name?: string
  entryCombinator?: 'and' | 'or'
  entryClauses: CustomClauseInput[]
  exitCombinator?: 'and' | 'or'
  exitClauses?: CustomClauseInput[]
  minHealthScore?: number | null
  longEntryInterOp?: 'and' | 'or'
  longEntryGroups?: RuleGroupInput[]
  longExitInterOp?: 'and' | 'or'
  longExitGroups?: RuleGroupInput[]
  shortEntryInterOp?: 'and' | 'or'
  shortEntryGroups?: RuleGroupInput[]
  shortExitInterOp?: 'and' | 'or'
  shortExitGroups?: RuleGroupInput[]
}

export type StrategyPresetSlug =
  | 'sumi_v4_pa_vp_vpa'
  | 'qmv_s1'
  | 'qmv_s2'
  | 'qmv_s3'
  | 'qmv_s4'
  | 'qmv_s5'
  | 'qmv_s6'
  | 'qmv_s7'
  | 'qmv_s8'
  | 'pa_s9_medio'
  | 'pa_s10_tam_hop'
  | 'pa_s11_two_way'
  | 'sma_ema'
  | 'rsi_mean_rev'
  | 'macd'
  | 'bb_squeeze'
  | 'donchian_atr'
  | 'rsi_bb'
  | 'custom'

export interface StrategyBacktestInput {
  ticker: string
  interval: string
  preset: StrategyPresetSlug
  direction: 'long' | 'short' | 'both'
  initialCash: number
  commissionBps: number
  taxSellBps: number
  slippageBps: number
  lotStep: number
  positionSizePct: number
  stopLossPct?: number | null
  takeProfitPct?: number | null
  minHoldingBars?: number | null
  fastSma?: number | null
  slowEma?: number | null
  rsiPeriod?: number | null
  rsiOversold?: number | null
  rsiOverbought?: number | null
  rsiConfluenceBuy?: number | null
  rsiConfluenceSell?: number | null
  macdFast?: number | null
  macdSlow?: number | null
  macdSignal?: number | null
  macdTrendEma?: number | null
  bbPeriod?: number | null
  bbStdMult?: number | null
  maxSqueezeBwPct?: number | null
  donchianEntry?: number | null
  donchianExit?: number | null
  inSampleSplitPct?: number | null
  maxBars?: number | null
  fromTimestampMs?: number | null
  toTimestampMs?: number | null
  maxLeverage?: number | null
  customRules?: CustomRulesInput | null
  // QMV Strategy Parameters (S1..S6 & QMV Risk Management)
  qmvSupportWindow?: number | null
  qmvRvolConfirm?: number | null
  qmvTrailMode?: number | null
  qmvDivOsc?: number | null
  qmvConfirmMode?: number | null
  qmvIchiVariant?: number | null
  qmvFlowHorizonPair?: number | null
  qmvFlowLowZone?: number | null
  qmvFlowHighZone?: number | null
  qmvUseVnindexGate?: boolean | null
  qmvMinPillars?: number | null
  supportStopLookback?: number | null
  qmvWaveTrailing23?: boolean | null
  // Wave 5 — Strategy Tester 2.0 Risk & Magnifier Controls
  maxPyramiding?: number | null
  scaleOutPct?: number | null
  tp1Pct?: number | null
  trailingStopAtrMult?: number | null
  trailingMaPeriod?: number | null
  trailingKijunPeriod?: number | null
  useBarMagnifier?: boolean | null
  // Milestone M4 Unified Risk & Playbook Controls
  minPretradeRr?: number | null
  setupTimeStopBars?: number | null
  cutHalfRescueOnSupportBreak?: boolean | null
  medioKeylevelTrailing?: boolean | null
  autoBreakevenAt1r?: boolean | null
  // Mũi A Opt-In Experimental Dials (default false)
  enforceMax2ZoneTouches?: boolean | null
  skipAfter3barDirectionalRun?: boolean | null
  s11RelaxHtfBiasOnSweep?: boolean | null
}

export interface PortfolioConstituentAttribution {
  symbol: string
  instrument_id: string
  timeframe: string
  final_weight_pct: number
  standalone_return_pct: number
  standalone_max_dd_pct: number
  weighted_return_contribution_pct: number
  num_trades: number
}

export interface PortfolioBacktestInput {
  backtest: StrategyBacktestInput
  tickers: string[]
  qmvGroup?: string | null
  weighting?: 'equal' | 'inverse_vol' | 'active_leaders'
}

export interface PortfolioBacktestResponse {
  presetLabel: string
  interval: string
  weightingLabel: string
  constituentCount: number
  initialCapital: number
  tearsheet: BacktestTearsheet
  avgConstituentMaxDdPct: number
  diversificationDdReductionPct: number
  equityCurve: StrategyEquityPointDto[]
  constituents: PortfolioConstituentAttribution[]
  survivorBiasCaveat: string | null
}

export interface BacktestChartOverlayState {
  ticker: string
  interval: string
  presetLabel: string
  trades: StrategyTradeDto[]
  visible: boolean
}

export interface BacktestTearsheet {
  initial_cash: number
  final_cash: number
  final_equity: number
  realized_net_profit: number
  total_return_abs: number
  total_return_pct: number
  cagr_pct: number | null
  max_drawdown_abs: number
  max_drawdown_pct: number
  max_drawdown_duration_bars: number
  sharpe_ratio: number | null
  sortino_ratio: number | null
  calmar_ratio: number | null
  num_trades: number
  num_winners: number
  num_losers: number
  num_breakeven: number
  win_rate_pct: number
  profit_factor: number | null
  expectancy_net: number | null
  avg_trade_return_pct: number
  avg_win_pct: number
  avg_loss_pct: number
  avg_bars_held: number
  avg_r_multiple: number | null
  exposure_pct: number
  total_fees_and_tax: number
  low_sample_warning: boolean
  gross_profit_before_costs?: number
  cost_to_gross_edge_pct?: number | null
  deflated_sharpe_prob_pct?: number | null
  ulcer_index_pct?: number
  martin_ratio?: number | null
  bar_cvar_95_pct?: number | null
}

export interface StrategyEquityPointDto {
  barIndex: number
  timestampMs: number
  equity: number
  underwaterPct: number
}

export interface StrategyTradeDto {
  tradeId: number
  side: string
  quantity: number
  entryBarIndex: number
  exitBarIndex: number
  entryTimestampMs: number
  exitTimestampMs: number
  entryPrice: number
  exitPrice: number
  barsHeld: number
  grossPnl: number
  netPnl: number
  returnPct: number
  rMultiple: number | null
  maePct: number
  mfePct: number
  exitReason: string
}

export interface MonthlyReturnCellDto {
  year: number
  month: number
  returnPct: number
  tradesCount: number
}

export interface BacktestTrancheDto {
  tranche_index: number
  qty: number
  entry_bar_abs: number
  unlock_bar_abs: number
  entry_timestamp: number
}

export interface OpenBacktestPositionDto {
  side: string
  quantity: number
  entry_bar_index: number
  entry_timestamp: number
  entry_price: number
  entry_fee: number
  stop_loss: number | null
  take_profit: number | null
  trailing_stop: number | null
  unrealized_pnl: number
  unrealized_return_pct: number
  tranches?: BacktestTrancheDto[]
}

export interface MfeTargetRowDto {
  targetR: number
  hitCount: number
  hitRatePct: number
  expectedNetR: number
}

export interface MfeOptimalRReport {
  sampleSize: number
  optimalTargetR: number
  maxExpectedNetR: number
  medianMfeR: number
  rows: MfeTargetRowDto[]
}

export interface AblationVariantRowDto {
  variantId: string
  labelVi: string
  totalReturnPct: number
  maxDrawdownPct: number
  sharpeRatio: number | null
  profitFactor: number | null
  winRatePct: number
  numTrades: number
  deltaReturnVsFullPct: number
  deltaReturnVsPrevPct?: number
  deltaPfVsPrev?: number | null
  deltaSharpeVsPrev?: number | null
}

export interface AblationStudyReport {
  symbol: string
  presetLabel: string
  variants: AblationVariantRowDto[]
  stackSteps?: AblationVariantRowDto[]
}

export interface SixPartInventoryInputDto {
  ticker: string
  interval?: string | null
  initialShares?: number | null
  corePartsOf6?: number | null
  z50SellZone?: number | null
  z50BuybackZone?: number | null
  fromTimestampMs?: number | null
  toTimestampMs?: number | null
}

export interface SixPartRotationEventDto {
  barIndex: number
  timestamp: number
  action: string
  shares: number
  execPrice: number
  feeAndTax: number
  pocketCashAfter: number
  totalSharesAfter: number
  noteVi: string
}

export interface RawBacktestEquityPointDto {
  bar_index: number
  timestamp: number
  equity: number
  cash: number
  drawdown_abs: number
  underwater_pct: number
  position_qty: number
}

export interface SixPartInventoryReport {
  initialShares: number
  coreShares: number
  rotatingShares: number
  initialStockValue: number
  finalTotalValue: number
  buyAndHoldFinalValue: number
  alphaVsBuyHoldPct: number
  netPocketCashGenerated: number
  effectiveCostBasisReductionPct: number
  finalSharesHeld: number
  completedRotations: number
  maxDrawdownPct: number
  buyHoldMaxDrawdownPct: number
  events: SixPartRotationEventDto[]
  equityCurve: RawBacktestEquityPointDto[]
}

export interface TwoWayDerivativesInputDto {
  ticker: string
  ltfInterval?: string | null
  htfInterval?: string | null
  initialNav?: number | null
  riskPctPerTrade?: number | null
  contractMultiplier?: number | null
  tickSize?: number | null
  dailyLossLimitR?: number | null
  autoBreakevenAt1r?: boolean | null
  useRetestLimitWith15rCancel?: boolean | null
  targetRr?: number | null
  s11RelaxHtfBiasOnSweep?: boolean | null
  fromTimestampMs?: number | null
  toTimestampMs?: number | null
}

export interface RawBacktestTradeDto {
  trade_id: number
  side: string
  quantity: number
  entry_bar_index: number
  exit_bar_index: number
  entry_timestamp: number
  exit_timestamp: number
  entry_price: number
  exit_price: number
  bars_held: number
  gross_pnl: number
  entry_fee: number
  exit_fee: number
  exit_tax: number
  net_pnl: number
  return_pct: number
  r_multiple: number | null
  mae_pct: number
  mfe_pct: number
  exit_reason: string
}

export interface TwoWayDerivativesReport {
  tearsheet: BacktestTearsheet
  trades: RawBacktestTradeDto[]
  equityCurve: RawBacktestEquityPointDto[]
  longTrades: number
  shortTrades: number
  breakevenShifts: number
  cancelledRunawayLimits: number
  circuitBreakerDays: number
}

export interface StrategyBacktestResponse {
  ticker: string
  interval: string
  presetLabel: string
  barCount: number
  tearsheet: BacktestTearsheet
  inSampleTearsheet: BacktestTearsheet | null
  outOfSampleTearsheet: BacktestTearsheet | null
  robustness: string | null
  openPosition?: OpenBacktestPositionDto | null
  equityCurve: StrategyEquityPointDto[]
  trades: StrategyTradeDto[]
  monthlyReturns?: MonthlyReturnCellDto[]
  barMagnifierBars?: number
  mfeOptimalR?: MfeOptimalRReport
}

export interface WalkForwardFoldResult {
  fold_index: number
  is_start_bar: number
  is_end_bar: number
  oos_start_bar: number
  oos_end_bar: number
  winning_label: string
  is_tearsheet: BacktestTearsheet
  oos_tearsheet: BacktestTearsheet
}

export interface WalkForwardResponse {
  ticker: string
  interval: string
  totalBars: number
  profitableFolds: number
  foldCount: number
  wfePct: number | null
  paramStabilityPct: number
  verdict: string
  verdictLabel: string
  stitchedOosTearsheet: BacktestTearsheet
  stitchedOosCurve: StrategyEquityPointDto[]
  folds: WalkForwardFoldResult[]
  barMagnifierBars?: number
  fullWindowBestIsCurve?: StrategyEquityPointDto[]
  fullWindowIllusionReturnPct?: number
  returnDegradationPct?: number | null
  plateau?: PlateauStabilitySummary
}

export interface QuantileEnvelope5 {
  p5: number
  p25: number
  p50: number
  p75: number
  p95: number
}

export interface MonteCarloRiskMetrics {
  terminal_equity: QuantileEnvelope5
  terminal_return_pct: QuantileEnvelope5
  max_drawdown_p50_pct: number
  max_drawdown_var_95_pct: number
  max_drawdown_cvar_95_pct: number
  max_drawdown_var_99_pct: number
  max_drawdown_cvar_99_pct: number
  prob_of_profit_pct: number
  prob_of_loss_pct: number
  prob_of_ruin_pct: number
}

export interface MonteCarloResponse {
  simulations: number
  seed: number
  sampleCount: number
  horizonSteps: number
  validity: string
  lowSampleWarning: boolean
  statusReason: string
  metrics: MonteCarloRiskMetrics | null
  checkpointEnvelopes: QuantileEnvelope5[]
}

// ─── QMV Stock Screener (123 Signals) Types ────────────────────────────────

export type QmvSignalRoleSlug =
  | 'tier1_flow_context'
  | 'tier2_entry_trigger'
  | 'tier2_exit_warning'
  | 'derivatives_only_s11'
  | 'deprecated_anti_pattern'

export interface SignalCatalogItemDto {
  id: string
  astAlias: string
  labelEn: string
  labelVi: string
  description: string
  category: string
  categoryLabel: string
  outputType: string
  status: string
  warmupBars: number
  isQmvCore?: boolean
  isOhlcvProxy?: boolean
  qmvRole?: QmvSignalRoleSlug
}

export type ScreenerExchangeFilter =
  | 'ALL'
  | 'ALL_VN'
  | 'PIT_DT1_DT2'
  | 'PIT_DT1'
  | 'HOSE'
  | 'HNX'
  | 'UPCOM'
  | 'QMV30'
  | 'QMV60'
  | 'QMV_PORTFOLIO'
  | 'QMV_SCREENER'
  | 'QMV_IDEALS'
  | 'DT1'
  | 'DT2'
  | 'DT3'
  | 'WATCHLIST'

export interface YumekoPracticalBasketsDto {
  asOf?: string | null
  portfolioSymbols: string[]
  portfolioAsOf?: string | null
  screenerSymbols: string[]
  screenerAsOf?: string | null
  idealsSymbols: string[]
  idealsAsOf?: string | null
}

export interface StockScreenerInput {
  exchangeFilter: ScreenerExchangeFilter
  tickers?: string[]
  signalId?: string
  signalIds?: string[]
  qmvBasket?: string | null
  sectorGroupFilter?: string | null
  sectorFilter?: string | null
  moneyTierFilter?: string | null
  priceTierFilter?: string | null
  minAvgVol20?: number | null
  categoryFilter?: string
  regimeFilter?: string
  searchQuery?: string
  maxSymbols?: number
  minRsi?: number | null
  maxRsi?: number | null
  minRvol?: number | null
  minChangePct?: number | null
  maxChangePct?: number | null
  macdFilter?: 'all' | 'positive' | 'negative' | null
  minHealthScore?: number | null
  autoRefreshStale?: boolean | null
  // Wave 4 MTF + Fundamentals + Yumeko Blackbox filters
  weeklyRegimeFilter?: string | null
  enableMtf1h?: boolean | null
  maxPe?: number | null
  maxPb?: number | null
  minRoe?: number | null
  minMarketCapBn?: number | null
  onlyMoneyInToday?: boolean | null
  minQmvTmc?: number | null
  minQmvDspi?: number | null
  onlyQmvReversalTPlus?: boolean | null
  // Milestone M3 Top-Down Radar, Anti-Delisting Safety, Bo Cung & Causal Replay Lock
  hideBoCung?: boolean | null
  onlySafeAntiDelisting?: boolean | null
  asOfTimestampMs?: number | null
  respectReplayCursor?: boolean | null
  // Chặng 3B Single-Brain `CAND_K`: PIT BCTC (IAS-33) & U3 RS / Anti-Chase
  onlyU6QualityPass?: boolean | null
  onlyU3LeaderPass?: boolean | null
  minEpsYoy?: number | null
  maxDilutionPct?: number | null
  // Sumi v4 2-Step Screener Native BB v4.1 filters (additive backward-compatible)
  onlyTier1FlowPass?: boolean | null
  onlyV4FlipzoneDryup?: boolean | null
  onlyNativeBbSupplyDryup?: boolean | null
  onlyNativeBbStealthAccum?: boolean | null
  onlyNativeBbOutflowWarn?: boolean | null
  lockPhase4WeakRs20?: boolean | null
}

export type MarketTacticalPhaseKindSlug =
  | 'phase1_early_recovery'
  | 'phase2_selective_expansion'
  | 'phase3_broad_bull'
  | 'phase4_narrow_pillar_sideway'
  | 'phase5_distribution_downtrend'

export interface MarketTacticalPhaseSnapshotDto {
  phase: MarketTacticalPhaseKindSlug | string
  phaseCode: string
  phaseNumber: number
  phaseLabelVi: string
  gearboxMaxSlots: number
  recommendedMaxSlots: number
  slotNavPct: number
  vniAboveSma50: boolean
  pitBreadthAboveSma50Pct: number
  dt1InflowPct: number
  indexBreadthDivergence: boolean
  guardChangeRedAlert: boolean
  postDistributionBullTrap: boolean
  lockWeakRs20Default: boolean
  derivativesS11Stance: 'SHORT_T0' | 'LONG_T0' | 'SELECTIVE_T0' | string
  priorityPlaybooks: string[]
  tacticalGuidanceVi: string
  tacticalGuardrailsVi: string[]
}

export interface QmvMarketBreadthBbDto {
  evaluatedTimestamp: number | null
  participatingCount: number
  dt1Dt2BreadthCount?: number
  bbs20Pct: number
  bbs50Pct: number
  bbs200Pct: number
  bbs20Slope5d: number
  mbaInflowPct: number
  mbzFlowZ50: number
  saturationWarning: boolean
  postDistributionBullTrap: boolean
  dt3OverheatWarning: boolean
  guardChangeRedAlert: boolean
  sentiment: string
  sentimentCode: string
  sentimentLabelVi: string
  exposureCeiling: string
  exposureCode: string
  exposureLabelVi: string
  maxExposurePct: number
  vnindexUptrend?: boolean | null
  vnindexDowntrend?: boolean | null
  headlineVi: string
}

export interface NineBallCellDto {
  cellId: string
  sectorGroup: string
  moneyTier: string
  labelVi: string
  symbolCount: number
  activeInflowCount: number
  inflowPct: number
  avgStarRating: number
  improvingCount: number
  avgRet5dPct: number
  flowAccel5d: number
  heatScore: number
  quadrantState: string
  topTickers: string[]
}

export interface NineBallRotationDto {
  evaluatedTimestamp: number | null
  cells: NineBallCellDto[]
  pennyCell: NineBallCellDto
  dt1InflowPct: number
  dt2InflowPct: number
  dt3InflowPct: number
  dt3OverheatWarning: boolean
  guardChangeRedAlert: boolean
  leadingBallId: string | null
  alertBannerVi: string | null
}

export interface ScreenerRowDto {
  ticker: string
  exchange: string
  symbol: string
  description: string
  lastClose: number
  changePct: number
  lastVolume: number
  avgVol20?: number | null
  rvol20: number | null
  rsi14: number | null
  macdHist: number | null
  atrPct: number | null
  regime: string
  regimeShort: string
  healthScore: number | null
  bullishSignals: number
  bearishSignals: number
  matchedSignals: string[]
  selectedSignalValue: string | null
  lastTimestampMs: number
  qmvSectorGroup?: string
  qmvSector?: string
  qmvSectorLabel?: string
  moneyTier?: string
  inQmv30?: boolean
  inQmv60?: boolean
  priceTier?: string
  qmvFlowZ50T05?: number | null
  qmvFlowZ50T20?: number | null
  // Wave 4 MTF + Fundamentals + Yumeko QMV Real columns
  weeklyRegime?: string
  weeklyRegimeShort?: string
  hourlyTiming?: string | null
  mtfAligned?: boolean
  pe?: number | null
  pb?: number | null
  roe?: number | null
  marketCapBn?: number | null
  qmvRealTmc?: number | null
  qmvRealDspi?: number | null
  qmvRealMoneyInToday?: boolean
  qmvRealProvenance?: boolean
  // Milestone M3 columns
  starRating?: number
  starMomentum?: string
  isBoCung?: boolean
  boCungScore?: number
  rawUnadjustedClose?: number | null
  isPennyUnder10kRaw?: boolean
  safetyPassed?: boolean | null
  safetySummary?: string | null
  beneishMScore?: number | null
  beneishManipulatorRisk?: boolean
  paMedioTrend?: string
  paNukidaSignal?: string | null
  // Chặng 3B Single-Brain `CAND_K` columns
  pitQuarterLabel?: string | null
  pitEpsYoyPct?: number | null
  pitRoePct?: number | null
  pitDilutionPct?: number | null
  u6QualityPassed?: boolean
  u6VetoReasonVi?: string | null
  rs20Pct?: number | null
  rs60Pct?: number | null
  extSma50Pct?: number | null
  u3GatePassed?: boolean
  u3VetoReasonVi?: string | null
  isU4PromotedDt2?: boolean
  // Sumi v4 Native BB v4.1 & 2-Step Funnel columns (additive backward-compatible)
  nativeBbStatus?: 'TienKhoe' | 'TienDuyTri' | 'TienBaoHoa' | 'TienYeu' | string
  nativeBbEm03?: number | null
  nativeBbPriorityScore?: number | null
  nativeBbSupplyDryup?: boolean
  nativeBbStealthAccum?: boolean
  nativeBbFomoVeto?: boolean
  tier1FlowGatePass?: boolean
  v4BuySignalKind?: 'none' | 'watch_m1_support' | 'm2_breakout_lvn' | 'm3_flip_retest'
  v4CausalRr?: number | null
  minorityLeakagePct?: number | null
  valuationAnomalyFlag?: boolean
  dechowFScore?: number | null
  altmanZDoublePrime?: number | null
  forensicTier?: 'clean' | 'watch' | 'severe' | 'exempt_financial' | 'insufficient_data' | string | null
  inQmvPortfolio?: boolean
  inQmvScreener?: boolean
  inQmvIdeals?: boolean
  qmvRealContentDate?: string | null
  qmvRealStalenessSessions?: number | null
  qmvRealFresh5d?: boolean
}

export interface StockScreenerResponse {
  totalCatalogSignals: number
  scannedSymbols: number
  matchedSymbols: number
  elapsedMs: number
  expectedSessionDate?: string | null
  freshSymbolsCount?: number
  staleSymbolsCount?: number
  medianCachedDate?: string | null
  rows: ScreenerRowDto[]
  marketBreadthBb?: QmvMarketBreadthBbDto | null
  nineBallRotation?: NineBallRotationDto | null
  boCungHiddenCount?: number
  replayLocked?: boolean
  blindMasked?: boolean
  // Sumi v4 Market Slot Gearbox (6 -> 4 -> 2 -> 0 × 12.5% NAV)
  recommendedMaxSlots?: 6 | 4 | 2 | 0 | number
  slotNavPct?: number
  vnindexRv20Pct?: number | null
  pitBreadthAboveSma50Pct?: number | null
  slotGearReasonVi?: string | null
  tacticalPhase?: MarketTacticalPhaseSnapshotDto | null
  yumekoBaskets?: YumekoPracticalBasketsDto | null
}

export type VnBandsDisplayMode = 'auto' | 'on' | 'off'

export interface ChartPaneConfig {
  slotId: string
  ticker: string
  interval: IntervalKey
  chartStyle: ChartStyleKind
  priceScale: PriceScaleKind
  adjustment?: 'splits' | 'unadjusted'
  showVnBands: boolean
  vnBandsMode?: VnBandsDisplayMode
  showPositionPlanLines?: boolean
  maximizedPaneId?: string | null
  showCountdown: boolean
  indicators: SavedIndicatorSpec[]
}

// ─── AFC — Analog Forecast Cone Types (SPEC-SUMI-AFC-V1) ──────────────────

export interface AnalogConeStepDto {
  step: number
  projectedTimestampMs: number
  p10: number
  p25: number
  p50: number
  p75: number
  p90: number
  p10RetPct: number
  p25RetPct: number
  p50RetPct: number
  p75RetPct: number
  p90RetPct: number
  cumulativeFloor: number | null
  cumulativeCeiling: number | null
}

export interface AnalogMatchCaseDto {
  ticker: string
  symbol: string
  entryTimestampMs: number
  entryDate: string
  similarityPct: number
  distance: number
  weight: number
  realizedT5RetPct: number | null
  realizedT10RetPct: number | null
}

export interface AnalogConeForecastDto {
  steps: AnalogConeStepDto[]
  winRatePct: number
  probGainGt3Pct: number
  probTailDrop6Pct: number
  probGainGt3pct?: number
  probTailDrop6pct?: number
  skewRatio: number
  expectedReturnP50Pct: number
  expectedReturnMeanPct: number
  queryYz20Vol: number
  pitCandidateCount: number
  fastCandidateCount: number
  topAnalogs: AnalogMatchCaseDto[]
}

export interface AnalogConeResponseDto {
  ticker: string
  exchange: string
  symbol: string
  venue: string
  interval: string
  supportedInterval: boolean
  replayLocked: boolean
  asOfTimestampMs: number | null
  asOfDate: string | null
  anchorClose: number | null
  horizon: number
  topK: number
  weightProfile: 'MarketAware' | 'EndogenousOnly' | string
  queryLatencyUs: number
  statusMessage: string | null
  forecast: AnalogConeForecastDto | null
}

export interface AnalogConeQueryParams {
  ticker: string
  interval: IntervalKey | string
  horizon?: number
  topK?: number
  useMarketContext?: boolean
  asOfTimestampMs?: number | null
}

// ─── Yumeko v3.0 Read-Only Top-Down Bridge & KT01 Evidence Types (Wave 2) ──

export interface YumekoBridgeStatus {
  available: boolean
  sqlitePath: string
  qmvSharedPath: string | null
  latestAsOfDates: string[]
  qmvTechnicalSymbols: number
  qmvActiveMoneySymbols: number
  qmvForeignFlowSymbols: number
  valuationSymbols: number
  dnseHistorySymbols: number
  macroObservationsCount: number
  portfolioSnapshotsCount: number
  watchlistSymbolsCount: number
  note: string
}

export interface MacroObservationDto {
  indicatorCode: string
  periodDate: string
  releaseDate: string
  value: number | null
  valueText: string | null
  unit: string
  sourceName: string
}

export interface SectorBreadthSnapshotDto {
  icb2Code: string
  icb2Name: string
  changePct: number | null
  advancers: number | null
  decliners: number | null
  unchanged: number | null
  totalStocks: number | null
  advancingRatioPct: number | null
}

export interface Vm01MarketContextDto {
  effectiveAsOf: string | null
  marketSentiment: number | null
  marketBbm05: number | null
  marketBbm20: number | null
  marketBbmz05: number | null
  marketBbmz20: number | null
  marketForeignNetValue: number | null
  topSectors: SectorBreadthSnapshotDto[]
  macroHighlights: MacroObservationDto[]
}

export interface QmvStockBlackboxSnapshotDto {
  contentDate: string
  sourceProvenance: 'qmv_real' | 'local_proxy' | string
  isProviderProprietary: boolean
  closeVnd: number | null
  closeKvnd: number | null
  tmc: number | null
  tma20: number | null
  tma50: number | null
  dspi: number | null
  dspiMa5: number | null
  dspiMa20: number | null
  mpicpAll: number | null
  mpicpZ: number | null
  dm: number | null
  ds: number | null
  tradingScore: number | null
  priceTrend: string | null
  stopLossVnd: number | null
  targetPrice1Vnd: number | null
  targetPrice2Vnd: number | null
  moneyInToday: boolean
  moneyIn2Sessions: boolean
  moneyIn3Sessions: boolean
  reversalUpTPlus: boolean
  reversalUpSwing: boolean
  activeFlags: string[]
  qmvRating: string | null
  tradingSuitability: string | null
  divisionAllocationGroup: string | null
  divisionMoneyFlowLabel: string | null
  inQmv60: boolean
}

export interface ValuationQuarterDto {
  period: string
  contentDate: string | null
  priceEvalDate?: string | null
  sourceFamily: string
  pe: number | null
  pb: number | null
  ps: number | null
  evEbitda: number | null
  eps: number | null
  bvps: number | null
  roe: number | null
  roa: number | null
  debtToEquity: number | null
}

export interface Dm01HoldingDto {
  asOf: string
  effectiveAsOf: string
  sha256Verified: boolean
  quantity: number
  avgCostVnd: number
  currentPriceVnd: number
  currentValueVnd: number
  unrealizedPnlVnd: number
  unrealizedPnlPct: number
  weightPct: number
  daysHeld: number | null
  sector: string | null
  portfolioNavVnd?: number | null
  portfolioCashVnd?: number | null
}

export interface Dm01WatchlistEntryDto {
  symbol: string
  strategyTag: string
  note: string
  targetBuyVnd: number | null
  invalidationLevelVnd: number | null
  updatedAt: string
}

export interface EpisodicThesisDto {
  decisionId: string
  asOf: string
  functionName: string
  gateStep: string | null
  stance: string
  confidence: string
  thesisSummary: string
}

export interface WeeklyFocusSymbolPlanV1 {
  symbol: string
  sector?: string
  money_tier?: string
  role_tag: string
  second_touch_buy_low_vnd?: number | null
  second_touch_buy_high_vnd?: number | null
  stop_loss_vnd?: number | null
  tranche_fraction_label: string
  tranche_fraction: number
  raw_consensus_tp_vnd?: number | null
  haircut_tp_minus_one_third_vnd?: number | null
  rebalance_t0_buy_support_vnd?: number | null
  rebalance_t0_sell_resist_vnd?: number | null
  rebalance_t0_note_vi?: string
}

export interface WeeklySectorRotationPairV1 {
  trim_from_sector: string
  trim_from_symbol?: string | null
  rotate_to_sector: string
  rotate_to_dt1_symbol: string
  tranche_label: string
  rationale_vi: string
}

export interface WeeklyVn30f1mHedgePlanV1 {
  locked_t2_notional_vnd: number
  portfolio_beta: number
  vn30f1m_ref_points: number
  hedge_coverage_ratio_min: number
  hedge_coverage_ratio_max: number
  recommended_short_contracts_min: number
  recommended_short_contracts_max: number
  trigger_and_unwind_rule_vi: string
}

export interface WeeklyScenarioBranchV1 {
  scenario_code: 'bull' | 'sideway_box' | 'risk_off' | string
  badge_vi: string
  vnindex_trigger_vi: string
  vnindex_floor?: number | null
  vnindex_ceiling?: number | null
  tm_ts_mbz_trigger_vi: string
  max_equity_exposure_pct: number
  max_slots: number
  forbid_breakout_entries: boolean
  focus_symbols: WeeklyFocusSymbolPlanV1[]
  sector_rotations: WeeklySectorRotationPairV1[]
  vn30f1m_t2_hedge: WeeklyVn30f1mHedgePlanV1
  action_playbook_vi?: string
}

export interface WeeklyPlanAdherenceScoreV1 {
  prior_week_id: string
  prior_as_of: string
  score_pct: number
  grade_label_vi: string
  in_plan_actions: number
  fomo_or_drift_count: number
  summary_vi: string
}

export interface WeeklyScenarioPlanV1 {
  schema_version: string
  week_id: string
  as_of: string
  status: 'draft' | 'sealed' | string
  active_scenario_code: 'bull' | 'sideway_box' | 'risk_off' | string
  title_vi: string
  gate_summary_vi?: string
  scenarios: WeeklyScenarioBranchV1[]
  prior_week_adherence?: WeeklyPlanAdherenceScoreV1 | null
  source_device_id: string
  updated_at_utc: string
  sealed_at_utc?: string | null
  plan_sha256: string
}

export interface TopDownSymbolContextDto {
  symbol: string
  requestedAsOf: string | null
  effectiveAsOf: string | null
  bridgeAvailable: boolean
  flowProvenance: 'qmv_real' | 'local_proxy' | string
  vm01Market: Vm01MarketContextDto
  hp01Blackbox: QmvStockBlackboxSnapshotDto | null
  dn01Valuations: ValuationQuarterDto[]
  dm01RealHolding: Dm01HoldingDto | null
  dm01YumekoWatchlist: Dm01WatchlistEntryDto | null
  dn01SafetyAudit?: CorporateSafetyAuditDto | null
  activeWeeklyScenarioPlan?: WeeklyScenarioPlanV1 | null
  episodicTheses: EpisodicThesisDto[]
  dnsePitAvailable: boolean
  gaps: string[]
}

export interface PrewarmReportDto {
  requestedSeries: number
  alreadyWarmSeries: number
  fetchedSeries: number
  totalBarsCached: number
  skippedOffline: number
  failedSeries: number
  errors: string[]
  elapsedMs: number
}

export interface AntiDelistingGateDto {
  passed: boolean
  lossTwoConsecutiveYears: boolean
  retainedDeficitExceedsCapital: boolean
  negativeBookEquity: boolean
  tradingRestrictionOrAuditWarning: boolean
  roeNegativeFiveYears: boolean
  failedReasons: string[]
}

export type BeneishZone = 'safe' | 'grey_watch' | 'manipulation_risk' | 'insufficient_data'

export interface BeneishMScoreDto {
  mScore: number | null
  zone: BeneishZone
  dsri: number | null
  gmi: number | null
  aqi: number | null
  sgi: number | null
  depi: number | null
  sgai: number | null
  lvgi: number | null
  tata: number | null
  isPartialProxy: boolean
  redFlags: string[]
}

export interface CorporateSafetyAuditDto {
  symbol: string
  asOf: string | null
  dataAvailable: boolean
  periodsEvaluated: number
  antiDelisting: AntiDelistingGateDto
  beneish: BeneishMScoreDto
  dechowFScore?: number | null
  altmanZDoublePrime?: number | null
  minorityLeakagePct?: number | null
  forensicTier?: 'clean' | 'watch' | 'severe' | 'exempt_financial' | string
  allowInvesting: boolean
  allowSwingTrading: boolean
  allowPennySpeculation: boolean
}

export interface DivisionSymbolEntryDto {
  symbol: string
  tradingDate: string
  sectorGroupCode: string
  moneyTierCode: string
  marketCapTier: string | null
  closeVnd: number | null
  pctChange: number | null
  volume: number | null
  tmc: number | null
  dspi: number | null
  isTraDaUnder10k: boolean
  icbCode?: string | null
  icbName?: string | null
  qmvSectorCode?: string | null
  qmvIndustryFlowRank?: number | null
}

export interface CalibrationCandidateScoreDto {
  demandAsymmetry: number
  tmcDirectionAgreementPct: number
  dspiPearsonCorr: number
  bbStatusMatchPct: number
  compositeScore: number
}

export interface BlackboxCalibrationReportDto {
  symbol: string
  asOf: string | null
  overlappingDays: number
  tmcDirectionAgreementPct: number
  dspiPearsonCorr: number
  bbStatusMatchPct: number
  recommendedDemandAsymmetry: number
  gridScores: CalibrationCandidateScoreDto[]
  note: string
}

export interface QmvStockBbPointDto {
  date: string
  timestampMs: number
  closeVnd: number | null
  tmc: number | null
  tma20: number | null
  tma50: number | null
  dspi: number | null
  dspiMa5: number | null
  dspiMa20: number | null
  mpicpAll: number | null
  mpicpZ: number | null
  dm: number | null
  ds: number | null
  stopLossVnd: number | null
  tp1Vnd: number | null
  tp2Vnd: number | null
}

export interface QmvActiveMoneyPointDto {
  date: string
  timestampMs: number
  priceVnd: number | null
  shark: number | null
  wolf: number | null
  sheep: number | null
  trendShark: number | null
  trendWolf: number | null
  trendSheep: number | null
  volume: number | null
}

export interface QmvForeignFlowPointDto {
  date: string
  timestampMs: number
  priceVnd: number | null
  buyValue: number | null
  sellValue: number | null
  netValue: number | null
  buyVolume: number | null
  sellVolume: number | null
  netVolume: number | null
}

export interface NativeBbV41ChartPointDto {
  date: string
  timestampMs: number
  hasUnadjustedBar: boolean
  tmc: number
  tsc: number
  tma20: number
  tma50: number
  bbStatus: 'TienKhoe' | 'TienDuyTri' | 'TienBaoHoa' | 'TienYeu' | string
  em03: number
  em05: number
  z50Em03: number
  z50Em05: number
  z50Em20: number
  dspiV4: number
  mpicpV4: number
  rs20VsVnindexPct: number
  supplyDryupBull: boolean
  stealthAccumulation: boolean
  tPlusAbsorption: boolean
  retailFomoVeto: boolean
  signedStars: number
  tieBreakerPriorityScore: number
}

export interface MarketSlotGearboxSnapshotDto {
  maxSlots: number
  slotNavPct: number
  maxEquityExposurePct: number
  vniAboveSma20: boolean
  vniAboveSma50: boolean
  vnindexRv20Pct: number | null
  pitBreadthAboveSma50Pct: number | null
  breadthIsEstimated: boolean
}

export type SumiV4BuySignalKindDto =
  | 'none'
  | 'watch_m1_support'
  | 'trigger_m2_breakout_lvn'
  | 'trigger_m3_flip_retest'

export type SumiV4ExitSignalKindDto =
  | 'none'
  | 'christmas_tree_climax'
  | 'extended_stalling_high_vol'
  | 'consensus_bear_div_outflow'
  | 'vnindex_bear_defense'
  | 'broken_sma50_or_node67'

export type SumiV4VetoReasonDto =
  | 'bo_cung_manipulated'
  | 'vnindex_below_sma50'
  | 'below_sma50_or_bear_cycle'
  | 'weak_flow_or_outflow'
  | 'retail_fomo_mpicp82'
  | 'third_touch_weakened'
  | 'three_day_exhaustion_near_hvn'
  | 'causal_rr_below12'

export interface SumiV4SignatureBarPointDto {
  timestamp: number
  pricePlane: 'splits_vnd' | 'unadjusted_vnd' | 'blind_100'
  bbProvenance: 'qmv_real' | 'sumi_native_bb_v41' | 'blind_normalized'
  bbStatus: 'TienKhoe' | 'TienDuyTri' | 'TienBaoHoa' | 'TienYeu'
  tmc: number
  tma20: number
  tma50: number
  em03: number
  em05: number
  dspiV4: number
  mpicpV4: number
  rs20VsVnindexPct: number
  priorityScore: number
  supplyDryupBull: boolean
  stealthAccumulation: boolean
  retailFomoVeto: boolean
  tier1FlowPass: boolean
  tier1OverallPass: boolean
  sma50: number | null
  cycleNode: number
  flipZonePrice: number | null
  flipZoneTouches: number
  box20SupportLow: number | null
  box55ResistanceHigh: number | null
  waveTwoThirdsStop: number | null
  vp60Valid: boolean
  vp60Val: number | null
  vp60Poc: number | null
  vp60Vah: number | null
  vp60InLvnOrOpenAir: boolean
  vp60NextHvnAbove: number | null
  vp60PriorTouches20d: number
  buySignal: SumiV4BuySignalKindDto
  qmvWebappSignalEquiv: number | null
  exitSignal: SumiV4ExitSignalKindDto
  vetoReason: SumiV4VetoReasonDto | null
  recommendedEntry: number
  recommendedStopLoss: number | null
  recommendedTargetHvn: number | null
  causalRrToHvn: number | null
}

export interface QmvRealChartSeriesDto {
  symbol: string
  asOf: string | null
  sourceProvenance: 'qmv_real' | 'sumi_native_bb_v41' | 'local_proxy' | string
  isProviderProprietary: boolean
  stockBb: QmvStockBbPointDto[]
  activeMoney: QmvActiveMoneyPointDto[]
  foreignFlow: QmvForeignFlowPointDto[]
  nativeBbV41?: NativeBbV41ChartPointDto[]
  marketSlotGearbox?: MarketSlotGearboxSnapshotDto | null
  sumiV4Signature?: SumiV4SignatureBarPointDto[]
}

export type Kt01GateVerdict = 'PASS' | 'WATCH' | 'WAIT_PULLBACK' | 'REJECT'

export interface KT01GateVerdictV1 {
  schemaVersion: string
  verdictId: string
  symbol: string
  ticker: string
  asOf: string
  generatedAtUtc: string
  advisoryOnly: boolean
  flowProvenance: string
  verdict: Kt01GateVerdict
  verdictLabelVi: string
  confidenceScore: number
  mtfAlignment: {
    weeklyTrend: string
    dailyRegime: string
    dailyHealthScore: number | null
    hourlyTiming: string | null
    ma20Vnd: number | null
    ma50Vnd: number | null
    ma200Vnd: number | null
    rsi14: number | null
    rvol20: number | null
    activeSignals: string[]
  }
  executionLevels: {
    lastCloseVnd: number
    lastCloseKvnd: number
    entryZoneLowVnd: number
    entryZoneHighVnd: number
    stopLossVnd: number
    stopLossKvnd: number
    takeProfit1Vnd: number
    takeProfit1Kvnd: number
    takeProfit2Vnd: number
    takeProfit2Kvnd: number
    riskPct: number
    rewardTp1Pct: number
    rrRatioTp1: number
    levelsSource: string
  }
  afcSummary: {
    horizonBars: number
    winRatePct: number
    expectedP50Pct: number
    p10Pct: number
    p90Pct: number
    probTailDrop6Pct: number
  } | null
  dm01IsRealHolding: boolean
  dm01IsYumekoWatchlist: boolean
  invalidationTriggers: string[]
  caveats: string[]
  verdictSha256: string
}

export interface ExportedVerdictReceipt {
  verdict: KT01GateVerdictV1
  jsonPath: string
  markdownPath: string
  yumekoDropzonePath: string | null
  markdownSummary: string
}

export interface ExportedVerdictListItem {
  verdictId: string
  symbol: string
  asOf: string
  verdict: Kt01GateVerdict
  confidenceScore: number
  flowProvenance: string
  jsonPath: string
  markdownPath: string
  generatedAtUtc: string
}

export interface ResearchExportVerificationDto {
  exportDir: string
  manifestFound: boolean
  verifiedFiles: number
  failedFiles: string[]
  asOf: string | null
  valid: boolean
}

export interface DeepLinkPayload {
  rawUrl: string
  action: string
  ticker: string
  symbol: string
  asOf: string | null
  interval: IntervalKey | null
  tab: string | null
}

// ─── Wave 3 Quantitative Analytics, Alerts 2.0, Trade Planner, DOM, Debrief ──

export interface AlertTriggerLogRecord {
  id: string
  alertId: string
  ticker: string
  alertKind: string
  condition: string
  triggerPrice: number
  barTimestampMs: number
  triggeredAtMs: number
  message: string
  deliveredChannels: string
}

export interface AlertDeliveryConfig {
  osNotificationEnabled: boolean
  telegramBotToken: string
  telegramChatId: string
  webhookUrl: string
  watchlistBackgroundScanEnabled: boolean
}

export type RrgQuadrant = 'Leading' | 'Weakening' | 'Lagging' | 'Improving'

export interface SymbolBreadthRotation {
  instrument_id: string
  symbol: string
  preset_label: string
  last_close: number
  return_1bar_pct: number
  traded_value: number
  buy_flow_ratio_pct: number
  above_sma20: boolean | null
  above_ema50: boolean | null
  rs_ratio: number
  rs_momentum: number
  quadrant: RrgQuadrant
  trail: Array<[number, number]>
}

export interface MarketBreadthSnapshot {
  benchmark_symbol: string
  evaluated_timestamp: number | null
  participating_count: number
  advancers: number
  decliners: number
  unchanged: number
  adv_dec_ratio: number
  pct_above_sma20: number
  pct_above_ema50: number
  total_traded_value: number
  aggregate_buy_value: number
  aggregate_sell_value: number
  money_flow_buy_pct: number
  vn30_participating_count: number
  vn30_money_flow_buy_pct: number
  quadrant_counts: [number, number, number, number]
  rotations: SymbolBreadthRotation[]
}

export interface SectorHeatmapTileDto {
  ticker: string
  symbol: string
  sectorCode: string
  sectorLabel: string
  lastClose: number
  changePct: number
  tradedValue: number
  buyFlowRatioPct: number
  rsRatio: number
  rsMomentum: number
  quadrant: RrgQuadrant
  inQmv30: boolean
  inQmv60: boolean
}

export interface SectorHeatmapGroupDto {
  sectorCode: string
  sectorLabel: string
  sectorGroupLabel: string
  stockCount: number
  advancers: number
  decliners: number
  unchanged: number
  avgChangePct: number
  weightedChangePct: number
  totalTradedValue: number
  avgBuyFlowPct: number
  stocks: SectorHeatmapTileDto[]
}

export interface MarketBreadthRrgResponse {
  scope: string
  asOfDate: string | null
  replayLocked: boolean
  snapshot: MarketBreadthSnapshot
  sectors: SectorHeatmapGroupDto[]
  marketBreadthBb?: QmvMarketBreadthBbDto | null
  nineBallRotation?: NineBallRotationDto | null
  elapsedMs: number
}

export interface TradePlanRequestDto {
  ticker: string
  side: 'LONG' | 'SHORT'
  accountEquity: number
  availableCash: number
  riskPct: number
  maxPositionPct?: number | null
  entryPrice: number
  stopLoss: number
  targetPrice: number
  referencePrice?: number | null
  commissionBps?: number | null
  taxSellBps?: number | null
  slippageBps?: number | null
  entryTimestampMs?: number | null
}

export interface TrancheOrderTicketDto {
  trancheIndex: number
  labelVi: string
  orderType: string
  quantity: number
  triggerPrice: number
  stopLoss: number
  takeProfit: number
  roleNoteVi: string
}

export interface TradePlanResponseDto {
  ticker: string
  venue: string
  side: 'LONG' | 'SHORT' | string
  snappedEntry: number
  snappedStop: number
  snappedTarget: number
  breakevenPrice: number
  maxRiskAmount: number
  plannedQuantity: number
  positionNotional: number
  marginRequired: number
  plannedRiskAmount: number
  plannedRiskPctActual: number
  estimatedNetProfit: number
  estimatedRoundTripFriction: number
  grossRMultiple: number
  netRMultiple: number
  requiredWinRatePct: number
  settlementTimestampMs: number | null
  t3ReviewTimestampMs?: number | null
  rrGatePassed?: boolean
  breakeven1rTriggerPrice?: number
  runaway15rCancelPrice?: number
  trancheTickets?: TrancheOrderTicketDto[]
  affordable: boolean
  warnings: string[]
}

export interface DomLadderRow {
  price: number
  tick_size: number
  band_state: 'AboveCeiling' | 'Ceiling' | 'Reference' | 'Floor' | 'BelowFloor' | 'Normal' | string
  is_at_mark: boolean
  is_at_position_entry: boolean
  synth_bid_depth: number
  synth_ask_depth: number
  traded_buy_volume: number
  traded_sell_volume: number
  net_delta: number
  working_buy_qty: number
  working_sell_qty: number
  working_order_ids: number[]
}

export interface DomLadderSnapshot {
  data_fidelity: string
  venue: string
  resolved_unit: string
  price_decimals: number
  mark_price: number
  center_price: number
  daily_band: {
    reference_price: number
    ceiling_price: number
    floor_price: number
    band_pct: number
  } | null
  rows: DomLadderRow[]
  max_row_depth: number
  max_row_volume: number
  cumulative_buy_volume: number
  cumulative_sell_volume: number
  bid_ask_imbalance_pct: number
  poc_price: number | null
  causal_bar_count: number
  last_causal_timestamp: number | null
}

export interface JournalSetupBreakdown {
  setup: string
  trade_count: number
  win_rate_pct: number
  net_pnl: number
  avg_r: number | null
}

export interface JournalAnalytics {
  visible_entry_count: number
  planned_count: number
  closed_count: number
  win_count: number
  loss_count: number
  win_rate_pct: number
  total_net_pnl: number
  profit_factor: number | null
  expectancy_r: number | null
  sqn: number | null
  discipline_score_pct: number
  mistake_trade_count: number
  cost_of_mistakes: number
  avg_entry_drift_pct: number | null
  current_streak: number
  setup_attribution: JournalSetupBreakdown[]
}

export interface JournalEquityPointDto {
  tradeIndex: number
  timestampMs: number
  cumulativePnl: number
  tradePnl: number
}

export interface NukidaFactorAuditRecordDto {
  tradeId: number
  ticker: string
  entryTrigger: 'early' | 'market_close' | 'limit_retest' | string
  internalFactorsMask: number
  externalFactorsMask: number
  mfeMaxRBeforeSl: number
  realizedR: number
  netPnl: number
  isRuleViolationQuarantined: boolean
  violationReason: string
  updatedAtMs: number
}

export interface NukidaQuarantineStatsReportDto {
  validTradeCount: number
  validWinCount: number
  validLossCount: number
  validWinRatePct: number
  validNetPnl: number
  validProfitFactor: number | null
  validExpectancyR: number | null
  optimalFixedR: number
  expectedRAtOptimal: number
  medianValidMfeR: number
  highConfluenceWinRatePct: number | null
  mfeDistributionRows: MfeTargetRowDto[]
  quarantinedTradeCount: number
  quarantinedWinCount: number
  quarantinedLossCount: number
  quarantinedWinRatePct: number
  quarantinedNetPnl: number
  quarantinedExpectancyR: number | null
  disciplineLeakCostAbs: number
}

export interface DojoScenarioThemeMetaDto {
  code: string
  labelVi: string
  playbookFocus: string
  descriptionVi: string
}

export interface DojoStaticSampleTagDto {
  id: string
  aliasOrTicker: string
  cursorBarIndex: number
  patternTag: string
  entryMode: string
  estimatedRr: number
  note: string
  createdAtMs: number
}

export interface DojoDisciplineScorecardDto {
  totalScore100: number
  grade: string
  slAndRrGateScore20: number
  structureKeylevelScore20: number
  vpaFlowTimingScore20: number
  lotAndT2SizingScore20: number
  exitExecutionScore20: number
  evaluatedTrades: number
  strengthsVi: string[]
  violationsVi: string[]
}

export interface JournalAnalyticsResponseDto {
  ticker: string
  analytics: JournalAnalytics
  equityPoints: JournalEquityPointDto[]
  nukidaStats?: NukidaQuarantineStatsReportDto
  nukidaAudits?: NukidaFactorAuditRecordDto[]
}

export interface CoachingCallout {
  severity: 'Positive' | 'Neutral' | 'Caution' | 'Critical' | string
  title: string
  detail: string
}

export interface MistakeCostBreakdown {
  mistake: string
  trade_count: number
  decision_note_count: number
  net_pnl_impact: number
  adverse_cost_abs: number
}

export interface SetupEdgeBreakdown {
  setup: string
  trade_count: number
  win_count: number
  win_rate_pct: number
  net_pnl: number
  avg_r: number | null
}

export interface SessionDebriefReport {
  symbol: string
  timeframe: string
  closed_trades: number
  win_count: number
  loss_count: number
  breakeven_count: number
  win_rate_pct: number
  total_net_pnl: number
  total_return_pct: number
  avg_return_pct: number
  profit_factor: number | null
  expectancy_pnl: number | null
  net_r_multiple: number
  avg_r_multiple: number | null
  max_drawdown_pct: number
  total_opened_positions: number
  sl_adherent_positions: number
  sl_adherence_pct: number | null
  mistake_breakdown: MistakeCostBreakdown[]
  setup_breakdown: SetupEdgeBreakdown[]
  callouts: CoachingCallout[]
}

export interface ExportBacktestHtmlResponse {
  filePath: string
  html: string
}

export interface SweepVariantRow {
  rank: number
  label: string
  config: Record<string, unknown>
  tearsheet: BacktestTearsheet
  in_sample_return_pct: number | null
  out_of_sample_return_pct: number | null
  robustness: string | null
}

export interface PlateauStabilitySummary {
  total_variants: number
  profitable_variants: number
  profitable_variants_pct: number
  median_return_pct: number
  best_return_pct: number
  plateau_passed: boolean
}

export interface ParameterSweepResponseDto {
  ticker: string
  interval: string
  presetLabel: string
  rankingLabel: string
  variants: SweepVariantRow[]
  plateau?: PlateauStabilitySummary
}

export interface PresetBattleItemDto {
  rank: number
  presetSlug: StrategyPresetSlug | string
  presetLabel: string
  paramSummary: string
  tearsheet: BacktestTearsheet
  robustness: string | null
}

export interface PresetsBattleResponseDto {
  ticker: string
  interval: string
  rankingLabel: string
  rows: PresetBattleItemDto[]
}

// ─── Wave 4: Fundamentals (DN01/TV), Multi-Symbol Compare & Saved Screens ───

export interface SymbolFundamentalsResponse {
  ticker: string
  symbol: string
  exchange: string
  source: 'yumeko_dn01' | 'tradingview_cache' | 'none' | string
  sector: string | null
  industry: string | null
  marketCapBasic: number | null
  pe: number | null
  pb: number | null
  ps: number | null
  evEbitda: number | null
  roe: number | null
  roa: number | null
  eps: number | null
  bvps: number | null
  debtToEquity: number | null
  totalRevenue: number | null
  totalSharesOutstanding: number | null
  earningsReleaseDate: number | null
  businessDescription: string | null
  quarterlyValuations: ValuationQuarterDto[]
}

export interface ComparePointDto {
  timestamp: number
  pct: number
}

export interface CompareSeriesItemDto {
  ticker: string
  symbol: string
  points: ComparePointDto[]
}

export interface CompareSeriesResponse {
  baseTicker: string
  series: CompareSeriesItemDto[]
}

export interface SavedScreenRecord {
  id: string
  name: string
  filterJson: Record<string, unknown>
  updatedAtMs: number
}

// ─── Milestone M2: Unified QMV × Medio × Nukida Co-Pilot & Fox DNA Types ────

export interface FoxDnaProfileDto {
  behavioralClass: string
  behavioralLabelVi: string
  isBoCungManipulated: boolean
  isTraDaUnder10k: boolean
  volumeCv30: number
  upsideBeta: number
  downsideBeta: number
  breakoutSampleCount: number
  trueBreakoutT3RatePct: number
  bullTrapT3RatePct: number
  springWinRatePct: number
  atoPaintRatePct: number
  optimalFixedR: number
  expectedRAtOptimal: number
  bestRespectingMa: number
  bestOscillator: string
  recommendedPlaybooks: string[]
  sectorCode?: string | null
  moneyTierCode?: string | null
}

export interface QmvPaUnifiedDiagnosisDto {
  barCount: number
  lastClose: number
  qmvVpa: {
    barIndex: number
    timestamp: number
    volSma5: number | null
    rvolSma5: number | null
    atSpecialZone: boolean
    vpaState: string
    spring: boolean
    upthrust: boolean
    upthrustNegated3bar: boolean
    killRed: boolean
    killGreen: boolean
  }
  qmvZones: {
    supportZoneMid: number | null
    resistanceZoneMid: number | null
    supportTouches: number
    resistanceTouches: number
    thirdTouchAlert: boolean
    monthEqQuarterHigh: boolean
    boxSlope: string
    breakoutBody23: boolean
    parabolic23Stop: number | null
    causalRrRatio: number | null
  }
  qmvCycle: {
    node: string
    nodeNumber: number
    sentiment: string
    foxRabbit: string
    postBreakdownMemory: boolean
    weeklyEma200Proxy: number | null
    distToWeeklyEma200Pct: number | null
  }
  qmvRegimeDiv: {
    mode: string
    suppressPrematureRsiSell: boolean
    disableMaCrossNoise: boolean
    rsi14: number | null
    cci14: number | null
    bb152SecondDipBuy: boolean
    ichimokuV7BearTrapBuy: boolean
    ichimokuThinKumoWarning: boolean
    oscTrendlineBreakUp: boolean
    regularBullDiv: boolean
    regularBearDiv: boolean
    macdThreeBottomBullDiv: boolean
  }
  qmvBlackbox: {
    tmc: number
    tma20: number
    tma50: number
    bbStatus: string
    spSpread: number
    dspi: number
    mpicp: number
    z50SafeT05: number
    z50SafeT20: number
    uonLenTPlus: boolean
    stars: number
    starMomentum: 'tot_hon' | 'on_dinh' | 'kem_hon' | string
    bullSignal: string | null
    bearSignal: string | null
  }
  paMedio: {
    trend: 'uptrend' | 'downtrend' | 'undefined' | string
    impKeylevel: number | null
    swingHigh: number | null
    swingLow: number | null
    flipZoneLevel: number | null
    fibo50Level: number | null
    fibo618Level: number | null
    pullbackKind: string
    pullbackImpKeylevel: number | null
    pullbackEndedTrigger: boolean
    insidePauseMerged: boolean
    falseBreakTrap: boolean
    filledGapNoise: boolean
    diamondConfluence: boolean
    borrowedTightSl: number | null
    inNoMansLand: boolean
    impulseLegCount: number
    lateTrendParadoxWarning: boolean
  }
  paNukida: {
    bullZoneSupport: number | null
    bearZoneResistance: number | null
    actionableBuyZone: boolean
    actionableSellZone: boolean
    active123bo: {
      direction: 'long' | 'short' | string
      p1Idx: number
      p1Price: number
      p1PrimeIdx: number
      p1PrimePrice: number
      p2Idx: number
      p2Price: number
      p3Idx: number
      p3Price: number
      touchLine: number
      stopLoss: number
      oneR: number
    } | null
    nested123bo: boolean
    wickSweepPenalty: boolean
    isFingerPattern: boolean
    counterTrendFingerAllowed: boolean
    internalFactorBits: number
    externalFactorBits: number
    vpaSma5Confirmed: boolean
    roomToOppR: number
    winProbEst: number
    recommendedEntryMode: string
    limitOrderState: string
    pendingRetestTouchLine?: number | null
    pendingRetestStopLoss?: number | null
  }
  foxDna: FoxDnaProfileDto
  actionStance: string
  actionLabelVi: string
  foxAdvocateWarnings: string[]
  pitBctcGate?: {
    hasPitBctc: boolean
    fiscalYear: number | null
    fiscalQuarter: number | null
    quarterLabel: string | null
    epsTtm: number | null
    epsYoyPct: number | null
    roePct: number | null
    netProfitYoyPct: number | null
    dilutionPct: number | null
    roeYoyDeltaPct: number | null
    u6Passed: boolean
    u6VetoReasonVi: string | null
    rationaleTagVi: string | null
  } | null
  u3TechnicalGate?: {
    rs20VsVnindexPct: number | null
    rs60VsVnindexPct: number | null
    extSma50Pct: number | null
    ddFrom120dHighPct: number | null
    isHighTightFlagLeader: boolean
    dt2Narrow23Restricted: boolean
    u3Passed: boolean
    u3VetoReasonVi: string | null
  } | null
  sumiV4TwoStep?: SumiV4TwoStepSummaryDto | null
  sumiV4Signature?: SumiV4SignatureBarPointDto | null
}

export interface SumiV4TwoStepSummaryDto {
  nativeBbStatus: 'TienKhoe' | 'TienDuyTri' | 'TienBaoHoa' | 'TienYeu' | string
  nativeBbStatusLabelVi: string
  hasUnadjustedBar: boolean
  tmc: number
  tsc: number
  tma20: number
  tma50: number
  em03: number
  em05: number
  dspiV4: number
  mpicpV4: number
  rs20VsVnindexPct: number
  tieBreakerPriorityScore: number
  retailFomoVeto: boolean
  supplyDryupBull: boolean
  tPlusAbsorption: boolean
  stealthAccumulation: boolean
  sma50: number | null
  aboveSma50: boolean
  cycleNode0To3: boolean
  tier1FlowGatePass: boolean
  tier1OverallPass: boolean
  flipZoneLevel: number | null
  flipZoneTouches: number
  thirdTouchWeakened: boolean
  vp60Valid: boolean
  vp60Poc: number | null
  vp60Vah: number | null
  vp60Val: number | null
  vp60InLvnOrOpenAir: boolean
  vp60NextHvnAbove: number | null
  vp60PriorTouches20d: number
  vp60CausalRr: number | null
  vpaTietCung2a2: boolean
  vpaBreakout23: boolean
  vpaClimaxWarning: boolean
  legARetestReady: boolean
  legBBreakoutReady: boolean
  veto3dayOrRr: boolean
}

export interface QmvPaCopilotResponseDto {
  ticker: string
  interval: string
  blindMasked: boolean
  replayLocked: boolean
  staleSessionsBehindVnindex?: number
  blackboxProvenance?: 'qmv_real' | 'sumi_native_bb_v41' | 'local_proxy_calibrated' | 'local_proxy_haircut50' | 'local_proxy' | 'blind_normalized' | string
  blackboxWarningVi?: string | null
  tacticalPhase?: MarketTacticalPhaseSnapshotDto | null
  corporateSafety?: CorporateSafetyAuditDto | null
  minorityLeakagePct?: number | null
  diagnosis: QmvPaUnifiedDiagnosisDto | null
}

// ─── Sumi Agent v3.2 (Milestones M6 & M7: ACP Co-Pilot, Dojo Sparring, Arena & WFO Skill Lab) ─

export interface AcpSelectOptionItemDto {
  value: string
  name: string
}

export interface AcpSessionCatalogDto {
  currentModel: string | null
  models: AcpSelectOptionItemDto[]
  thoughtConfigId: string
  currentThoughtLevel: string | null
  thoughtLevels: AcpSelectOptionItemDto[]
  accountTier: string | null
}

export interface SumiAgentStatusDto {
  agyProbe: {
    status: 'available' | 'binary_not_found' | 'execution_failed' | string
    binary_path?: string
    version?: string
    remediation?: string
  }
  catalog: AcpSessionCatalogDto
  offlineMode: boolean
  canonicalSkillCount: number
  learnedSkillCount: number
  pendingProposalCount: number
  blindDojoLocked: boolean
  resolvedSumiMcpBin?: string
}

export interface AgentActionChipDto {
  chipId: string
  kind: 'draw_setup_on_chart' | 'open_trade_planner' | 'run_playbook_backtest' | 'open_arena_duel' | string
  labelVi: string
  ticker: string
  interval: string
  playbookId: string
  side: string
  medioKeylevel: number | null
  nukidaTouchLine: number | null
  entryPrice: number
  stopLoss: number
  targetTp1: number
  targetTp2: number | null
}

export interface AgentChatTurnInputDto {
  prompt: string
  ticker: string
  interval: string
  asOfDate?: string | null
  model?: string | null
  thoughtLevel?: string | null
  preferLiveAcp?: boolean
  sessionKey?: string | null
}

export interface AgentChatTurnResponseDto {
  replyMarkdown: string
  runtimeMode: 'agy_acp' | 'agy_acp_blind' | 'deterministic_offline' | string
  modelUsed: string
  toolCalls: string[]
  steeringFiles: string[]
  actionChips: AgentActionChipDto[]
  blindMasked: boolean
  acpErrorNote?: string | null
  companionChips?: CompanionActionChipDto[]
  sessionKey?: string
  intentCode?: string | null
  symbolContext?: string | null
  userMessageId?: string | null
  assistantMessageId?: string | null
}

export interface DojoSparringEpisodeDto {
  episodeIndex: number
  aliasCode: string
  realTicker: string
  theme: string
  cutDate: string
  playbookUsed: string
  tradeCount: number
  netRMultiple: number
  disciplineScore100: number
  grade: string
  generatedLessonId: string | null
  summaryVi: string
}

export interface AutonomousDojoSparringReportDto {
  scenariosRequested: number
  scenariosCompleted: number
  avgDisciplineScore: number
  winEpisodes: number
  totalNetR: number
  lessonsRecorded: number
  episodes: DojoSparringEpisodeDto[]
}

export interface ArenaTradeMarkerDto {
  actor: 'human' | 'sumi_agent' | string
  side: string
  entryTimestamp: number
  entryPrice: number
  exitTimestamp: number
  exitPrice: number
  netPnl: number
  rMultiple: number
  quarantined: boolean
}

export interface ArenaSideMetricsDto {
  label: string
  totalReturnPct: number
  maxDrawdownPct: number
  winRatePct: number
  profitFactor: number | null
  tradeCount: number
  quarantinedRuleViolations: number
  disciplineLeakVnd: number
}

export interface HumanVsAgentArenaReportDto {
  symbol: string
  interval: string
  comparisonMode: string
  human: ArenaSideMetricsDto
  sumiAgent: ArenaSideMetricsDto
  winner: 'human' | 'sumi_agent' | 'draw' | string
  verdictVi: string
  humanMarkers: ArenaTradeMarkerDto[]
  agentMarkers: ArenaTradeMarkerDto[]
  userTradesCountForSymbol?: number
  tradeMarkers?: ArenaTradeMarkerDto[]
  portfolioReferenceHuman?: ArenaSideMetricsDto | null
  coachingInsight?: string
}

export interface SkillCompactEntryDto {
  name: string
  tier: 'canonical' | 'learned' | string
  description: string
  sha256: string
}

export interface SkillViewDto {
  name: string
  tier: string
  description: string
  markdown: string
  sha256: string
}

export interface SkillEvolutionProposalDto {
  proposalId: string
  skillName: string
  wfoRunId: string
  patchMarkdown: string
  patchSha256: string
  prevSha256: string | null
  status: 'pending_human' | 'approved' | 'rejected' | 'rolled_back' | string
  createdAtMs: number
  reviewedAtMs: number | null
}

export interface SkillLedgerEventDto {
  eventId: string
  action: 'approve' | 'rollback' | string
  proposalId: string | null
  skillName: string
  prevSha256: string | null
  newSha256: string | null
  timestampMs: number
}

export interface AgentLessonRecordDto {
  lessonId: string
  decisionId: string | null
  symbol: string | null
  patternTag: string
  createdDate: string
  resolvedDate: string
  lessonMarkdown: string
  status: string
}

export interface SumiSkillCuratorTelemetryDto {
  skillName: string
  isCanonical: boolean
  useCount: number
  lastUsedAsOf: string | null
  postApprovalEvalCount: number
  postApprovalWinCount: number
  pinned: boolean
  curatorState: 'active' | 'stale' | 'archived' | string
  staleReason: string | null
  firstSeenAsOf: string
  stateChangedAsOf: string
  updatedAtMs: number
}

export interface AgentSkillLabSnapshotDto {
  skills: SkillCompactEntryDto[]
  archivedSkills?: SkillCompactEntryDto[]
  curatorTelemetry?: SumiSkillCuratorTelemetryDto[]
  proposals: SkillEvolutionProposalDto[]
  ledgerEvents: SkillLedgerEventDto[]
  recentLessons: AgentLessonRecordDto[]
}

// ─── v3.2.1: Immutable SHA-256 Forward Shadow Scorecard (Sổ Tiền Kiểm Hàng Ngày) ───

export interface ForwardShadowEntryDto {
  entryId: string
  sealMode: 'live_eod' | 'replay_60d_audit' | string
  sealDate: string
  sealedAtMs: number
  ticker: string
  moneyTier: string
  sourceActor: string
  strategyId: string
  verdictKind: 'ACTIONABLE_LONG' | 'WAIT_LIMIT' | 'HARD_VETO' | string
  orderType: 'LIMIT_TOUCH_LINE' | 'ATC_CLOSE' | 'NONE' | string
  nineBallCeiling: string
  guardChangeAlert: boolean
  vnindexMatchedDate: boolean
  blackboxProvenance: string
  blackboxStars: number
  signalClosePrice: number
  plannedEntryPrice: number | null
  stopLossPrice: number | null
  targetTp1Price: number | null
  dojoDisciplineScore: number
  payloadSha256: string
  sha256Valid: boolean
  fillStatus: string
  filledDate: string | null
  filledPrice: number | null
  retT3NetPct: number | null
  retT10NetPct: number | null
  retT20NetPct: number | null
  realizedRT20: number | null
  mfe20dPct: number | null
  mae20dPct: number | null
  vetoSavedLoss: boolean
  statusStage: string
  lastGradedBarDate: string | null
}

export interface PromotionGateCheckDto {
  gateId: string
  titleVi: string
  passed: boolean
  metricLabel: string
  targetLabel: string
}

export interface StrategyHealthRowDto {
  strategyId: string
  strategyLabelVi: string
  filledTradesCount: number
  distinctSealedSessions: number
  liveReturnPct: number
  liveDdPct: number
  referenceOosMaxDdPct: number
  watchLineDdPct: number
  killLineDdPct: number
  distanceToKillLinePct: number
  tradesPer20Sessions: number
  expectedOosTradesPer20Sessions: number
  frequencyRatio: number | null
  frequencyDriftFlagged: boolean
  healthStatus: 'KEEP' | 'WATCH' | 'FREQ_DRIFT' | 'KILL_LINE_ALERT' | string
  advisoryNoteVi: string
  advisoryOnly: boolean
}

export interface ForwardScorecardDashboardDto {
  sealMode: 'live_eod' | 'replay_60d_audit' | string
  totalSealedEntries: number
  distinctSealedDays: number
  burnInTargetSessions?: number
  burnInProgressPct?: number
  staleBarsCount?: number
  candKArmedEntriesCount?: number
  sha256AllVerified: boolean
  tamperedEntriesCount: number
  actionableFilledCount: number
  settledT20TradesCount: number
  cancelledAtoGapCount: number
  hardVetoCount: number
  hardVetoSettledCount: number
  hardVetoTruePositivePct: number
  hitRateT3Pct: number | null
  hitRateT10Pct: number | null
  hitRateT20Pct: number | null
  avgNetRetT20Pct: number | null
  profitFactor: number | null
  expectancyR: number | null
  shadowPortfolioReturnPct: number
  shadowPortfolioMaxDdPct: number
  avgDojoDisciplineScore: number
  staleFreeDaysPct: number
  qmvRealProvenancePct: number
  macro03BuyViolations: number
  promotionVerdict: 'READY_LIVE_CAPITAL' | 'SHADOW_ACCUMULATING_SAMPLES' | 'DEFENSIVE_HALF_SIZE' | 'GATE_FAILED' | string
  promotionVerdictVi: string
  gates: PromotionGateCheckDto[]
  entries: ForwardShadowEntryDto[]
  strategyHealth?: StrategyHealthRowDto[]
}

export interface SealBatchReceiptDto {
  sealMode: string
  asOfDate: string
  nineBallCeiling: string
  guardChangeAlert: boolean
  sealedActionable: number
  sealedWaitLimit: number
  sealedHardVeto: number
  newlySettledEntries: number
  pitUniverseScanned?: number
  candKArmedSealed?: number
}

// ============================================================================
// Sumi v3.3 — 16-Year Visual Autonomous Trade Inspector (2010 -> 2026)
// ============================================================================

export interface AutonomousProfileOptionDto {
  profileId: string
  labelVi: string
}

export interface AutonomousCurvePointDto {
  timestampMs: number
  date: string
  cycleCode: string
  sumiNavVnd: number
  vnindexNavVnd: number
  drawdownPct: number
  investedPct: number
  activePositions: number
}

export interface AutonomousSlRatchetPointDto {
  timestampMs: number
  date: string
  adjStopLoss: number
  rawStopLossVnd: number
  label: string
}

export type AutonomousActionKind =
  | 'BUY_LO_1'
  | 'ADD_LO_2'
  | 'ADD_LO_3'
  | 'PARTIAL_TP_50'
  | 'RESCUE_CUT_SETTLED'
  | 'FLOOR_LOCK_BLOCKED'
  | 'EXIT_ALL'
  | string

export interface AutonomousJournalRowDto {
  seq: number
  campaignId: number
  date: string
  timestampMs: number
  signalBarTsMs: number | null
  cycleCode: string
  actionKind: AutonomousActionKind
  ticker: string
  playbook: string
  pitMoneyTier: string
  nineBallCeiling: string
  leadingBall: string
  trancheLabel: string
  nominalShares: number
  rawExecPriceVnd: number
  adjExecPrice: number
  rawAvgEntryVnd: number
  adjAvgEntry: number
  rawStopLossVnd: number
  adjStopLoss: number
  rawTargetPriceVnd: number
  adjTargetPrice: number
  adjSma50AtBar: number | null
  grossValueVnd: number
  feeAndTaxVnd: number
  realizedPnlVnd: number | null
  realizedReturnPct: number | null
  cashAfterVnd: number
  navAfterVnd: number
  activePositionsAfter: number
  rationaleVi: string
}

export interface AutonomousCampaignDto {
  campaignId: number
  tradeId: number | null
  ticker: string
  cycleCode: string
  playbook: string
  pitMoneyTier: string
  nineBallCeilingAtEntry: string
  leadingBallAtEntry: string
  entryDate: string
  entryTimestampMs: number
  exitDate: string | null
  exitTimestampMs: number | null
  isOpen: boolean
  barsHeld: number
  maxTrancheReached: number
  scaledOutPartial: boolean
  floorLockDelays: number
  adjInitialEntry: number
  rawInitialEntryVnd: number
  adjAvgEntry: number
  rawAvgEntryVnd: number
  adjInitialSl: number
  rawInitialSlVnd: number
  adjTargetPrice: number
  rawTargetPriceVnd: number
  adjExitOrMarkPrice: number
  rawExitOrMarkPriceVnd: number
  highestAdjSinceEntry: number
  campaignCostVnd: number
  netPnlVnd: number
  returnPct: number
  rMultiple: number | null
  exitReasonLabel: string
  entryRationaleVi: string
  exitRationaleVi: string | null
  journalSeqs: number[]
  slRatchetPoints: AutonomousSlRatchetPointDto[]
}

export interface AutonomousHistoricalCycleScoreDto {
  cycleCode: string
  cycleLabelVi: string
  startDate: string
  endDate: string
  sessions: number
  startNavVnd: number
  endNavVnd: number
  cycleReturnPct: number
  cagrPct: number
  maxDrawdownPct: number
  vnindexReturnPct: number
  vnindexMaxDrawdownPct: number
  alphaVsVnindexPct: number
  closedTrades: number
  winRatePct: number
  profitFactor: number
  avgActivePositions: number
  pctDaysInCashDefense: number
  floorLockEvents: number
}

export interface AutonomousMultiCycleWfoFoldDto {
  foldIndex: number
  isPeriod: string
  oosPeriod: string
  selectedCandidateId: string
  isReturnPct: number
  isMaxDdPct: number
  isObjectiveScore: number
  oosReturnPct: number
  oosMaxDdPct: number
  oosVnindexReturnPct: number
  oosAlphaPct: number
  oosProfitFactor: number
}

export interface AutonomousCandidateWfoSummaryRowDto {
  candidateId: string
  labelVi: string
  isAblationControl: boolean
  full16yReturnPct: number
  full16yCagrPct: number
  full16yMaxDdPct: number
  full16yCalmar: number
  full16yProfitFactor: number
  meanOosObjectiveScore: number
  meanOosAlphaPct: number
  worstOosDdPct: number
  worstBearCycleDdPct: number
  compositeWfoScore: number
  foldsWonInSample: number
}

export interface AutonomousStitchedOosSummaryDto {
  startDate: string
  endDate: string
  totalSessions: number
  totalReturnPct: number
  cagrPct: number
  maxDrawdownPct: number
  sharpeRatio: number
  calmarRatio: number
  profitFactor: number
  vnindexReturnPct: number
  vnindexCagrPct: number
  vnindexMaxDrawdownPct: number
  alphaVsVnindexPct: number
  totalClosedTrades: number
}

export interface AutonomousMultiCycleWfoDto {
  folds: AutonomousMultiCycleWfoFoldDto[]
  stitchedOosSummary: AutonomousStitchedOosSummaryDto
  candidateRankings: AutonomousCandidateWfoSummaryRowDto[]
  winningCandidate: {
    candidateId: string
    labelVi: string
    maxPositionsBull: number
    breakoutTimeStopBars: number | null
    coreSma50DryVolBufferPct: number
    partialTpFraction?: number
    u6PitFundamentalMode?: string
  }
}

export interface AutonomousAblationStepDto {
  stepIndex: number
  stepId: string
  labelVi: string
  finalNavVnd: number
  totalReturnPct: number
  deltaReturnVsPrevPct: number
  cagrPct: number
  maxDrawdownPct: number
  sharpeRatio: number
  calmarRatio: number
  profitFactor: number
  totalClosedTrades: number
  c1ReturnPct: number
  c1MaxDdPct: number
  c4ReturnPct: number
  c4MaxDdPct: number
  c5ReturnPct: number
  c5AlphaPct: number
  dig2022Buys: number
}

export interface AutonomousAblationLadderDto {
  startDate: string
  endDate: string
  initialCashVnd: number
  steps: AutonomousAblationStepDto[]
}

export interface AutonomousArmedOrderDto {
  priorityRank: number
  actionKind: string
  side: 'BUY' | 'SELL' | 'HOLD' | string
  campaignId: number | null
  signalDate: string
  signalTimestampMs: number
  ticker: string
  exchange: string
  playbook: string
  pitMoneyTier: string
  nineBallCeiling: string
  leadingBall: string
  trancheLabel: string
  nominalShares: number
  settledSharesT1: number
  totalHeldShares: number
  rawOrderPriceVnd: number
  rawMaxAtoChaseVnd: number | null
  maxGapChasePct: number
  rawAvgEntryVnd: number | null
  rawStopLossVnd: number
  rawTargetPriceVnd: number
  adjOrderPrice: number
  adjStopLoss: number
  adjTargetPrice: number
  estimatedGrossVnd: number
  estimatedFeeTaxVnd: number
  riskPct: number
  netRrRatio: number
  currentReturnPct: number | null
  currentRMultiple: number | null
  latestSlRatchetLabel: string | null
  pitQuarterLabel: string | null
  pitRoePct: number | null
  pitEpsYoyPct: number | null
  pitDilutionPct: number | null
  rs20VsVnindexPct?: number | null
  rationaleVi: string
}

export interface AutonomousInspectorBundleDto {
  profileId: string
  profileLabelVi: string
  availableProfiles: AutonomousProfileOptionDto[]
  startDate: string
  endDate: string
  vnindexLatestDate?: string | null
  latestStoreVnindexDate?: string | null
  isLiveAutoRefreshed?: boolean
  isRevalidatingLive?: boolean
  totalSessions: number
  initialCashVnd: number
  finalNavVnd: number
  finalCashVnd: number
  finalReceivableCashVnd: number
  availableCashT1Vnd?: number
  latestNineBallCeiling?: string
  latestLeadingBall?: string
  latestBbs20Pct?: number
  latestBbs50Pct?: number
  latestMedianRs20Pct?: number
  latestIndexBreadthDivergence?: boolean
  latestGuardChangeAlert?: boolean
  latestDt3Overheat?: boolean
  qmvRealEnabled?: boolean
  qmvRealSymbolCount?: number
  totalReturnPct: number
  cagrPct: number
  maxDrawdownPct: number
  sharpeRatio: number
  sortinoRatio: number
  calmarRatio: number
  vnindexTotalReturnPct: number
  vnindexCagrPct: number
  vnindexMaxDrawdownPct: number
  totalClosedTrades: number
  winRatePct: number
  profitFactor: number
  expectancyR: number
  totalFeesAndTaxesVnd: number
  totalTranche2Adds: number
  totalTranche3Adds: number
  totalRescueHalfCuts: number
  totalFloorLockDelays: number
  avgConcurrentPositions: number
  maxConcurrentPositionsReached: number
  playbookTradeCounts: Record<string, number>
  cycleScores: AutonomousHistoricalCycleScoreDto[]
  equityCurve: AutonomousCurvePointDto[]
  journal: AutonomousJournalRowDto[]
  campaigns: AutonomousCampaignDto[]
  armedNextSessionOrders?: AutonomousArmedOrderDto[]
  tacticalPhase?: MarketTacticalPhaseSnapshotDto | null
  wfoReport: AutonomousMultiCycleWfoDto | null
  ablationLadder: AutonomousAblationLadderDto | null
}

export interface ActiveAutonomousCampaignOverlay {
  profileId: string
  focusedSeq: number
  campaign: AutonomousCampaignDto
  events: AutonomousJournalRowDto[]
}

// ============================================================================
// Sumi v3.4.0 — Personal Trading Coach & Agent-First Companion DTOs
// ============================================================================

export type PersonalMistakeCode =
  | 'M01_COUNTER_REGIME_BUY'
  | 'M02_FOMO_CHASE'
  | 'M03_AVERAGING_DOWN_LOSER'
  | 'M04_BAGHOLDING_NO_SL'
  | 'M05_DISPOSITION_EARLY_EXIT'
  | 'M06_PREMATURE_FALLING_KNIFE'
  | 'M07_BULLTRAP_T25_BREAKOUT'
  | 'M08_PENNY_BOCUNG_CORP_RISK'
  | 'M09_OVERSIZED_SINGLE_BET'
  | 'M10_OVERTRADING_CHURN'
  | string

export interface CompanionActionChipDto {
  chipId: string
  label: string
  actionKind:
    | 'open_guide_f1'
    | 'focus_companion_card'
    | 'open_campaign_on_chart'
    | 'start_dojo_replay'
    | 'switch_ui_mode'
    | 'open_trade_planner'
    | 'sync_real_portfolio'
    | 'open_dock_tab'
    | string
  target: string | null
}

export interface CompanionChatMessageDto {
  messageId: string
  sessionKey: string
  role: 'user' | 'assistant' | string
  symbolContext: string | null
  tradingDate: string
  contentMarkdown: string
  engineSource: string
  intentCode: string | null
  actionChips: CompanionActionChipDto[]
  agentActionChips?: AgentActionChipDto[]
  referencedSkills: string[]
  createdAtMs: number
}

export interface CompanionChatSessionSummaryDto {
  sessionKey: string
  title: string
  lastSymbolContext: string | null
  lastTradingDate: string | null
  previewSnippet: string
  messageCount: number
  pinned: boolean
  createdAtMs: number
  updatedAtMs: number
}

export interface CompanionRenderedChatItem {
  id: string
  role: 'user' | 'agent'
  text: string
  symbolContext?: string | null
  meta?: {
    runtimeMode: string
    modelUsed: string
    steeringFiles: string[]
    actionChips: AgentActionChipDto[]
    companionChips?: CompanionActionChipDto[]
    acpErrorNote?: string | null
  }
}

export interface PersonalPortfolioSyncSummaryDto {
  workspaceRevision: string
  asOf: string
  navVnd: number
  cashVnd: number
  openHoldingsCount: number
  totalTransactionsStored: number
  totalDividendsStored: number
  fullResyncPerformed: boolean
  pagesFetched: number
  borrowedFromYumekoVault: boolean
  backfilledSymbols: string[]
  syncedAtMs: number
}

export interface RealHoldingShieldItemDto {
  symbol: string
  canonicalTicker: string
  instrumentKind: 'equity' | 'etf' | 'covered_warrant' | string
  quantity: number
  sellableQty?: number | null
  lockedT2Qty?: number | null
  sleeveStyle?: string | null
  bctcGameBasket?: string | null
  avgCostVnd: number
  marketPriceVnd: number
  marketValueVnd: number
  navWeightPct: number
  exceedsMaxWeightCap: boolean
  unrealizedPnlVnd: number
  unrealizedPnlPct: number
  currentCloseSplits: number | null
  splitFactorK?: number | null
  stopLossKeylevelVnd: number | null
  sma20Vnd: number | null
  sma50Vnd: number | null
  distToStopLossPct: number | null
  shieldStance:
    | 'GIU_THEO_SONG'
    | 'CHOT_50_KHOA_LAI'
    | 'DOI_SL_HOA_VON'
    | 'VI_PHAM_CHAN_LAI'
    | 'CANH_BAO_SAT_SL'
    | 'VI_PHAM_SL_CAT_1_2'
    | string
  shieldNoteVi: string
  actionTier?:
    | 'ACTION_BREACH_SL'
    | 'ACTION_OVERWEIGHT_TRIM'
    | 'ACTION_PROFIT_LOCK'
    | 'ACTION_HOLD_OR_T2_LOCKED'
    | string
  actionTierLabelVi?: string
  latestCandleDate?: string | null
  candleLagsVnindex?: boolean
  prevCloseVnd?: number | null
  dayChangePct?: number | null
  dayPnlVnd?: number | null
  dayRvol20?: number | null
}

export interface RealPortfolioShieldReportDto {
  synced: boolean
  workspaceRevision: string | null
  asOf: string
  navVnd: number
  cashVnd: number
  cashRatioPct: number
  minCashBufferPct: number
  maxSymbolAllocationPct: number
  cashBufferOk: boolean
  borrowedFromYumekoVault: boolean
  syncedAtMs: number | null
  totalTransactions20212026: number
  holdings: RealHoldingShieldItemDto[]
  urgentAlertCount: number
  summaryVi: string
  dayPnlTotalVnd?: number
  dayPnlPctNav?: number
}

export interface RealAnnualPerformanceRowDto {
  year: number
  state: string
  navOpenVnd: number | null
  navEndVnd: number | null
  externalFlowVnd: number
  pnlVnd: number | null
  realizedPnlVnd: number | null
  cashDividendsVnd: number | null
}

export interface AdvisorProfileSyncDto {
  state: string
  riskProfile: string
  investmentGoal: string
  timeHorizon: string
  styleLock: string | null
  navVnd: number | null
  maxSymbolAllocationPct: number
  minCashBufferPct: number
  stagedOrderFraction: number
  averagingDownPolicy: string
}

export interface RealPortfolioWorkspaceSnapshotDto {
  workspaceRevision: string
  asOf: string
  navVnd: number
  cashVnd: number
  marketValueVnd: number
  openingDate: string | null
  openingCashVnd: number | null
  periodStart?: string | null
  annualTable: RealAnnualPerformanceRowDto[]
  advisorProfile: AdvisorProfileSyncDto
  syncedAtMs: number
  borrowedFromYumeko: boolean
}

export interface CompanionPortfolioOverviewDto {
  shield: RealPortfolioShieldReportDto
  workspace: RealPortfolioWorkspaceSnapshotDto | null
  doraemiConnected: boolean
  hasPersonalReadScope: boolean
  personalScopeUpgradeRequired: boolean
  borrowedFromYumekoVault: boolean
}

export interface RealCampaignLegDto {
  txUid: string
  tradeDate: string
  timestampMs: number
  orderSide: 'BUY' | 'SELL' | 'TRANSFER_IN' | 'TRANSFER_OUT' | string
  quantity: number
  priceVnd: number
  priceSplits: number
  splitFactorK: number
  grossAmountVnd: number
  feeVnd: number
  taxPitVnd: number
  distToSma20Pct: number | null
  medioKeylevelSplits: number | null
  mistakeCodes: PersonalMistakeCode[]
}

export interface RealTradeCampaignDto {
  campaignId: string
  symbol: string
  canonicalTicker: string
  instrumentKind: string
  status: 'closed' | 'open' | string
  seededFromOpening: boolean
  entryDate: string
  exitDate: string | null
  entryTimestampMs: number
  exitTimestampMs: number | null
  holdingBars: number
  totalBuyQtyNominal: number
  totalSellQtyNominal: number
  remainingQtySplitsEquiv: number
  avgEntryPriceVnd: number
  avgEntryPriceSplits: number
  avgExitPriceVnd: number | null
  avgExitPriceSplits: number | null
  totalBuyCostVnd: number
  totalSellProceedsVnd: number
  cashDividendsVnd: number
  totalFeeTaxVnd: number
  realizedNetPnlVnd: number
  realizedReturnPct: number
  maePct: number
  mfePct: number
  mfeR: number
  realizedR: number
  postExit20dMfePct: number | null
  postExit40dMfePct: number | null
  postExitResolvedDate: string | null
  entryMedioKeylevelSplits: number | null
  entryNukidaTouchSplits: number | null
  entrySma20Splits: number | null
  entrySma50Splits: number | null
  mistakeCodes: PersonalMistakeCode[]
  isQuarantinedRuleViolation: boolean
  summaryNoteVi: string
  legs: RealCampaignLegDto[]
  realizedPartialPnlVnd?: number
  openUnrealizedPnlVnd?: number
  remainingQtyNominal?: number
  remainingWacVnd?: number
  peakUnrealizedPnlVnd?: number
  isRoundTripGiveback?: boolean
  isTimeStopT5Violation?: boolean
  isCutFlowersWaterWeeds?: boolean
  isLuckyQuarantineWin?: boolean
  isAdministrativeSeeded?: boolean
}

export interface MistakeSummaryBucketDto {
  mistakeCode: PersonalMistakeCode
  shortCode: string
  titleVi: string
  campaignCount: number
  losingCount: number
  lossRatePct: number
  financialDamageVnd: number
  mostRecentSymbol: string | null
  mostRecentDate: string | null
  coachingRemedyVi: string
}

export interface AnnualDisciplineBreakdownDto {
  year: number
  campaignCount: number
  compliantCampaignCount: number
  quarantinedCampaignCount: number
  complianceRatePct: number
  realizedNetPnlVnd: number
  validMethodPnlVnd: number
  disciplineLeakCostVnd: number
  feeAndTaxDragVnd: number
  topMistakeCode: PersonalMistakeCode | null
}

export interface UserMistakeFingerprintDto {
  asOf: string
  totalEquityCampaigns: number
  closedCampaignsCount: number
  openCampaignsCount: number
  cwCampaignsExcluded: number
  cwRealizedPnlVnd: number
  totalRealizedNetPnlVnd: number
  totalDisciplineLeakVnd: number
  totalMissedUpsideM05Vnd: number
  totalFeeAndTaxVnd: number
  overallComplianceRatePct: number
  topMistakes: MistakeSummaryBucketDto[]
  annualBreakdown: AnnualDisciplineBreakdownDto[]
  improvementTrendVi: string
}

export interface SixGapBucketDto {
  gapId: string
  shortCode: string
  titleVi: string
  impactVnd: number
  shareOfTotalGapPct: number
  affectedCampaigns: number
  noteVi: string
}

export interface SixGapAttributionDto {
  periodLabel: string
  referenceInitialCapitalVnd: number
  realRealizedNetPnlVnd: number
  systemDisciplinedBenchmarkPnlVnd: number
  totalGapRealMinusSystemVnd: number
  buckets: SixGapBucketDto[]
}

export interface PersonalForensicsFullReportDto {
  asOf: string
  fingerprint: UserMistakeFingerprintDto
  campaigns: RealTradeCampaignDto[]
  sixGapAttribution?: SixGapAttributionDto | null
}

export interface DejaVuWarningItemDto {
  mistakeCode: PersonalMistakeCode
  shortCode: string
  titleVi: string
  historicalOccurrences: number
  historicalLosses: number
  historicalDamageVnd: number
  recentExampleSymbol: string | null
  recentExampleDate: string | null
  warningMessageVi: string
}

export interface MatchedSymbolPastLossDto {
  campaignId: string
  symbol: string
  status: string
  entryDate: string
  exitDate: string | null
  realizedNetPnlVnd: number
  realizedReturnPct: number
  maePct: number
  mfePct: number
  peakUnrealizedPnlVnd: number
  isRoundTripGiveback: boolean
  mistakeCodes: string[]
  realizedPartialPnlVnd?: number
  cashDividendsVnd?: number
  openUnrealizedPnlVnd?: number
  openUnrealizedReturnPct?: number
}

export interface PreTradeDejaVuGuardVerdictDto {
  symbol: string
  severity: 'CLEAR' | 'CAUTION' | 'HIGH_RISK_DEJA_VU' | 'HARD_VETO' | string
  passedClean: boolean
  currentSymbolWeightPct: number
  projectedSymbolWeightPct: number
  maxSymbolAllocationPct: number
  openHoldingsCount: number
  nineBallMaxHoldings: number
  recommendedWaitPriceVnd: number | null
  triggeredWarnings: DejaVuWarningItemDto[]
  bannerMarkdownVi: string
  matchedSymbolPastLosses?: MatchedSymbolPastLossDto[]
}

export interface PreTradeGuardQueryDto {
  symbol: string
  side?: string
  entryPrice?: number | null
  stopLoss?: number | null
  targetPrice?: number | null
  quantity?: number | null
  accountEquityVnd?: number | null
  maxPositionPct?: number | null
  pricePlane?: 'raw' | 'splits' | string | null
  nineBallCeiling?: string
  guardChangeAlert?: boolean
  asOf?: string | null
}

export interface SuggestedDojoReplayDto {
  campaignId: string
  symbol: string
  canonicalTicker: string
  entryDate: string
  mistakeShortCode: string
  mistakeTitleVi: string
  historicalPnlVnd: number
  promptVi: string
}

export interface CompanionDailyChecklistDto {
  tradingDate: string
  isVnTradingDay: boolean
  step1Macro9ballDone: boolean
  step2PortfolioSlDone: boolean
  step3TopMistakePledgeDone: boolean
  topMistakeCode: string | null
  topMistakeTitleVi: string | null
  todayNewFillsCount: number
  eod5sChoice: 'A_PLANNED' | 'B_FOMO' | 'C_IMPULSE' | string | null
  dojoReplayDone: boolean
  suggestedDojoReplay: SuggestedDojoReplayDto | null
  completedStepsCount: number
  totalRequiredSteps: number
  dayCompleted: boolean
  updatedAtMs: number
}

export interface CompanionRoutinePrefsDto {
  calmModeIntraday: boolean
  macosNotificationsEnabled: boolean
  telegramNotificationsEnabled: boolean
  currentStreakDays: number
  bestStreakDays: number
  lastCompletedTradingDate: string | null
  updatedAtMs: number
}

export interface CompanionReminderItemDto {
  reminderId: string
  title: string
  symbol: string | null
  triggerPriceVnd: number | null
  scheduledAtIct: string
  scheduledEpochMs: number
  recurrence: string
  channels: string[]
  status: string
  sourcePrompt: string
  createdAtMs: number
  firedAtMs: number | null
}

export interface CompanionRoutineStatusDto {
  nowIctIso: string
  tradingDate: string
  isVnTradingDay: boolean
  isVnHoliday: boolean
  phase: string
  phaseCode: string
  phaseLabelVi: string
  suppressNonUrgentAlerts: boolean
  urgentOverrideActive: boolean
  urgentOverrideReasonVi: string | null
  nineBallCeilingCode: string
  guardChangeAlert: boolean
  checklist: CompanionDailyChecklistDto
  prefs: CompanionRoutinePrefsDto
  pendingReminders: CompanionReminderItemDto[]
  dueReminders: CompanionReminderItemDto[]
  weeklyCompliancePct: number | null
  coachHeadlineVi: string
}

export interface CompanionGuideChapterDto {
  guideId: string
  title: string
  markdown: string
}

// ─── Bottom-Layer Chart UI Overlay State Contracts (Breaks `chart <-> components` Cycle) ───

export type DrawingLineStyleKind = 'solid' | 'dashed' | 'dotted'

export interface SelectedDrawingState {
  id: string
  name: string
  color: string
  size: number
  lineStyle: DrawingLineStyleKind
  lock: boolean
  text?: string
}

export interface ChartContextMenuState {
  x: number
  y: number
  price: number | null
  timestamp: number | null
  priceLabel: string
  hasSelectedDrawing: boolean
}
