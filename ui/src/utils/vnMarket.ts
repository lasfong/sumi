import type {
  IntervalKey,
  MatchedSymbolPastLossDto,
  OhlcvBar,
  RealHoldingShieldItemDto,
  SymbolPlanNoteStance,
  ThemeMode,
  VnBandsDisplayMode,
  WatchlistQuoteSnapshot,
} from '../types/market'
import { formatVietnameseEnumBadge } from './vietnameseDisplaySanitizer'

export type TimeframeVisibilityPreset = 'all' | 'intraday' | 'swing' | 'current'

export const INTRADAY_INTERVALS: IntervalKey[] = ['1m', '5m', '15m', '30m', '1h', '4h']
export const SWING_INTERVALS: IntervalKey[] = ['1D', '1W', '1M']

const DAILY_AND_INTRADAY_VN_BAND_INTERVALS: ReadonlySet<IntervalKey> = new Set([
  '1m',
  '5m',
  '15m',
  '30m',
  '1h',
  '4h',
  '1D',
])

/**
 * Daily statutory Vietnam fluctuation bands (`TRẦN / TC / SÀN` ±7%/±10%/±15%) apply only to
 * `1D` and intraday intervals (`1m..4h`); suppress them on `1W` and `1M`.
 */
export function shouldShowDailyVnPriceBands(
  interval: IntervalKey,
  showVnBands: boolean,
): boolean {
  return Boolean(showVnBands && DAILY_AND_INTRADAY_VN_BAND_INTERVALS.has(interval))
}

/**
 * Resolves timeframe-aware Vietnam fluctuation bands (`TRẦN / TC / SÀN`) visibility:
 * - `'auto'` (default): `OFF` on `'1D' | '1W' | '1M'` (clean daily/weekly Swing candlesticks)
 *   and `ON` on intraday `'1m'..'4h'` for VN exchange symbols (`HOSE/HNX/UPCOM`).
 * - `'on'`: `ON` across `'1m'..'1D'` for VN exchange symbols (`OFF` on `'1W' | '1M'`).
 * - `'off'`: `OFF` across all timeframes.
 */
export function resolveEffectiveShowVnBands(
  interval: IntervalKey,
  ticker: string,
  vnBandsMode?: VnBandsDisplayMode,
  legacyShowVnBands?: boolean,
): boolean {
  if (!isVietnamTicker(ticker) || isSyntheticFormulaTicker(ticker)) return false
  if (!DAILY_AND_INTRADAY_VN_BAND_INTERVALS.has(interval)) return false
  if (vnBandsMode === 'off') return false
  if (vnBandsMode === 'on') return true
  if (vnBandsMode === undefined && legacyShowVnBands === false) return false
  return INTRADAY_INTERVALS.includes(interval)
}

/**
 * Returns true if `ticker` belongs to a Vietnamese exchange (`HOSE`, `HNX`, `UPCOM`).
 */
export function isVietnamTicker(ticker: string): boolean {
  const upper = ticker.trim().toUpperCase()
  return upper.startsWith('HOSE:') || upper.startsWith('HNX:') || upper.startsWith('UPCOM:')
}

/**
 * Returns true if `ticker` is a VN30 Index Futures continuous/expiry contract (`HNX:VN30F1!`).
 */
export function isVn30FuturesTicker(ticker: string): boolean {
  const upper = ticker.trim().toUpperCase()
  return upper.includes('VN30F') || upper.includes('VN301!')
}

/**
 * Formats a tactical plan price (`SymbolPlanNoteV1`) with venue-appropriate precision and unit:
 * - `HNX:VN30F*` derivatives & non-VN foreign/crypto tickers: preserves fractional ticks (`1,345.5`) without `đ`.
 * - Vietnam cash equities (`HOSE`/`HNX`/`UPCOM` or bare VN symbols): appends `đ` for `>= 1,000` VND.
 */
export function formatPlanPriceLabel(
  value: number | null | undefined,
  ticker?: string | null,
): string {
  if (value === null || value === undefined || !Number.isFinite(value) || value <= 0) {
    return '—'
  }
  const tk = (ticker ?? '').trim().toUpperCase()
  const isDerivOrForeign =
    isVn30FuturesTicker(tk) || (tk.includes(':') && !isVietnamTicker(tk))
  if (isDerivOrForeign) {
    return value.toLocaleString('en-US', {
      minimumFractionDigits: Number.isInteger(value) ? 0 : 1,
      maximumFractionDigits: 2,
    })
  }
  if (value >= 1000) {
    return Number.isInteger(value)
      ? `${Math.round(value).toLocaleString('en-US')}đ`
      : `${value.toLocaleString('en-US', { maximumFractionDigits: 2 })}đ`
  }
  return value.toLocaleString('en-US', { maximumFractionDigits: 2 })
}

/**
 * Snaps an arbitrary dragged or clicked price to the statutory venue tick size:
 * - `HNX:VN30F*`: `0.1` index point
 * - `HOSE` stocks: `< 10,000 => 10 VND`, `10,000..49,950 => 50 VND`, `>= 50,000 => 100 VND`
 * - `HNX` / `UPCOM` stocks: `100 VND`
 * - Crypto / US / FX: rounded cleanly by magnitude
 */
export function snapPriceToVenueTick(ticker: string, rawPrice: number): number {
  if (!Number.isFinite(rawPrice) || rawPrice <= 0) return rawPrice
  const upper = ticker.trim().toUpperCase()
  if (isVn30FuturesTicker(upper)) {
    return Number((Math.round(rawPrice * 10) / 10).toFixed(1))
  }
  if (upper.startsWith('HOSE:')) {
    const step = rawPrice < 10_000 ? 10 : rawPrice < 50_000 ? 50 : 100
    return Math.round(rawPrice / step) * step
  }
  if (upper.startsWith('HNX:') || upper.startsWith('UPCOM:')) {
    return Math.round(rawPrice / 100) * 100
  }
  if (rawPrice >= 10) return Number(rawPrice.toFixed(2))
  if (rawPrice >= 1) return Number(rawPrice.toFixed(3))
  return Number(rawPrice.toFixed(4))
}

/**
 * Evaluates whether a drawing should be visible on `currentInterval` based on its
 * `extendData.visibleTimeframes` metadata (TradingView Visibility by Timeframe, v2.2).
 */
export function isDrawingVisibleOnInterval(
  extendData: unknown,
  currentInterval: IntervalKey,
): boolean {
  if (!extendData || typeof extendData !== 'object') return true
  const raw = (extendData as Record<string, unknown>).visibleTimeframes
  if (!raw || raw === 'all') return true
  if (raw === 'intraday') return INTRADAY_INTERVALS.includes(currentInterval)
  if (raw === 'swing') return SWING_INTERVALS.includes(currentInterval)
  if (Array.isArray(raw)) {
    if (raw.length === 0) return true
    return raw.includes(currentInterval)
  }
  return true
}

export interface VnSessionBreakMarker {
  timestamp: number
  label: string
  kind: 'morning' | 'afternoon' | 'atc'
}

/**
 * Detects Vietnam intraday session transitions (`09:00` Morning Open, `13:00` Afternoon Open,
 * `14:30` ATC) in ICT (`UTC+7`) across visible intraday bars (`1m`, `5m`, `15m`, `1h`).
 */
export function computeVnSessionBreaks(
  bars: Pick<OhlcvBar, 'timestamp'>[],
  interval: IntervalKey,
  maxMarkers = 45,
): VnSessionBreakMarker[] {
  if (!['1m', '5m', '15m', '30m', '1h'].includes(interval) || bars.length < 2) {
    return []
  }
  const ICT_OFFSET_MS = 7 * 3_600_000
  const out: VnSessionBreakMarker[] = []
  let prevDay = -1
  let prevSession = ''

  for (const bar of bars) {
    const ictMs = bar.timestamp + ICT_OFFSET_MS
    const day = Math.floor(ictMs / 86_400_000)
    const minuteOfDay = Math.floor((ictMs % 86_400_000 + 86_400_000) % 86_400_000 / 60_000)
    const session =
      minuteOfDay < 12 * 60
        ? 'morning'
        : minuteOfDay >= 14 * 60 + 30
          ? 'atc'
          : 'afternoon'

    if (prevDay !== -1) {
      if (day !== prevDay) {
        const d = new Date(ictMs)
        const dd = String(d.getUTCDate()).padStart(2, '0')
        const mm = String(d.getUTCMonth() + 1).padStart(2, '0')
        out.push({ timestamp: bar.timestamp, label: `${dd}/${mm} 09:00`, kind: 'morning' })
      } else if (session === 'afternoon' && prevSession === 'morning') {
        out.push({ timestamp: bar.timestamp, label: '13:00 Chiều', kind: 'afternoon' })
      } else if (session === 'atc' && prevSession !== 'atc' && interval !== '1h') {
        out.push({ timestamp: bar.timestamp, label: '14:30 ATC', kind: 'atc' })
      }
    }
    prevDay = day
    prevSession = session
  }

  return out.length > maxMarkers ? out.slice(out.length - maxMarkers) : out
}

/**
 * Returns true if `ticker` is a synthetic spread / ratio arithmetic formula
 * (e.g. `"HOSE:SSI / HOSE:VNINDEX"`, `"HOSE:FPT - HOSE:CMG"`, `"(HOSE:SSI+HOSE:VCI)/2"`).
 */
export function isSyntheticFormulaTicker(ticker: string): boolean {
  const trimmed = ticker.trim()
  if (!trimmed || trimmed.startsWith('###') || trimmed.startsWith('MÃ ẨN')) return false
  if (/[/*+()]/.test(trimmed)) return true
  if (/\s-\s/.test(trimmed)) return true
  return /:[A-Z0-9._!]+\s*-\s*(?:[A-Z]+:|\d)/i.test(trimmed)
}

/**
 * Returns true when money/PnL values should be rendered in neutral Blind-Drill Dojo units (`đv`)
 * without exposing `$` USD or `₫` VND currency clues.
 */
export function isBlindDrillMoneyContext(
  isBlindUnrevealed: boolean,
  symbolOrTicker?: string | null,
  venue?: string | null,
): boolean {
  if (isBlindUnrevealed) return true
  const sym = (symbolOrTicker ?? '').trim().toUpperCase()
  if (sym.startsWith('MÃ ẨN') || sym.startsWith('BLIND:')) return true
  return (venue ?? '').trim().toUpperCase() === 'BLIND'
}

export function formatWorkstationMoney(
  v: number,
  opts: { isVnd: boolean; isBlind?: boolean },
): string {
  if (!Number.isFinite(v)) return '—'
  if (opts.isBlind) {
    return `${v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })} đv`
  }
  if (opts.isVnd) {
    return `${Math.round(v).toLocaleString('en-US')} ₫`
  }
  return `$${v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`
}

export function formatWorkstationSignedMoney(
  v: number,
  opts: { isVnd: boolean; isBlind?: boolean },
): string {
  if (!Number.isFinite(v)) return '—'
  const sign = v >= 0 ? '+' : '-'
  const abs = Math.abs(v)
  if (opts.isBlind) {
    return `${sign}${abs.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })} đv`
  }
  if (opts.isVnd) {
    return `${v >= 0 ? '+' : ''}${Math.round(v).toLocaleString('en-US')} ₫`
  }
  return `${sign}$${abs.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`
}

/**
 * Converts a bar/quote epoch millisecond timestamp to ICT (`UTC+7`) `YYYY-MM-DD`.
 */
export function timestampMsToIctYmd(timestampMs: number | null | undefined): string | null {
  if (typeof timestampMs !== 'number' || !Number.isFinite(timestampMs) || timestampMs <= 0) {
    return null
  }
  const d = new Date(timestampMs + 7 * 3_600_000)
  const yyyy = d.getUTCFullYear()
  if (yyyy < 1995 || yyyy > 2100) return null
  const mm = String(d.getUTCMonth() + 1).padStart(2, '0')
  const dd = String(d.getUTCDate()).padStart(2, '0')
  return `${yyyy}-${mm}-${dd}`
}

export function formatYmdShortDdMm(ymd: string | null | undefined): string {
  if (!ymd) return '—'
  const parts = ymd.trim().slice(0, 10).split('-')
  if (parts.length === 3) return `${parts[2]}/${parts[1]}`
  return ymd
}

export const MISTAKE_SHORT_LABEL_VI: Record<string, string> = {
  M01: 'M01 · Mua ngược bão 0-Slot',
  M02: 'M02 · Mua đuổi FOMO / Cản HVN',
  M03: 'M03 · Bình quân giá xuống',
  M04: 'M04 · Gồng lỗ không SL / Quá T+5',
  M05: 'M05 · Chốt non bán sớm',
  M06: 'M06 · Bắt dao rơi Nút 6–8',
  M07: 'M07 · Đu Bulltrap nổ T+2.5',
  M08: 'M08 · Hàng <10k / Bo cung / Rủi ro BCTC',
  M09: 'M09 · Quá trần tỷ trọng Slot',
  M10: 'M10 · Quá 10 lệnh/tháng · Trả thù <48h',
}

export function formatMistakeChipVi(rawCode: string): string {
  const clean = rawCode.trim()
  const prefix = clean.toUpperCase().slice(0, 3)
  return MISTAKE_SHORT_LABEL_VI[prefix] ?? clean
}

export function formatMistakeCodeShort(rawCode: string): string {
  const clean = rawCode.trim().toUpperCase()
  const m = /^M\d{2}/.exec(clean)
  return m ? m[0] : clean.slice(0, 6)
}

/**
 * Normalizes Vietnamese text (NFC/NFD diacritics + `đ/Đ -> d`) to lowercase ASCII space-separated tokens.
 */
export function normalizeViSearch(raw: string | null | undefined): string {
  if (!raw) return ''
  return raw
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[đĐ]/g, 'd')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, ' ')
    .trim()
}

/**
 * Tokenized `AND` accent-insensitive Vietnamese search across one or more fields.
 */
export function matchesViQuery(
  rawQuery: string | null | undefined,
  ...fields: Array<string | null | undefined>
): boolean {
  const qNorm = normalizeViSearch(rawQuery)
  if (!qNorm) return true
  const tokens = qNorm.split(/\s+/).filter(Boolean)
  if (tokens.length === 0) return true
  const haystack = fields.map((f) => normalizeViSearch(f)).filter(Boolean).join(' ')
  return tokens.every((tok) => haystack.includes(tok))
}

export type HoldingActionTierCode =
  | 'ACTION_BREACH_SL'
  | 'ACTION_OVERWEIGHT_TRIM'
  | 'ACTION_PROFIT_LOCK'
  | 'ACTION_HOLD_OR_T2_LOCKED'

export interface HoldingActionTierUiMeta {
  tierCode: HoldingActionTierCode
  tierNumber: 1 | 2 | 3 | 4
  shortBadgeVi: string
  fullLabelVi: string
  borderColor: string
  badgeBg: string
  badgeFg: string
}

export function resolveHoldingActionTierMeta(
  item: Pick<
    RealHoldingShieldItemDto,
    'actionTier' | 'actionTierLabelVi' | 'shieldStance' | 'exceedsMaxWeightCap' | 'sellableQty' | 'quantity'
  >,
  theme: ThemeMode = 'dark',
): HoldingActionTierUiMeta {
  const isLight = theme === 'light'
  const hasSellable = (item.sellableQty ?? item.quantity) > 0
  let code: HoldingActionTierCode
  if (
    item.actionTier === 'ACTION_BREACH_SL' ||
    item.actionTier === 'ACTION_OVERWEIGHT_TRIM' ||
    item.actionTier === 'ACTION_PROFIT_LOCK' ||
    item.actionTier === 'ACTION_HOLD_OR_T2_LOCKED'
  ) {
    code = item.actionTier
  } else if (
    hasSellable &&
    (item.shieldStance === 'VI_PHAM_SL_CAT_1_2' || item.shieldStance === 'VI_PHAM_CHAN_LAI')
  ) {
    code = 'ACTION_BREACH_SL'
  } else if (item.exceedsMaxWeightCap) {
    code = 'ACTION_OVERWEIGHT_TRIM'
  } else if (item.shieldStance === 'CHOT_50_KHOA_LAI' || item.shieldStance === 'DOI_SL_HOA_VON') {
    code = 'ACTION_PROFIT_LOCK'
  } else {
    code = 'ACTION_HOLD_OR_T2_LOCKED'
  }

  switch (code) {
    case 'ACTION_BREACH_SL':
      return {
        tierCode: code,
        tierNumber: 1,
        shortBadgeVi: 'Tầng 1 · Gãy SL',
        fullLabelVi: item.actionTierLabelVi || 'Tầng 1 · Ưu tiên xử lý SL trên hàng T+2.5',
        borderColor: isLight ? '#DC2626' : '#F23645',
        badgeBg: isLight ? 'rgba(220, 38, 38, 0.14)' : 'rgba(242, 54, 69, 0.22)',
        badgeFg: isLight ? '#991B1B' : '#FCA5A5',
      }
    case 'ACTION_OVERWEIGHT_TRIM':
      return {
        tierCode: code,
        tierNumber: 2,
        shortBadgeVi: 'Tầng 2 · Quá trần >20%',
        fullLabelVi: item.actionTierLabelVi || 'Tầng 2 · Vượt trần 20% NAV · Canh hồi tỉa gọn',
        borderColor: isLight ? '#B45309' : '#F59E0B',
        badgeBg: isLight ? 'rgba(180, 83, 9, 0.14)' : 'rgba(245, 158, 11, 0.22)',
        badgeFg: isLight ? '#92400E' : '#FCD34D',
      }
    case 'ACTION_PROFIT_LOCK':
      return {
        tierCode: code,
        tierNumber: 3,
        shortBadgeVi: 'Tầng 3 · Khóa lãi',
        fullLabelVi: item.actionTierLabelVi || 'Tầng 3 · Đang khóa lãi chống tàu lượn',
        borderColor: isLight ? 'rgba(4, 120, 87, 0.45)' : 'rgba(16, 185, 129, 0.45)',
        badgeBg: isLight ? 'rgba(4, 120, 87, 0.13)' : 'rgba(16, 185, 129, 0.20)',
        badgeFg: isLight ? '#064E3B' : '#34D399',
      }
    default:
      return {
        tierCode: 'ACTION_HOLD_OR_T2_LOCKED',
        tierNumber: 4,
        shortBadgeVi: !hasSellable ? 'Tầng 4 · Chờ T+2.5' : 'Tầng 4 · Giữ ổn định',
        fullLabelVi:
          item.actionTierLabelVi ||
          (!hasSellable
            ? 'Tầng 4 · Đang chờ hàng T+2.5 về tài khoản'
            : 'Tầng 4 · Giữ ổn định trên hỗ trợ Keylevel'),
        borderColor: 'var(--tv-border)',
        badgeBg: isLight ? 'rgba(29, 78, 216, 0.12)' : 'rgba(59, 130, 246, 0.18)',
        badgeFg: isLight ? '#1E3A8A' : '#93C5FD',
      }
  }
}

export function formatFundamentalProvenanceBadge(
  source: string | null | undefined,
  theme: ThemeMode = 'dark',
): { label: string; bg: string; fg: string } {
  const isLight = theme === 'light'
  switch (source) {
    case 'sumi_pit_bctc':
      return {
        label: 'Sumi PIT BCTC (59 cột)',
        bg: isLight ? 'rgba(4, 120, 87, 0.14)' : 'rgba(8, 153, 129, 0.18)',
        fg: isLight ? '#064E3B' : '#34D399',
      }
    case 'yumeko_dn01':
      return {
        label: 'Yumeko DN01',
        bg: isLight ? 'rgba(4, 120, 87, 0.14)' : 'rgba(8, 153, 129, 0.16)',
        fg: isLight ? '#064E3B' : '#34D399',
      }
    case 'tradingview_fundamental':
      return {
        label: 'TV Fundamental',
        bg: isLight ? 'rgba(29, 78, 216, 0.12)' : 'rgba(41, 98, 255, 0.16)',
        fg: isLight ? '#1E3A8A' : '#82AAFF',
      }
    default:
      return {
        label: 'TV Cache',
        bg: isLight ? 'rgba(29, 78, 216, 0.12)' : 'rgba(41, 98, 255, 0.14)',
        fg: isLight ? '#1E3A8A' : '#82AAFF',
      }
  }
}

export function formatMatchedPastLossOpenSummaryVi(
  loss: Pick<
    MatchedSymbolPastLossDto,
    | 'status'
    | 'entryDate'
    | 'realizedNetPnlVnd'
    | 'realizedReturnPct'
    | 'realizedPartialPnlVnd'
    | 'cashDividendsVnd'
    | 'openUnrealizedPnlVnd'
    | 'openUnrealizedReturnPct'
  >,
  fmtMillionFn: (vnd: number) => string,
): string | null {
  if (loss.status !== 'open') return null
  const fmtSigned = (val: number) => {
    const cleanMag = fmtMillionFn(Math.abs(val)).trim().replace(/^[+-]/, '')
    return `${val >= 0 ? '+' : '-'}${cleanMag}`
  }
  const partial = loss.realizedPartialPnlVnd ?? 0
  const div = loss.cashDividendsVnd ?? 0
  const openUnrl = loss.openUnrealizedPnlVnd ?? 0
  const openRet = loss.openUnrealizedReturnPct ?? 0
  const parts: string[] = []
  if (Math.abs(partial) >= 1) {
    parts.push(`đã chốt từng phần ${fmtSigned(partial)}`)
  }
  if (div >= 1) {
    const divClean = fmtMillionFn(Math.abs(div)).trim().replace(/^[+-]/, '')
    parts.push(`đã nhận +${divClean} cổ tức tiền mặt`)
  }
  const openStr = `lô còn nắm giữ ${fmtSigned(openUnrl)} (${openRet >= 0 ? '+' : ''}${openRet.toFixed(1)}%)`
  if (parts.length > 0) {
    return `Chiến dịch đang mở từ ${loss.entryDate}: ${parts.join(', ')}; riêng ${openStr}`
  }
  return `Chiến dịch đang mở từ ${loss.entryDate}: ${openStr}`
}

const KNOWN_HNX_PLAN_SYMBOLS: ReadonlySet<string> = new Set([
  'IDC',
  'MBS',
  'PVS',
  'SHS',
  'CEO',
  'TNG',
  'VCS',
  'LAS',
  'HUT',
  'NTP',
  'VC3',
  'DTD',
])

const KNOWN_UPCOM_PLAN_SYMBOLS: ReadonlySet<string> = new Set([
  'DDV',
  'STH',
  'VGI',
  'ACV',
  'VEA',
  'QNS',
  'OIL',
  'FOX',
  'BSR',
  'MCH',
  'MVN',
])

/**
 * Resolves a raw or bare `SymbolPlanNoteV1` ticker (`"FPT"`, `"PVS"`, `"VN30F1!"`, `"HOSE:FPT"`)
 * into a canonical `"EXCHANGE:SYMBOL"` ticker so bare-ticker plan notes also receive SQLite bar
 * snapshots, live WebSocket quote subscriptions, and `🔔 Cần Chú Ý` trigger proximity checks.
 */
export function resolveCanonicalPlanNoteTicker(
  rawTicker: string,
  context?: {
    holdings?: ReadonlyArray<Pick<RealHoldingShieldItemDto, 'symbol' | 'canonicalTicker'>> | null
    watchlists?: ReadonlyArray<{ tickers: ReadonlyArray<string> }> | null
    quotesMap?: Record<string, WatchlistQuoteSnapshot> | null
  },
): string {
  const clean = rawTicker.trim().replace(/^@+/, '').toUpperCase()
  if (!clean) return ''
  if (clean.includes(':')) return clean
  if (isVn30FuturesTicker(clean)) return `HNX:${clean}`

  const fromHolding = context?.holdings?.find(
    (h) => h.symbol.trim().toUpperCase() === clean && h.canonicalTicker.includes(':'),
  )?.canonicalTicker
  if (fromHolding) return fromHolding.trim().toUpperCase()

  for (const wl of context?.watchlists ?? []) {
    for (const tk of wl.tickers) {
      const trimmed = tk.trim().toUpperCase()
      if (!trimmed || trimmed.startsWith('###') || !trimmed.includes(':')) continue
      if (trimmed.split(':').pop() === clean) return trimmed
    }
  }

  const qMap = context?.quotesMap
  if (qMap) {
    for (const ex of ['HOSE', 'HNX', 'UPCOM'] as const) {
      const candidate = `${ex}:${clean}`
      if (qMap[candidate]) return candidate
    }
  }

  if (KNOWN_HNX_PLAN_SYMBOLS.has(clean)) return `HNX:${clean}`
  if (KNOWN_UPCOM_PLAN_SYMBOLS.has(clean)) return `UPCOM:${clean}`
  return `HOSE:${clean}`
}

export interface EffectiveHoldingLiveMetrics {
  useLiveQuote: boolean
  effMarketPriceVnd: number
  dayChangePct: number | null
  dayPnlVnd: number | null
  rvol20: number | null
  effUnrealizedPnlVnd: number
  effUnrealizedPnlPct: number
  effDistToSlPct: number | null
  navDeltaFromBaseVnd: number
}

/**
 * Resolves live effective intraday & total position metrics for a real holding (`h`) by merging
 * either a newer-session quote (`liveQYmd > h.latestCandleDate`) OR a same-day streaming WebSocket
 * tick (`liveQ.isLiveQuote && liveQYmd === h.latestCandleDate`), while respecting PIT locks
 * (`replayActive`, `yumekoAsOf`) and anchoring same-day deltas to causal GDKHQ-safe `h.prevCloseVnd`.
 */
export function resolveEffectiveHoldingLiveMetrics(
  h: RealHoldingShieldItemDto,
  liveQ: WatchlistQuoteSnapshot | undefined,
  replayActive: boolean,
  yumekoAsOf?: string | null,
): EffectiveHoldingLiveMetrics {
  const liveQYmd = !replayActive ? timestampMsToIctYmd(liveQ?.timestampMs) : null
  const pitAllowed = !yumekoAsOf || (liveQYmd !== null && liveQYmd <= yumekoAsOf)
  const hasValidLivePx = Boolean(
    !replayActive &&
      pitAllowed &&
      liveQ &&
      typeof liveQ.lastPrice === 'number' &&
      Number.isFinite(liveQ.lastPrice) &&
      liveQ.lastPrice > 0 &&
      liveQYmd !== null,
  )
  const isNewerSession = Boolean(
    hasValidLivePx && h.latestCandleDate && liveQYmd && liveQYmd > h.latestCandleDate,
  )
  const isSameDayLiveTick = Boolean(
    hasValidLivePx &&
      liveQ?.isLiveQuote &&
      (!h.latestCandleDate || (liveQYmd && liveQYmd === h.latestCandleDate)),
  )
  const useLiveQuote = isNewerSession || isSameDayLiveTick

  if (useLiveQuote && liveQ && typeof liveQ.lastPrice === 'number') {
    const effMarketPriceVnd = liveQ.lastPrice
    let dayChangePct: number | null = null
    let dayPnlVnd: number | null = null

    if (
      isSameDayLiveTick &&
      typeof h.prevCloseVnd === 'number' &&
      Number.isFinite(h.prevCloseVnd) &&
      h.prevCloseVnd > 0
    ) {
      const chgPerShare = effMarketPriceVnd - h.prevCloseVnd
      dayChangePct = (chgPerShare / h.prevCloseVnd) * 100
      dayPnlVnd = chgPerShare * h.quantity
    } else if (typeof liveQ.change === 'number' && Number.isFinite(liveQ.change)) {
      dayPnlVnd = liveQ.change * h.quantity
      dayChangePct =
        typeof liveQ.changePercent === 'number' && Number.isFinite(liveQ.changePercent)
          ? liveQ.changePercent
          : typeof liveQ.prevClose === 'number' && liveQ.prevClose > 0
            ? (liveQ.change / liveQ.prevClose) * 100
            : h.marketPriceVnd > 0
              ? ((effMarketPriceVnd - h.marketPriceVnd) / h.marketPriceVnd) * 100
              : null
    } else if (typeof liveQ.prevClose === 'number' && liveQ.prevClose > 0) {
      const chgPerShare = effMarketPriceVnd - liveQ.prevClose
      dayChangePct = (chgPerShare / liveQ.prevClose) * 100
      dayPnlVnd = chgPerShare * h.quantity
    } else if (isNewerSession && h.marketPriceVnd > 0) {
      const chgPerShare = effMarketPriceVnd - h.marketPriceVnd
      dayChangePct = (chgPerShare / h.marketPriceVnd) * 100
      dayPnlVnd = chgPerShare * h.quantity
    } else {
      dayChangePct =
        typeof h.dayChangePct === 'number' && Number.isFinite(h.dayChangePct)
          ? h.dayChangePct
          : null
      dayPnlVnd =
        typeof h.dayPnlVnd === 'number' && Number.isFinite(h.dayPnlVnd) ? h.dayPnlVnd : null
    }

    const rvol20 =
      typeof liveQ.rvol20 === 'number' && Number.isFinite(liveQ.rvol20)
        ? liveQ.rvol20
        : isSameDayLiveTick && typeof h.dayRvol20 === 'number' && Number.isFinite(h.dayRvol20)
          ? h.dayRvol20
          : null
    const effUnrealizedPnlVnd = (effMarketPriceVnd - h.avgCostVnd) * h.quantity
    const effUnrealizedPnlPct =
      h.avgCostVnd > 0
        ? ((effMarketPriceVnd - h.avgCostVnd) / h.avgCostVnd) * 100
        : h.unrealizedPnlPct
    const effDistToSlPct =
      typeof h.stopLossKeylevelVnd === 'number' && h.stopLossKeylevelVnd > 0
        ? ((effMarketPriceVnd - h.stopLossKeylevelVnd) / h.stopLossKeylevelVnd) * 100
        : (h.distToStopLossPct ?? null)
    const navDeltaFromBaseVnd =
      h.marketPriceVnd > 0 ? (effMarketPriceVnd - h.marketPriceVnd) * h.quantity : 0

    return {
      useLiveQuote: true,
      effMarketPriceVnd,
      dayChangePct,
      dayPnlVnd,
      rvol20,
      effUnrealizedPnlVnd,
      effUnrealizedPnlPct,
      effDistToSlPct,
      navDeltaFromBaseVnd,
    }
  }

  const dayChangePct =
    typeof h.dayChangePct === 'number' && Number.isFinite(h.dayChangePct)
      ? h.dayChangePct
      : !replayActive &&
          pitAllowed &&
          typeof liveQ?.changePercent === 'number' &&
          Number.isFinite(liveQ.changePercent)
        ? liveQ.changePercent
        : null
  const dayPnlVnd =
    typeof h.dayPnlVnd === 'number' && Number.isFinite(h.dayPnlVnd)
      ? h.dayPnlVnd
      : !replayActive &&
          pitAllowed &&
          typeof liveQ?.change === 'number' &&
          Number.isFinite(liveQ.change)
        ? liveQ.change * h.quantity
        : null
  const rvol20 =
    typeof h.dayRvol20 === 'number' && Number.isFinite(h.dayRvol20)
      ? h.dayRvol20
      : !replayActive &&
          pitAllowed &&
          typeof liveQ?.rvol20 === 'number' &&
          Number.isFinite(liveQ.rvol20)
        ? liveQ.rvol20
        : null

  return {
    useLiveQuote: false,
    effMarketPriceVnd: h.marketPriceVnd,
    dayChangePct,
    dayPnlVnd,
    rvol20,
    effUnrealizedPnlVnd: Number.isFinite(h.unrealizedPnlVnd) ? h.unrealizedPnlVnd : 0,
    effUnrealizedPnlPct: h.unrealizedPnlPct,
    effDistToSlPct: h.distToStopLossPct ?? null,
    navDeltaFromBaseVnd: 0,
  }
}

const WEEKLY_FOCUS_ROLE_TAG_VI_MAP: Readonly<Record<string, string>> = {
  trim_or_exit: 'Canh hạ / Thoát',
  trim_exit: 'Canh hạ / Thoát',
  exit: 'Canh hạ / Thoát',
  sell_or_exit: 'Canh hạ / Thoát',
  buy_on_pullback: 'Canh mua nhịp rũ',
  pullback_buy: 'Canh mua nhịp rũ',
  second_touch_buy: 'Canh mua nhịp rũ',
  second_touch: 'Canh mua chạm 2',
  flip_zone_touch2: 'Canh mua chạm 2',
  rebalance_t0: 'Lướt T0 hạ giá vốn',
  t0_rebalance: 'Lướt T0 hạ giá vốn',
  hold: 'Nắm giữ',
  keep_holding: 'Nắm giữ',
  trailing_hold: 'Nắm giữ dời SL',
  watch: 'Quan sát',
  monitor: 'Quan sát',
  observe: 'Quan sát',
  wait: 'Quan sát chờ điểm',
  avoid: 'Đứng ngoài',
  veto: 'Đứng ngoài',
  do_not_buy: 'Đứng ngoài',
  forbid_buy: 'Đứng ngoài',
  stand_aside: 'Đứng ngoài',
  stand_aside_or_reduce: 'Đứng ngoài / Hạ tỷ trọng',
  cash_defense: 'Phòng thủ tiền mặt',
  defensive: 'Phòng thủ',
  reduce: 'Hạ tỷ trọng',
  trim: 'Hạ tỷ trọng',
  partial_trim: 'Hạ tỷ trọng từng phần',
  scale_down: 'Hạ tỷ trọng',
  accumulate: 'Tích lũy',
  scale_in: 'Tích lũy từng phần',
  add_on_pullback: 'Gia tăng nhịp rũ',
  leader_dt1: 'Dẫn dắt DT1',
  dt1_leader: 'Dẫn dắt DT1',
  rotate_in: 'Đón sóng xoay ngành',
  rotation_target: 'Đón sóng xoay ngành',
  hedge_short: 'Phòng vệ Short',
}

/**
 * Translates raw English `role_tag` / scenario action enum slugs (`trim_or_exit`, `buy_on_pullback`,
 * `hold`, `watch`, `avoid`, `stand_aside`, `reduce`, `accumulate`, `rebalance_t0`, ...) into natural
 * trader Vietnamese while preserving already-localized Vietnamese phrases (`Chạm 2 Flip-Zone`, `Leader RS20`).
 */
export function formatWeeklyFocusRoleTagVi(rawTag: string | null | undefined): string {
  const trimmed = (rawTag ?? '').trim()
  if (!trimmed) return 'Quan sát'
  const key = trimmed.toLowerCase().replace(/[\s-]+/g, '_')
  const mapped = WEEKLY_FOCUS_ROLE_TAG_VI_MAP[key]
  if (mapped) return mapped
  if (/^[a-z0-9_]+$/i.test(trimmed) && trimmed.includes('_')) {
    if (key.includes('trim') || key.includes('exit')) return 'Canh hạ / Thoát'
    if (key.includes('reduce')) return 'Hạ tỷ trọng'
    if (key.includes('pullback') || key.includes('touch')) return 'Canh mua nhịp rũ'
    if (key.includes('accum') || key.includes('buy')) return 'Tích lũy'
    if (key.includes('avoid') || key.includes('aside') || key.includes('veto')) return 'Đứng ngoài'
    if (key.includes('hold')) return 'Nắm giữ'
    if (key.includes('watch')) return 'Quan sát'
    return formatVietnameseEnumBadge(trimmed)
  }
  return trimmed
}

export function inferPlanNoteStanceFromRoleTag(
  rawTag: string | null | undefined,
): SymbolPlanNoteStance {
  const key = (rawTag ?? '').trim().toLowerCase().replace(/[\s-]+/g, '_')
  if (
    key === 'trim_or_exit' ||
    key === 'trim_exit' ||
    key === 'exit' ||
    key === 'reduce' ||
    key === 'trim' ||
    key === 'partial_trim' ||
    key === 'scale_down' ||
    key === 'stand_aside_or_reduce'
  ) {
    return 'TRIM_WATCH'
  }
  if (
    key === 'avoid' ||
    key === 'stand_aside' ||
    key === 'veto' ||
    key === 'do_not_buy' ||
    key === 'forbid_buy' ||
    key === 'watch' ||
    key === 'monitor' ||
    key === 'observe'
  ) {
    return 'OBSERVE'
  }
  if (key === 'hold' || key === 'keep_holding' || key === 'trailing_hold') {
    return 'HOLD'
  }
  return 'BUY_WATCH'
}
