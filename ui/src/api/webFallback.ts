import type {
  AnalogConeQueryParams,
  AnalogConeResponseDto,
  AnalogConeStepDto,
  AnalogMatchCaseDto,
  AutonomousInspectorBundleDto,
  BarsPageResponse,
  BrokerStateSnapshot,
  DataStatusResponse,
  IntervalKey,
  MonteCarloResponse,
  OhlcvBar,
  ParameterSweepResponseDto,
  PriceAlertRecord,
  ReplaySnapshotResponse,
  ResolvedSymbol,
  ResolvedSymbolResponse,
  SavedDrawingRecord,
  SavedIndicatorSpec,
  SavedLayoutRecord,
  SignalCatalogItemDto,
  StockScreenerInput,
  StockScreenerResponse,
  StrategyBacktestInput,
  StrategyBacktestResponse,
  SubmitPaperOrderInput,
  SymbolSearchResult,
  VnBandLevels,
  WalkForwardResponse,
  WatchlistGroup,
  WatchlistQuoteSnapshot,
  WorkspaceBootstrapResponse,
  ForwardScorecardDashboardDto,
  ForwardShadowEntryDto,
  SealBatchReceiptDto,
  QmvRealChartSeriesDto,
  TopDownSymbolContextDto,
  YumekoBridgeStatus,
  CompanionActionChipDto,
  CompanionChatMessageDto,
  CompanionChatSessionSummaryDto,
  DoraemiRemoteSyncCheckDto,
  SumiBackupSnapshotSummaryDto,
} from '../types/market'
import { intervalToDurationMs } from '../types/market'
import { lastCompletedVnEodSessionYmd, vnSessionClose1445IctUtcMs } from '../utils/vnSessionClock'

const WEB_DAILY_SESSION_KEY = 'copilot:daily_companion'
const webCompanionChatStore: CompanionChatMessageDto[] = []
const webCompanionSessionMeta = new Map<
  string,
  { title: string; pinned: boolean; createdAtMs: number; updatedAtMs: number }
>()

function normalizeWebCopilotSessionKey(raw?: string | null): string {
  const s = (raw ?? '').trim()
  if (!s || s.toLowerCase().startsWith('blind:') || !s.startsWith('copilot:')) {
    return WEB_DAILY_SESSION_KEY
  }
  return s
}

function summarizeWebCompanionSessions(limit = 60): CompanionChatSessionSummaryDto[] {
  const keys = new Set<string>()
  for (const k of webCompanionSessionMeta.keys()) {
    if (k.startsWith('copilot:')) keys.add(k)
  }
  for (const m of webCompanionChatStore) {
    if (m.sessionKey.startsWith('copilot:')) keys.add(m.sessionKey)
  }
  const out: CompanionChatSessionSummaryDto[] = []
  for (const sk of keys) {
    const meta = webCompanionSessionMeta.get(sk)
    const msgs = webCompanionChatStore.filter((m) => m.sessionKey === sk)
    const firstUser = msgs.find((m) => m.role === 'user')
    const lastMsg = msgs.length > 0 ? msgs[msgs.length - 1] : null
    const lastSym =
      [...msgs]
        .reverse()
        .map((m) => m.symbolContext)
        .find((s) => Boolean(s && !s.startsWith('MÃ ẨN'))) ?? null
    const createdAtMs =
      meta?.createdAtMs ?? (msgs.length > 0 ? msgs[0]!.createdAtMs : Date.now())
    const updatedAtMs = Math.max(
      meta?.updatedAtMs ?? 0,
      lastMsg ? lastMsg.createdAtMs : createdAtMs,
    )
    const autoTitle = firstUser
      ? firstUser.contentMarkdown.replace(/\s+/g, ' ').trim().slice(0, 56)
      : sk === WEB_DAILY_SESSION_KEY
        ? 'Phiên đồng hành chính'
        : 'Cuộc trò chuyện mới'
    const title =
      meta?.title &&
      !(meta.title === 'Cuộc trò chuyện mới' && firstUser?.contentMarkdown.trim())
        ? meta.title
        : autoTitle
    out.push({
      sessionKey: sk,
      title,
      lastSymbolContext: lastSym,
      lastTradingDate: lastMsg?.tradingDate ?? null,
      previewSnippet: lastMsg
        ? lastMsg.contentMarkdown.replace(/\s+/g, ' ').trim().slice(0, 90)
        : '',
      messageCount: msgs.length,
      pinned: meta?.pinned ?? false,
      createdAtMs,
      updatedAtMs,
    })
  }
  out.sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updatedAtMs - a.updatedAtMs)
  return out.slice(0, Math.max(1, limit))
}

const webBackupSnapshotsStore: SumiBackupSnapshotSummaryDto[] = []
let webBackupSnapshotSeq = 0

const CURATED_SYMBOLS: Array<{
  ticker: string
  exchange: string
  symbol: string
  description: string
  marketType: string
  currency: string
  basePrice: number
  precision: number
}> = [
  { ticker: 'HOSE:FPT', exchange: 'HOSE', symbol: 'FPT', description: 'Công ty Cổ phần FPT', marketType: 'stock', currency: 'VND', basePrice: 132500, precision: 0 },
  { ticker: 'HOSE:VCB', exchange: 'HOSE', symbol: 'VCB', description: 'Ngân hàng TMCP Ngoại thương Việt Nam', marketType: 'stock', currency: 'VND', basePrice: 92400, precision: 0 },
  { ticker: 'HOSE:HPG', exchange: 'HOSE', symbol: 'HPG', description: 'Tập đoàn Hòa Phát', marketType: 'stock', currency: 'VND', basePrice: 27450, precision: 0 },
  { ticker: 'HOSE:MWG', exchange: 'HOSE', symbol: 'MWG', description: 'Đầu tư Thế Giới Di Động', marketType: 'stock', currency: 'VND', basePrice: 64200, precision: 0 },
  { ticker: 'HOSE:TCB', exchange: 'HOSE', symbol: 'TCB', description: 'Ngân hàng TMCP Kỹ thương Việt Nam', marketType: 'stock', currency: 'VND', basePrice: 24350, precision: 0 },
  { ticker: 'HOSE:MBB', exchange: 'HOSE', symbol: 'MBB', description: 'Ngân hàng TMCP Quân đội (MBBank)', marketType: 'stock', currency: 'VND', basePrice: 25600, precision: 0 },
  { ticker: 'HOSE:SSI', exchange: 'HOSE', symbol: 'SSI', description: 'Chứng khoán SSI', marketType: 'stock', currency: 'VND', basePrice: 26850, precision: 0 },
  { ticker: 'HOSE:VHM', exchange: 'HOSE', symbol: 'VHM', description: 'Vinhomes JSC', marketType: 'stock', currency: 'VND', basePrice: 41900, precision: 0 },
  { ticker: 'HOSE:VNM', exchange: 'HOSE', symbol: 'VNM', description: 'Sữa Việt Nam (Vinamilk)', marketType: 'stock', currency: 'VND', basePrice: 66800, precision: 0 },
  { ticker: 'HOSE:VIC', exchange: 'HOSE', symbol: 'VIC', description: 'Tập đoàn Vingroup', marketType: 'stock', currency: 'VND', basePrice: 42300, precision: 0 },
  { ticker: 'HOSE:ACB', exchange: 'HOSE', symbol: 'ACB', description: 'Ngân hàng TMCP Á Châu', marketType: 'stock', currency: 'VND', basePrice: 25400, precision: 0 },
  { ticker: 'HOSE:MSN', exchange: 'HOSE', symbol: 'MSN', description: 'Tập đoàn Masan', marketType: 'stock', currency: 'VND', basePrice: 74500, precision: 0 },
  { ticker: 'HOSE:VNINDEX', exchange: 'HOSE', symbol: 'VNINDEX', description: 'Chỉ số VN-Index (HOSE)', marketType: 'index', currency: 'VND', basePrice: 1278.45, precision: 2 },
  { ticker: 'HOSE:VN30', exchange: 'HOSE', symbol: 'VN30', description: 'Chỉ số VN30 (HOSE)', marketType: 'index', currency: 'VND', basePrice: 1345.2, precision: 2 },
  { ticker: 'HNX:VN30F1!', exchange: 'HNX', symbol: 'VN30F1!', description: 'HĐTL VN30 kỳ hạn gần nhất', marketType: 'futures', currency: 'VND', basePrice: 1348.5, precision: 1 },
  { ticker: 'HNX:SHS', exchange: 'HNX', symbol: 'SHS', description: 'Chứng khoán Sài Gòn - Hà Nội', marketType: 'stock', currency: 'VND', basePrice: 15200, precision: 0 },
  { ticker: 'HNX:PVS', exchange: 'HNX', symbol: 'PVS', description: 'Dịch vụ Kỹ thuật Dầu khí Việt Nam', marketType: 'stock', currency: 'VND', basePrice: 38700, precision: 0 },
  { ticker: 'UPCOM:ACV', exchange: 'UPCOM', symbol: 'ACV', description: 'Tổng Công ty Cảng hàng không Việt Nam', marketType: 'stock', currency: 'VND', basePrice: 118500, precision: 0 },
  { ticker: 'BINANCE:BTCUSDT', exchange: 'BINANCE', symbol: 'BTCUSDT', description: 'Bitcoin / TetherUS', marketType: 'crypto', currency: 'USDT', basePrice: 91450.5, precision: 2 },
  { ticker: 'BINANCE:ETHUSDT', exchange: 'BINANCE', symbol: 'ETHUSDT', description: 'Ethereum / TetherUS', marketType: 'crypto', currency: 'USDT', basePrice: 3280.4, precision: 2 },
  { ticker: 'BINANCE:SOLUSDT', exchange: 'BINANCE', symbol: 'SOLUSDT', description: 'Solana / TetherUS', marketType: 'crypto', currency: 'USDT', basePrice: 214.8, precision: 2 },
  { ticker: 'NASDAQ:AAPL', exchange: 'NASDAQ', symbol: 'AAPL', description: 'Apple Inc.', marketType: 'stock', currency: 'USD', basePrice: 229.4, precision: 2 },
  { ticker: 'NASDAQ:NVDA', exchange: 'NASDAQ', symbol: 'NVDA', description: 'NVIDIA Corporation', marketType: 'stock', currency: 'USD', basePrice: 141.8, precision: 2 },
  { ticker: 'AMEX:SPY', exchange: 'AMEX', symbol: 'SPY', description: 'SPDR S&P 500 ETF Trust', marketType: 'fund', currency: 'USD', basePrice: 594.2, precision: 2 },
  { ticker: 'FX_IDC:USDVND', exchange: 'FX_IDC', symbol: 'USDVND', description: 'US Dollar / Vietnamese Dong', marketType: 'forex', currency: 'VND', basePrice: 25420, precision: 0 },
]

function hashStr(s: string): number {
  let h = 2166136261
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i)
    h = Math.imul(h, 16777619)
  }
  return h >>> 0
}

function generateSeries(ticker: string, interval: IntervalKey, count = 420): OhlcvBar[] {
  const meta = CURATED_SYMBOLS.find((s) => s.ticker === ticker) ?? {
    basePrice: 50000,
    precision: 0,
    exchange: 'HOSE',
  }
  const stepMs = intervalToDurationMs(interval)
  const now = Math.floor(Date.now() / stepMs) * stepMs
  let seed = hashStr(`${ticker}@${interval}`)
  const nextRand = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    return seed / 0xffffffff
  }
  const bars: OhlcvBar[] = []
  let price = meta.basePrice * 0.78
  const tick = meta.precision === 0 ? (price >= 50000 ? 100 : 50) : Math.pow(10, -meta.precision)
  const snap = (v: number) => Math.round(v / tick) * tick
  for (let i = count - 1; i >= 0; i--) {
    const ts = now - i * stepMs
    const drift = (nextRand() - 0.482) * 0.028
    const open = snap(price)
    const close = snap(Math.max(tick, open * (1 + drift)))
    const wickUp = Math.abs((nextRand() - 0.2) * 0.014) * open
    const wickDn = Math.abs((nextRand() - 0.2) * 0.014) * open
    const high = snap(Math.max(open, close) + wickUp)
    const low = snap(Math.max(tick, Math.min(open, close) - wickDn))
    const volume = Math.round((800_000 + nextRand() * 4_500_000) * (1 + Math.abs(drift) * 20))
    bars.push({ timestamp: ts, open, high, low, close, volume, turnover: close * volume })
    price = close
  }
  return bars
}

function computeBand(exchange: string, marketType: string, ref: number): VnBandLevels | null {
  if (marketType === 'index' || !['HOSE', 'HNX', 'UPCOM'].includes(exchange)) return null
  const pct = exchange === 'HOSE' ? 0.07 : exchange === 'HNX' ? 0.1 : 0.15
  const tick = exchange === 'HOSE' ? (ref >= 50000 ? 100 : ref >= 10000 ? 50 : 10) : 100
  const ceiling = Math.floor((ref * (1 + pct)) / tick) * tick
  const floor = Math.ceil((ref * (1 - pct)) / tick) * tick
  return {
    venue: exchange,
    label: `±${Math.round(pct * 100)}%`,
    reference: ref,
    ceiling,
    floor,
    tickSize: tick,
  }
}

function makeResolvedSymbol(ticker: string): ResolvedSymbol {
  const found = CURATED_SYMBOLS.find((s) => s.ticker === ticker)
  const [ex = 'HOSE', sym = ticker] = ticker.split(':')
  const precision = found?.precision ?? (['HOSE', 'HNX', 'UPCOM'].includes(ex) ? 0 : 2)
  return {
    ticker: found?.ticker ?? `${ex}:${sym}`,
    exchange: found?.exchange ?? ex,
    listed_exchange: found?.exchange ?? ex,
    symbol: found?.symbol ?? sym,
    description: found?.description ?? `${sym} (${ex})`,
    market_type: found?.marketType ?? 'stock',
    currency: found?.currency ?? (['HOSE', 'HNX', 'UPCOM'].includes(ex) ? 'VND' : 'USD'),
    timezone: ['HOSE', 'HNX', 'UPCOM'].includes(ex) ? 'Asia/Ho_Chi_Minh' : 'Etc/UTC',
    session: ['HOSE', 'HNX', 'UPCOM'].includes(ex) ? '0900-1500' : '24x7',
    price_precision: precision,
    volume_precision: found?.marketType === 'crypto' ? 4 : 0,
    pricescale: Math.pow(10, precision),
    minmov: 1,
    minmove2: 0,
    tick_size: precision === 0 ? 100 : Math.pow(10, -precision),
    variable_tick_size: ex === 'HOSE' ? '10 10000 50 50000 100' : '',
    variable_tick_table: null,
    point_value: sym.startsWith('VN30F') ? 100000 : 1,
    delay_secs: 0,
    isin: '',
  }
}

const DEFAULT_WATCHLISTS: WatchlistGroup[] = [
  {
    id: 'wl_qmv30',
    name: 'QMV30 — 30 Cổ Phiếu Trụ Cột',
    tickers: ['HOSE:FPT', 'HOSE:VCB', 'HOSE:HPG', 'HOSE:MWG', 'HOSE:TCB', 'HOSE:MBB', 'HOSE:SSI', 'HOSE:VHM', 'HOSE:VNM', 'HOSE:VIC', 'HOSE:BID', 'HOSE:CTG', 'UPCOM:BSR', 'HNX:IDC'],
    sortOrder: 0,
  },
  {
    id: 'wl_qmv60',
    name: 'QMV60 — Rổ Theo Dõi Trọng Điểm',
    tickers: ['HOSE:ACB', 'HOSE:BID', 'HOSE:CTG', 'HOSE:FPT', 'HOSE:HPG', 'HOSE:MBB', 'HOSE:MWG', 'HOSE:SSI', 'HOSE:STB', 'HOSE:TCB', 'HOSE:VCB', 'HOSE:VCI', 'HOSE:VNM', 'HOSE:VPB'],
    sortOrder: 1,
  },
  {
    id: 'wl_yumeko_core',
    name: 'Danh Mục Tham Chiếu Yumeko Core 10',
    tickers: ['HOSE:BID', 'HOSE:FPT', 'HOSE:MBB', 'HOSE:SAB', 'HOSE:SSI', 'HOSE:TCX', 'HOSE:VCB', 'HOSE:VCI', 'HOSE:VNM', 'HOSE:VTP'],
    sortOrder: 2,
  },
  {
    id: 'wl_vn_indices',
    name: 'Chỉ Số & Rào Chắn Thị Trường VN',
    tickers: ['HOSE:VNINDEX', 'HOSE:VN30', 'HNX:HNXINDEX', 'HOSE:VNXALL', 'HNX:VN30F1!'],
    sortOrder: 3,
  },
]

const lsGet = <T,>(k: string, fallback: T): T => {
  try {
    const raw = localStorage.getItem(k)
    return raw ? (JSON.parse(raw) as T) : fallback
  } catch {
    return fallback
  }
}
const lsSet = (k: string, v: unknown) => {
  try {
    localStorage.setItem(k, JSON.stringify(v))
  } catch {
    // ignore quota errors
  }
}

let webReplay: {
  ticker: string
  interval: IntervalKey
  bars: OhlcvBar[]
  cursor: number
  speed: number
} | null = null

let webBrokerOrders: BrokerStateSnapshot['orders'] = []
import { matchesViQuery } from '../utils/vnMarket'

let webBrokerInitialCash = 500_000_000
let webBrokerCash = 500_000_000
let webBrokerPos: BrokerStateSnapshot['openPosition'] = null
let webBrokerLots: BrokerStateSnapshot['fifoSummary']['lots'] = []
let webBrokerClosed: BrokerStateSnapshot['closedTrades'] = []
let webNextId = 1

export const webFallbackApi = {
  searchSymbols(query: string, category?: string): SymbolSearchResult[] {
    const q = query.trim()
    const cat = (category ?? 'all').toLowerCase()
    return CURATED_SYMBOLS.filter((item) => {
      if (cat === 'hose' && item.exchange !== 'HOSE') return false
      if (cat === 'hnx' && (item.exchange !== 'HNX' || item.marketType === 'futures')) return false
      if (cat === 'upcom' && item.exchange !== 'UPCOM') return false
      if (cat === 'derivatives' && item.marketType !== 'futures') return false
      if (cat === 'crypto' && item.marketType !== 'crypto') return false
      if (cat === 'global' && (['HOSE', 'HNX', 'UPCOM'].includes(item.exchange) || item.marketType === 'crypto')) return false
      return !q || matchesViQuery(q, item.symbol, item.ticker, item.description)
    }).map((item) => ({
      ticker: item.ticker,
      exchange: item.exchange,
      prefix: item.exchange,
      symbol: item.symbol,
      description: item.description,
      market_type: item.marketType,
      currency_code: item.currency,
      country_code: ['HOSE', 'HNX', 'UPCOM'].includes(item.exchange) ? 'VN' : 'US',
      provider_id: 'web_preview',
      type_specs: [],
    }))
  },

  resolveSymbol(ticker: string): ResolvedSymbolResponse {
    const info = makeResolvedSymbol(ticker)
    const bars = generateSeries(ticker, '1D', 60)
    const last = bars[bars.length - 1]
    const prev = bars[bars.length - 2]
    const change = last && prev ? last.close - prev.close : 0
    const changePercent = prev && prev.close ? (change / prev.close) * 100 : 0
    return {
      symbolInfo: info,
      lastPrice: last?.close ?? null,
      prevClose: prev?.close ?? null,
      change,
      changePercent,
      volume: last?.volume ?? null,
      vnBand: prev ? computeBand(info.exchange, info.market_type, prev.close) : null,
    }
  },

  getBars(ticker: string, interval: IntervalKey, mode: string, timestamp?: number | null, limit = 300): BarsPageResponse {
    const info = makeResolvedSymbol(ticker)
    let all = generateSeries(ticker, interval, 480)
    const replayActive = Boolean(webReplay && webReplay.ticker === ticker && webReplay.interval === interval)
    if (replayActive && webReplay) {
      all = webReplay.bars.slice(0, webReplay.cursor + 1)
    }
    let slice: OhlcvBar[]
    if (mode === 'forward' && timestamp != null) {
      const older = all.filter((b) => b.timestamp < timestamp)
      slice = older.slice(-limit)
    } else if (mode === 'backward' && timestamp != null) {
      const newer = all.filter((b) => b.timestamp > timestamp)
      slice = newer.slice(0, limit)
    } else {
      slice = all.slice(-limit)
    }
    const prevClose = all.length >= 2 ? all[all.length - 2].close : all[all.length - 1]?.close ?? 0
    return {
      bars: slice,
      hasOlder: slice.length > 0 && slice[0].timestamp > all[0].timestamp,
      hasNewer: false,
      source: 'cache_hit',
      symbolInfo: info,
      vnBand: prevClose > 0 ? computeBand(info.exchange, info.market_type, prevClose) : null,
      replayActive,
    }
  },

  getWatchlistSnapshots(tickers: string[]): WatchlistQuoteSnapshot[] {
    return tickers.map((ticker) => {
      const res = this.resolveSymbol(ticker)
      const bars = generateSeries(ticker, '1D', 60)
      const last = bars[bars.length - 1]
      let avgVol20: number | null = null
      let rvol20: number | null = null
      if (bars.length >= 21 && last) {
        const prior20 = bars.slice(bars.length - 21, bars.length - 1)
        const sum20 = prior20.reduce(
          (acc, b) => acc + (Number.isFinite(b.volume) && b.volume >= 0 ? b.volume : 0),
          0,
        )
        if (sum20 > 0) {
          avgVol20 = sum20 / 20
          rvol20 = last.volume / avgVol20
        }
      }
      return {
        ticker: res.symbolInfo.ticker,
        exchange: res.symbolInfo.exchange,
        symbol: res.symbolInfo.symbol,
        description: res.symbolInfo.description,
        lastPrice: res.lastPrice,
        prevClose: res.prevClose,
        change: res.change,
        changePercent: res.changePercent,
        volume: res.volume,
        rvol20,
        avgVol20,
        pricePrecision: res.symbolInfo.price_precision,
        vnBand: res.vnBand,
        timestampMs: Date.now(),
      }
    })
  },

  getDataStatus(): DataStatusResponse {
    const today = new Date().toISOString().slice(0, 10)
    return {
      stats: {
        db_path: '~/.local/share/sumi/sumi_market.db (preview)',
        total_symbols: 473,
        total_series: 473,
        total_bars: 951420,
      },
      offlineMode: false,
      freshness: (() => {
        const expectedDate = lastCompletedVnEodSessionYmd(Date.now())
        return {
          expectedSessionMs: vnSessionClose1445IctUtcMs(expectedDate),
          expectedSessionDate: expectedDate,
          totalVnD1Series: 473,
          freshSeries: 473,
          staleSeries: 0,
          newestCachedDate: expectedDate,
          medianCachedDate: expectedDate,
          maxMissingSessions: 0,
        }
      })(),
      dataDir: '~/.local/share/sumi',
      configDir: '~/.config/sumi',
      yumekoDbDetected: false,
      marketDbBytes: 184_500_000,
      workspaceDbBytes: 420_000,
      agentMemoryDbBytes: 1_240_000,
      vnindexLatestDate: today,
      pitBctcRows: 76674,
      pitBctcLatestPeriod: 'Q3/2026',
      realHoldingsTotal: 0,
      realHoldingsDualFresh: 0,
      desyncedHoldingSymbols: [],
      realTransactionsCount: 0,
      realPortfolioSyncedAtMs: null,
      realPortfolioBorrowedFromYumeko: false,
      yumekoQmvLatestDate: null,
      weeklyPlanWeekId: null,
      weeklyPlanStatus: null,
    }
  },

  refreshPrioritySymbolsEod(tickers: string[], onlyIfStale = false) {
    const today = new Date().toISOString().slice(0, 10)
    return {
      checkedSymbols: tickers.length,
      updatedSplitsSymbols: 0,
      updatedUnadjustedSymbols: 0,
      updatedBars: 0,
      vnindexLatestDate: today,
      healedPostDividendBars: 0,
      elapsedMs: 1,
      skippedFresh: Boolean(onlyIfStale),
      updatedTickers: [] as string[],
    }
  },

  getCorporateEvents(_ticker: string) {
    return []
  },

  syncGetStatus() {
    return {
      deviceId: 'web-preview',
      syncFolder: null,
      syncBundleExists: false,
      autoSyncOnLaunch: false,
      lastSyncedAtMs: null,
      lastSyncedSha256: null,
      dataDir: '~/.local/share/sumi',
      configDir: '~/.config/sumi',
      preSyncBackupCount: webBackupSnapshotsStore.filter((s) => s.tag !== 'manual').length,
      manualBackupCount: webBackupSnapshotsStore.filter((s) => s.tag === 'manual').length,
      doraemiTransport: {
        configured: false,
        sourceFile: null,
        baseUrl: null,
        migration0006RequiredNote:
          'Chưa tìm thấy phiên Google SSO trong Kho Phiên Chung Yumeko hoặc Sumi. Hãy đăng nhập 1 lần trên Yumeko.app (0-Login) hoặc bấm Đăng nhập Google SSO bên dưới.',
        readyForCloudPush: false,
        borrowedFromYumeko: false,
        vaultEncrypted: false,
        hasRefreshToken: false,
        authMode: null,
        expiresAt: null,
      },
    }
  },

  syncDoraemiCheckRemoteStatus(): DoraemiRemoteSyncCheckDto {
    return {
      configured: false,
      readyForCloudSync: false,
      remoteHeadRevisionSeq: 0,
      localLastRevisionSeq: 0,
      needsPull: false,
      checkedAtMs: Date.now(),
    }
  },

  backupCreateFullSnapshot(tag = 'manual'): SumiBackupSnapshotSummaryDto {
    webBackupSnapshotSeq += 1
    const now = Date.now() + webBackupSnapshotSeq
    const snap: SumiBackupSnapshotSummaryDto = {
      snapshotId: `sumi_backup_${now}_${tag}`,
      tag,
      createdAtMs: now,
      createdAtUtc: new Date(now).toISOString(),
      deviceId: 'web-preview',
      osFamily: 'macOS',
      path: `~/.local/share/sumi/backups/sumi_backup_${now}_${tag}`,
      totalBytes: 1_660_000,
      manifestSha256: 'a'.repeat(64),
      hasWorkspaceDb: true,
      hasAgentMemoryDb: true,
      integrityOk: true,
      stats: {
        watchlistsCount: 1,
        drawingsCount: 0,
        layoutsCount: 0,
        alertsCount: 0,
        agentLessonsCount: 0,
        chatMessagesCount: webCompanionChatStore.length,
        learnedSkillsCount: 0,
        realTransactionsCount: 0,
        weeklyPlansCount: 0,
        kt01VerdictsCount: 0,
      },
    }
    webBackupSnapshotsStore.unshift(snap)
    return snap
  },

  backupListSnapshots(): SumiBackupSnapshotSummaryDto[] {
    return [...webBackupSnapshotsStore]
  },

  backupMaybeRunAutoDaily(): SumiBackupSnapshotSummaryDto | null {
    const latest = webBackupSnapshotsStore[0]
    if (latest && Date.now() - latest.createdAtMs < 86_400_000) {
      return null
    }
    const created = this.backupCreateFullSnapshot('auto_daily')
    let autoSeen = 0
    for (let i = 0; i < webBackupSnapshotsStore.length; i++) {
      if (webBackupSnapshotsStore[i]?.tag === 'auto_daily') {
        autoSeen += 1
        if (autoSeen > 7) {
          webBackupSnapshotsStore.splice(i, 1)
          i -= 1
        }
      }
    }
    return created
  },

  backupRestoreSnapshot(snapshotId: string) {
    const target = webBackupSnapshotsStore.find((s) => s.snapshotId === snapshotId)
    const preRestore = this.backupCreateFullSnapshot('pre_restore')
    return {
      restoredSnapshotId: snapshotId,
      preRestoreSnapshotId: preRestore.snapshotId,
      restoredWorkspaceDb: true,
      restoredAgentMemoryDb: true,
      restoredFilesCount: 2,
      manifestSha256: target?.manifestSha256 ?? 'a'.repeat(64),
      stats: target?.stats ?? preRestore.stats,
    }
  },

  loadBootstrap(): WorkspaceBootstrapResponse {
    return {
      settings: lsGet<Record<string, unknown> | null>('sumi_ws_settings', null),
      layouts: lsGet<SavedLayoutRecord[]>('sumi_ws_layouts', []),
      watchlists: lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS),
      alerts: lsGet<PriceAlertRecord[]>('sumi_ws_alerts', []),
    }
  },

  saveSettings(settings: Record<string, unknown>) {
    lsSet('sumi_ws_settings', settings)
  },

  getDrawings(ticker: string): SavedDrawingRecord[] {
    return lsGet<SavedDrawingRecord[]>(`sumi_drawings_${ticker}`, [])
  },

  upsertDrawing(d: SavedDrawingRecord) {
    const list = this.getDrawings(d.ticker).filter((x) => x.id !== d.id)
    list.push(d)
    lsSet(`sumi_drawings_${d.ticker}`, list)
  },

  deleteDrawing(ticker: string, id: string) {
    const list = this.getDrawings(ticker).filter((x) => x.id !== id)
    lsSet(`sumi_drawings_${ticker}`, list)
  },

  clearDrawings(ticker: string) {
    lsSet(`sumi_drawings_${ticker}`, [])
  },

  getPaneIndicators(slotId: string): SavedIndicatorSpec[] {
    return lsGet<SavedIndicatorSpec[]>(`sumi_inds_${slotId}`, [])
  },

  savePaneIndicators(slotId: string, inds: SavedIndicatorSpec[]) {
    lsSet(`sumi_inds_${slotId}`, inds)
  },

  saveLayout(id: string, name: string, layoutJson: Record<string, unknown>): SavedLayoutRecord {
    const rec: SavedLayoutRecord = { id, name, layoutJson, updatedAtMs: Date.now() }
    const list = lsGet<SavedLayoutRecord[]>('sumi_ws_layouts', []).filter((x) => x.id !== id)
    list.unshift(rec)
    lsSet('sumi_ws_layouts', list)
    return rec
  },

  deleteLayout(id: string) {
    lsSet('sumi_ws_layouts', lsGet<SavedLayoutRecord[]>('sumi_ws_layouts', []).filter((x) => x.id !== id))
  },

  createWatchlist(id: string, name: string): WatchlistGroup {
    const list = lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS)
    const group: WatchlistGroup = { id, name, tickers: [], sortOrder: list.length }
    list.push(group)
    lsSet('sumi_ws_watchlists', list)
    return group
  },

  deleteWatchlist(id: string) {
    lsSet('sumi_ws_watchlists', lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS).filter((w) => w.id !== id))
  },

  addWatchlistSymbol(watchlistId: string, ticker: string) {
    const list = lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS).map((w) =>
      w.id === watchlistId && !w.tickers.includes(ticker) ? { ...w, tickers: [...w.tickers, ticker] } : w,
    )
    lsSet('sumi_ws_watchlists', list)
  },

  removeWatchlistSymbol(watchlistId: string, ticker: string) {
    const list = lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS).map((w) =>
      w.id === watchlistId ? { ...w, tickers: w.tickers.filter((t) => t !== ticker) } : w,
    )
    lsSet('sumi_ws_watchlists', list)
  },

  renameWatchlist(id: string, name: string) {
    const list = lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS).map((w) =>
      w.id === id ? { ...w, name: name.trim() } : w,
    )
    lsSet('sumi_ws_watchlists', list)
  },

  reorderWatchlistSymbols(watchlistId: string, tickers: string[]) {
    const list = lsGet<WatchlistGroup[]>('sumi_ws_watchlists', DEFAULT_WATCHLISTS).map((w) =>
      w.id === watchlistId ? { ...w, tickers } : w,
    )
    lsSet('sumi_ws_watchlists', list)
  },

  listSymbolFlags() {
    return lsGet<Array<{ ticker: string; color: string; updatedAtMs: number }>>('sumi_symbol_flags', [])
  },

  setSymbolFlag(ticker: string, color: string) {
    const rec = { ticker: ticker.trim().toUpperCase(), color: color.trim().toLowerCase(), updatedAtMs: Date.now() }
    const next = this.listSymbolFlags().filter((f) => f.ticker !== rec.ticker)
    next.push(rec)
    lsSet('sumi_symbol_flags', next)
    return rec
  },

  clearSymbolFlag(ticker: string) {
    const up = ticker.trim().toUpperCase()
    lsSet(
      'sumi_symbol_flags',
      this.listSymbolFlags().filter((f) => f.ticker !== up),
    )
  },

  replayStartRandomBlindDrill(interval: IntervalKey = '1D'): ReplaySnapshotResponse {
    const pick = CURATED_SYMBOLS[Math.floor(Math.random() * 10)] ?? CURATED_SYMBOLS[0]
    const raw = generateSeries(pick.ticker, interval, 240)
    const cutIdx = 150
    const cutClose = raw[cutIdx]?.close || 100
    const scale = 100 / cutClose
    const scaled = raw.map((b) => ({
      ...b,
      open: Number((b.open * scale).toFixed(2)),
      high: Number((b.high * scale).toFixed(2)),
      low: Number((b.low * scale).toFixed(2)),
      close: Number((b.close * scale).toFixed(2)),
    }))
    const alias = `MÃ ẨN #${1000 + Math.floor(Math.random() * 9000)}`
    webReplay = { ticker: alias, interval, bars: scaled, cursor: cutIdx, speed: 1 }
    return {
      active: true,
      status: 'Paused',
      ticker: alias,
      interval,
      trackedIntervals: [interval],
      cursorIndex: cutIdx,
      totalBars: scaled.length,
      cutoffTimestampMs: scaled[cutIdx]?.timestamp ?? null,
      speedMultiplier: 1,
      visibleBars: scaled.slice(0, cutIdx + 1),
      steppedBar: null,
      cutoffBar: scaled[cutIdx] ?? null,
      prevCutoffClose: scaled[cutIdx - 1]?.close ?? null,
      vnBand: null,
      broker: null,
      blindDrill: {
        enabled: true,
        aliasCode: alias,
        priceScale: scale,
        revealed: false,
        realTicker: '',
        cutDate: '',
      },
    }
  },

  replayStartCampaignBlindDrill(
    ticker: string,
    anchorTimestampMs: number,
    stepBackOneBar = true,
    interval: IntervalKey = '1D',
  ): ReplaySnapshotResponse {
    const raw = generateSeries(ticker, interval, 320)
    const targetMs =
      Math.abs(anchorTimestampMs) < 100_000_000_000 ? anchorTimestampMs * 1000 : anchorTimestampMs
    let matchedIdx = raw.findIndex((b) => b.timestamp >= targetMs)
    if (matchedIdx < 0) matchedIdx = Math.max(150, raw.length - 40)
    const cutIdx = Math.max(20, Math.min(raw.length - 5, stepBackOneBar ? matchedIdx - 1 : matchedIdx))
    const cutClose = raw[cutIdx]?.close || 100
    const scale = 100 / cutClose
    const scaled = raw.map((b) => ({
      ...b,
      open: Number((b.open * scale).toFixed(2)),
      high: Number((b.high * scale).toFixed(2)),
      low: Number((b.low * scale).toFixed(2)),
      close: Number((b.close * scale).toFixed(2)),
    }))
    const alias = `MÃ ẨN #${1000 + Math.floor(Math.random() * 9000)}`
    webReplay = { ticker: alias, interval, bars: scaled, cursor: cutIdx, speed: 1 }
    return {
      active: true,
      status: 'Paused',
      ticker: alias,
      interval,
      trackedIntervals: [interval],
      cursorIndex: cutIdx,
      totalBars: scaled.length,
      cutoffTimestampMs: scaled[cutIdx]?.timestamp ?? null,
      speedMultiplier: 1,
      visibleBars: scaled.slice(0, cutIdx + 1),
      steppedBar: null,
      cutoffBar: scaled[cutIdx] ?? null,
      prevCutoffClose: scaled[cutIdx - 1]?.close ?? null,
      vnBand: null,
      broker: null,
      blindDrill: {
        enabled: true,
        aliasCode: alias,
        priceScale: scale,
        revealed: false,
        realTicker: '',
        cutDate: '',
      },
    }
  },

  replayRevealBlindDrill(): ReplaySnapshotResponse {
    const prevAlias = webReplay?.ticker ?? 'MÃ ẨN'
    if (webReplay) {
      webReplay.ticker = 'HOSE:FPT'
    }
    return {
      active: Boolean(webReplay),
      status: 'Paused',
      ticker: 'HOSE:FPT',
      interval: webReplay?.interval ?? '1D',
      cursorIndex: webReplay?.cursor ?? 0,
      totalBars: webReplay?.bars.length ?? 0,
      cutoffTimestampMs: webReplay?.bars[webReplay.cursor]?.timestamp ?? null,
      speedMultiplier: webReplay?.speed ?? 1,
      visibleBars: webReplay ? webReplay.bars.slice(0, webReplay.cursor + 1) : [],
      steppedBar: null,
      broker: null,
      blindDrill: {
        enabled: true,
        aliasCode: prevAlias,
        priceScale: 1,
        revealed: true,
        realTicker: 'HOSE:FPT',
        cutDate: new Date().toISOString().slice(0, 10),
      },
    }
  },

  createAlert(ticker: string, condition: string, targetPrice: number, message: string): PriceAlertRecord {
    const rec: PriceAlertRecord = {
      id: `alert_${Date.now()}`,
      ticker,
      condition,
      targetPrice,
      message,
      status: 'armed',
      createdAtMs: Date.now(),
      triggeredAtMs: null,
    }
    const list = lsGet<PriceAlertRecord[]>('sumi_ws_alerts', [])
    list.unshift(rec)
    lsSet('sumi_ws_alerts', list)
    return rec
  },

  toggleAlert(id: string, status: string) {
    const list = lsGet<PriceAlertRecord[]>('sumi_ws_alerts', []).map((a) => (a.id === id ? { ...a, status } : a))
    lsSet('sumi_ws_alerts', list)
  },

  deleteAlert(id: string) {
    lsSet('sumi_ws_alerts', lsGet<PriceAlertRecord[]>('sumi_ws_alerts', []).filter((a) => a.id !== id))
  },

  replayStart(ticker: string, interval: IntervalKey, cutTimestampMs?: number | null): ReplaySnapshotResponse {
    const bars = generateSeries(ticker, interval, 480)
    let cursor = Math.max(20, bars.length - 60)
    if (cutTimestampMs != null) {
      let cut = 1
      for (let i = 0; i < bars.length; i++) {
        if (bars[i].timestamp <= cutTimestampMs) cut = i
        else break
      }
      cursor = Math.max(1, Math.min(bars.length - 1, cut))
    }
    webReplay = { ticker, interval, bars, cursor, speed: 1 }
    return {
      active: true,
      status: 'Paused',
      ticker,
      interval,
      cursorIndex: cursor,
      totalBars: bars.length,
      cutoffTimestampMs: bars[cursor].timestamp,
      speedMultiplier: 1,
      visibleBars: bars.slice(0, cursor + 1),
      steppedBar: null,
      broker: this.brokerState(ticker, interval),
    }
  },

  replayJump(targetTimestampMs: number): ReplaySnapshotResponse {
    if (!webReplay) throw new Error('Replay chưa khởi động')
    let cut = 1
    for (let i = 0; i < webReplay.bars.length; i++) {
      if (webReplay.bars[i].timestamp <= targetTimestampMs) cut = i
      else break
    }
    webReplay.cursor = Math.max(1, Math.min(webReplay.bars.length - 1, cut))
    return {
      active: true,
      status: webReplay.cursor >= webReplay.bars.length - 1 ? 'Completed' : 'Paused',
      ticker: webReplay.ticker,
      interval: webReplay.interval,
      cursorIndex: webReplay.cursor,
      totalBars: webReplay.bars.length,
      cutoffTimestampMs: webReplay.bars[webReplay.cursor].timestamp,
      speedMultiplier: webReplay.speed,
      visibleBars: webReplay.bars.slice(0, webReplay.cursor + 1),
      steppedBar: null,
      broker: this.brokerState(webReplay.ticker, webReplay.interval),
    }
  },

  replayStep(delta: number): ReplaySnapshotResponse {
    if (!webReplay) throw new Error('Replay chưa khởi động')
    const prev = webReplay.cursor
    webReplay.cursor = Math.max(1, Math.min(webReplay.bars.length - 1, webReplay.cursor + delta))
    const stepped = delta === 1 && webReplay.cursor === prev + 1 ? webReplay.bars[webReplay.cursor] : null
    return {
      active: true,
      status: webReplay.cursor >= webReplay.bars.length - 1 ? 'Completed' : 'Paused',
      ticker: webReplay.ticker,
      interval: webReplay.interval,
      cursorIndex: webReplay.cursor,
      totalBars: webReplay.bars.length,
      cutoffTimestampMs: webReplay.bars[webReplay.cursor].timestamp,
      speedMultiplier: webReplay.speed,
      visibleBars: stepped ? [] : webReplay.bars.slice(0, webReplay.cursor + 1),
      steppedBar: stepped,
      broker: this.brokerState(webReplay.ticker, webReplay.interval),
    }
  },

  replayStop() {
    webReplay = null
  },

  brokerState(ticker: string, interval: IntervalKey): BrokerStateSnapshot {
    const res = this.resolveSymbol(ticker)
    const replayBar =
      webReplay && webReplay.ticker === ticker && webReplay.interval === interval
        ? webReplay.bars[webReplay.cursor]
        : null
    const mark = replayBar?.close ?? res.lastPrice ?? 100000
    const unreal = webBrokerPos ? (mark - webBrokerPos.avg_entry_price) * webBrokerPos.quantity : 0
    const equity = webBrokerCash + unreal
    const nowSec = replayBar ? Math.floor(replayBar.timestamp / 1000) : Math.floor(Date.now() / 1000)
    const sellable = webBrokerLots.filter((l) => nowSec >= l.sellable_at_timestamp).reduce((a, b) => a + b.remaining_qty, 0)
    const totalHeld = webBrokerLots.reduce((a, b) => a + b.remaining_qty, 0)
    return {
      ticker,
      interval,
      venue: res.symbolInfo.exchange,
      boardLot: ['HOSE', 'HNX', 'UPCOM'].includes(res.symbolInfo.exchange) ? 100 : 1,
      allowsShort: !['HOSE', 'HNX', 'UPCOM'].includes(res.symbolInfo.exchange),
      enforceVnT2LotLock: ['HOSE', 'HNX', 'UPCOM'].includes(res.symbolInfo.exchange),
      markPrice: mark,
      markTimestampMs: Date.now(),
      vnBand: res.vnBand,
      config: {
        initial_cash: webBrokerInitialCash,
        commission_bps: 15,
        tax_sell_bps: 10,
        slippage_bps: 2,
        contract_multiplier: 1,
        initial_margin_pct: 100,
        max_leverage: 1,
        allow_short: false,
        enforce_vn_t2_lot_lock: true,
        venue: res.symbolInfo.exchange,
        base_timeframe_secs: 86400,
      },
      metrics: {
        cash_balance: webBrokerCash,
        unrealized_pnl: unreal,
        equity,
        net_pnl: equity - webBrokerInitialCash,
        return_pct: ((equity - webBrokerInitialCash) / Math.max(1, webBrokerInitialCash)) * 100,
        max_drawdown_pct: 0,
        pending_order_count: webBrokerOrders.filter((o) => o.order.status === 'Pending').length,
        fill_count: webBrokerOrders.filter((o) => o.order.status === 'Filled').length,
        closed_trade_count: webBrokerClosed.length,
        win_count: webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length,
        loss_count: webBrokerClosed.filter((t) => t.trade.net_pnl < 0).length,
        breakeven_count: 0,
        win_rate_pct: webBrokerClosed.length ? (webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length / webBrokerClosed.length) * 100 : 0,
        avg_return_pct: 0,
        profit_factor: null,
        net_r_multiple: 0,
        avg_r_multiple: null,
        expectancy_pnl: null,
      },
      openPosition: webBrokerPos,
      orders: webBrokerOrders,
      fifoSummary: {
        venue: res.symbolInfo.exchange,
        as_of_timestamp: nowSec,
        lots: webBrokerLots,
        total_held_qty: totalHeld,
        sellable_qty: sellable,
        locked_t2_qty: totalHeld - sellable,
        earliest_unlock_timestamp: webBrokerLots.find((l) => nowSec < l.sellable_at_timestamp)?.sellable_at_timestamp ?? null,
        unsettled_sell_violation_qty: 0,
      },
      closedTrades: webBrokerClosed,
      replayLinked: Boolean(webReplay),
    }
  },

  submitPaperOrder(input: SubmitPaperOrderInput): BrokerStateSnapshot {
    const snap = this.brokerState(input.ticker, input.interval as IntervalKey)
    if (snap.boardLot === 100 && input.quantity % 100 !== 0) {
      throw new Error(`Sàn ${snap.venue}: khối lượng phải là bội số lô chẵn 100 cổ phiếu`)
    }
    const price = input.vnOrderType === 'LO' ? (input.price ?? snap.markPrice) : snap.markPrice
    if (input.vnOrderType === 'LO' && snap.vnBand) {
      if (price > snap.vnBand.ceiling || price < snap.vnBand.floor) {
        throw new Error(`Giá đặt nằm ngoài biên độ trần/sàn [${snap.vnBand.floor} — ${snap.vnBand.ceiling}]`)
      }
    }
    const id = webNextId++
    const isMarket = ['MP', 'ATO', 'ATC'].includes(input.vnOrderType)
    const nowMs = Date.now()
    const nowSec = Math.floor(nowMs / 1000)
    webBrokerOrders = [
      {
        order: {
          id,
          side: input.side === 'BUY' ? 'Buy' : 'Sell',
          kind: isMarket ? 'Market' : { Limit: { limit_price: price } },
          quantity: input.quantity,
          stop_loss: input.stopLoss ?? null,
          take_profit: input.takeProfit ?? null,
          submitted_base_index: 0,
          submitted_timestamp: nowSec,
          status: isMarket ? 'Filled' : 'Pending',
          filled_price: isMarket ? price : null,
          filled_timestamp: isMarket ? nowSec : null,
        },
        vnOrderType: input.vnOrderType,
        submittedTimestampMs: nowMs,
        filledTimestampMs: isMarket ? nowMs : null,
      },
      ...webBrokerOrders,
    ]
    if (isMarket && input.side === 'BUY') {
      // Match sumi-core accounting: cash_balance tracks realized equity ledger (deduct fill fee;
      // equity = cash_balance + unrealized_pnl). Available buying power subtracts open notional in UI.
      webBrokerCash -= price * input.quantity * 0.0015
      const prevQty = webBrokerPos?.quantity ?? 0
      const newQty = prevQty + input.quantity
      const avg = webBrokerPos ? (webBrokerPos.avg_entry_price * prevQty + price * input.quantity) / newQty : price
      webBrokerPos = {
        side: 'Long',
        quantity: newQty,
        avg_entry_price: avg,
        contract_multiplier: 1,
        opened_timestamp: nowSec,
        opened_base_index: 0,
        stop_loss: input.stopLoss ?? null,
        take_profit: input.takeProfit ?? null,
        initial_stop_loss: input.stopLoss ?? null,
        initial_risk_amount: null,
        had_initial_sl_at_open: Boolean(input.stopLoss),
      }
      webBrokerLots.push({
        lot_id: id,
        buy_fill_id: id,
        buy_base_index: 0,
        buy_timestamp: nowSec,
        buy_price: price,
        initial_qty: input.quantity,
        remaining_qty: input.quantity,
        sellable_at_timestamp: nowSec + 2 * 86400,
      })
    }
    return this.brokerState(input.ticker, input.interval as IntervalKey)
  },

  cancelPaperOrder(ticker: string, interval: IntervalKey, orderId: number): BrokerStateSnapshot {
    webBrokerOrders = webBrokerOrders.map((item) =>
      item.order.id === orderId && item.order.status === 'Pending'
        ? { ...item, order: { ...item.order, status: 'Cancelled' } }
        : item,
    )
    return this.brokerState(ticker, interval)
  },

  modifyPaperOrder(
    ticker: string,
    interval: IntervalKey,
    orderId: number,
    newPrice: number,
  ): BrokerStateSnapshot {
    webBrokerOrders = webBrokerOrders.map((item) => {
      if (item.order.id !== orderId || item.order.status !== 'Pending') return item
      const kind =
        typeof item.order.kind === 'object' && 'Stop' in item.order.kind
          ? { Stop: { stop_price: newPrice } }
          : { Limit: { limit_price: newPrice } }
      return { ...item, order: { ...item.order, kind } }
    })
    return this.brokerState(ticker, interval)
  },

  updatePositionBrackets(
    ticker: string,
    interval: IntervalKey,
    stopLoss: number | null,
    takeProfit: number | null,
  ): BrokerStateSnapshot {
    if (webBrokerPos) {
      webBrokerPos = {
        ...webBrokerPos,
        stop_loss: stopLoss,
        take_profit: takeProfit,
      }
    }
    return this.brokerState(ticker, interval)
  },

  flattenPaperPosition(ticker: string, interval: IntervalKey): BrokerStateSnapshot {
    const snap = this.brokerState(ticker, interval)
    if (webBrokerPos) {
      const nowSec = Math.floor(Date.now() / 1000)
      if (snap.enforceVnT2LotLock && snap.fifoSummary.sellable_qty <= 0) {
        throw new Error('Cổ phiếu đang khóa thanh toán VSD T+2 (về tài khoản 13:00 ICT) — chưa khả dụng để bán')
      }
      const mark = snap.markPrice
      const gross = (mark - webBrokerPos.avg_entry_price) * webBrokerPos.quantity
      const fee = mark * webBrokerPos.quantity * 0.0025
      webBrokerCash += gross - fee
      const id = webNextId++
      webBrokerClosed = [
        {
          trade: {
            trade_id: id,
            side: webBrokerPos.side,
            quantity: webBrokerPos.quantity,
            entry_price: webBrokerPos.avg_entry_price,
            exit_price: mark,
            entry_base_index: 0,
            exit_base_index: 1,
            entry_timestamp: webBrokerPos.opened_timestamp,
            exit_timestamp: nowSec,
            exit_reason: 'ManualFlatten',
            initial_stop_loss: webBrokerPos.initial_stop_loss,
            had_initial_sl_at_open: webBrokerPos.had_initial_sl_at_open,
            gross_pnl: gross,
            total_fees: fee,
            net_pnl: gross - fee,
            return_pct: ((mark - webBrokerPos.avg_entry_price) / webBrokerPos.avg_entry_price) * 100,
            r_multiple: null,
          },
          entryTimestampMs: webBrokerPos.opened_timestamp * 1000,
          exitTimestampMs: nowSec * 1000,
          maePct: -0.8,
          mfePct: 1.4,
          setupTag: '',
          mistakeTag: '',
          note: '',
        },
        ...webBrokerClosed,
      ]
      webBrokerPos = null
      webBrokerLots = []
    }
    return this.brokerState(ticker, interval)
  },

  resetPaperAccount(ticker: string, interval: IntervalKey, initialCash = 500_000_000): BrokerStateSnapshot {
    webBrokerOrders = []
    webBrokerInitialCash = initialCash
    webBrokerCash = initialCash
    webBrokerPos = null
    webBrokerLots = []
    webBrokerClosed = []
    webNextId = 1
    return this.brokerState(ticker, interval)
  },

  runBacktest(input: StrategyBacktestInput): StrategyBacktestResponse {
    const presetLabels: Record<StrategyBacktestInput['preset'], string> = {
      sumi_v4_pa_vp_vpa:
        'Sumi v4 Chủ Lực · PA Flip-Zone ≤2 Chạm × Rolling VP60 × VPA Tiết Cung (Native BB v4.1)',
      qmv_s1: 'QMV S1 — Hỗ Trợ Cứng + Cạn Cung & Nổ Vol (KT01)',
      qmv_s2: 'QMV S2 — Bắt Đáy An Toàn & Phân Kỳ Đáy (DT1/DT2)',
      qmv_s3: 'QMV S3 — Xu Hướng Mây Ichimoku V7 (6-18-36)',
      qmv_s4: 'QMV S4 — Đồng Pha Chu Kỳ Dòng Tiền T+ & Sóng (Proxy)',
      qmv_s5: 'QMV S5 — Vượt Vùng Tắc Nghẽn & Đỉnh 50 Phiên',
      qmv_s6: 'QMV S6 — Hợp Lưu Đa Trụ Cột QMV (Multi-Gate)',
      qmv_s7: 'QMV S7 — Mua Chỉnh Sóng Đẹp Tụt Dải BB(15, 2) Lần 2',
      qmv_s8: 'QMV S8 — Vượt Nền & Retest Đổi Vai Kháng Cự -> Hỗ Trợ (2A2)',
      pa_s9_medio: 'Medio PA S9 — Đón Kết Thúc Sóng Hồi (CHoCH) Tại Keylevel Vàng',
      pa_s10_tam_hop: 'Tam Hợp S10 — Medio Keylevel × VPA Cạn Cung × Nukida 123BO',
      pa_s11_two_way: 'Phái Sinh S11 — Medio Đa Khung × Nukida 123BO 2 Chiều (T+0)',
      sma_ema: 'SMA/EMA Trend Crossover',
      rsi_mean_rev: 'RSI Mean Reversion',
      macd: 'MACD Momentum',
      bb_squeeze: 'Bollinger Squeeze Breakout',
      donchian_atr: 'Donchian ATR Breakout',
      rsi_bb: 'RSI + Bollinger Confluence',
      custom: input.customRules?.name || 'Tự thiết kế QMV Signal Rules',
    }
    let bars = generateSeries(input.ticker, input.interval as IntervalKey, 480)
    if (input.fromTimestampMs != null && input.toTimestampMs != null && input.fromTimestampMs > input.toTimestampMs) {
      throw new Error("Khoảng thời gian Backtest không hợp lệ: 'Từ ngày' phải nhỏ hơn hoặc bằng 'Đến ngày'")
    }
    if (input.fromTimestampMs != null || input.toTimestampMs != null) {
      bars = bars.filter(
        (b) =>
          (input.fromTimestampMs == null || b.timestamp >= input.fromTimestampMs) &&
          (input.toTimestampMs == null || b.timestamp <= input.toTimestampMs),
      )
    }
    if (bars.length < 30) {
      throw new Error(`Không đủ lịch sử nến trong khoảng thời gian đã chọn cho ${input.ticker} (có ${bars.length} nến, cần >= 30)`)
    }
    const paramSeed =
      (input.fastSma ?? 20) +
      (input.slowEma ?? 50) +
      (input.rsiPeriod ?? 14) +
      (input.macdFast ?? 12) +
      (input.bbPeriod ?? 20) +
      (input.donchianEntry ?? 20)
    const step = Math.max(18, Math.floor(bars.length / 7))
    const hold = Math.max(8, Math.min(26, 12 + (paramSeed % 13)))
    const entryIndices: number[] = []
    for (let idx = Math.min(24, Math.floor(bars.length * 0.1)); idx + hold < bars.length; idx += step) {
      entryIndices.push(idx)
      if (entryIndices.length >= 8) break
    }

    const trades = entryIndices.map((idx, k) => {
      const entry = bars[idx]
      const exitIdx = Math.min(bars.length - 1, idx + hold)
      const exit = bars[exitIdx]
      const isShort = input.direction === 'short' || (input.direction === 'both' && k % 2 === 1)
      const ret = isShort
        ? ((entry.close - exit.close) / entry.close) * 100
        : ((exit.close - entry.close) / entry.close) * 100
      const qty = Math.max(100, Math.floor((input.initialCash * 0.85) / Math.max(1, entry.close) / 100) * 100)
      const grossPnl = (isShort ? entry.close - exit.close : exit.close - entry.close) * qty
      return {
        tradeId: k + 1,
        side: isShort ? 'SHORT' : 'LONG',
        quantity: qty,
        entryBarIndex: idx,
        exitBarIndex: exitIdx,
        entryTimestampMs: entry.timestamp,
        exitTimestampMs: exit.timestamp,
        entryPrice: entry.close,
        exitPrice: exit.close,
        barsHeld: exitIdx - idx,
        grossPnl,
        netPnl: grossPnl * 0.996,
        returnPct: ret,
        rMultiple: ret / 3.5,
        maePct: -Math.abs(ret * 0.45 + 1.1),
        mfePct: Math.abs(ret) + 2.2,
        exitReason: ret >= 0 ? 'TP' : 'SL',
      }
    })

    const totalNetPnl = trades.reduce((acc, t) => acc + t.netPnl, 0)
    const totalRetPct = input.initialCash > 0 ? (totalNetPnl / input.initialCash) * 100 : 0
    const equityCurve = bars.map((b, i) => {
      const progress = i / Math.max(1, bars.length - 1)
      const eq = input.initialCash + totalNetPnl * progress + Math.sin(i / 14) * input.initialCash * 0.025
      return {
        barIndex: i,
        timestampMs: b.timestamp,
        equity: eq,
        underwaterPct: Math.min(0, Math.sin(i / 14) * 4.5 - 1.5),
      }
    })
    const winners = trades.filter((t) => t.netPnl > 0)
    const losers = trades.filter((t) => t.netPnl <= 0)
    const sumWin = winners.reduce((a, b) => a + b.netPnl, 0)
    const sumLoss = Math.abs(losers.reduce((a, b) => a + b.netPnl, 0))
    const totalFeesAndTax = Math.abs(totalNetPnl) * 0.04 + 850_000
    const grossProfitBeforeCosts = totalNetPnl + totalFeesAndTax
    const costToGrossEdgePct =
      grossProfitBeforeCosts > 1e-9 ? (totalFeesAndTax / grossProfitBeforeCosts) * 100 : null

    return {
      ticker: input.ticker,
      interval: input.interval,
      presetLabel: presetLabels[input.preset] ?? 'SMA/EMA Trend Crossover',
      barCount: bars.length,
      tearsheet: {
        initial_cash: input.initialCash,
        final_cash: input.initialCash + totalNetPnl,
        final_equity: input.initialCash + totalNetPnl,
        realized_net_profit: totalNetPnl,
        total_return_abs: totalNetPnl,
        total_return_pct: totalRetPct,
        cagr_pct: totalRetPct * 0.85,
        max_drawdown_abs: input.initialCash * 0.062,
        max_drawdown_pct: 6.2,
        max_drawdown_duration_bars: 28,
        sharpe_ratio: totalRetPct >= 0 ? 1.54 : -0.45,
        sortino_ratio: totalRetPct >= 0 ? 2.12 : -0.62,
        calmar_ratio: totalRetPct / 6.2,
        num_trades: trades.length,
        num_winners: winners.length,
        num_losers: losers.length,
        num_breakeven: 0,
        win_rate_pct: trades.length ? (winners.length / trades.length) * 100 : 0,
        profit_factor: sumLoss > 0 ? sumWin / sumLoss : winners.length > 0 ? 3.5 : 0,
        expectancy_net: trades.length ? totalNetPnl / trades.length : 0,
        avg_trade_return_pct: trades.length ? trades.reduce((a, b) => a + b.returnPct, 0) / trades.length : 0,
        avg_win_pct: winners.length ? winners.reduce((a, b) => a + b.returnPct, 0) / winners.length : 0,
        avg_loss_pct: losers.length ? losers.reduce((a, b) => a + b.returnPct, 0) / losers.length : 0,
        avg_bars_held: hold,
        avg_r_multiple: 1.18,
        exposure_pct: 44.5,
        total_fees_and_tax: totalFeesAndTax,
        low_sample_warning: trades.length < 15,
        gross_profit_before_costs: grossProfitBeforeCosts,
        cost_to_gross_edge_pct: costToGrossEdgePct,
        deflated_sharpe_prob_pct: totalRetPct >= 0 ? 86.4 : 14.2,
      },
      inSampleTearsheet: null,
      outOfSampleTearsheet: null,
      robustness: 'Robust',
      equityCurve,
      trades,
      mfeOptimalR: {
        sampleSize: trades.length,
        optimalTargetR: 2.5,
        maxExpectedNetR: 0.62,
        medianMfeR: 2.3,
        rows: [1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0].map((targetR) => {
          const hitRatePct = Math.max(8, 78 - targetR * 7.2)
          return {
            targetR,
            hitCount: Math.round((trades.length * hitRatePct) / 100),
            hitRatePct,
            expectedNetR: (hitRatePct / 100) * targetR - (1 - hitRatePct / 100),
          }
        }),
      },
    }
  },

  runWfo(input: StrategyBacktestInput): WalkForwardResponse {
    const bt = this.runBacktest(input)
    const oosRet = bt.tearsheet.total_return_pct
    const illusionRet = oosRet > 0 ? oosRet * 1.28 : 8.5
    const illusionCurve = bt.equityCurve.map((pt, idx) => {
      const progress = bt.equityCurve.length > 1 ? idx / (bt.equityCurve.length - 1) : 1
      return {
        ...pt,
        equity: pt.equity * (1 + 0.08 * progress),
      }
    })
    return {
      ticker: input.ticker,
      interval: input.interval,
      totalBars: bt.barCount,
      profitableFolds: 3,
      foldCount: 4,
      wfePct: 76.4,
      paramStabilityPct: 75.0,
      verdict: 'RobustOutOfSample',
      verdictLabel: 'WFO ROBUST',
      stitchedOosTearsheet: bt.tearsheet,
      stitchedOosCurve: bt.equityCurve,
      folds: [],
      fullWindowBestIsCurve: illusionCurve,
      fullWindowIllusionReturnPct: illusionRet,
      returnDegradationPct:
        illusionRet > 0 ? ((illusionRet - oosRet) / Math.abs(illusionRet)) * 100 : null,
      plateau: {
        total_variants: 12,
        profitable_variants: 9,
        profitable_variants_pct: 75.0,
        median_return_pct: Math.max(2.4, oosRet * 0.85),
        best_return_pct: illusionRet,
        plateau_passed: true,
      },
    }
  },

  runParameterSweep(input: StrategyBacktestInput, rankingMetric = 'sharpe'): ParameterSweepResponseDto {
    const bt = this.runBacktest(input)
    const baseRet = bt.tearsheet.total_return_pct
    const offsets = [4.2, 3.1, 2.4, 1.8, 1.1, 0.5, -0.3, -1.2, 2.0, 0.9, -2.4, 1.5]
    const variants = offsets
      .map((off, idx) => {
        const ret = baseRet + off
        return {
          rank: idx + 1,
          label: `Variant #${idx + 1} (${off >= 0 ? '+' : ''}${off.toFixed(1)}%)`,
          config: {},
          tearsheet: {
            ...bt.tearsheet,
            total_return_pct: ret,
            deflated_sharpe_prob_pct: Math.max(5, Math.min(99, (bt.tearsheet.deflated_sharpe_prob_pct ?? 70) - 8)),
          },
          in_sample_return_pct: ret * 0.72,
          out_of_sample_return_pct: ret * 0.28,
          robustness: ret > 0 ? 'Robust' : 'Degraded',
        }
      })
      .sort((a, b) => b.tearsheet.total_return_pct - a.tearsheet.total_return_pct)
      .map((v, i) => ({ ...v, rank: i + 1 }))
    const sortedAsc = variants.map((v) => v.tearsheet.total_return_pct).sort((a, b) => a - b)
    const profCount = sortedAsc.filter((r) => r > 0).length
    const profPct = (profCount / 12) * 100
    const medianRet = 0.5 * (sortedAsc[5] + sortedAsc[6])
    return {
      ticker: input.ticker,
      interval: input.interval,
      presetLabel: bt.presetLabel,
      rankingLabel: rankingMetric,
      variants,
      plateau: {
        total_variants: 12,
        profitable_variants: profCount,
        profitable_variants_pct: profPct,
        median_return_pct: medianRet,
        best_return_pct: sortedAsc[11],
        plateau_passed: profPct >= 65 && medianRet > 0,
      },
    }
  },

  runMonteCarlo(input: StrategyBacktestInput): MonteCarloResponse {
    return {
      simulations: 1000,
      seed: 202615,
      sampleCount: 30,
      horizonSteps: 30,
      validity: 'Valid',
      lowSampleWarning: false,
      statusReason: 'OK',
      metrics: {
        terminal_equity: {
          p5: input.initialCash * 0.94,
          p25: input.initialCash * 1.11,
          p50: input.initialCash * 1.24,
          p75: input.initialCash * 1.38,
          p95: input.initialCash * 1.56,
        },
        terminal_return_pct: { p5: -6, p25: 11, p50: 24, p75: 38, p95: 56 },
        max_drawdown_p50_pct: 7.4,
        max_drawdown_var_95_pct: 15.2,
        max_drawdown_cvar_95_pct: 18.6,
        max_drawdown_var_99_pct: 21.1,
        max_drawdown_cvar_99_pct: 24.0,
        prob_of_profit_pct: 88.4,
        prob_of_loss_pct: 11.6,
        prob_of_ruin_pct: 0.2,
      },
      checkpointEnvelopes: Array.from({ length: 16 }, (_, i) => {
        const f = i / 15
        return {
          p5: input.initialCash * (1 - 0.06 * f),
          p25: input.initialCash * (1 + 0.11 * f),
          p50: input.initialCash * (1 + 0.24 * f),
          p75: input.initialCash * (1 + 0.38 * f),
          p95: input.initialCash * (1 + 0.56 * f),
        }
      }),
    }
  },

  getSignalCatalog(): SignalCatalogItemDto[] {
    return [
      { id: 'health.composite_score', astAlias: 'health_score', labelEn: 'Technical Health Score', labelVi: 'Điểm Sức khỏe Kỹ thuật (4-Family)', description: 'Composite causal health score [-100..+100]', category: 'health', categoryLabel: 'Technical Health', outputType: 'FLOAT', status: 'ACTIVE', warmupBars: 50, qmvRole: 'tier1_flow_context' },
      { id: 'qmv.v2.blackbox_star_4plus', astAlias: 'qmv_bb_4star', labelEn: 'QMV Blackbox >= 4 Stars Improving', labelVi: 'QMV Hộp Đen ≥ 4★ + Tốt Hơn', description: 'Asymmetric QMV Blackbox v2 >= 4 stars', category: 'flow', categoryLabel: 'Order Flow Proxy', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 25, isQmvCore: true, isOhlcvProxy: true, qmvRole: 'tier1_flow_context' },
      { id: 'qmv.vsa_support_dry_up', astAlias: 'qmv_vsa_dry_up', labelEn: 'QMV Support Supply Dry-Up', labelVi: 'QMV — Hỗ Trợ Cứng Cạn Cung (Tiết Cung 2A-2)', description: 'Support dry-up <= 0.75x vol', category: 'vsa', categoryLabel: 'VSA & Supply Dry-Up', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 25, isQmvCore: true, qmvRole: 'tier2_entry_trigger' },
      { id: 'pa.medio_pullback_end_choch', astAlias: 'medio_choch', labelEn: 'Medio PA Pullback Ended CHoCH', labelVi: 'Medio PA — Kết Thúc Sóng Hồi (CHoCH)', description: 'Medio Important Keylevel CHoCH', category: 'structure', categoryLabel: 'Market & Candle Structure', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 15, isQmvCore: true, qmvRole: 'tier2_entry_trigger' },
      { id: 'pa.nukida_123bo_bull_trigger', astAlias: 'nukida_123bo', labelEn: 'Nukida PA 123BO Bullish Breakout', labelVi: 'Nukida PA — Phá Vỡ 123BO Mua + VPA SMA5', description: 'Validated 1-1prime-2-3-BO Long', category: 'pattern', categoryLabel: 'Candlestick & Volatility Patterns', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 20, isQmvCore: true, qmvRole: 'derivatives_only_s11' },
      { id: 'vol.rvol_spike_2x', astAlias: 'vol_2x', labelEn: 'Volume Spike >= 2.0x', labelVi: 'Đột biến Khối lượng >= 2.0x', description: 'Relative volume surge above 2x 20-bar mean', category: 'volume', categoryLabel: 'Relative Volume', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 20, qmvRole: 'tier2_entry_trigger' },
      { id: 'ichi.kumo_breakout', astAlias: 'kumo_brk', labelEn: 'Ichimoku Kumo Breakout', labelVi: 'Phá vỡ Đám mây Ichimoku (Kumo)', description: 'Close breaks above Senkou Span A & B cloud', category: 'ichimoku', categoryLabel: 'Ichimoku Kinko Hyo', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 52, qmvRole: 'tier2_entry_trigger' },
      { id: 'qmv.v2.majority_2of3_bear_div', astAlias: 'qmv_2of3_bear_div', labelEn: 'Majority >=2/3 Bearish Divergence', labelVi: 'Phân Kỳ Đỉnh Đồng Thuận ≥2/3 (RSI/MACD/CCI)', description: 'Causal >=2/3 regular bearish divergence', category: 'divergence', categoryLabel: 'Divergence', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 35, isQmvCore: true, qmvRole: 'tier2_exit_warning' },
      { id: 'qmv.v2.vpa_climax_christmas_tree', astAlias: 'qmv_xmas_climax', labelEn: 'Christmas Tree Buying Climax', labelVi: 'VPA — Cảnh Báo Đỉnh Cây Thông Climax', description: 'Parabolic climax distribution warning', category: 'vsa', categoryLabel: 'VSA', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 25, isQmvCore: true, qmvRole: 'tier2_exit_warning' },
      { id: 'tech.golden_cross', astAlias: 'golden_cross', labelEn: 'SMA20 / EMA50 Golden Cross', labelVi: 'Giao cắt Vàng SMA20/EMA50', description: 'Lagging moving average crossover', category: 'technical', categoryLabel: 'Technical Crossovers', outputType: 'BOOL', status: 'ACTIVE', warmupBars: 50, qmvRole: 'deprecated_anti_pattern' },
    ]
  },

  runScreener(input: StockScreenerInput): StockScreenerResponse {
    const q = (input.searchQuery ?? '').trim().toUpperCase()
    const ex = input.exchangeFilter.toUpperCase()
    const regimeTarget = (input.regimeFilter ?? '').trim().toLowerCase()
    const sgTarget = (input.sectorGroupFilter ?? '').trim().toUpperCase()
    const mtTarget = (input.moneyTierFilter ?? '').trim().toUpperCase()
    const ptTarget = (input.priceTierFilter ?? '').trim().toUpperCase()
    const hideBoCung = Boolean(input.hideBoCung)
    const groups = ['GROUP_1', 'GROUP_2', 'GROUP_3']
    const tiers = ['DT1', 'DT2', 'DT3']

    const allRows = CURATED_SYMBOLS.filter((s) => s.marketType === 'stock')
      .filter((s) => {
        if (ex === 'WATCHLIST') return !input.tickers?.length || input.tickers.includes(s.ticker)
        if (['ALL', 'ALL_VN', 'QMV60', 'QMV30', 'DT1', 'DT2', 'DT3'].includes(ex)) {
          return ['HOSE', 'HNX', 'UPCOM'].includes(s.exchange)
        }
        return s.exchange === ex
      })
      .map((s, idx) => {
        const res = this.resolveSymbol(s.ticker)
        const closePx = res.lastPrice ?? s.basePrice
        const sg = groups[idx % 3]
        const mt = tiers[idx % 3]
        const isBoCung = idx % 11 === 10
        const stars = 2 + (idx % 4)
        return {
          ticker: s.ticker,
          exchange: s.exchange,
          symbol: s.symbol,
          description: s.description,
          lastClose: closePx,
          changePct: res.changePercent ?? 0,
          lastVolume: res.volume ?? 1500000,
          rvol20: 1.1 + ((idx * 37) % 18) / 10,
          rsi14: 42 + ((idx * 19) % 34),
          macdHist: ((idx % 5) - 2) * 120,
          atrPct: 1.8 + ((idx * 7) % 20) / 10,
          regime: idx % 3 === 0 ? 'Uptrend' : idx % 3 === 1 ? 'Recovery' : 'Pullback',
          regimeShort: idx % 3 === 0 ? 'UP' : idx % 3 === 1 ? 'REC' : 'PB',
          healthScore: 35 + ((idx * 23) % 55),
          bullishSignals: 3 + (idx % 6),
          bearishSignals: idx % 3,
          matchedSignals: ['QMV Hộp Đen ≥ 4★ + Tốt Hơn', 'Medio PA — Kết Thúc Sóng Hồi'],
          selectedSignalValue: input.signalId ? 'BULL' : null,
          lastTimestampMs: Date.now(),
          qmvSectorGroup: sg,
          qmvSectorLabel: sg === 'GROUP_1' ? 'Ngân hàng' : sg === 'GROUP_2' ? 'Công nghệ' : 'Điện & Tiện ích',
          moneyTier: mt,
          priceTier: closePx < 10_000 ? 'UNDER_10K' : 'OVER_50K',
          starRating: stars,
          starMomentum: stars >= 4 ? 'Tốt hơn' : 'Ổn định',
          isBoCung,
          boCungScore: isBoCung ? 74 : 18,
          rawUnadjustedClose: closePx,
          isPennyUnder10kRaw: closePx < 10_000,
          safetyPassed: true,
          safetySummary: 'Đạt chuẩn an toàn',
          beneishMScore: -2.48,
          beneishManipulatorRisk: false,
          paMedioTrend: 'UP',
          paNukidaSignal: idx % 4 === 0 ? '123BO_LONG' : null,
          nativeBbStatus:
            idx % 4 === 0 ? 'TienKhoe' : idx % 4 === 1 ? 'TienDuyTri' : idx % 4 === 2 ? 'TienBaoHoa' : 'TienYeu',
          nativeBbEm03: idx % 4 <= 1 ? 0.34 - idx * 0.02 : -0.18,
          nativeBbPriorityScore: Math.max(12, Math.min(96, 86 - (idx % 5) * 14)),
          nativeBbSupplyDryup: idx % 3 === 0,
          nativeBbStealthAccum: idx % 4 === 1,
          nativeBbFomoVeto: idx % 9 === 8,
          tier1FlowGatePass: !isBoCung && idx % 4 <= 1 && idx % 9 !== 8,
        }
      })

    let boCungHiddenCount = 0
    const rows = allRows.filter((r) => {
      if (r.isBoCung && hideBoCung) {
        boCungHiddenCount += 1
        return false
      }
      if (q && !r.symbol.includes(q) && !r.description.toUpperCase().includes(q)) return false
      if (regimeTarget && r.regime.toLowerCase() !== regimeTarget) return false
      if (sgTarget && r.qmvSectorGroup !== sgTarget) return false
      if (mtTarget && r.moneyTier !== mtTarget) return false
      if (ptTarget && r.priceTier !== ptTarget) return false
      if (input.onlyTier1FlowPass && !r.tier1FlowGatePass) return false
      if (input.onlyV4FlipzoneDryup && !(r.tier1FlowGatePass && r.nativeBbSupplyDryup)) return false
      if (input.onlyNativeBbSupplyDryup && !r.nativeBbSupplyDryup) return false
      if (input.onlyNativeBbStealthAccum && !r.nativeBbStealthAccum) return false
      if (input.onlyNativeBbOutflowWarn && !(r.nativeBbStatus === 'TienBaoHoa' || r.nativeBbStatus === 'TienYeu')) {
        return false
      }
      return true
    })

    const cells = groups.flatMap((g) =>
      tiers.map((t) => {
        const sub = allRows.filter((r) => r.qmvSectorGroup === g && r.moneyTier === t)
        const inflowPct = sub.length ? 62 : 0
        return {
          cellId: `${g}_${t}`,
          sectorGroup: g,
          moneyTier: t,
          labelVi: `${g.replace('GROUP_', 'NN')} · ${t}`,
          symbolCount: sub.length,
          activeInflowCount: Math.ceil(sub.length * 0.62),
          inflowPct,
          avgStarRating: 3.6,
          improvingCount: Math.ceil(sub.length * 0.5),
          avgRet5dPct: 2.4,
          flowAccel5d: 8.5,
          heatScore: 28,
          quadrantState: t === 'DT1' ? 'LEADING' : 'IMPROVING',
          topTickers: sub.slice(0, 3).map((x) => x.symbol),
        }
      }),
    )

    return {
      totalCatalogSignals: 135,
      scannedSymbols: allRows.length,
      matchedSymbols: rows.length,
      elapsedMs: 11,
      rows,
      boCungHiddenCount,
      replayLocked: false,
      blindMasked: false,
      recommendedMaxSlots: 4,
      slotNavPct: 12.5,
      vnindexRv20Pct: 14.2,
      pitBreadthAboveSma50Pct: 58.2,
      slotGearReasonVi:
        'Thuận xu hướng chuẩn (4 Slot = 50% NAV): VNINDEX trên SMA20–50 · RV20 14.2% · Độ rộng ≥SMA50 58%',
      marketBreadthBb: {
        evaluatedTimestamp: Math.floor(Date.now() / 1000),
        participatingCount: allRows.length,
        bbs20Pct: 64.5,
        bbs50Pct: 58.2,
        bbs200Pct: 61.0,
        bbs20Slope5d: 6.4,
        mbaInflowPct: 61.5,
        mbzFlowZ50: 62.0,
        saturationWarning: false,
        postDistributionBullTrap: false,
        dt3OverheatWarning: false,
        guardChangeRedAlert: false,
        sentiment: 'BroadExpansion',
        sentimentCode: 'BROAD_EXPANSION',
        sentimentLabelVi: 'Lan tỏa Đồng thuận Sóng tăng',
        exposureCeiling: 'FullThreeThirds',
        exposureCode: '3/3',
        exposureLabelVi: '3/3 Đồng thuận Sóng (Full 3 lô)',
        maxExposurePct: 100,
        headlineVi: 'Lan tỏa Đồng thuận Sóng tăng · BBS20 65% / BBS50 58% · Trần tỷ trọng 3/3',
      },
      nineBallRotation: {
        evaluatedTimestamp: Math.floor(Date.now() / 1000),
        cells,
        pennyCell: {
          cellId: 'PENNY_UNDER_10K',
          sectorGroup: 'ALL',
          moneyTier: 'PENNY',
          labelVi: 'Ô thứ 10 · Trà đá (< 10.000đ)',
          symbolCount: allRows.filter((r) => r.isPennyUnder10kRaw).length,
          activeInflowCount: 0,
          inflowPct: 25,
          avgStarRating: 2.1,
          improvingCount: 0,
          avgRet5dPct: 0.4,
          flowAccel5d: -2.0,
          heatScore: -8,
          quadrantState: 'LAGGING',
          topTickers: [],
        },
        dt1InflowPct: 68,
        dt2InflowPct: 60,
        dt3InflowPct: 45,
        dt3OverheatWarning: false,
        guardChangeRedAlert: false,
        leadingBallId: 'GROUP_1_DT1',
        alertBannerVi: null,
      },
    }
  },

  computeAnalogCone(params: AnalogConeQueryParams): AnalogConeResponseDto {
    const info = makeResolvedSymbol(params.ticker)
    const horizon = Math.max(1, Math.min(20, Math.round(params.horizon ?? 10)))
    const topK = Math.max(10, Math.min(250, Math.round(params.topK ?? 100)))
    const useMkt = params.useMarketContext !== false
    const isVnAsset = ['HOSE', 'HNX', 'UPCOM'].includes(info.exchange)
    const weightProfile = useMkt && isVnAsset ? 'MarketAware' : 'EndogenousOnly'

    if (params.interval !== '1D') {
      return {
        ticker: info.ticker,
        exchange: info.exchange,
        symbol: info.symbol,
        venue: info.exchange,
        interval: String(params.interval),
        supportedInterval: false,
        replayLocked: false,
        asOfTimestampMs: null,
        asOfDate: null,
        anchorClose: null,
        horizon,
        topK,
        weightProfile,
        queryLatencyUs: 0,
        statusMessage: 'AFC hiệu lực trên khung 1D',
        forecast: null,
      }
    }

    const replayActive = Boolean(
      webReplay && webReplay.ticker.toUpperCase() === info.ticker.toUpperCase(),
    )
    let allBars = generateSeries(info.ticker, '1D', 480)
    let cutMs = params.asOfTimestampMs ?? null
    if (replayActive && webReplay) {
      const repCut = webReplay.bars[webReplay.cursor]?.timestamp ?? null
      cutMs = cutMs !== null && repCut !== null ? Math.min(cutMs, repCut) : (repCut ?? cutMs)
    }
    if (cutMs !== null) {
      allBars = allBars.filter((b) => b.timestamp <= cutMs!)
    }

    if (allBars.length <= 65) {
      return {
        ticker: info.ticker,
        exchange: info.exchange,
        symbol: info.symbol,
        venue: info.exchange,
        interval: '1D',
        supportedInterval: true,
        replayLocked: replayActive,
        asOfTimestampMs: allBars[allBars.length - 1]?.timestamp ?? null,
        asOfDate: null,
        anchorClose: allBars[allBars.length - 1]?.close ?? null,
        horizon,
        topK,
        weightProfile,
        queryLatencyUs: 120,
        statusMessage: `Cần tối thiểu 66 phiên lịch sử 1D để mã hóa trạng thái AFC (hiện có ${allBars.length})`,
        forecast: null,
      }
    }

    const snapTick = (p: number): number => {
      if (!isVnAsset || info.market_type === 'index') {
        const sc = Math.pow(10, info.price_precision)
        return Math.round(p * sc) / sc
      }
      const tick = info.exchange === 'HOSE' ? (p < 10_000 ? 10 : p < 50_000 ? 50 : 100) : 100
      return Math.max(tick, Math.round(p / tick) * tick)
    }

    const anchorBar = allBars[allBars.length - 1]
    const anchorClose = snapTick(anchorBar.close)
    const asOfMs = anchorBar.timestamp
    const asOfDate = new Date(asOfMs).toISOString().slice(0, 10)
    const qRet5 = Math.log(anchorBar.close / Math.max(1, allBars[allBars.length - 6].close))
    const qRet20 = Math.log(anchorBar.close / Math.max(1, allBars[allBars.length - 21].close))

    // Gather strictly PIT-settled historical analogs (`settleTs <= asOfMs`) across curated VN equities
    const vnStocks = CURATED_SYMBOLS.filter(
      (s) => s.marketType === 'stock' && ['HOSE', 'HNX', 'UPCOM'].includes(s.exchange),
    )
    const candidates: Array<{
      ticker: string
      symbol: string
      entryTs: number
      dist: number
      bars: OhlcvBar[]
      idx: number
    }> = []

    for (const stock of vnStocks) {
      const sBars = generateSeries(stock.ticker, '1D', 480)
      for (let t = 65; t + horizon < sBars.length; t++) {
        const settleTs = sBars[t + horizon].timestamp
        if (settleTs > asOfMs) break
        if (stock.ticker === info.ticker && t + 20 >= allBars.length) continue
        const r5 = Math.log(sBars[t].close / Math.max(1, sBars[t - 5].close))
        const r20 = Math.log(sBars[t].close / Math.max(1, sBars[t - 20].close))
        const d = Math.hypot((r5 - qRet5) * 28, (r20 - qRet20) * 18)
        candidates.push({
          ticker: stock.ticker,
          symbol: stock.symbol,
          entryTs: sBars[t].timestamp,
          dist: d,
          bars: sBars,
          idx: t,
        })
      }
    }

    candidates.sort((a, b) => a.dist - b.dist)
    const selected = candidates.slice(0, Math.min(topK, candidates.length))
    const medD = selected[Math.floor(selected.length / 2)]?.dist ?? 1
    const scaleD = medD + 1e-4
    const rawW = selected.map((c) => Math.exp((-1.5 * c.dist) / scaleD))
    const sumW = rawW.reduce((a, b) => a + b, 0) || 1
    const weights = rawW.map((w) => w / sumW)

    const bandPct =
      info.market_type === 'index' || !isVnAsset
        ? null
        : info.exchange === 'HOSE'
          ? 0.07
          : info.exchange === 'HNX'
            ? 0.1
            : 0.15

    const pathsClose: number[][] = selected.map(() => new Array<number>(horizon).fill(anchorClose))
    const pathsLow: number[][] = selected.map(() => new Array<number>(horizon).fill(anchorClose))

    for (let j = 0; j < selected.length; j++) {
      const c = selected[j]
      const baseC = c.bars[c.idx].close
      let prevRef = anchorClose
      for (let h = 0; h < horizon; h++) {
        const fut = c.bars[c.idx + 1 + h]
        let simC = anchorClose * (fut.close / baseC)
        let simL = anchorClose * (fut.low / baseC)
        if (bandPct !== null) {
          const tick = info.exchange === 'HOSE' ? (prevRef < 10_000 ? 10 : prevRef < 50_000 ? 50 : 100) : 100
          const ceil = Math.floor((prevRef * (1 + bandPct)) / tick) * tick
          const flr = Math.max(tick, Math.ceil((prevRef * (1 - bandPct)) / tick) * tick)
          simC = Math.min(ceil, Math.max(flr, snapTick(simC)))
          simL = Math.min(simC, Math.max(flr, snapTick(simL)))
        } else {
          simC = snapTick(simC)
          simL = Math.min(simC, snapTick(simL))
        }
        pathsClose[j][h] = simC
        pathsLow[j][h] = simL
        prevRef = simC
      }
    }

    const quantileAt = (vals: number[], q: number): number => {
      const pairs = vals.map((v, idx) => ({ v, w: weights[idx] })).sort((a, b) => a.v - b.v)
      let cum = 0
      for (const p of pairs) {
        cum += p.w
        if (cum >= q) return p.v
      }
      return pairs[pairs.length - 1]?.v ?? anchorClose
    }

    let cumFloorRef = anchorClose
    let cumCeilRef = anchorClose
    const steps: AnalogConeStepDto[] = []

    for (let h = 0; h < horizon; h++) {
      if (bandPct !== null) {
        const tickF = info.exchange === 'HOSE' ? (cumFloorRef < 10_000 ? 10 : cumFloorRef < 50_000 ? 50 : 100) : 100
        const tickC = info.exchange === 'HOSE' ? (cumCeilRef < 10_000 ? 10 : cumCeilRef < 50_000 ? 50 : 100) : 100
        cumFloorRef = Math.max(tickF, Math.ceil((cumFloorRef * (1 - bandPct)) / tickF) * tickF)
        cumCeilRef = Math.max(cumFloorRef, Math.floor((cumCeilRef * (1 + bandPct)) / tickC) * tickC)
      }
      const col = pathsClose.map((p) => p[h])
      const rawQs = [0.1, 0.25, 0.5, 0.75, 0.9].map((q) => snapTick(quantileAt(col, q)))
      for (let qi = 0; qi < 5; qi++) {
        if (bandPct !== null) {
          rawQs[qi] = Math.min(cumCeilRef, Math.max(cumFloorRef, rawQs[qi]))
        }
        if (qi > 0 && rawQs[qi] < rawQs[qi - 1]) rawQs[qi] = rawQs[qi - 1]
      }
      const [p10, p25, p50, p75, p90] = rawQs
      steps.push({
        step: h + 1,
        projectedTimestampMs: asOfMs + (h + 1) * 86_400_000,
        p10,
        p25,
        p50,
        p75,
        p90,
        p10RetPct: ((p10 / anchorClose) - 1) * 100,
        p25RetPct: ((p25 / anchorClose) - 1) * 100,
        p50RetPct: ((p50 / anchorClose) - 1) * 100,
        p75RetPct: ((p75 / anchorClose) - 1) * 100,
        p90RetPct: ((p90 / anchorClose) - 1) * 100,
        cumulativeFloor: bandPct !== null ? cumFloorRef : null,
        cumulativeCeiling: bandPct !== null ? cumCeilRef : null,
      })
    }

    let winW = 0
    let gain3W = 0
    let tail6W = 0
    let meanRet = 0
    for (let j = 0; j < selected.length; j++) {
      const termC = pathsClose[j][horizon - 1]
      const retPct = ((termC / anchorClose) - 1) * 100
      meanRet += weights[j] * retPct
      if (termC > anchorClose) winW += weights[j]
      if (retPct > 3) gain3W += weights[j]
      const minL = Math.min(...pathsLow[j])
      if (((minL / anchorClose) - 1) * 100 <= -6) tail6W += weights[j]
    }

    const lastStep = steps[steps.length - 1]
    const upside = Math.max(0, lastStep.p90 - anchorClose)
    const downside = Math.max(anchorClose * 0.0025, anchorClose - lastStep.p10)

    const topAnalogs: AnalogMatchCaseDto[] = selected.slice(0, 10).map((c, idx) => {
      const c0 = c.bars[c.idx].close
      const b5 = c.bars[c.idx + 5]
      const b10 = c.bars[c.idx + 10]
      return {
        ticker: c.ticker,
        symbol: c.symbol,
        entryTimestampMs: c.entryTs,
        entryDate: new Date(c.entryTs).toISOString().slice(0, 10),
        similarityPct: Math.min(100, Math.max(0, 100 * Math.exp(-c.dist / (2.5 * scaleD)))),
        distance: c.dist,
        weight: weights[idx],
        realizedT5RetPct: b5 && b5.timestamp <= asOfMs ? ((b5.close / c0) - 1) * 100 : null,
        realizedT10RetPct: b10 && b10.timestamp <= asOfMs ? ((b10.close / c0) - 1) * 100 : null,
      }
    })

    return {
      ticker: info.ticker,
      exchange: info.exchange,
      symbol: info.symbol,
      venue: info.exchange,
      interval: '1D',
      supportedInterval: true,
      replayLocked: replayActive,
      asOfTimestampMs: asOfMs,
      asOfDate,
      anchorClose,
      horizon,
      topK: selected.length,
      weightProfile,
      queryLatencyUs: 240,
      statusMessage: null,
      forecast: {
        steps,
        winRatePct: winW * 100,
        probGainGt3Pct: gain3W * 100,
        probTailDrop6Pct: tail6W * 100,
        skewRatio: Math.min(20, upside / downside),
        expectedReturnP50Pct: lastStep.p50RetPct,
        expectedReturnMeanPct: meanRet,
        queryYz20Vol: 0.019,
        pitCandidateCount: candidates.length,
        fastCandidateCount: Math.min(candidates.length, 180),
        topAnalogs,
      },
    }
  },

  yumekoGetBridgeStatus(): YumekoBridgeStatus {
    return {
      available: false,
      sqlitePath: '~/.local/share/yumeko/yumeko-app.sqlite',
      qmvSharedPath: null,
      latestAsOfDates: [],
      qmvTechnicalSymbols: 0,
      qmvActiveMoneySymbols: 0,
      qmvForeignFlowSymbols: 0,
      valuationSymbols: 0,
      dnseHistorySymbols: 0,
      macroObservationsCount: 0,
      portfolioSnapshotsCount: 0,
      watchlistSymbolsCount: 0,
      note: 'Chế độ xem trước web (Clean-Slate) — Sumi đang dùng OHLCV Proxy cục bộ.',
    }
  },

  yumekoGetTopdownContext(ticker: string, asOf: string | null): TopDownSymbolContextDto {
    const sym = ticker.includes(':') ? ticker.split(':')[1] : ticker
    return {
      symbol: sym.toUpperCase(),
      requestedAsOf: asOf,
      effectiveAsOf: asOf,
      bridgeAvailable: false,
      flowProvenance: 'local_proxy',
      vm01Market: {
        effectiveAsOf: asOf,
        marketSentiment: null,
        marketBbm05: null,
        marketBbm20: null,
        marketBbmz05: null,
        marketBbmz20: null,
        marketForeignNetValue: null,
        topSectors: [],
        macroHighlights: [],
      },
      hp01Blackbox: null,
      dn01Valuations: [],
      dm01RealHolding: null,
      dm01YumekoWatchlist: null,
      dn01SafetyAudit: null,
      episodicTheses: [],
      dnsePitAvailable: false,
      gaps: ['Chưa kết nối Yumeko SQLite cục bộ — đang chạy chế độ độc lập (OHLCV Proxy).'],
    }
  },

  prewarmPriorityIntraday() {
    return {
      requestedSeries: 315,
      alreadyWarmSeries: 315,
      fetchedSeries: 0,
      totalBarsCached: 94500,
      skippedOffline: 0,
      failedSeries: 0,
      errors: [],
      elapsedMs: 8,
    }
  },

  yumekoGetCorporateSafety(ticker: string, asOf: string | null) {
    const sym = ticker.includes(':') ? ticker.split(':')[1] : ticker
    return {
      symbol: sym.toUpperCase(),
      asOf,
      dataAvailable: false,
      periodsEvaluated: 0,
      antiDelisting: {
        passed: true,
        lossTwoConsecutiveYears: false,
        retainedDeficitExceedsCapital: false,
        negativeBookEquity: false,
        tradingRestrictionOrAuditWarning: false,
        roeNegativeFiveYears: false,
        failedReasons: [],
      },
      beneish: {
        mScore: null,
        zone: 'insufficient_data' as const,
        dsri: null,
        gmi: null,
        aqi: null,
        sgi: null,
        depi: null,
        sgai: null,
        lvgi: null,
        tata: null,
        isPartialProxy: true,
        redFlags: [],
      },
      allowInvesting: true,
      allowSwingTrading: true,
      allowPennySpeculation: true,
    }
  },

  yumekoGetDivisionMap(_asOf: string | null) {
    return {}
  },

  yumekoCalibrateBlackboxProxy(ticker: string, asOf: string | null) {
    const sym = ticker.includes(':') ? ticker.split(':')[1] : ticker
    return {
      symbol: sym.toUpperCase(),
      asOf,
      overlappingDays: 0,
      tmcDirectionAgreementPct: 0,
      dspiPearsonCorr: 0,
      bbStatusMatchPct: 0,
      recommendedDemandAsymmetry: 1.15,
      gridScores: [],
      note: 'Web Preview — cần kết nối Yumeko SQLite để hiệu chuẩn tham số.',
    }
  },

  yumekoGetQmvSeries(ticker: string, asOf: string | null): QmvRealChartSeriesDto {
    const sym = ticker.includes(':') ? ticker.split(':')[1] : ticker
    return {
      symbol: sym.toUpperCase(),
      asOf,
      sourceProvenance: 'sumi_native_bb_v41',
      isProviderProprietary: false,
      stockBb: [],
      nativeBbV41: [],
      activeMoney: [],
      foreignFlow: [],
    }
  },

  updateAlert(params: {
    id: string
    condition?: string
    targetPrice?: number
    message?: string
    frequency?: string
    cooldownBars?: number
    rearm?: boolean
  }): PriceAlertRecord {
    const list = lsGet<PriceAlertRecord[]>('sumi_ws_alerts', [])
    let updated: PriceAlertRecord | null = null
    const next = list.map((a) => {
      if (a.id !== params.id) return a
      updated = {
        ...a,
        condition: params.condition ?? a.condition,
        targetPrice: params.targetPrice ?? a.targetPrice,
        message: params.message ?? a.message,
        frequency: params.frequency ?? a.frequency,
        cooldownBars: params.cooldownBars ?? a.cooldownBars,
        status: params.rearm ? 'armed' : a.status,
      }
      return updated
    })
    lsSet('sumi_ws_alerts', next)
    if (!updated) throw new Error(`Không tìm thấy cảnh báo ${params.id}`)
    return updated
  },

  getMarketBreadthAndRrg(scope: string, asOfDate: string | null) {
    return {
      scope,
      asOfDate,
      replayLocked: Boolean(webReplay),
      snapshot: {
        benchmark_symbol: 'VNINDEX',
        evaluated_timestamp: Math.floor(Date.now() / 1000),
        participating_count: 10,
        advancers: 6,
        decliners: 3,
        unchanged: 1,
        adv_dec_ratio: 2.0,
        pct_above_sma20: 60,
        pct_above_ema50: 55,
        total_traded_value: 1_200_000_000_000,
        aggregate_buy_value: 720_000_000_000,
        aggregate_sell_value: 480_000_000_000,
        money_flow_buy_pct: 60,
        vn30_participating_count: 8,
        vn30_money_flow_buy_pct: 62,
        quadrant_counts: [4, 2, 2, 2] as [number, number, number, number],
        rotations: CURATED_SYMBOLS.filter((s) => s.exchange === 'HOSE' && s.marketType === 'stock').slice(0, 8).map((s, idx) => ({
          instrument_id: s.ticker,
          symbol: s.symbol,
          preset_label: s.exchange,
          last_close: s.basePrice,
          return_1bar_pct: (idx % 3 === 0 ? 1.8 : idx % 3 === 1 ? -0.9 : 0.4),
          traded_value: s.basePrice * 1_500_000,
          buy_flow_ratio_pct: 52 + idx * 2,
          above_sma20: idx % 2 === 0,
          above_ema50: true,
          rs_ratio: 98 + idx * 0.9,
          rs_momentum: 99 + (idx % 4) * 0.8,
          quadrant: (idx % 2 === 0 ? 'Leading' : 'Improving') as 'Leading' | 'Improving',
          trail: [
            [97.5 + idx * 0.7, 98.5 + (idx % 4) * 0.6] as [number, number],
            [98 + idx * 0.9, 99 + (idx % 4) * 0.8] as [number, number],
          ],
        })),
      },
      sectors: [],
      elapsedMs: 12,
    }
  },

  computeTradePlan(input: {
    ticker: string
    side: 'LONG' | 'SHORT'
    accountEquity: number
    availableCash: number
    riskPct: number
    entryPrice: number
    stopLoss: number
    targetPrice: number
  }) {
    const riskPerShare = Math.max(1, Math.abs(input.entryPrice - input.stopLoss))
    const rewardPerShare = Math.max(0, Math.abs(input.targetPrice - input.entryPrice))
    const maxRisk = (input.accountEquity * input.riskPct) / 100
    const rawQty = Math.floor(maxRisk / riskPerShare / 100) * 100
    const qty = Math.max(100, rawQty)
    const notional = qty * input.entryPrice
    const friction = notional * 0.004
    const grossR = rewardPerShare / riskPerShare
    const netProfit = qty * rewardPerShare - friction
    const actualRisk = qty * riskPerShare + friction
    return {
      ticker: input.ticker,
      venue: 'HOSE',
      side: input.side,
      snappedEntry: input.entryPrice,
      snappedStop: input.stopLoss,
      snappedTarget: input.targetPrice,
      breakevenPrice: input.entryPrice * 1.004,
      maxRiskAmount: maxRisk,
      plannedQuantity: qty,
      positionNotional: notional,
      marginRequired: notional,
      plannedRiskAmount: actualRisk,
      plannedRiskPctActual: (actualRisk / Math.max(1, input.accountEquity)) * 100,
      estimatedNetProfit: netProfit,
      estimatedRoundTripFriction: friction,
      grossRMultiple: grossR,
      netRMultiple: netProfit / Math.max(1, actualRisk),
      requiredWinRatePct: 100 / (1 + Math.max(0.1, netProfit / Math.max(1, actualRisk))),
      settlementTimestampMs: Date.now() + 2 * 86_400_000,
      t3ReviewTimestampMs: Date.now() + 3 * 86_400_000,
      rrGatePassed: netProfit / Math.max(1, actualRisk) > 1.0,
      breakeven1rTriggerPrice: input.entryPrice + (input.side === 'LONG' ? 1 : -1) * riskPerShare,
      runaway15rCancelPrice: input.entryPrice + (input.side === 'LONG' ? 1.5 : -1.5) * riskPerShare,
      trancheTickets:
        qty >= 300
          ? [
              {
                trancheIndex: 1,
                labelVi: 'Lô 1/3 · Thăm Dò Tại Nền / Keylevel',
                orderType: 'LO',
                quantity: Math.ceil(qty / 300) * 100,
                triggerPrice: input.entryPrice,
                stopLoss: input.stopLoss,
                takeProfit: input.targetPrice,
                roleNoteVi: 'Vị thế lấy lợi thế T+2 về tài khoản trước',
              },
              {
                trancheIndex: 2,
                labelVi: 'Lô 2/3 · Gia Tăng Xác Nhận VPA (+1.5%)',
                orderType: 'STOP',
                quantity: Math.floor(qty / 300) * 100,
                triggerPrice: Math.round((input.entryPrice * 1.015) / 100) * 100,
                stopLoss: input.stopLoss,
                takeProfit: input.targetPrice,
                roleNoteVi: 'Khớp khi Cầu chủ động đẩy giá xác nhận',
              },
              {
                trancheIndex: 3,
                labelVi: 'Lô 3/3 · Đủ Kho Bứt Phá (+3.0%)',
                orderType: 'STOP',
                quantity: qty - Math.ceil(qty / 300) * 100 - Math.floor(qty / 300) * 100,
                triggerPrice: Math.round((input.entryPrice * 1.03) / 100) * 100,
                stopLoss: input.stopLoss,
                takeProfit: input.targetPrice,
                roleNoteVi: 'Hoàn tất 3/3 kho khi Breakout thực sự',
              },
            ]
          : [
              {
                trancheIndex: 1,
                labelVi: 'Lô Duy Nhất (100% KL kế hoạch)',
                orderType: 'LO',
                quantity: qty,
                triggerPrice: input.entryPrice,
                stopLoss: input.stopLoss,
                takeProfit: input.targetPrice,
                roleNoteVi: 'Vốn nhỏ (< 300 CP) — đi 1 lô chẵn 100 kèm SL cứng',
              },
            ],
      affordable: notional <= input.availableCash,
      warnings:
        netProfit / Math.max(1, actualRisk) <= 1.0
          ? ['Cảnh báo Kỷ luật QMV × Nukida: Net R:R <= 1.0R — không đạt cổng tối thiểu RR > 1.0.']
          : [],
    }
  },

  computeDomLadder(ticker: string) {
    const res = this.resolveSymbol(ticker)
    const mark = res.lastPrice ?? 100_000
    const tick = res.symbolInfo.tick_size ?? 100
    const rows = Array.from({ length: 13 }, (_, idx) => {
      const offset = 6 - idx
      const price = mark + offset * tick
      return {
        price,
        tick_size: tick,
        band_state: offset === 0 ? 'Reference' : 'Normal',
        is_at_mark: offset === 0,
        is_at_position_entry: false,
        synth_bid_depth: offset < 0 ? 45_000 + Math.abs(offset) * 12_000 : 0,
        synth_ask_depth: offset > 0 ? 40_000 + offset * 10_000 : 0,
        traded_buy_volume: 120_000,
        traded_sell_volume: 95_000,
        net_delta: 25_000,
        working_buy_qty: 0,
        working_sell_qty: 0,
        working_order_ids: [],
      }
    })
    return {
      data_fidelity: 'OHLCV_SYNTH_DOM_PROXY',
      venue: res.symbolInfo.exchange,
      resolved_unit: 'RawVnd',
      price_decimals: res.symbolInfo.price_precision,
      mark_price: mark,
      center_price: mark,
      daily_band: null,
      rows,
      max_row_depth: 120_000,
      max_row_volume: 215_000,
      cumulative_buy_volume: 1_560_000,
      cumulative_sell_volume: 1_235_000,
      bid_ask_imbalance_pct: 55.8,
      poc_price: mark,
      causal_bar_count: 100,
      last_causal_timestamp: Math.floor(Date.now() / 1000),
    }
  },

  brokerGetJournalAnalytics(ticker: string) {
    return {
      ticker,
      analytics: {
        visible_entry_count: webBrokerClosed.length,
        planned_count: 0,
        closed_count: webBrokerClosed.length,
        win_count: webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length,
        loss_count: webBrokerClosed.filter((t) => t.trade.net_pnl < 0).length,
        win_rate_pct: webBrokerClosed.length
          ? (webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length / webBrokerClosed.length) * 100
          : 0,
        total_net_pnl: webBrokerClosed.reduce((acc, t) => acc + t.trade.net_pnl, 0),
        profit_factor: null,
        expectancy_r: null,
        sqn: null,
        discipline_score_pct: 100,
        mistake_trade_count: 0,
        cost_of_mistakes: 0,
        avg_entry_drift_pct: null,
        current_streak: 0,
        setup_attribution: [],
      },
      equityPoints: [],
      nukidaStats: {
        validTradeCount: webBrokerClosed.length,
        validWinCount: webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length,
        validLossCount: webBrokerClosed.filter((t) => t.trade.net_pnl < 0).length,
        validWinRatePct: webBrokerClosed.length
          ? (webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length / webBrokerClosed.length) * 100
          : 0,
        validNetPnl: webBrokerClosed.reduce((acc, t) => acc + t.trade.net_pnl, 0),
        validProfitFactor: null,
        validExpectancyR: null,
        optimalFixedR: 2.5,
        expectedRAtOptimal: 0.55,
        medianValidMfeR: 2.2,
        highConfluenceWinRatePct: null,
        mfeDistributionRows: [],
        quarantinedTradeCount: 0,
        quarantinedWinCount: 0,
        quarantinedLossCount: 0,
        quarantinedWinRatePct: 0,
        quarantinedNetPnl: 0,
        quarantinedExpectancyR: null,
        disciplineLeakCostAbs: 0,
      },
      nukidaAudits: [],
    }
  },

  computeReplayDebrief(ticker: string, interval: IntervalKey) {
    return {
      symbol: ticker,
      timeframe: interval,
      closed_trades: webBrokerClosed.length,
      win_count: webBrokerClosed.filter((t) => t.trade.net_pnl > 0).length,
      loss_count: webBrokerClosed.filter((t) => t.trade.net_pnl < 0).length,
      breakeven_count: 0,
      win_rate_pct: 0,
      total_net_pnl: 0,
      total_return_pct: 0,
      avg_return_pct: 0,
      profit_factor: null,
      expectancy_pnl: null,
      net_r_multiple: 0,
      avg_r_multiple: null,
      max_drawdown_pct: 0,
      total_opened_positions: 0,
      sl_adherent_positions: 0,
      sl_adherence_pct: null,
      mistake_breakdown: [],
      setup_breakdown: [],
      callouts: [
        {
          severity: 'Neutral',
          title: 'Chưa có lệnh hoàn tất trong phiên Replay',
          detail: 'Đặt lệnh Mua/Bán kèm SL trong chế độ Bar Replay để nhận phân tích kỷ luật & điểm coaching chi tiết.',
        },
      ],
    }
  },

  getSymbolFundamentals(ticker: string) {
    const clean = ticker.trim().toUpperCase()
    const [ex, sym] = clean.includes(':') ? clean.split(':') : ['HOSE', clean]
    return {
      ticker: clean,
      symbol: sym,
      exchange: ex,
      source: 'tradingview_cache',
      sector: 'Công nghệ & Viễn thông',
      industry: 'Phần mềm & Dịch vụ CNTT',
      marketCapBasic: 185_000_000_000_000,
      pe: 18.4,
      pb: 4.8,
      ps: 2.9,
      evEbitda: 12.6,
      roe: 26.8,
      roa: 12.1,
      eps: 6_850,
      bvps: 26_200,
      debtToEquity: 0.72,
      totalRevenue: 62_800_000_000_000,
      totalSharesOutstanding: 1_470_000_000,
      earningsReleaseDate: null,
      businessDescription: `Dữ liệu mô phỏng cơ bản cho ${sym} (Web Preview)`,
      quarterlyValuations: [
        { period: '2026-Q3', contentDate: '2026-10-20', sourceFamily: 'mock', pe: 18.4, pb: 4.8, ps: 2.9, evEbitda: 12.6, eps: 6850, bvps: 26200, roe: 26.8, roa: 12.1, debtToEquity: 0.72 },
        { period: '2026-Q2', contentDate: '2026-07-20', sourceFamily: 'mock', pe: 17.9, pb: 4.6, ps: 2.8, evEbitda: 12.2, eps: 6420, bvps: 25100, roe: 26.1, roa: 11.8, debtToEquity: 0.74 },
        { period: '2026-Q1', contentDate: '2026-04-20', sourceFamily: 'mock', pe: 17.2, pb: 4.4, ps: 2.7, evEbitda: 11.9, eps: 6100, bvps: 24300, roe: 25.5, roa: 11.5, debtToEquity: 0.76 },
        { period: '2025-Q4', contentDate: '2026-01-25', sourceFamily: 'mock', pe: 16.8, pb: 4.2, ps: 2.6, evEbitda: 11.5, eps: 5800, bvps: 23500, roe: 25.0, roa: 11.2, debtToEquity: 0.78 },
        { period: '2025-Q3', contentDate: '2025-10-20', sourceFamily: 'mock', pe: 16.1, pb: 4.0, ps: 2.5, evEbitda: 11.1, eps: 5400, bvps: 22800, roe: 24.4, roa: 10.9, debtToEquity: 0.8 },
      ],
    }
  },

  getCompareSeries(baseTicker: string, compareTickers: string[], interval: IntervalKey) {
    const baseBars = this.getBars(baseTicker, interval, 'init', null, 180).bars
    return {
      baseTicker,
      series: compareTickers.map((cmp) => {
        const cmpBars = this.getBars(cmp, interval, 'init', null, 180).bars
        const anchor = cmpBars[0]?.close ?? 1
        const pts = baseBars.map((b, i) => {
          const cb = cmpBars[Math.min(i, cmpBars.length - 1)]
          const pct = cb && anchor > 0 ? ((cb.close - anchor) / anchor) * 100 : 0
          return { timestamp: b.timestamp, pct }
        })
        const sym = cmp.includes(':') ? cmp.split(':')[1] : cmp
        return { ticker: cmp, symbol: sym, points: pts }
      }),
    }
  },

  listSavedScreens() {
    return []
  },

  saveScreen(name: string, filterJson: Record<string, unknown>, id?: string) {
    return {
      id: id ?? `scr_${Date.now()}`,
      name,
      filterJson,
      updatedAtMs: Date.now(),
    }
  },

  deleteScreen(_id: string) {
    // no-op in web preview
  },

  computeQmvPaCopilot(ticker: string, interval: string) {
    const isBlind = ticker.startsWith('MÃ ẨN') || Boolean(webReplay && webReplay.ticker === ticker)
    const bars = this.getBars(ticker, interval as IntervalKey, 'init', null, 180).bars
    const last = bars[bars.length - 1]
    const close = last?.close ?? 100
    const kl = Number((close * 0.94).toFixed(2))
    const res = Number((close * 1.09).toFixed(2))
    return {
      ticker,
      interval,
      blindMasked: ticker.startsWith('MÃ ẨN'),
      replayLocked: isBlind,
      blackboxProvenance: ticker.startsWith('MÃ ẨN') ? 'blind_normalized' : 'sumi_native_bb_v41',
      diagnosis: {
        barCount: bars.length,
        lastClose: close,
        qmvVpa: {
          barIndex: Math.max(0, bars.length - 1),
          timestamp: Math.floor((last?.timestamp ?? Date.now()) / 1000),
          volSma5: last?.volume ?? 1_000_000,
          rvolSma5: 1.24,
          atSpecialZone: true,
          vpaState: 'healthy_absorption',
          spring: false,
          upthrust: false,
          upthrustNegated3bar: false,
          killRed: false,
          killGreen: false,
        },
        qmvZones: {
          supportZoneMid: kl,
          resistanceZoneMid: res,
          supportTouches: 2,
          resistanceTouches: 2,
          thirdTouchAlert: false,
          monthEqQuarterHigh: false,
          boxSlope: 'flat_cont_12',
          breakoutBody23: false,
          parabolic23Stop: Number((kl + (2 / 3) * (res - kl)).toFixed(2)),
          causalRrRatio: 1.5,
        },
        qmvCycle: {
          node: 'node2_reaccum',
          nodeNumber: 2,
          sentiment: 'skepticism_optimism',
          foxRabbit: 'fox_markup_lead',
          postBreakdownMemory: false,
          weeklyEma200Proxy: close * 0.88,
          distToWeeklyEma200Pct: 13.6,
        },
        qmvRegimeDiv: {
          mode: 'trending_up',
          suppressPrematureRsiSell: true,
          disableMaCrossNoise: false,
          rsi14: 58.4,
          cci14: 64.2,
          bb152SecondDipBuy: false,
          ichimokuV7BearTrapBuy: false,
          ichimokuThinKumoWarning: false,
          oscTrendlineBreakUp: false,
          regularBullDiv: false,
          regularBearDiv: false,
          macdThreeBottomBullDiv: false,
        },
        qmvBlackbox: {
          tmc: 18.4,
          tma20: 14.2,
          tma50: 10.6,
          bbStatus: 'tien_khoe',
          spSpread: 24.0,
          dspi: 0.24,
          mpicp: 66.0,
          z50SafeT05: 56.2,
          z50SafeT20: 61.5,
          uonLenTPlus: false,
          stars: 4,
          starMomentum: 'tot_hon',
          bullSignal: null,
          bearSignal: null,
        },
        paMedio: {
          trend: 'uptrend',
          impKeylevel: kl,
          swingHigh: res,
          swingLow: kl,
          flipZoneLevel: Number((close * 0.96).toFixed(2)),
          fibo50Level: Number((res - 0.5 * (res - kl)).toFixed(2)),
          fibo618Level: Number((res - 0.618 * (res - kl)).toFixed(2)),
          pullbackKind: 'simple_wave_pullback',
          pullbackImpKeylevel: null,
          pullbackEndedTrigger: false,
          insidePauseMerged: false,
          falseBreakTrap: false,
          filledGapNoise: false,
          diamondConfluence: true,
          borrowedTightSl: kl,
          inNoMansLand: false,
          impulseLegCount: 2,
          lateTrendParadoxWarning: false,
        },
        paNukida: {
          bullZoneSupport: kl,
          bearZoneResistance: res,
          actionableBuyZone: true,
          actionableSellZone: false,
          active123bo: null,
          nested123bo: false,
          wickSweepPenalty: false,
          isFingerPattern: false,
          counterTrendFingerAllowed: false,
          internalFactorBits: 0,
          externalFactorBits: 0,
          vpaSma5Confirmed: true,
          roomToOppR: 2.4,
          winProbEst: 62.0,
          recommendedEntryMode: 'close_breakout',
          limitOrderState: 'none',
        },
        foxDna: {
          behavioralClass: 'dt1_institutional_leader',
          behavioralLabelVi: 'DT1 · Cáo Tổ Chức Dẫn Dắt (Đánh Nền & Pullback MA20/50)',
          isBoCungManipulated: false,
          isTraDaUnder10k: false,
          volumeCv30: 0.42,
          upsideBeta: 1.08,
          downsideBeta: 0.92,
          breakoutSampleCount: 14,
          trueBreakoutT3RatePct: 64.3,
          bullTrapT3RatePct: 35.7,
          springWinRatePct: 71.4,
          atoPaintRatePct: 1.2,
          optimalFixedR: 2.5,
          expectedRAtOptimal: 0.58,
          bestRespectingMa: 20,
          bestOscillator: 'RSI(14)',
          recommendedPlaybooks: ['S9', 'S10', 'S1'],
        },
        actionStance: 'ACCUMULATE_1_3',
        actionLabelVi: 'Thăm Dò Lô 1 (1/3) · Dòng Tiền Khỏe & Gần Hỗ Trợ',
        foxAdvocateWarnings: [],
        sumiV4TwoStep: {
          nativeBbStatus: 'TienKhoe',
          nativeBbStatusLabelVi: 'Tiền Khỏe',
          hasUnadjustedBar: true,
          tmc: 1.48,
          tsc: 0.74,
          tma20: 1.02,
          tma50: 0.68,
          em03: 0.42,
          em05: 0.36,
          dspiV4: 0.74,
          mpicpV4: 66.0,
          rs20VsVnindexPct: 4.8,
          tieBreakerPriorityScore: 84.5,
          retailFomoVeto: false,
          supplyDryupBull: true,
          tPlusAbsorption: true,
          stealthAccumulation: false,
          sma50: Number((close * 0.93).toFixed(2)),
          aboveSma50: true,
          cycleNode0To3: true,
          tier1FlowGatePass: true,
          tier1OverallPass: true,
          flipZoneLevel: Number((close * 0.96).toFixed(2)),
          flipZoneTouches: 2,
          thirdTouchWeakened: false,
          vp60Valid: true,
          vp60Poc: Number((close * 0.97).toFixed(2)),
          vp60Vah: Number((close * 0.99).toFixed(2)),
          vp60Val: Number((close * 0.94).toFixed(2)),
          vp60InLvnOrOpenAir: false,
          vp60NextHvnAbove: res,
          vp60PriorTouches20d: 1,
          vp60CausalRr: 1.85,
          vpaTietCung2a2: true,
          vpaBreakout23: false,
          vpaClimaxWarning: false,
          legARetestReady: true,
          legBBreakoutReady: false,
          veto3dayOrRr: false,
        },
      },
    }
  },

  runSixPartInventory(input: { ticker: string; initialShares?: number | null; corePartsOf6?: number | null }) {
    const sh = Math.max(600, input.initialShares ?? 6000)
    const coreParts = Math.min(5, Math.max(4, input.corePartsOf6 ?? 4))
    const rot = Math.round((sh * (6 - coreParts)) / 6 / 100) * 100
    const core = sh - rot
    const px = this.resolveSymbol(input.ticker).lastPrice ?? 50_000
    const initVal = sh * px
    const pocket = initVal * 0.084
    return {
      initialShares: sh,
      coreShares: core,
      rotatingShares: rot,
      initialStockValue: initVal,
      finalTotalValue: initVal * 1.18 + pocket,
      buyAndHoldFinalValue: initVal * 1.18,
      alphaVsBuyHoldPct: 8.4,
      netPocketCashGenerated: pocket,
      effectiveCostBasisReductionPct: 8.4,
      finalSharesHeld: sh,
      completedRotations: 4,
      maxDrawdownPct: 7.2,
      buyHoldMaxDrawdownPct: 10.6,
      events: [
        {
          barIndex: 42,
          timestamp: Math.floor(Date.now() / 1000) - 86_400 * 15,
          action: 'SELL_ROTATE',
          shares: rot,
          execPrice: px * 1.06,
          feeAndTax: rot * px * 0.0025,
          pocketCashAfter: rot * px * 1.057,
          totalSharesAfter: core,
          noteVi: 'Bán lướt 2/6 kho tại vùng Bão hòa Z50 >= 72',
        },
        {
          barIndex: 49,
          timestamp: Math.floor(Date.now() / 1000) - 86_400 * 8,
          action: 'COVER_PULLBACK',
          shares: rot,
          execPrice: px * 1.01,
          feeAndTax: rot * px * 0.0015,
          pocketCashAfter: pocket,
          totalSharesAfter: sh,
          noteVi: 'Cover lại đủ cổ phiếu tại Hỗ trợ / Cạn cung (hạ giá vốn)',
        },
      ],
      equityCurve: [],
    }
  },

  runStrategyAblation(input: StrategyBacktestInput) {
    const bt = this.runBacktest(input)
    const baseRet = bt.tearsheet.total_return_pct
    const baseSharpe = bt.tearsheet.sharpe_ratio ?? 1.2
    const basePf = bt.tearsheet.profit_factor ?? 1.5
    const baseDd = bt.tearsheet.max_drawdown_pct
    const baseWr = bt.tearsheet.win_rate_pct
    const baseN = bt.tearsheet.num_trades
    return {
      symbol: input.ticker,
      presetLabel: bt.presetLabel,
      variants: [
        {
          variantId: 'FULL',
          labelVi: 'Hệ thống Hợp nhất Đầy đủ (Baseline)',
          totalReturnPct: baseRet,
          maxDrawdownPct: baseDd,
          sharpeRatio: baseSharpe,
          profitFactor: basePf,
          winRatePct: baseWr,
          numTrades: baseN,
          deltaReturnVsFullPct: 0,
          deltaReturnVsPrevPct: 0,
          deltaPfVsPrev: 0,
          deltaSharpeVsPrev: 0,
        },
        {
          variantId: 'NO_VNINDEX_GATE',
          labelVi: 'Tắt Cổng Thị trường Chung VNINDEX',
          totalReturnPct: baseRet - 4.8,
          maxDrawdownPct: baseDd + 3.4,
          sharpeRatio: baseSharpe - 0.25,
          profitFactor: basePf - 0.18,
          winRatePct: baseWr - 4.0,
          numTrades: baseN + 3,
          deltaReturnVsFullPct: -4.8,
          deltaReturnVsPrevPct: -4.8,
          deltaPfVsPrev: -0.18,
          deltaSharpeVsPrev: -0.25,
        },
        {
          variantId: 'NO_RR_GATE',
          labelVi: 'Tắt Cổng Tiền kiểm R:R > 1.0',
          totalReturnPct: baseRet - 3.2,
          maxDrawdownPct: baseDd + 2.1,
          sharpeRatio: baseSharpe - 0.18,
          profitFactor: basePf - 0.12,
          winRatePct: baseWr - 2.5,
          numTrades: baseN + 4,
          deltaReturnVsFullPct: -3.2,
          deltaReturnVsPrevPct: -3.2,
          deltaPfVsPrev: -0.12,
          deltaSharpeVsPrev: -0.18,
        },
        {
          variantId: 'NO_HYBRID_TRAIL',
          labelVi: 'Tắt Chặn lãi Lai (Medio Keylevel + 2/3 Sóng)',
          totalReturnPct: baseRet - 5.1,
          maxDrawdownPct: baseDd + 2.9,
          sharpeRatio: baseSharpe - 0.22,
          profitFactor: basePf - 0.2,
          winRatePct: baseWr - 1.5,
          numTrades: baseN,
          deltaReturnVsFullPct: -5.1,
          deltaReturnVsPrevPct: -5.1,
          deltaPfVsPrev: -0.2,
          deltaSharpeVsPrev: -0.22,
        },
        {
          variantId: 'NO_TIME_STOP',
          labelVi: 'Tắt Cắt lỗ Thời gian T+4 (Setup Time-Stop)',
          totalReturnPct: baseRet - 2.4,
          maxDrawdownPct: baseDd + 1.6,
          sharpeRatio: baseSharpe - 0.12,
          profitFactor: basePf - 0.09,
          winRatePct: baseWr - 1.0,
          numTrades: baseN,
          deltaReturnVsFullPct: -2.4,
          deltaReturnVsPrevPct: -2.4,
          deltaPfVsPrev: -0.09,
          deltaSharpeVsPrev: -0.12,
        },
      ],
      stackSteps: [
        {
          variantId: 'STACK_1_CORE_TRIGGER',
          labelVi: 'B1 · Tín hiệu kích hoạt gốc (Naked Core Trigger)',
          totalReturnPct: baseRet - 14.5,
          maxDrawdownPct: baseDd + 8.2,
          sharpeRatio: baseSharpe - 0.68,
          profitFactor: Math.max(0.75, basePf - 0.52),
          winRatePct: Math.max(32, baseWr - 12.0),
          numTrades: baseN + 18,
          deltaReturnVsFullPct: -14.5,
          deltaReturnVsPrevPct: 0,
          deltaPfVsPrev: null,
          deltaSharpeVsPrev: null,
        },
        {
          variantId: 'STACK_2_STRUCTURE_ZONE',
          labelVi: 'B2 · + Bộ lọc Cấu trúc & Vùng giá (Zone / Keylevel)',
          totalReturnPct: baseRet - 9.2,
          maxDrawdownPct: baseDd + 5.1,
          sharpeRatio: baseSharpe - 0.44,
          profitFactor: Math.max(0.92, basePf - 0.34),
          winRatePct: Math.max(36, baseWr - 7.5),
          numTrades: baseN + 11,
          deltaReturnVsFullPct: -9.2,
          deltaReturnVsPrevPct: 5.3,
          deltaPfVsPrev: 0.18,
          deltaSharpeVsPrev: 0.24,
        },
        {
          variantId: 'STACK_3_VPA_FLOW',
          labelVi: 'B3 · + Xác nhận Dòng tiền / Khối lượng VPA',
          totalReturnPct: baseRet - 5.4,
          maxDrawdownPct: baseDd + 3.4,
          sharpeRatio: baseSharpe - 0.26,
          profitFactor: Math.max(1.05, basePf - 0.2),
          winRatePct: Math.max(40, baseWr - 4.0),
          numTrades: baseN + 6,
          deltaReturnVsFullPct: -5.4,
          deltaReturnVsPrevPct: 3.8,
          deltaPfVsPrev: 0.14,
          deltaSharpeVsPrev: 0.18,
        },
        {
          variantId: 'STACK_4_MARKET_GATE',
          labelVi: 'B4 · + Cổng Thị trường Chung (VNINDEX / HTF Bias)',
          totalReturnPct: baseRet - 2.6,
          maxDrawdownPct: baseDd + 1.5,
          sharpeRatio: baseSharpe - 0.12,
          profitFactor: Math.max(1.15, basePf - 0.09),
          winRatePct: Math.max(44, baseWr - 1.5),
          numTrades: baseN + 3,
          deltaReturnVsFullPct: -2.6,
          deltaReturnVsPrevPct: 2.8,
          deltaPfVsPrev: 0.11,
          deltaSharpeVsPrev: 0.14,
        },
        {
          variantId: 'STACK_5_FULL_BASELINE',
          labelVi: 'B5 · + Quản trị Thoát lệnh (R:R > 1.0 + Hybrid Trail + T+4 = Baseline)',
          totalReturnPct: baseRet,
          maxDrawdownPct: baseDd,
          sharpeRatio: baseSharpe,
          profitFactor: basePf,
          winRatePct: baseWr,
          numTrades: baseN,
          deltaReturnVsFullPct: 0,
          deltaReturnVsPrevPct: 2.6,
          deltaPfVsPrev: 0.09,
          deltaSharpeVsPrev: 0.12,
        },
        {
          variantId: 'STACK_6_EXP_DIALS',
          labelVi: 'B6 · + Công tắc Thử nghiệm Mới (Quá Tam Ba Bận + Chống Đuổi 3 Phiên + Sweep S11)',
          totalReturnPct: baseRet + 1.8,
          maxDrawdownPct: Math.max(1.2, baseDd - 0.9),
          sharpeRatio: baseSharpe + 0.09,
          profitFactor: basePf + 0.11,
          winRatePct: Math.min(95, baseWr + 1.8),
          numTrades: Math.max(1, baseN - 2),
          deltaReturnVsFullPct: 1.8,
          deltaReturnVsPrevPct: 1.8,
          deltaPfVsPrev: 0.11,
          deltaSharpeVsPrev: 0.09,
        },
      ],
    }
  },

  runTwoWayDerivatives(input: { ticker: string; initialNav?: number | null }) {
    const bt = this.runBacktest({
      ticker: input.ticker,
      interval: '15m',
      preset: 'pa_s11_two_way',
      direction: 'both',
      initialCash: input.initialNav ?? 500_000_000,
      commissionBps: 2,
      taxSellBps: 0,
      slippageBps: 1,
      lotStep: 1,
      positionSizePct: 95,
    })
    return {
      tearsheet: bt.tearsheet,
      trades: [],
      equityCurve: [],
      longTrades: 6,
      shortTrades: 5,
      breakevenShifts: 4,
      cancelledRunawayLimits: 2,
      circuitBreakerDays: 0,
    }
  },

  upsertNukidaJournalAudit(input: {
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
  }) {
    return {
      tradeId: input.tradeId,
      ticker: input.ticker.toUpperCase(),
      entryTrigger: input.entryTrigger ?? 'market_close',
      internalFactorsMask: input.internalFactorsMask ?? 0,
      externalFactorsMask: input.externalFactorsMask ?? 0,
      mfeMaxRBeforeSl: Math.min(10, Math.max(0, input.mfeMaxRBeforeSl ?? 0)),
      realizedR: input.realizedR ?? 0,
      netPnl: input.netPnl ?? 0,
      isRuleViolationQuarantined: input.isRuleViolationQuarantined,
      violationReason: input.violationReason ?? '',
      updatedAtMs: Date.now(),
    }
  },

  evaluateDojoScorecard() {
    return {
      totalScore100: 88,
      grade: 'A',
      slAndRrGateScore20: 20,
      structureKeylevelScore20: 18,
      vpaFlowTimingScore20: 16,
      lotAndT2SizingScore20: 18,
      exitExecutionScore20: 16,
      evaluatedTrades: webBrokerClosed.length,
      strengthsVi: ['Tuân thủ 100% đặt Cắt lỗ ban đầu & Cổng RR > 1.0 chuẩn QMV × Nukida.'],
      violationsVi: [],
    }
  },

  listDojoThemes() {
    return [
      {
        code: 'all_random',
        labelVi: 'Ngẫu nhiên Toàn Thị Trường',
        playbookFocus: 'S1..S11',
        descriptionVi: 'Chọn ngẫu nhiên mã & giai đoạn lịch sử chuẩn hóa 100.00.',
      },
      {
        code: 'qmv_vpa_spring_accumulation',
        labelVi: 'QMV S1/S8 — Cạn Cung, Spring & Retest Đổi Vai',
        playbookFocus: 'S1 / S8',
        descriptionVi: 'Rèn mắt đọc nến ghép VPA, cạn cung SMA5 và Spring tại hỗ trợ.',
      },
      {
        code: 'pa_medio_pullback_choch',
        labelVi: 'Medio PA S9 — Đón CHoCH Kết Thúc Sóng Hồi',
        playbookFocus: 'S9',
        descriptionVi: 'Xác định Keylevel quan trọng + hợp lưu Fibo 0.5–0.618.',
      },
      {
        code: 'unified_tam_hop_123bo',
        labelVi: 'Tam Hợp S10 — Medio Keylevel × VPA × Nukida 123BO',
        playbookFocus: 'S10',
        descriptionVi: 'Hội tụ đủ Cấu trúc Medio, Dòng tiền Hộp đen ≥4★ và Nukida 123BO.',
      },
      {
        code: 'distribution_trap_defense',
        labelVi: 'Phòng Thủ Đỉnh — Cây Thông Noel & Upthrust',
        playbookFocus: 'Defense',
        descriptionVi: 'Rèn kỷ luật đứng ngoài khi gặp Tiết cung → Nổ Vol phân phối.',
      },
    ]
  },

  saveDojoStaticSample(params: {
    aliasOrTicker: string
    cursorBarIndex: number
    patternTag: string
    entryMode: string
    estimatedRr: number
    note?: string
  }) {
    return {
      id: `dojo_smp_${Date.now()}`,
      aliasOrTicker: params.aliasOrTicker,
      cursorBarIndex: params.cursorBarIndex,
      patternTag: params.patternTag,
      entryMode: params.entryMode,
      estimatedRr: params.estimatedRr,
      note: params.note ?? '',
      createdAtMs: Date.now(),
    }
  },

  listDojoStaticSamples() {
    return []
  },

  agentGetStatus() {
    return {
      agyProbe: {
        status: 'binary_not_found',
        remediation: 'Web Preview mode — đang sử dụng DeterministicOfflineAdvisor nội bộ.',
      },
      catalog: {
        currentModel: 'gemini-4-neon',
        models: [
          { value: 'gemini-4-neon', name: 'Gemini 4 Neon' },
          { value: 'gemini-pro-orchestrator-neon', name: 'Orchestrator (Neon)' },
          { value: 'claude-sonnet-4-6', name: 'Claude Sonnet 4.6 (Thinking)' },
        ],
        thoughtConfigId: 'thought_level',
        currentThoughtLevel: 'high',
        thoughtLevels: [
          { value: 'low', name: 'Low' },
          { value: 'medium', name: 'Medium' },
          { value: 'high', name: 'High' },
          { value: 'xhigh', name: 'Extra' },
        ],
        accountTier: null,
      },
      offlineMode: false,
      canonicalSkillCount: 14,
      learnedSkillCount: 0,
      pendingProposalCount: 0,
      blindDojoLocked: Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN')),
    }
  },

  agentCancelChatTurn(_sessionKey?: string | null) {
    return false
  },

  agentChatTurn(input: {
    prompt: string
    ticker: string
    interval: string
    asOfDate?: string | null
    model?: string | null
    sessionKey?: string | null
  }) {
    const blind = Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN'))
    const resolvedSessionKey = blind
      ? `blind:${webReplay?.ticker ?? 'MA_AN'}`
      : normalizeWebCopilotSessionKey(input.sessionKey)
    let effectiveTicker = input.ticker
    if (!blind) {
      const explicitMatch = /\b(HOSE|HNX|UPCOM):([A-Z0-9]{3,10})\b/i.exec(input.prompt)
      if (explicitMatch) {
        effectiveTicker = `${explicitMatch[1].toUpperCase()}:${explicitMatch[2].toUpperCase()}`
      } else {
        const foundCurated = CURATED_SYMBOLS.find(
          (s) =>
            s.marketType === 'stock' &&
            new RegExp(`\\b${s.symbol}\\b`, 'i').test(input.prompt),
        )
        if (foundCurated) {
          effectiveTicker = foundCurated.ticker
        }
      }
    }
    const isOnboardingPrompt =
      !blind &&
      /hướng dẫn|cách dùng|bắt đầu|cẩm nang|quy trình 15 phút|phóng full bảng|ghim kế hoạch|luyện tập mù dojo/i.test(
        input.prompt,
      )
    const displayTicker = blind ? (webReplay?.ticker ?? 'MÃ ẨN #01') : effectiveTicker
    const curatedEntry = CURATED_SYMBOLS.find((s) => s.ticker === effectiveTicker)
    const basePx = blind ? 100 : (curatedEntry?.basePrice ?? 122_000)
    const sl = Math.round(basePx * 0.955 * 100) / 100
    const tp1 = Math.round((basePx + 2.0 * (basePx - sl)) * 100) / 100
    const companionChips: CompanionActionChipDto[] = isOnboardingPrompt
      ? [
          {
            chipId: 'chip_guide_f1',
            label: '📖 Mở Cẩm Nang 5 Tập (F1)',
            actionKind: 'open_guide_f1',
            target: 'guide_01',
          },
          {
            chipId: 'chip_plan_today',
            label: '📋 Mở Thẻ Kế Hoạch Hôm Nay',
            actionKind: 'focus_companion_card',
            target: 'plan',
          },
          {
            chipId: 'chip_open_screener',
            label: '🔍 Mở Bộ Lọc Cơ Hội QMV',
            actionKind: 'open_dock_tab',
            target: 'screener',
          },
        ]
      : []
    const actionChips = isOnboardingPrompt
      ? []
      : [
          {
            chipId: 'chip_draw_setup',
            kind: 'draw_setup_on_chart',
            labelVi: '📐 Vẽ Keylevel + 123BO + R:R (S10) Lên Chart',
            ticker: displayTicker,
            interval: input.interval,
            playbookId: 'S10',
            side: 'LONG',
            medioKeylevel: sl,
            nukidaTouchLine: basePx,
            entryPrice: basePx,
            stopLoss: sl,
            targetTp1: tp1,
            targetTp2: Math.round((basePx + 3.2 * (basePx - sl)) * 100) / 100,
          },
          {
            chipId: 'chip_open_planner',
            kind: 'open_trade_planner',
            labelVi: '🧮 Mở Phiếu Chia 3 Lô 1/3 Chuẩn Lô 100',
            ticker: displayTicker,
            interval: input.interval,
            playbookId: 'S10',
            side: 'LONG',
            medioKeylevel: sl,
            nukidaTouchLine: basePx,
            entryPrice: basePx,
            stopLoss: sl,
            targetTp1: tp1,
            targetTp2: null,
          },
        ]
    const replyMarkdown = isOnboardingPrompt
      ? `### 🧭 Hướng Dẫn Sử Dụng Sumi \`v4.6\` (\`15 Phút/Ngày\`)\n\n` +
        `- **Không gian \`🧭 Hôm Nay\`:** Nhìn \`Market Pulse Strip\` (\`VNINDEX · RVol\` + Hộp số \`0/2/4/6 Slot\`), viết & ghim \`📌 Kế hoạch mã\` ở thẻ **\`📋 Kế Hoạch\`**, rà 2 cột *Trong phiên / Tổng vị thế* ở **\`💼 Danh Mục\`**, và lướt **\`🔭 Theo Dõi & Cơ Hội\`** (\`🔔 Cần Chú Ý · ⭐ Watchlist · 🎯 Cơ Hội QMV\`).\n` +
        `- **Không gian \`📈 Phân Tích & Lọc Mã\`:** Bấm **1 nút phóng to chuẩn \`[⤢]\`** trên thanh Dock để mở \`100%\` chiều cao cho \`🛡️ Danh Mục & 141 Chiến Dịch\`, \`🔍 Bộ Lọc QMV\` hoặc \`🧭 Bản Đồ Ngành RRG\` (nhấp đúp dòng mã mở lại đồ thị).\n` +
        `- **Không gian \`🧪 Luyện Tập & Lab\` & \`🤖 Sumi AI Toàn Màn Hình\`:** Rèn phản xạ \`🥋 Dojo & Giả Lập T+2\`, và bấm \`[⤢]\` (\`⌘⇧J\` / \`Alt+C\`) mở **Sumi AI Toàn màn hình 100%** kèm cột trái \`🕘 Lịch sử Session\`!`
      : `### 📈 KỊCH BẢN LONG CÓ ĐIỀU KIỆN (ĐỒNG THUẬN TAM HỢP)\n` +
        `**Đối tượng:** \`${displayTicker}\` · Khung \`${input.interval}\` *(advisory_only = true)*\n\n` +
        `- **Cấu trúc Medio:** \`Uptrend\` · Keylevel quan trọng: **\`${sl}\`** · Hợp lưu Kim cương.\n` +
        `- **Mẫu hình Nukida 123BO:** Điểm 3 nén cạn Vol SMA5 · Room-to-Left \`2.4R\`.\n` +
        `- **Kế hoạch đi vốn:** Chia **3 lô \`1/3 – 1/3 – 1/3\`** chuẩn khóa \`T+2\`, kiểm cổng \`R:R = 2.0R > 1.0\`.\n\n` +
        `> **🦊 Phản biện Cáo:** Nếu đóng nến thủng \`${sl}\` Vol cao (\`Kill Nến Xanh\`), kích hoạt Cắt 1/2 lô khả dụng ngay!`

    const nowMs = Date.now()
    const nonce = Math.random().toString(36).slice(2, 8)
    const userMessageId = blind ? null : `msg_u_${nowMs}_${nonce}`
    const assistantMessageId = blind ? null : `msg_a_${nowMs + 1}_${nonce}`
    if (!blind && userMessageId && assistantMessageId) {
      const tradingDate = input.asOfDate?.trim() || '2026-12-06'
      const intentCode = isOnboardingPrompt ? 'onboarding_and_guide' : 'pretrade_symbol_check'
      webCompanionChatStore.push(
        {
          messageId: userMessageId,
          sessionKey: resolvedSessionKey,
          role: 'user',
          symbolContext: effectiveTicker,
          tradingDate,
          contentMarkdown: input.prompt,
          engineSource: 'user',
          intentCode,
          actionChips: [],
          agentActionChips: [],
          referencedSkills: [],
          createdAtMs: nowMs,
        },
        {
          messageId: assistantMessageId,
          sessionKey: resolvedSessionKey,
          role: 'assistant',
          symbolContext: effectiveTicker,
          tradingDate,
          contentMarkdown: replyMarkdown,
          engineSource: 'deterministic_offline',
          intentCode,
          actionChips: companionChips,
          agentActionChips: actionChips,
          referencedSkills: [
            isOnboardingPrompt ? 'sumi-app-onboarding-mentor' : 'unified-qmv-pa-synthesis',
          ],
          createdAtMs: nowMs + 1,
        },
      )
      const prevMeta = webCompanionSessionMeta.get(resolvedSessionKey)
      const autoTitle = input.prompt.replace(/\s+/g, ' ').trim().slice(0, 56) || 'Phiên đồng hành chính'
      webCompanionSessionMeta.set(resolvedSessionKey, {
        title:
          prevMeta?.title && prevMeta.title !== 'Cuộc trò chuyện mới'
            ? prevMeta.title
            : autoTitle,
        pinned: prevMeta?.pinned ?? false,
        createdAtMs: prevMeta?.createdAtMs ?? nowMs,
        updatedAtMs: nowMs + 1,
      })
    }

    return {
      replyMarkdown,
      runtimeMode: 'deterministic_offline',
      modelUsed: input.model ?? 'sumi-rust-advisor-v3.4',
      toolCalls: ['sumi_symbol_6step_diagnosis', 'sumi_propose_trade_plan_overlay'],
      steeringFiles: blind ? ['mode_blind_dojo.md'] : ['sector_bds_cyclical.md'],
      blindMasked: blind,
      acpErrorNote: null,
      symbolContext: blind ? null : effectiveTicker,
      userMessageId,
      assistantMessageId,
      actionChips,
      companionChips,
      sessionKey: resolvedSessionKey,
      intentCode: isOnboardingPrompt ? 'onboarding_and_guide' : 'pretrade_symbol_check',
    }
  },

  agentRunDojoSparring(scenarios = 3) {
    const n = Math.max(1, Math.min(10, scenarios))
    const episodes = Array.from({ length: n }, (_, i) => ({
      episodeIndex: i + 1,
      aliasCode: `MÃ ẨN #0${i + 1}`,
      realTicker: 'HOSE:FPT',
      theme: 'unified_tam_hop_123bo',
      cutDate: `2024-0${(i % 8) + 1}-15`,
      playbookUsed: 'S10 (Tam Hợp)',
      tradeCount: 1,
      netRMultiple: i % 3 === 2 ? -1.0 : 2.1,
      disciplineScore100: i % 3 === 2 ? 78 : 92,
      grade: i % 3 === 2 ? 'B' : 'S',
      generatedLessonId: i % 3 === 2 ? `les_dojo_${i + 1}` : null,
      summaryVi: i % 3 === 2 ? 'Dừng lỗ đúng SL -1.0R, sinh 1 Lesson Candidate' : 'Đạt TP1 +2.1R chuẩn 123BO',
    }))
    return {
      scenariosRequested: n,
      scenariosCompleted: n,
      avgDisciplineScore: episodes.reduce((a, e) => a + e.disciplineScore100, 0) / n,
      winEpisodes: episodes.filter((e) => e.netRMultiple > 0).length,
      totalNetR: episodes.reduce((a, e) => a + e.netRMultiple, 0),
      lessonsRecorded: episodes.filter((e) => e.generatedLessonId !== null).length,
      episodes,
    }
  },

  agentRunArenaDuel(ticker: string, interval: string) {
    return {
      symbol: ticker,
      interval,
      comparisonMode: 'strategy_benchmark_duel',
      human: {
        label: 'Chiến lược Người dùng (S4)',
        totalReturnPct: 18.4,
        maxDrawdownPct: 11.2,
        winRatePct: 52.0,
        profitFactor: 1.48,
        tradeCount: 25,
        quarantinedRuleViolations: 0,
        disciplineLeakVnd: 0,
      },
      sumiAgent: {
        label: 'Sumi Agent (S10)',
        totalReturnPct: 26.8,
        maxDrawdownPct: 7.4,
        winRatePct: 64.5,
        profitFactor: 2.12,
        tradeCount: 22,
        quarantinedRuleViolations: 0,
        disciplineLeakVnd: 0,
      },
      winner: 'sumi_agent',
      verdictVi: '🤖 Sumi Agent dẫn trước (+26.8% vs +18.4%, MaxDD 7.4%) nhờ lọc cổng R:R > 1.0 & Keylevel Medio.',
      humanMarkers: [],
      agentMarkers: [],
      userTradesCountForSymbol: 0,
      tradeMarkers: [],
      portfolioReferenceHuman: null,
      coachingInsight: `Chưa có lịch sử khớp lệnh hoặc lệnh tập trên ${ticker} — đang so găng mô phỏng chiến lược S4 vs Sumi Agent (S10).`,
    }
  },

  agentListSkillsAndProposals() {
    const slugs = [
      'qmv-topdown-9ball',
      'qmv-6step-diagnosis',
      'qmv-strategy-router',
      'qmv-vpa-merged-candles',
      'qmv-safe-bottom-s2',
      'qmv-ichimoku-trend-s3',
      'qmv-validated-breakout-s4',
      'qmv-active-exit-rebalance-s8',
      'qmv-backtest-ablation-protocol',
      'pa-medio-keylevel-structure',
      'pa-nukida-123bo-execution',
      'unified-qmv-pa-synthesis',
      'sumi-app-onboarding-mentor',
      'sumi-personal-habit-and-mistake-coach',
    ]
    return {
      skills: slugs.map((name) => ({
        name,
        tier: 'canonical',
        description: `Quy trình chuẩn ${name} (QMV × Medio × Nukida)`,
        sha256: 'canonical_sha256',
      })),
      archivedSkills: [],
      curatorTelemetry: [],
      proposals: [],
      ledgerEvents: [],
      recentLessons: [],
    }
  },

  agentPinLearnedSkill(skillName: string, pinned: boolean, asOfDate: string | null) {
    const asOf = asOfDate ?? '2026-12-10'
    return {
      skillName,
      isCanonical: false,
      useCount: 0,
      lastUsedAsOf: null,
      postApprovalEvalCount: 0,
      postApprovalWinCount: 0,
      pinned,
      curatorState: 'active',
      staleReason: null,
      firstSeenAsOf: asOf,
      stateChangedAsOf: asOf,
      updatedAtMs: Date.now(),
    }
  },

  agentRestoreLearnedSkill(skillName: string, asOfDate: string | null) {
    const asOf = asOfDate ?? '2026-12-10'
    return {
      skillName,
      isCanonical: false,
      useCount: 0,
      lastUsedAsOf: asOf,
      postApprovalEvalCount: 0,
      postApprovalWinCount: 0,
      pinned: false,
      curatorState: 'active',
      staleReason: null,
      firstSeenAsOf: asOf,
      stateChangedAsOf: asOf,
      updatedAtMs: Date.now(),
    }
  },

  agentViewSkill(skillName: string) {
    return {
      name: skillName,
      tier: 'canonical',
      description: `Quy trình chuẩn ${skillName}`,
      markdown: `# ${skillName}\nQuy trình chuẩn đã nhúng trong kho tri thức Sumi Agent v3.2.`,
      sha256: 'canonical_sha256',
    }
  },

  forwardScorecardGetDashboard(sealMode = 'live_eod'): ForwardScorecardDashboardDto {
    const entries: ForwardShadowEntryDto[] =
      sealMode === 'replay_60d_audit'
        ? [
            {
              entryId: 'fsc_replay_fpt_1',
              sealMode: 'replay_60d_audit',
              sealDate: '2026-09-10',
              sealedAtMs: 1_757_520_000_000,
              ticker: 'HOSE:FPT',
              moneyTier: 'DT1',
              sourceActor: 'sumi_agent_eod',
              strategyId: 'S10',
              verdictKind: 'ACTIONABLE_LONG',
              orderType: 'LIMIT_TOUCH_LINE',
              nineBallCeiling: '2/3',
              guardChangeAlert: false,
              vnindexMatchedDate: true,
              blackboxProvenance: 'local_proxy_calibrated',
              blackboxStars: 4,
              signalClosePrice: 128000,
              plannedEntryPrice: 128200,
              stopLossPrice: 122500,
              targetTp1Price: 138400,
              dojoDisciplineScore: 93,
              payloadSha256: '9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08',
              sha256Valid: true,
              fillStatus: 'FILLED_LIMIT',
              filledDate: '2026-09-11',
              filledPrice: 128100,
              retT3NetPct: 2.1,
              retT10NetPct: 5.4,
              retT20NetPct: 7.8,
              realizedRT20: 1.75,
              mfe20dPct: 9.2,
              mae20dPct: -1.4,
              vetoSavedLoss: false,
              statusStage: 'COMPLETED_T20',
              lastGradedBarDate: '2026-10-09',
            },
          ]
        : []
    return {
      sealMode,
      totalSealedEntries: entries.length,
      distinctSealedDays: entries.length > 0 ? 12 : 0,
      burnInTargetSessions: 60,
      burnInProgressPct: entries.length > 0 ? 20 : 0,
      staleBarsCount: 0,
      candKArmedEntriesCount: entries.length,
      sha256AllVerified: true,
      tamperedEntriesCount: 0,
      actionableFilledCount: entries.length,
      settledT20TradesCount: entries.length,
      cancelledAtoGapCount: sealMode === 'replay_60d_audit' ? 3 : 0,
      hardVetoCount: sealMode === 'replay_60d_audit' ? 4 : 0,
      hardVetoSettledCount: sealMode === 'replay_60d_audit' ? 4 : 0,
      hardVetoTruePositivePct: sealMode === 'replay_60d_audit' ? 75.0 : 0,
      hitRateT3Pct: entries.length > 0 ? 62.5 : null,
      hitRateT10Pct: entries.length > 0 ? 66.7 : null,
      hitRateT20Pct: entries.length > 0 ? 70.0 : null,
      avgNetRetT20Pct: entries.length > 0 ? 4.85 : null,
      profitFactor: entries.length > 0 ? 1.82 : null,
      expectancyR: entries.length > 0 ? 0.44 : null,
      shadowPortfolioReturnPct: entries.length > 0 ? 8.4 : 0,
      shadowPortfolioMaxDdPct: entries.length > 0 ? 2.9 : 0,
      avgDojoDisciplineScore: 93,
      staleFreeDaysPct: 100,
      qmvRealProvenancePct: 0,
      macro03BuyViolations: 0,
      promotionVerdict: 'SHADOW_ACCUMULATING_SAMPLES',
      promotionVerdictVi: '⏳ ĐANG TÍCH LŨY MẪU THỬ LỬA (Cần ≥ 20 phiên & ≥ 12 lệnh T+20 trên Desktop)',
      gates: [
        {
          gateId: 'gate1_freshness',
          titleVi: 'Cổng 1 — Dữ liệu Nến Sạch (Zero Stale-Bar)',
          passed: true,
          metricLabel: '100.0% khớp ngày VNINDEX',
          targetLabel: '100% khớp ngày VNINDEX',
        },
        {
          gateId: 'gate2_macro_9ball',
          titleVi: 'Cổng 2 — Kỷ luật Vĩ mô 9 Quả Bóng (0/3 = Đứng ngoài)',
          passed: true,
          metricLabel: '0 vi phạm mua khi 0/3',
          targetLabel: '0 lệnh mua khi 9-Ball = 0/3',
        },
        {
          gateId: 'gate3_expectancy',
          titleVi: 'Cổng 3 — Kỳ vọng Dương ròng sau Phí + Thuế 0.25%',
          passed: entries.length >= 12,
          metricLabel: entries.length > 0 ? 'PF 1.82 · E[R] +0.44R' : 'Chưa đủ 12 lệnh T+20',
          targetLabel: 'PF ≥ 1.35 & E[R] ≥ +0.20R (≥ 12 lệnh)',
        },
        {
          gateId: 'gate4_shadow_dd',
          titleVi: 'Cổng 4 — Sụt giảm Tối đa Danh mục Tiền Kiểm',
          passed: true,
          metricLabel: 'MaxDD -2.90%',
          targetLabel: 'Shadow MaxDD ≤ 6.0%',
        },
        {
          gateId: 'gate5_dojo_sha',
          titleVi: 'Cổng 5 — Chữ ký SHA-256 & Kỷ luật Dojo',
          passed: true,
          metricLabel: 'Dojo 93/100 · SHA OK',
          targetLabel: '100% SHA-256 hợp lệ & Dojo ≥ 85',
        },
      ],
      entries,
      strategyHealth:
        entries.length > 0
          ? [
              {
                strategyId: 'S10',
                strategyLabelVi: 'S10 — Tam Hợp QMV × Medio × Nukida',
                filledTradesCount: 16,
                distinctSealedSessions: sealMode === 'replay_60d_audit' ? 60 : 18,
                liveReturnPct: 8.6,
                liveDdPct: 1.45,
                referenceOosMaxDdPct: 3.0,
                watchLineDdPct: 3.0,
                killLineDdPct: 6.0,
                distanceToKillLinePct: (1.45 / 6.0) * 100,
                tradesPer20Sessions: sealMode === 'replay_60d_audit' ? 5.33 : 4.44,
                expectedOosTradesPer20Sessions: 5.0,
                frequencyRatio: sealMode === 'replay_60d_audit' ? 5.33 / 5.0 : 4.44 / 5.0,
                frequencyDriftFlagged: false,
                healthStatus: 'KEEP',
                advisoryNoteVi:
                  'Sức khỏe nằm trong biên chuẩn OOS C5 (DD & tần suất ổn định) — duy trì kỷ luật đi vốn hiện hành.',
                advisoryOnly: true,
              },
            ]
          : [],
    }
  },

  forwardScorecardSealBatch(asOfDate: string | null, sealMode = 'live_eod'): SealBatchReceiptDto {
    return {
      sealMode,
      asOfDate: asOfDate ?? '2026-11-30',
      nineBallCeiling: '2/3',
      guardChangeAlert: false,
      sealedActionable: 3,
      sealedWaitLimit: 2,
      sealedHardVeto: 2,
      newlySettledEntries: 0,
      pitUniverseScanned: 80,
      candKArmedSealed: 2,
    }
  },

  forwardScorecardSealSingle(ticker: string, sourceActor = 'copilot_manual'): ForwardShadowEntryDto {
    return {
      entryId: `fsc_web_${ticker}_${Date.now()}`,
      sealMode: 'live_eod',
      sealDate: '2026-11-30',
      sealedAtMs: Date.now(),
      ticker: ticker.toUpperCase(),
      moneyTier: 'DT1',
      sourceActor,
      strategyId: 'S10',
      verdictKind: 'ACTIONABLE_LONG',
      orderType: 'LIMIT_TOUCH_LINE',
      nineBallCeiling: '2/3',
      guardChangeAlert: false,
      vnindexMatchedDate: true,
      blackboxProvenance: 'local_proxy_calibrated',
      blackboxStars: 4,
      signalClosePrice: 132500,
      plannedEntryPrice: 132600,
      stopLossPrice: 126800,
      targetTp1Price: 143500,
      dojoDisciplineScore: 92,
      payloadSha256: 'a3f1e2d4c5b6a7980123456789abcdef0123456789abcdef0123456789abcdef',
      sha256Valid: true,
      fillStatus: 'PENDING',
      filledDate: null,
      filledPrice: null,
      retT3NetPct: null,
      retT10NetPct: null,
      retT20NetPct: null,
      realizedRT20: null,
      mfe20dPct: null,
      mae20dPct: null,
      vetoSavedLoss: false,
      statusStage: 'OPEN_PENDING',
      lastGradedBarDate: null,
    }
  },

  forwardScorecardSettleNow(_sealMode = 'live_eod'): number {
    return 0
  },

  forwardScorecardRun60dAudit(): ForwardScorecardDashboardDto {
    return this.forwardScorecardGetDashboard('replay_60d_audit')
  },

  autonomousInspectorLoad(
    profile?: string | null,
    useYumekoQmvReal?: boolean | null,
  ): AutonomousInspectorBundleDto {
    const pid = profile?.trim() || 'winning_unified'
    const qmvRealOn = useYumekoQmvReal !== false
    const entryTs = Date.UTC(2024, 1, 15)
    const addTs = Date.UTC(2024, 1, 23)
    const tpTs = Date.UTC(2024, 3, 4)
    const exitTs = Date.UTC(2024, 6, 12)
    return {
      profileId: pid,
      profileLabelVi:
        pid === 'baseline_v321'
          ? 'Baseline v3.2.1 (Trước cải tiến · Legacy)'
          : pid === 'cand_c_v321'
            ? 'Unified CAND_C v3.2.1+ (Max 10 CP · TS 5p)'
            : pid === 'u5_price_vol'
              ? 'Thuần Giá–Khối Lượng U5 (CAND_A · Trước U6 PIT BCTC)'
              : 'Chiến thắng WFO v3.3.1 (CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)',
      availableProfiles: [
        {
          profileId: 'winning_unified',
          labelVi: 'Chiến thắng WFO v3.3.1 (CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)',
        },
        {
          profileId: 'u5_price_vol',
          labelVi: 'Thuần Giá–Khối Lượng U5 (CAND_A · Trước U6 PIT BCTC)',
        },
        { profileId: 'cand_c_v321', labelVi: 'Unified CAND_C v3.2.1+ (Max 10 CP · TS 5p)' },
        { profileId: 'baseline_v321', labelVi: 'Baseline v3.2.1 (Trước cải tiến · Legacy)' },
      ],
      startDate: '2010-01-04',
      endDate: '2026-12-01',
      vnindexLatestDate: '2026-12-01',
      isLiveAutoRefreshed: false,
      totalSessions: 4198,
      initialCashVnd: 1_000_000_000,
      finalNavVnd: 8_245_778_217,
      finalCashVnd: 6_410_220_000,
      finalReceivableCashVnd: 0,
      availableCashT1Vnd: 6_410_220_000,
      latestNineBallCeiling: '2/3',
      latestLeadingBall: 'GROUP_2_DT1',
      latestBbs20Pct: 54.2,
      latestBbs50Pct: 51.8,
      latestMedianRs20Pct: -0.8,
      latestIndexBreadthDivergence: false,
      latestGuardChangeAlert: false,
      latestDt3Overheat: false,
      qmvRealEnabled: qmvRealOn,
      qmvRealSymbolCount: qmvRealOn ? 64 : 0,
      totalReturnPct: 724.58,
      cagrPct: 13.29,
      maxDrawdownPct: 18.27,
      sharpeRatio: 1.15,
      sortinoRatio: 1.62,
      calmarRatio: 0.73,
      vnindexTotalReturnPct: 219.6,
      vnindexCagrPct: 7.16,
      vnindexMaxDrawdownPct: 45.26,
      totalClosedTrades: 429,
      winRatePct: 31.7,
      profitFactor: 2.42,
      expectancyR: 0.61,
      totalFeesAndTaxesVnd: 563_595_223,
      totalTranche2Adds: 195,
      totalTranche3Adds: 98,
      totalRescueHalfCuts: 0,
      totalFloorLockDelays: 1,
      avgConcurrentPositions: 3.95,
      maxConcurrentPositionsReached: 8,
      playbookTradeCounts: { S4: 182, S3: 96, S8: 85, S10: 46, S9: 30, S5: 4, S2: 1 },
      cycleScores: [
        {
          cycleCode: 'C1_2010_2012',
          cycleLabelVi: '2010–2012 (Thắt chặt tiền tệ, lãi suất >20%, ACB/Bầu Kiên)',
          startDate: '2010-01-04',
          endDate: '2012-12-28',
          sessions: 740,
          startNavVnd: 1_000_000_000,
          endNavVnd: 989_692_604,
          cycleReturnPct: -1.03,
          cagrPct: -0.35,
          maxDrawdownPct: 9.05,
          vnindexReturnPct: -19.99,
          vnindexMaxDrawdownPct: 38.72,
          alphaVsVnindexPct: 18.96,
          closedTrades: 33,
          winRatePct: 18.18,
          profitFactor: 0.82,
          avgActivePositions: 1.24,
          pctDaysInCashDefense: 50.8,
          floorLockEvents: 0,
        },
        {
          cycleCode: 'C5_2023_2026',
          cycleLabelVi: '2023–2026 (Phục hồi & phân hóa trụ T+2.5)',
          startDate: '2023-01-03',
          endDate: '2026-11-30',
          sessions: 965,
          startNavVnd: 5_107_969_025,
          endNavVnd: 6_665_122_291,
          cycleReturnPct: 30.48,
          cagrPct: 7.14,
          maxDrawdownPct: 17.16,
          vnindexReturnPct: 58.31,
          vnindexMaxDrawdownPct: 18.11,
          alphaVsVnindexPct: -27.83,
          closedTrades: 109,
          winRatePct: 27.52,
          profitFactor: 1.76,
          avgActivePositions: 4.33,
          pctDaysInCashDefense: 7.3,
          floorLockEvents: 0,
        },
      ],
      equityCurve: [
        {
          timestampMs: Date.UTC(2010, 0, 4),
          date: '2010-01-04',
          cycleCode: 'C1_2010_2012',
          sumiNavVnd: 1_000_000_000,
          vnindexNavVnd: 1_000_000_000,
          drawdownPct: 0,
          investedPct: 0,
          activePositions: 0,
        },
        {
          timestampMs: entryTs,
          date: '2024-02-15',
          cycleCode: 'C5_2023_2026',
          sumiNavVnd: 5_920_000_000,
          vnindexNavVnd: 2_450_000_000,
          drawdownPct: -2.4,
          investedPct: 62.5,
          activePositions: 5,
        },
        {
          timestampMs: Date.UTC(2026, 10, 30),
          date: '2026-11-30',
          cycleCode: 'C5_2023_2026',
          sumiNavVnd: 6_665_122_291,
          vnindexNavVnd: 3_196_000_000,
          drawdownPct: -4.1,
          investedPct: 48.0,
          activePositions: 4,
        },
      ],
      journal: [
        {
          seq: 1,
          campaignId: 1,
          date: '2024-02-15',
          timestampMs: entryTs,
          signalBarTsMs: Date.UTC(2024, 1, 14),
          cycleCode: 'C5_2023_2026',
          actionKind: 'BUY_LO_1',
          ticker: 'HOSE:FPT',
          playbook: 'S4',
          pitMoneyTier: 'DT1',
          nineBallCeiling: '2/3',
          leadingBall: 'B3_BANKS_FINS',
          trancheLabel: 'Lô 1/3',
          nominalShares: 1800,
          rawExecPriceVnd: 105200,
          adjExecPrice: 91400,
          rawAvgEntryVnd: 105200,
          adjAvgEntry: 91400,
          rawStopLossVnd: 99800,
          adjStopLoss: 86700,
          rawTargetPriceVnd: 118700,
          adjTargetPrice: 103100,
          adjSma50AtBar: 84200,
          grossValueVnd: 189_360_000,
          feeAndTaxVnd: 284_040,
          realizedPnlVnd: null,
          realizedReturnPct: null,
          cashAfterVnd: 2_120_000_000,
          navAfterVnd: 5_420_000_000,
          activePositionsAfter: 5,
          rationaleVi:
            'Giải ngân thăm dò Lô 1/3 (Limit Touch-Line, S4 Nền chồng nền Stage-D 5★) [PIT Q4/2023: ROE 24.2%, EPS YoY +22.4%]',
        },
        {
          seq: 2,
          campaignId: 1,
          date: '2024-02-23',
          timestampMs: addTs,
          signalBarTsMs: Date.UTC(2024, 1, 22),
          cycleCode: 'C5_2023_2026',
          actionKind: 'ADD_LO_2',
          ticker: 'HOSE:FPT',
          playbook: 'S4',
          pitMoneyTier: 'DT1',
          nineBallCeiling: '2/3',
          leadingBall: 'B3_BANKS_FINS',
          trancheLabel: 'Lô 2/3',
          nominalShares: 1700,
          rawExecPriceVnd: 111000,
          adjExecPrice: 96440,
          rawAvgEntryVnd: 108017,
          adjAvgEntry: 93848,
          rawStopLossVnd: 99800,
          adjStopLoss: 86700,
          rawTargetPriceVnd: 118700,
          adjTargetPrice: 103100,
          adjSma50AtBar: 85900,
          grossValueVnd: 188_700_000,
          feeAndTaxVnd: 283_050,
          realizedPnlVnd: null,
          realizedReturnPct: null,
          cashAfterVnd: 1_931_000_000,
          navAfterVnd: 5_465_000_000,
          activePositionsAfter: 5,
          rationaleVi: 'Lô 1 khả dụng & lãi đệm +5.5% -> Bồi Lô 2/3',
        },
        {
          seq: 3,
          campaignId: 1,
          date: '2024-04-04',
          timestampMs: tpTs,
          signalBarTsMs: tpTs,
          cycleCode: 'C5_2023_2026',
          actionKind: 'PARTIAL_TP_50',
          ticker: 'HOSE:FPT',
          playbook: 'S4',
          pitMoneyTier: 'DT1',
          nineBallCeiling: '3/3',
          leadingBall: 'B3_BANKS_FINS',
          trancheLabel: 'Chốt 50% Sóng',
          nominalShares: 1700,
          rawExecPriceVnd: 118900,
          adjExecPrice: 103300,
          rawAvgEntryVnd: 108017,
          adjAvgEntry: 93848,
          rawStopLossVnd: 108017,
          adjStopLoss: 93848,
          rawTargetPriceVnd: 118700,
          adjTargetPrice: 103100,
          adjSma50AtBar: 90100,
          grossValueVnd: 202_130_000,
          feeAndTaxVnd: 505_325,
          realizedPnlVnd: 17_995_000,
          realizedReturnPct: 10.07,
          cashAfterVnd: 2_132_000_000,
          navAfterVnd: 5_590_000_000,
          activePositionsAfter: 5,
          rationaleVi: 'Chốt lời 50% phần giao dịch theo sóng tại mục tiêu (lãi ròng +10.1%), nâng SL về hòa vốn',
        },
        {
          seq: 4,
          campaignId: 1,
          date: '2024-07-12',
          timestampMs: exitTs,
          signalBarTsMs: Date.UTC(2024, 6, 11),
          cycleCode: 'C5_2023_2026',
          actionKind: 'EXIT_ALL',
          ticker: 'HOSE:FPT',
          playbook: 'S4',
          pitMoneyTier: 'DT1',
          nineBallCeiling: '2/3',
          leadingBall: 'B3_BANKS_FINS',
          trancheLabel: 'Đóng hết',
          nominalShares: 1800,
          rawExecPriceVnd: 133500,
          adjExecPrice: 133500,
          rawAvgEntryVnd: 108017,
          adjAvgEntry: 93848,
          rawStopLossVnd: 108017,
          adjStopLoss: 93848,
          rawTargetPriceVnd: 118700,
          adjTargetPrice: 103100,
          adjSma50AtBar: 128400,
          grossValueVnd: 240_300_000,
          feeAndTaxVnd: 600_750,
          realizedPnlVnd: 63_264_000,
          realizedReturnPct: 16.73,
          cashAfterVnd: 2_371_000_000,
          navAfterVnd: 5_710_000_000,
          activePositionsAfter: 4,
          rationaleVi: 'Đóng nốt hàng lõi trung hạn do gãy đường xu hướng SMA50 2 phiên xác nhận',
        },
      ],
      campaigns: [
        {
          campaignId: 1,
          tradeId: 1,
          ticker: 'HOSE:FPT',
          cycleCode: 'C5_2023_2026',
          playbook: 'S4',
          pitMoneyTier: 'DT1',
          nineBallCeilingAtEntry: '2/3',
          leadingBallAtEntry: 'B3_BANKS_FINS',
          entryDate: '2024-02-15',
          entryTimestampMs: entryTs,
          exitDate: '2024-07-12',
          exitTimestampMs: exitTs,
          isOpen: false,
          barsHeld: 98,
          maxTrancheReached: 2,
          scaledOutPartial: true,
          floorLockDelays: 0,
          adjInitialEntry: 91400,
          rawInitialEntryVnd: 105200,
          adjAvgEntry: 93848,
          rawAvgEntryVnd: 108017,
          adjInitialSl: 86700,
          rawInitialSlVnd: 99800,
          adjTargetPrice: 103100,
          rawTargetPriceVnd: 118700,
          adjExitOrMarkPrice: 133500,
          rawExitOrMarkPriceVnd: 133500,
          highestAdjSinceEntry: 139200,
          campaignCostVnd: 378_060_000,
          netPnlVnd: 63_264_000,
          returnPct: 16.73,
          rMultiple: 2.85,
          exitReasonLabel: 'TimeStop',
          entryRationaleVi:
            'Giải ngân thăm dò Lô 1/3 (Limit Touch-Line, S4 Nền chồng nền Stage-D 5★) [PIT Q4/2023: ROE 24.2%, EPS YoY +22.4%]',
          exitRationaleVi: 'Đóng nốt hàng lõi trung hạn do gãy đường xu hướng SMA50 2 phiên xác nhận',
          journalSeqs: [1, 2, 3, 4],
          slRatchetPoints: [
            {
              timestampMs: entryTs,
              date: '2024-02-15',
              adjStopLoss: 86700,
              rawStopLossVnd: 99800,
              label: 'SL Khởi tạo',
            },
            {
              timestampMs: tpTs,
              date: '2024-04-04',
              adjStopLoss: 93848,
              rawStopLossVnd: 108017,
              label: 'Chốt sóng -> Hòa vốn',
            },
          ],
        },
      ],
      armedNextSessionOrders: [
        {
          priorityRank: 1,
          actionKind: 'BUY_LO_1',
          side: 'BUY',
          campaignId: null,
          signalDate: '2026-12-01',
          signalTimestampMs: Date.UTC(2026, 11, 1),
          ticker: 'HOSE:FPT',
          exchange: 'HOSE',
          playbook: 'S4',
          pitMoneyTier: 'DT1',
          nineBallCeiling: '2/3',
          leadingBall: 'GROUP_2_DT1',
          trancheLabel: 'Mở Lô 1/3 (8,200 CP · LO 45,600đ, Trần ATO ≤ 46,250đ · khóa T+2)',
          nominalShares: 8200,
          settledSharesT1: 0,
          totalHeldShares: 0,
          rawOrderPriceVnd: 45600,
          rawMaxAtoChaseVnd: 46250,
          maxGapChasePct: 1.5,
          rawAvgEntryVnd: null,
          rawStopLossVnd: 42900,
          rawTargetPriceVnd: 51800,
          adjOrderPrice: 45600,
          adjStopLoss: 42900,
          adjTargetPrice: 51800,
          estimatedGrossVnd: 373_920_000,
          estimatedFeeTaxVnd: 560_880,
          riskPct: 5.92,
          netRrRatio: 2.18,
          currentReturnPct: null,
          currentRMultiple: null,
          latestSlRatchetLabel: 'SL khởi điểm Lô 1',
          pitQuarterLabel: 'Q3/2026',
          pitRoePct: 27.4,
          pitEpsYoyPct: 21.8,
          pitDilutionPct: 0.0,
          rationaleVi:
            'S4 Nền tái tích lũy Hộp 2 trên SMA50 dốc lên (5★) [PIT Q3/2026: ROE 27.4%, EPS YoY +21.8%, Dilution +0.0%]',
        },
        {
          priorityRank: 2,
          actionKind: 'HOLD_SL_RATCHET',
          side: 'HOLD',
          campaignId: 12,
          signalDate: '2026-12-01',
          signalTimestampMs: Date.UTC(2026, 11, 1),
          ticker: 'HOSE:MBB',
          exchange: 'HOSE',
          playbook: 'S3',
          pitMoneyTier: 'DT1',
          nineBallCeiling: '2/3',
          leadingBall: 'GROUP_1_DT1',
          trancheLabel: 'Giữ 18,000 CP (18,000 KD · Lô 2/3)',
          nominalShares: 18000,
          settledSharesT1: 18000,
          totalHeldShares: 18000,
          rawOrderPriceVnd: 26400,
          rawMaxAtoChaseVnd: null,
          maxGapChasePct: 1.5,
          rawAvgEntryVnd: 24500,
          rawStopLossVnd: 24650,
          rawTargetPriceVnd: 29200,
          adjOrderPrice: 26400,
          adjStopLoss: 24650,
          adjTargetPrice: 29200,
          estimatedGrossVnd: 475_200_000,
          estimatedFeeTaxVnd: 0,
          riskPct: 6.63,
          netRrRatio: 1.6,
          currentReturnPct: 7.48,
          currentRMultiple: 1.38,
          latestSlRatchetLabel: 'Dời SL Hòa vốn (+0.6%)',
          pitQuarterLabel: 'Q3/2026',
          pitRoePct: 21.6,
          pitEpsYoyPct: 16.4,
          pitDilutionPct: 0.0,
          rationaleVi:
            'Gồng lãi chiến dịch #12: nắm 18,000 CP (khả dụng T+1: 18,000 CP, đã mở 2/3 lô), canh mốc chặn lãi/cắt lỗ động `Dời SL Hòa vốn (+0.6%)` @ 24,650đ [PIT Q3/2026: ROE 21.6%, EPS YoY +16.4%, Dilution +0.0%]',
        },
      ],
      wfoReport: {
        folds: [
          {
            foldIndex: 1,
            isPeriod: '2010-01..2013-12',
            oosPeriod: '2014-01..2016-12',
            selectedCandidateId: 'CAND_K_U6_VETO_8_TS4_BUF12',
            isReturnPct: 29.39,
            isMaxDdPct: 9.05,
            isObjectiveScore: 1.652,
            oosReturnPct: 49.92,
            oosMaxDdPct: 13.29,
            oosVnindexReturnPct: 31.79,
            oosAlphaPct: 18.14,
            oosProfitFactor: 2.7,
          },
          {
            foldIndex: 2,
            isPeriod: '2012-01..2016-12',
            oosPeriod: '2017-01..2019-12',
            selectedCandidateId: 'CAND_K_U6_VETO_8_TS4_BUF12',
            isReturnPct: 121.47,
            isMaxDdPct: 13.12,
            isObjectiveScore: 2.223,
            oosReturnPct: 47.94,
            oosMaxDdPct: 15.14,
            oosVnindexReturnPct: 43.0,
            oosAlphaPct: 4.94,
            oosProfitFactor: 2.55,
          },
          {
            foldIndex: 3,
            isPeriod: '2015-01..2019-12',
            oosPeriod: '2020-01..2022-12',
            selectedCandidateId: 'CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12',
            isReturnPct: 136.81,
            isMaxDdPct: 12.26,
            isObjectiveScore: 2.711,
            oosReturnPct: 28.72,
            oosMaxDdPct: 19.65,
            oosVnindexReturnPct: 4.18,
            oosAlphaPct: 24.54,
            oosProfitFactor: 2.11,
          },
          {
            foldIndex: 4,
            isPeriod: '2018-01..2022-12',
            oosPeriod: '2023-01..2026-12',
            selectedCandidateId: 'CAND_D_DYNAMIC_8_NO_TS_NO_BUF',
            isReturnPct: 111.13,
            isMaxDdPct: 16.32,
            isObjectiveScore: 2.86,
            oosReturnPct: 13.32,
            oosMaxDdPct: 17.9,
            oosVnindexReturnPct: 58.31,
            oosAlphaPct: -44.99,
            oosProfitFactor: 1.32,
          },
        ],
        stitchedOosSummary: {
          startDate: '2014-01-02',
          endDate: '2026-11-30',
          totalSessions: 3208,
          totalReturnPct: 250.78,
          cagrPct: 10.21,
          maxDrawdownPct: 18.27,
          sharpeRatio: 0.91,
          calmarRatio: 0.56,
          profitFactor: 1.97,
          vnindexReturnPct: 227.57,
          vnindexCagrPct: 9.69,
          vnindexMaxDrawdownPct: 45.26,
          alphaVsVnindexPct: 23.21,
          totalClosedTrades: 356,
        },
        candidateRankings: [
          {
            candidateId: 'CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12',
            labelVi:
              'U7 Phòng Thủ Phân Kỳ Chỉ Số–Độ Rộng + U6 PIT BCTC · Max 8 CP · Chốt 50% · TS T+4',
            isAblationControl: false,
            full16yReturnPct: 724.58,
            full16yCagrPct: 13.29,
            full16yMaxDdPct: 18.27,
            full16yCalmar: 0.73,
            full16yProfitFactor: 2.42,
            meanOosObjectiveScore: 1.78,
            meanOosAlphaPct: 14.2,
            worstOosDdPct: 18.27,
            worstBearCycleDdPct: 13.45,
            compositeWfoScore: 3.412,
            foldsWonInSample: 2,
          },
          {
            candidateId: 'CAND_K_U6_VETO_8_TS4_BUF12',
            labelVi: 'U6 PIT BCTC (Veto Lỗ & Pha Loãng Giấy) · Max 8 CP · Chốt 50% · TS T+4',
            isAblationControl: false,
            full16yReturnPct: 565.52,
            full16yCagrPct: 11.86,
            full16yMaxDdPct: 17.28,
            full16yCalmar: 0.69,
            full16yProfitFactor: 2.22,
            meanOosObjectiveScore: 1.56,
            meanOosAlphaPct: 8.56,
            worstOosDdPct: 16.94,
            worstBearCycleDdPct: 13.79,
            compositeWfoScore: 3.061,
            foldsWonInSample: 1,
          },
          {
            candidateId: 'CAND_A_DYNAMIC_8_TS4_BUF12',
            labelVi: 'Thuần Giá–KL U5 · Max 8 CP · Chốt 50% · TS T+4',
            isAblationControl: false,
            full16yReturnPct: 479.18,
            full16yCagrPct: 10.95,
            full16yMaxDdPct: 19.91,
            full16yCalmar: 0.55,
            full16yProfitFactor: 2.01,
            meanOosObjectiveScore: 1.51,
            meanOosAlphaPct: 7.77,
            worstOosDdPct: 18.45,
            worstBearCycleDdPct: 14.35,
            compositeWfoScore: 1.906,
            foldsWonInSample: 0,
          },
        ],
        winningCandidate: {
          candidateId: 'CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12',
          labelVi:
            'U7 Phòng Thủ Phân Kỳ Chỉ Số–Độ Rộng + U6 PIT BCTC · Max 8 CP · Chốt 50% · TS T+4',
          maxPositionsBull: 8,
          breakoutTimeStopBars: 4,
          coreSma50DryVolBufferPct: 1.2,
          partialTpFraction: 0.5,
          u6PitFundamentalMode: 'quality_veto_plus_pure_rank_conviction',
        },
      },
      ablationLadder: {
        startDate: '2010-01-04',
        endDate: '2026-11-30',
        initialCashVnd: 1_000_000_000,
        steps: [
          {
            stepIndex: 0,
            stepId: 'B0_CAND_C_V321_PLUS',
            labelVi: 'Mốc neo CAND_C v3.2.1+ (Max 10 CP · trước U1..U6)',
            finalNavVnd: 4_551_060_691,
            totalReturnPct: 355.11,
            deltaReturnVsPrevPct: 0,
            cagrPct: 9.38,
            maxDrawdownPct: 23.49,
            sharpeRatio: 0.83,
            calmarRatio: 0.4,
            profitFactor: 1.68,
            totalClosedTrades: 605,
            c1ReturnPct: -1.61,
            c1MaxDdPct: 12.21,
            c4ReturnPct: 55.09,
            c4MaxDdPct: 13.12,
            c5ReturnPct: -1.58,
            c5AlphaPct: -59.89,
            dig2022Buys: 0,
          },
          {
            stepIndex: 1,
            stepId: 'U1_DELIST_90D_LEDGER',
            labelVi: '+U1 · Vá thanh lý hủy niêm yết >90d & khớp sổ closed_trades',
            finalNavVnd: 4_662_832_268,
            totalReturnPct: 366.28,
            deltaReturnVsPrevPct: 11.18,
            cagrPct: 9.53,
            maxDrawdownPct: 22.49,
            sharpeRatio: 0.82,
            calmarRatio: 0.42,
            profitFactor: 1.66,
            totalClosedTrades: 644,
            c1ReturnPct: -1.61,
            c1MaxDdPct: 12.21,
            c4ReturnPct: 50.64,
            c4MaxDdPct: 13.85,
            c5ReturnPct: 7.42,
            c5AlphaPct: -50.89,
            dig2022Buys: 0,
          },
          {
            stepIndex: 2,
            stepId: 'U2_CEILING_BO_AND_NODE2_HTF',
            labelVi: '+U2 · Mở trần động S4/S5 & Fix Node2 cờ đuôi nheo',
            finalNavVnd: 4_716_444_103,
            totalReturnPct: 371.64,
            deltaReturnVsPrevPct: 5.36,
            cagrPct: 9.61,
            maxDrawdownPct: 22.51,
            sharpeRatio: 0.82,
            calmarRatio: 0.43,
            profitFactor: 1.65,
            totalClosedTrades: 646,
            c1ReturnPct: -1.61,
            c1MaxDdPct: 12.21,
            c4ReturnPct: 52.48,
            c4MaxDdPct: 13.82,
            c5ReturnPct: 5.86,
            c5AlphaPct: -52.45,
            dig2022Buys: 0,
          },
          {
            stepIndex: 3,
            stepId: 'U3_NARROW_DT2_AND_LEADER_LO3',
            labelVi: '+U3 · Siết DT2 pha hẹp 2/3 & mở ADD_LO_3 trụ dẫn sóng',
            finalNavVnd: 5_698_796_064,
            totalReturnPct: 469.88,
            deltaReturnVsPrevPct: 98.24,
            cagrPct: 10.84,
            maxDrawdownPct: 15.98,
            sharpeRatio: 0.97,
            calmarRatio: 0.68,
            profitFactor: 2.07,
            totalClosedTrades: 538,
            c1ReturnPct: -3.07,
            c1MaxDdPct: 9.33,
            c4ReturnPct: 55.57,
            c4MaxDdPct: 13.15,
            c5ReturnPct: 19.84,
            c5AlphaPct: -38.48,
            dig2022Buys: 0,
          },
          {
            stepIndex: 4,
            stepId: 'U4_SLOT_ROTATION_AND_INTRADAY_PIT',
            labelVi: '+U4 · Hoán đổi ghế có điều kiện & thăng hạng DT3->DT2 nội quý',
            finalNavVnd: 5_449_667_214,
            totalReturnPct: 444.97,
            deltaReturnVsPrevPct: -24.91,
            cagrPct: 10.55,
            maxDrawdownPct: 15.95,
            sharpeRatio: 0.95,
            calmarRatio: 0.66,
            profitFactor: 2.04,
            totalClosedTrades: 542,
            c1ReturnPct: -3.07,
            c1MaxDdPct: 9.33,
            c4ReturnPct: 52.33,
            c4MaxDdPct: 13.81,
            c5ReturnPct: 19.9,
            c5AlphaPct: -38.41,
            dig2022Buys: 0,
          },
          {
            stepIndex: 5,
            stepId: 'U5_PRICE_VOL_CONCENTRATION_TP',
            labelVi: '+U5 · Tập trung vốn thuần Giá–KL (Max 8 CP · TS T+4 · Đệm SMA50 1.2%)',
            finalNavVnd: 5_800_611_234,
            totalReturnPct: 480.06,
            deltaReturnVsPrevPct: 35.09,
            cagrPct: 10.96,
            maxDrawdownPct: 19.91,
            sharpeRatio: 0.96,
            calmarRatio: 0.55,
            profitFactor: 2.02,
            totalClosedTrades: 474,
            c1ReturnPct: -2.61,
            c1MaxDdPct: 11.11,
            c4ReturnPct: 53.63,
            c4MaxDdPct: 14.35,
            c5ReturnPct: 19.31,
            c5AlphaPct: -39.0,
            dig2022Buys: 0,
          },
          {
            stepIndex: 6,
            stepId: 'U6_PIT_BCTC_EPS_ROE_AND_ANTI_DILUTION',
            labelVi: '+U6 · Lọc BCTC Quý PIT (IAS-33 EPS/ROE YoY, TT 96/2020 & Chống Pha Loãng Giấy)',
            finalNavVnd: 6_655_189_950,
            totalReturnPct: 565.52,
            deltaReturnVsPrevPct: 86.34,
            cagrPct: 11.86,
            maxDrawdownPct: 17.28,
            sharpeRatio: 1.03,
            calmarRatio: 0.69,
            profitFactor: 2.22,
            totalClosedTrades: 445,
            c1ReturnPct: -1.03,
            c1MaxDdPct: 9.05,
            c4ReturnPct: 57.27,
            c4MaxDdPct: 13.79,
            c5ReturnPct: 30.29,
            c5AlphaPct: -28.02,
            dig2022Buys: 0,
          },
          {
            stepIndex: 7,
            stepId: 'U7_INDEX_BREADTH_DIVERGENCE_DEFENSE',
            labelVi:
              '+U7 · Phòng thủ Phân kỳ Chỉ số–Độ rộng (Kéo trụ xanh vỏ đỏ lòng) & Ưu tiên ghế EPS/ROE YoY',
            finalNavVnd: 8_245_778_217,
            totalReturnPct: 724.58,
            deltaReturnVsPrevPct: 159.06,
            cagrPct: 13.29,
            maxDrawdownPct: 18.27,
            sharpeRatio: 1.15,
            calmarRatio: 0.73,
            profitFactor: 2.42,
            totalClosedTrades: 429,
            c1ReturnPct: 1.82,
            c1MaxDdPct: 7.89,
            c4ReturnPct: 55.41,
            c4MaxDdPct: 13.45,
            c5ReturnPct: 34.17,
            c5AlphaPct: -24.14,
            dig2022Buys: 0,
          },
        ],
      },
    }
  },

  autonomousInspectorRunLive(
    dialect?: string | null,
    useYumekoQmvReal?: boolean | null,
  ): AutonomousInspectorBundleDto {
    const d = dialect?.trim() ?? ''
    if (d === 'legacy' || d === 'baseline_v321') {
      return this.autonomousInspectorLoad('baseline_v321', useYumekoQmvReal)
    }
    if (d === 'cand_c_v321') {
      return this.autonomousInspectorLoad('cand_c_v321', useYumekoQmvReal)
    }
    if (d === 'u5_price_vol') {
      return this.autonomousInspectorLoad('u5_price_vol', useYumekoQmvReal)
    }
    return this.autonomousInspectorLoad('winning_unified', useYumekoQmvReal)
  },

  // ─── Sumi v3.4.0 Personal Trading Coach & Companion Web Fallback ─────────────

  agentListCompanionChat(sessionKey?: string | null, limit = 120) {
    const blind = Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN'))
    if (blind) return []
    const sk = normalizeWebCopilotSessionKey(sessionKey)
    return webCompanionChatStore.filter((m) => m.sessionKey === sk).slice(-Math.max(1, limit))
  },

  agentClearCompanionChat(sessionKey?: string | null) {
    const blind = Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN'))
    if (blind) return 0
    const sk = normalizeWebCopilotSessionKey(sessionKey)
    const kept = webCompanionChatStore.filter((m) => m.sessionKey !== sk)
    const removed = webCompanionChatStore.length - kept.length
    webCompanionChatStore.length = 0
    webCompanionChatStore.push(...kept)
    webCompanionSessionMeta.delete(sk)
    return removed
  },

  agentListCompanionChatSessions(limit = 60): CompanionChatSessionSummaryDto[] {
    const blind = Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN'))
    if (blind) return []
    return summarizeWebCompanionSessions(limit)
  },

  agentCreateCompanionChatSession(title?: string | null): CompanionChatSessionSummaryDto {
    const blind = Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN'))
    if (blind) {
      throw new Error('Đang thi mù Blind Dojo — không mở phiên trò chuyện chính mới để chống lộ đề.')
    }
    const nowMs = Date.now()
    const short8 = Math.random().toString(36).slice(2, 10)
    const sessionKey = `copilot:thread_${nowMs}_${short8}`
    const cleanTitle = (title ?? '').trim().slice(0, 56) || 'Cuộc trò chuyện mới'
    webCompanionSessionMeta.set(sessionKey, {
      title: cleanTitle,
      pinned: false,
      createdAtMs: nowMs,
      updatedAtMs: nowMs,
    })
    return {
      sessionKey,
      title: cleanTitle,
      lastSymbolContext: null,
      lastTradingDate: null,
      previewSnippet: '',
      messageCount: 0,
      pinned: false,
      createdAtMs: nowMs,
      updatedAtMs: nowMs,
    }
  },

  agentRenameCompanionChatSession(
    sessionKey: string,
    title: string,
  ): CompanionChatSessionSummaryDto {
    const blind = Boolean(webReplay && webReplay.ticker.startsWith('MÃ ẨN'))
    if (blind) {
      throw new Error('Đang thi mù Blind Dojo — không đổi tên phiên trò chuyện chính để chống lộ đề.')
    }
    const sk = normalizeWebCopilotSessionKey(sessionKey)
    const cleanTitle = title.replace(/\s+/g, ' ').trim().slice(0, 56)
    if (!cleanTitle) {
      throw new Error('Tiêu đề phiên hội thoại không được để trống.')
    }
    const nowMs = Date.now()
    const prev = webCompanionSessionMeta.get(sk)
    webCompanionSessionMeta.set(sk, {
      title: cleanTitle,
      pinned: prev?.pinned ?? false,
      createdAtMs: prev?.createdAtMs ?? nowMs,
      updatedAtMs: nowMs,
    })
    const found = summarizeWebCompanionSessions(200).find((s) => s.sessionKey === sk)
    return (
      found ?? {
        sessionKey: sk,
        title: cleanTitle,
        lastSymbolContext: null,
        lastTradingDate: null,
        previewSnippet: '',
        messageCount: 0,
        pinned: false,
        createdAtMs: nowMs,
        updatedAtMs: nowMs,
      }
    )
  },

  companionSyncRealPortfolio() {
    return {
      workspaceRevision: 'rev_web_preview_v340',
      asOf: '2026-12-06',
      navVnd: 1_250_000_000,
      cashVnd: 375_000_000,
      openHoldingsCount: 2,
      totalTransactionsStored: 84,
      totalDividendsStored: 6,
      fullResyncPerformed: false,
      pagesFetched: 1,
      borrowedFromYumekoVault: true,
      backfilledSymbols: [],
      syncedAtMs: Date.now(),
    }
  },

  companionGetRealPortfolioShield() {
    return {
      doraemiConnected: true,
      hasPersonalReadScope: true,
      personalScopeUpgradeRequired: false,
      borrowedFromYumekoVault: true,
      workspace: {
        workspaceRevision: 'rev_web_preview_v340',
        asOf: '2026-12-06',
        navVnd: 1_250_000_000,
        cashVnd: 375_000_000,
        marketValueVnd: 875_000_000,
        openingDate: '2021-01-04',
        openingCashVnd: 500_000_000,
        annualTable: [
          {
            year: 2024,
            state: 'closed',
            navOpenVnd: 920_000_000,
            navEndVnd: 1_080_000_000,
            externalFlowVnd: 0,
            pnlVnd: 160_000_000,
            realizedPnlVnd: 145_000_000,
            cashDividendsVnd: 15_000_000,
          },
          {
            year: 2025,
            state: 'closed',
            navOpenVnd: 1_080_000_000,
            navEndVnd: 1_190_000_000,
            externalFlowVnd: 0,
            pnlVnd: 110_000_000,
            realizedPnlVnd: 98_000_000,
            cashDividendsVnd: 12_000_000,
          },
          {
            year: 2026,
            state: 'ytd',
            navOpenVnd: 1_190_000_000,
            navEndVnd: 1_250_000_000,
            externalFlowVnd: 0,
            pnlVnd: 60_000_000,
            realizedPnlVnd: 42_000_000,
            cashDividendsVnd: 18_000_000,
          },
        ],
        advisorProfile: {
          state: 'configured',
          riskProfile: 'balanced',
          investmentGoal: 'balanced_growth',
          timeHorizon: 'medium_term',
          styleLock: 'trading',
          navVnd: 1_250_000_000,
          maxSymbolAllocationPct: 20,
          minCashBufferPct: 10,
          stagedOrderFraction: 1 / 3,
          averagingDownPolicy: 'disabled',
        },
        syncedAtMs: Date.now(),
        borrowedFromYumeko: true,
      },
      shield: {
        synced: true,
        workspaceRevision: 'rev_web_preview_v340',
        asOf: '2026-12-06',
        navVnd: 1_250_000_000,
        cashVnd: 375_000_000,
        cashRatioPct: 30,
        minCashBufferPct: 10,
        maxSymbolAllocationPct: 20,
        cashBufferOk: true,
        borrowedFromYumekoVault: true,
        syncedAtMs: Date.now(),
        totalTransactions20212026: 84,
        urgentAlertCount: 0,
        summaryVi:
          'Khiên Danh Mục an toàn: đang giữ 2 mã (Tiền mặt 30.0% NAV) · Tất cả đều nằm trên mốc bảo vệ cấu trúc.',
        dayPnlTotalVnd: 11_700_000,
        dayPnlPctNav: 0.945,
        holdings: [
          {
            symbol: 'FPT',
            canonicalTicker: 'HOSE:FPT',
            instrumentKind: 'equity',
            quantity: 4_000,
            avgCostVnd: 124_500,
            marketPriceVnd: 136_000,
            marketValueVnd: 544_000_000,
            navWeightPct: 43.52,
            exceedsMaxWeightCap: true,
            unrealizedPnlVnd: 46_000_000,
            unrealizedPnlPct: 9.24,
            currentCloseSplits: 136_000,
            splitFactorK: 1,
            stopLossKeylevelVnd: 127_500,
            sma20Vnd: 131_200,
            sma50Vnd: 126_800,
            distToStopLossPct: 6.67,
            shieldStance: 'GIU_THEO_SONG',
            shieldNoteVi: 'Cấu trúc ổn định trên Keylevel (127,500đ) · Lưu ý tỷ trọng 43.5% > trần 20% NAV.',
            prevCloseVnd: 133_800,
            dayChangePct: 1.644,
            dayPnlVnd: 8_800_000,
            dayRvol20: 1.38,
          },
          {
            symbol: 'ACB',
            canonicalTicker: 'HOSE:ACB',
            instrumentKind: 'equity',
            quantity: 12_500,
            avgCostVnd: 25_200,
            marketPriceVnd: 26_480,
            marketValueVnd: 331_000_000,
            navWeightPct: 26.48,
            exceedsMaxWeightCap: true,
            unrealizedPnlVnd: 16_000_000,
            unrealizedPnlPct: 5.08,
            currentCloseSplits: 26_480,
            prevCloseVnd: 26_248,
            dayChangePct: 0.884,
            dayPnlVnd: 2_900_000,
            dayRvol20: 1.12,
            splitFactorK: 1,
            stopLossKeylevelVnd: 24_600,
            sma20Vnd: 25_800,
            sma50Vnd: 25_100,
            distToStopLossPct: 7.64,
            shieldStance: 'GIU_THEO_SONG',
            shieldNoteVi: 'Cấu trúc ổn định trên Keylevel (24,600đ) · Đệm an toàn +7.6%.',
          },
        ],
      },
    }
  },

  companionGetForensicsReport() {
    return {
      asOf: '2026-12-06',
      fingerprint: {
        asOf: '2026-12-06',
        totalEquityCampaigns: 36,
        closedCampaignsCount: 34,
        openCampaignsCount: 2,
        cwCampaignsExcluded: 2,
        cwRealizedPnlVnd: -3_500_000,
        totalRealizedNetPnlVnd: 285_000_000,
        totalDisciplineLeakVnd: 142_500_000,
        totalMissedUpsideM05Vnd: 48_000_000,
        totalFeeAndTaxVnd: 21_400_000,
        overallComplianceRatePct: 69.4,
        improvementTrendVi: 'Tỷ lệ tuân thủ tăng mạnh từ 48% (2022) lên 84% (2026).',
        topMistakes: [
          {
            mistakeCode: 'M02_FOMO_CHASE',
            shortCode: 'M02',
            titleVi: 'Đua Lệnh FOMO Giá Xanh/Trần · Lưng Chừng Xa Nền',
            campaignCount: 11,
            losingCount: 8,
            lossRatePct: 72.7,
            financialDamageVnd: 86_400_000,
            mostRecentSymbol: 'SSI',
            mostRecentDate: '2025-09-18',
            coachingRemedyVi:
              'Không bấm mua đuổi khi giá cách SMA20 / Keylevel > +5.5%; đặt lệnh LO canh nhịp retest.',
          },
          {
            mistakeCode: 'M04_BAGHOLDING_NO_SL',
            shortCode: 'M04',
            titleVi: 'Gồng Lỗ Không Chịu Cắt (Thủng Keylevel & SMA50)',
            campaignCount: 5,
            losingCount: 5,
            lossRatePct: 100,
            financialDamageVnd: 56_100_000,
            mostRecentSymbol: 'DIG',
            mostRecentDate: '2022-04-22',
            coachingRemedyVi:
              'Cài mốc cắt lỗ cứng dưới Keylevel Medio ngay lúc mua; thủng Keylevel khi hàng khả dụng là Cắt 1/2.',
          },
        ],
        annualBreakdown: [
          {
            year: 2022,
            campaignCount: 9,
            compliantCampaignCount: 4,
            quarantinedCampaignCount: 5,
            complianceRatePct: 44.4,
            realizedNetPnlVnd: -42_000_000,
            validMethodPnlVnd: 38_000_000,
            disciplineLeakCostVnd: 80_000_000,
            feeAndTaxDragVnd: 5_200_000,
            topMistakeCode: 'M04_BAGHOLDING_NO_SL',
          },
          {
            year: 2025,
            campaignCount: 12,
            compliantCampaignCount: 9,
            quarantinedCampaignCount: 3,
            complianceRatePct: 75.0,
            realizedNetPnlVnd: 98_000_000,
            validMethodPnlVnd: 132_000_000,
            disciplineLeakCostVnd: 34_000_000,
            feeAndTaxDragVnd: 6_100_000,
            topMistakeCode: 'M02_FOMO_CHASE',
          },
          {
            year: 2026,
            campaignCount: 15,
            compliantCampaignCount: 12,
            quarantinedCampaignCount: 3,
            complianceRatePct: 80.0,
            realizedNetPnlVnd: 229_000_000,
            validMethodPnlVnd: 257_500_000,
            disciplineLeakCostVnd: 28_500_000,
            feeAndTaxDragVnd: 10_100_000,
            topMistakeCode: 'M02_FOMO_CHASE',
          },
        ],
      },
      sixGapAttribution: {
        periodLabel: '2021–2026',
        referenceInitialCapitalVnd: 500_000_000,
        realRealizedNetPnlVnd: 285_000_000,
        systemDisciplinedBenchmarkPnlVnd: 490_000_000,
        totalGapRealMinusSystemVnd: -205_000_000,
        buckets: [
          {
            gapId: 'G1_DISCIPLINE_QUARANTINE',
            shortCode: 'G1',
            titleVi: 'Rò rỉ Kỷ luật Vào lệnh & Cắt lỗ (Quarantined M01..M04, M06..M10)',
            impactVnd: -142_500_000,
            shareOfTotalGapPct: (142_500_000 / 255_000_000) * 100,
            affectedCampaigns: 16,
            noteVi: 'Tổng thiệt hại từ các chiến dịch vi phạm quy tắc gốc đã bị cách ly theo Điều 8 Hiến pháp.',
          },
          {
            gapId: 'G2_M05_EARLY_EXIT',
            shortCode: 'G2',
            titleVi: 'Rò rỉ Điểm Chốt lời Sớm (M05 Disposition Early Exit)',
            impactVnd: -48_000_000,
            shareOfTotalGapPct: (48_000_000 / 255_000_000) * 100,
            affectedCampaigns: 5,
            noteVi: 'Lợi nhuận bỏ lỡ do bán non cảm tính trên các lệnh đúng xu hướng so với quy tắc nuôi sóng 50% theo SMA20/SMA50.',
          },
          {
            gapId: 'G3_FEES_TAX_SLIPPAGE',
            shortCode: 'G3',
            titleVi: 'Ma sát Phí, Thuế & Trượt giá Khớp lệnh (Fees, Tax & Execution Slippage)',
            impactVnd: -24_600_000,
            shareOfTotalGapPct: (24_600_000 / 255_000_000) * 100,
            affectedCampaigns: 52,
            noteVi: 'Tổng phí mua 0.15%, thuế + phí bán 0.25% và chênh lệch giá khớp thực tế so với giá tham chiếu tín hiệu.',
          },
          {
            gapId: 'G4_T25_SETTLEMENT_LIMIT_LOCK',
            shortCode: 'G4',
            titleVi: 'Độ trễ Thanh toán T+2.5 & Tắc Thanh khoản Trần/Sàn (Settlement & Limit-Lock Drag)',
            impactVnd: -11_400_000,
            shareOfTotalGapPct: (11_400_000 / 255_000_000) * 100,
            affectedCampaigns: 4,
            noteVi: 'Thiệt hại phát sinh trên các phiên gãy hỗ trợ khi hàng chưa về tài khoản hoặc mở cửa khóa sàn.',
          },
          {
            gapId: 'G5_BOARD_LOT_SPLIT_RESIDUALS',
            shortCode: 'G5',
            titleVi: 'Làm tròn Lô chẵn 100 CP & Nhiễu Chia tách/Cổ tức (Board-Lot & Split Residuals)',
            impactVnd: -3_500_000,
            shareOfTotalGapPct: (3_500_000 / 255_000_000) * 100,
            affectedCampaigns: 9,
            noteVi: 'Phần vốn lẻ không chia hết cho lô 100 CP và phần dư cổ phiếu lẻ sau chia tách.',
          },
          {
            gapId: 'G6_SIZING_CASH_UTILIZATION_DELTA',
            shortCode: 'G6',
            titleVi: 'Khác biệt Phân bổ Vốn & Tỷ trọng Tiền mặt (Sizing & Cash Utilization Delta)',
            impactVnd: 25_000_000,
            shareOfTotalGapPct: (25_000_000 / 255_000_000) * 100,
            affectedCampaigns: 52,
            noteVi: 'Phần chênh lệch còn lại do đi vốn thực tế khác tỷ trọng chuẩn 1/3 – 1/3 – 1/3 của mô hình.',
          },
        ],
      },
      campaigns: [
        {
          campaignId: 'camp_SSI_20250918_1',
          symbol: 'SSI',
          canonicalTicker: 'HOSE:SSI',
          instrumentKind: 'equity',
          status: 'closed',
          seededFromOpening: false,
          entryDate: '2025-09-18',
          exitDate: '2025-09-26',
          entryTimestampMs: 1_758_153_600_000,
          exitTimestampMs: 1_758_844_800_000,
          holdingBars: 6,
          totalBuyQtyNominal: 5_000,
          totalSellQtyNominal: 5_000,
          remainingQtySplitsEquiv: 0,
          avgEntryPriceVnd: 29_800,
          avgEntryPriceSplits: 29_800,
          avgExitPriceVnd: 27_400,
          avgExitPriceSplits: 27_400,
          totalBuyCostVnd: 149_000_000,
          totalSellProceedsVnd: 137_000_000,
          cashDividendsVnd: 0,
          totalFeeTaxVnd: 560_000,
          realizedNetPnlVnd: -12_560_000,
          realizedReturnPct: -8.43,
          maePct: -9.1,
          mfePct: 1.2,
          mfeR: 0.25,
          realizedR: -1.68,
          postExit20dMfePct: 3.1,
          postExit40dMfePct: 4.5,
          postExitResolvedDate: null,
          entryMedioKeylevelSplits: 27_200,
          entryNukidaTouchSplits: 27_900,
          entrySma20Splits: 27_500,
          entrySma50Splits: 26_400,
          mistakeCodes: ['M02_FOMO_CHASE'],
          isQuarantinedRuleViolation: true,
          summaryNoteVi: 'Phạm 1 lỗi kỷ luật: M02: Đua Lệnh FOMO Giá Xanh/Trần (+8.4% trên SMA20)',
          realizedPartialPnlVnd: 0,
          openUnrealizedPnlVnd: 0,
          remainingQtyNominal: 0,
          remainingWacVnd: 0,
          peakUnrealizedPnlVnd: 1_788_000,
          isRoundTripGiveback: false,
          isTimeStopT5Violation: true,
          isCutFlowersWaterWeeds: false,
          isLuckyQuarantineWin: false,
          isAdministrativeSeeded: false,
          legs: [
            {
              txUid: 'tx_ssi_b1',
              tradeDate: '2025-09-18',
              timestampMs: 1_758_153_600_000,
              orderSide: 'BUY',
              quantity: 5_000,
              priceVnd: 29_800,
              priceSplits: 29_800,
              splitFactorK: 1,
              grossAmountVnd: 149_000_000,
              feeVnd: 223_500,
              taxPitVnd: 0,
              distToSma20Pct: 8.36,
              medioKeylevelSplits: 27_200,
              mistakeCodes: ['M02_FOMO_CHASE'],
            },
            {
              txUid: 'tx_ssi_s1',
              tradeDate: '2025-09-26',
              timestampMs: 1_758_844_800_000,
              orderSide: 'SELL',
              quantity: 5_000,
              priceVnd: 27_400,
              priceSplits: 27_400,
              splitFactorK: 1,
              grossAmountVnd: 137_000_000,
              feeVnd: 205_500,
              taxPitVnd: 137_000,
              distToSma20Pct: -0.5,
              medioKeylevelSplits: 27_200,
              mistakeCodes: [],
            },
          ],
        },
      ],
    }
  },

  companionEvaluatePretradeGuard(query: {
    symbol: string
    side?: string
    entryPrice?: number | null
    stopLoss?: number | null
    targetPrice?: number | null
    quantity?: number | null
    accountEquityVnd?: number | null
    maxPositionPct?: number | null
    pricePlane?: string | null
    nineBallCeiling?: string
    guardChangeAlert?: boolean
    asOf?: string | null
  }) {
    const sym = (query.symbol.split(':').pop() ?? query.symbol).toUpperCase()
    const nav =
      query.accountEquityVnd && Number.isFinite(query.accountEquityVnd) && query.accountEquityVnd > 0
        ? query.accountEquityVnd
        : 1_250_000_000
    const maxCapPct =
      query.maxPositionPct && Number.isFinite(query.maxPositionPct) && query.maxPositionPct > 0
        ? Math.min(100, Math.max(2, query.maxPositionPct))
        : 20
    const px = query.entryPrice ?? 30_000
    const qty = query.quantity ?? 1_000
    const projWeightPct = ((px * qty) / nav) * 100
    const warnings = []
    if (query.nineBallCeiling === '0/3' || query.guardChangeAlert) {
      warnings.push({
        mistakeCode: 'M01_COUNTER_REGIME_BUY',
        shortCode: 'M01',
        titleVi: 'Mua Ngược Bão Vĩ Mô (9 Bóng 0/3 · Đổi Gác)',
        historicalOccurrences: 4,
        historicalLosses: 4,
        historicalDamageVnd: 38_000_000,
        recentExampleSymbol: 'DIG',
        recentExampleDate: '2022-04-22',
        warningMessageVi: '9 Quả Bóng đang báo 0/3 — Cấm mở mua mới ngược bão vĩ mô!',
      })
    }
    if (projWeightPct > maxCapPct + 0.2) {
      warnings.push({
        mistakeCode: 'M09_OVERSIZED_SINGLE_BET',
        shortCode: 'M09',
        titleVi: 'Đi Vốn Quá Tay (Vượt Trần 20% NAV / All-in 1 Cục)',
        historicalOccurrences: 6,
        historicalLosses: 4,
        historicalDamageVnd: 45_000_000,
        recentExampleSymbol: sym,
        recentExampleDate: '2025-09-18',
        warningMessageVi: `Tỷ trọng dự kiến ${projWeightPct.toFixed(1)}% vượt trần ${maxCapPct.toFixed(0)}% NAV/mã!`,
      })
    }
    const passed = warnings.length === 0
    return {
      symbol: sym,
      severity:
        query.nineBallCeiling === '0/3' || Boolean(query.guardChangeAlert)
          ? 'HARD_VETO'
          : passed
            ? 'CLEAR'
            : 'HIGH_RISK_DEJA_VU',
      passedClean: passed,
      currentSymbolWeightPct: 0,
      projectedSymbolWeightPct: projWeightPct,
      maxSymbolAllocationPct: maxCapPct,
      openHoldingsCount: 2,
      nineBallMaxHoldings: 7,
      recommendedWaitPriceVnd: Math.round(px * 0.96),
      triggeredWarnings: warnings,
      bannerMarkdownVi: passed
        ? `✅ Cổng kỷ luật cho mã \`${sym}\` thông thoáng (Tỷ trọng dự kiến ${projWeightPct.toFixed(1)}% <= 20% NAV).`
        : `⚠️ **CẢNH BÁO TỪ LỊCH SỬ 2021–2026:** ${warnings.map((w) => w.warningMessageVi).join(' ')}`,
      matchedSymbolPastLosses:
        sym === 'SSI' && (!query.asOf || query.asOf >= '2025-09-18')
          ? [
              {
                campaignId: 'camp_SSI_20250918_1',
                symbol: 'SSI',
                status: 'closed',
                entryDate: '2025-09-18',
                exitDate: '2025-09-26',
                realizedNetPnlVnd: -12_560_000,
                realizedReturnPct: -8.43,
                maePct: -9.1,
                mfePct: 1.2,
                peakUnrealizedPnlVnd: 1_788_000,
                isRoundTripGiveback: false,
                mistakeCodes: ['M02'],
              },
            ]
          : [],
    }
  },

  companionGetRoutineStatus() {
    return {
      nowIctIso: '2026-12-06T08:45:00+07:00',
      tradingDate: '2026-12-06',
      isVnTradingDay: true,
      isVnHoliday: false,
      phase: 'morning_briefing0840',
      phaseCode: 'morning_0840',
      phaseLabelVi: '08:40 · Bản Tin Cà Phê Sáng & Khóa Kế Hoạch (3 phút)',
      suppressNonUrgentAlerts: false,
      urgentOverrideActive: false,
      urgentOverrideReasonVi: null,
      nineBallCeilingCode: '2/3',
      guardChangeAlert: false,
      checklist: {
        tradingDate: '2026-12-06',
        isVnTradingDay: true,
        step1Macro9ballDone: true,
        step2PortfolioSlDone: false,
        step3TopMistakePledgeDone: false,
        topMistakeCode: 'M02',
        topMistakeTitleVi: 'Đua Lệnh FOMO Giá Xanh/Trần · Lưng Chừng Xa Nền',
        todayNewFillsCount: 0,
        eod5sChoice: null,
        dojoReplayDone: false,
        suggestedDojoReplay: {
          campaignId: 'camp_SSI_20250918_1',
          symbol: 'SSI',
          canonicalTicker: 'HOSE:SSI',
          entryDate: '2025-09-18',
          mistakeShortCode: 'M02',
          mistakeTitleVi: 'Đua Lệnh FOMO Giá Xanh/Trần · Lưng Chừng Xa Nền',
          historicalPnlVnd: -12_560_000,
          promptVi:
            'Đánh lại mù (ẩn tên mã) tình huống ngày 2025-09-18 từng phạm `M02` (-12.6 triệu VND) để luyện phản xạ kỷ luật.',
        },
        completedStepsCount: 1,
        totalRequiredSteps: 3,
        dayCompleted: false,
        updatedAtMs: Date.now(),
      },
      prefs: {
        calmModeIntraday: true,
        macosNotificationsEnabled: true,
        telegramNotificationsEnabled: false,
        currentStreakDays: 5,
        bestStreakDays: 12,
        lastCompletedTradingDate: '2026-12-04',
        updatedAtMs: Date.now(),
      },
      pendingReminders: [],
      dueReminders: [],
      weeklyCompliancePct: 85.7,
      coachHeadlineVi:
        'Chào buổi sáng! 9 Quả Bóng hôm nay mở trần vốn `2/3` · Hoàn tất 1/3 bước Checklist để giữ chuỗi 🔥 5 ngày.',
    }
  },

  companionRecordChecklistAction() {
    return {
      calmModeIntraday: true,
      macosNotificationsEnabled: true,
      telegramNotificationsEnabled: false,
      currentStreakDays: 6,
      bestStreakDays: 12,
      lastCompletedTradingDate: '2026-12-06',
      updatedAtMs: Date.now(),
    }
  },

  companionScheduleNaturalReminder(prompt: string, symbol?: string | null) {
    return {
      reminderId: `rem_${Date.now()}`,
      title: prompt,
      symbol: symbol ?? 'FPT',
      triggerPriceVnd: null,
      scheduledAtIct: '2026-12-07T08:45:00+07:00',
      scheduledEpochMs: Date.now() + 86_400_000,
      recurrence: 'once',
      channels: ['in_app', 'macos'],
      status: 'pending',
      sourcePrompt: prompt,
      createdAtMs: Date.now(),
      firedAtMs: null,
    }
  },

  companionListGuides() {
    return [
      {
        guideId: 'guide_01',
        title: '1. Quy Trình 15 Phút Mỗi Ngày',
        markdown:
          '# Quy Trình 15 Phút Mỗi Ngày (`🧭 Hôm Nay`)\n- **08:40 Sáng:** Nhìn `Market Pulse Strip` (`VNINDEX · RVol` + Hộp số `0/2/4/6 Slot`), xem `📋 Kế Hoạch` & ghim `📌 Kế hoạch mã` lên biểu đồ, rà `💼 Danh Mục` (Trong phiên vs Tổng vị thế) & `🔭 Theo Dõi & Cơ Hội` (`🔔 Cần Chú Ý`).\n- **09:00–14:45:** Chế độ Tĩnh tâm, bấm `🎯 Lập Lệnh` kiểm tra `Pre-Trade Deja-Vu Guard (< 10ms)` trước khi mua.\n- **15:10 Chiều:** `🗄️ Dữ Liệu → 🔄 Làm Mới Toàn Bộ (1 Chạm)`, lọc `🎯 Cơ Hội QMV` & tập 1 ván `🥋 Dojo`.',
      },
      {
        guideId: 'guide_02',
        title: '2. Bản Đồ 3 Không Gian & Sumi AI',
        markdown:
          '# Bản Đồ 3 Không Gian Làm Việc & `Sumi AI` 3 Nấc\n- **`🧭 Hôm Nay`:** `Market Pulse Strip` + `📋 Kế Hoạch` · `💼 Danh Mục` · `🔭 Theo Dõi & Cơ Hội` + Thanh hỏi nhanh `40px`.\n- **`📈 Phân Tích & Lọc Mã`:** Đa biểu đồ `1–4` ô, `41` chỉ báo, `BottomTradingDock` có 1 nút phóng to chuẩn `[⤢]` mở `100%` chiều cao cho `🛡️ Danh Mục & 141 Chiến Dịch`, `🔍 Bộ Lọc QMV`, `🧭 Bản Đồ Ngành RRG`.\n- **`🧪 Luyện Tập & Lab` & `🤖 Sumi AI`:** 6 công cụ Lab + Khung `Sumi AI` Toàn màn hình `100%` (`⌘⇧J` / `Alt+C`) có cột trái `🕘 Lịch sử Session`.',
      },
      {
        guideId: 'guide_03',
        title: '3. Từ Điển Bình Dân Hóa Thuật Ngữ',
        markdown:
          '# Từ Điển Bình Dân\n- **9 Quả Bóng & Hộp Số 0/2/4/6 Slot:** Trần vốn cổ phiếu tối đa (`1 Slot = 12.5% NAV`).\n- **`📌 Mốc Kế Hoạch trên Biểu đồ`:** Vạch kích hoạt / SL / TP ghim trực tiếp lên đồ thị.\n- **Keylevel Medio & 123BO:** Đáy cấu trúc bảo vệ xu hướng tăng & điểm bóp cò tiết cung.',
      },
      {
        guideId: 'guide_04',
        title: '4. Danh Mục & Giải Phẫu 141 Chiến Dịch',
        markdown:
          '# Danh Mục & Giải Phẫu 141 Chiến Dịch\n- Xem nhanh chip nhắc kỷ luật `[Khóa M03] / [Tránh M0x]` ngay trên `🧭 Hôm Nay → 💼 Danh Mục`, và mở bảng đầy đủ tại `📈 Phân Tích & Lọc Mã → 🛡️ Danh Mục & 141 Chiến Dịch` (bấm `[⤢]` phóng full màn hình, nhấp đúp dòng mã mở lại đồ thị).',
      },
      {
        guideId: 'guide_05',
        title: '5. Phòng Tập Dojo & Chuỗi Kỷ Luật 🔥',
        markdown:
          '# Phòng Tập Mù Dojo & Streak\n- Mở `🧪 Luyện Tập & Lab → 🥋 Dojo & Giả Lập T+2` hoặc bấm `🥋 Dojo` trên từng dòng chiến dịch sai lầm ở bảng `141 Chiến Dịch` để luyện phản xạ cắt lỗ không thiên kiến & giữ `Chuỗi Ngày Kỷ Luật 🔥`.',
      },
    ]
  },
  companionGetWeeklyScenarioPlan(_asOf?: string | null) {
    return null
  },
}
