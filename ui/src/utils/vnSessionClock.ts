// Authoritative Vietnam Stock Exchange (`HOSE` / `HNX` / `UPCOM` / `VN30F`) Dual-Cutoff Session Clock.
// 1:1 mirror of `crates/sumi-core/src/journal/market_rules.rs` (`VIETNAM_HOLIDAYS_V1`, 171 sorted entries 2016..=2030
// + Labor Code Art. 111(3)/112 & Resolution 28/2026/QH16 statutory fallback).
// Pure leaf module (`0` DOM/window dependencies, `100%` Node SSR-safe).

const ICT_OFFSET_MS = 7 * 3_600_000
const DAY_MS = 86_400_000
const VN_ACTIVE_OPEN_MINUTES_ICT = 9 * 60 // 09:00 ICT
const VN_COMPLETED_EOD_MINUTES_ICT = 15 * 60 + 10 // 15:10 ICT post-ATC settlement

export const VIETNAM_HOLIDAYS_V1: readonly number[] = [
  // 2016 (10)
  20160101, 20160208, 20160209, 20160210, 20160211, 20160212, 20160418, 20160502, 20160503, 20160902,
  // 2017 (10)
  20170102, 20170126, 20170127, 20170130, 20170131, 20170201, 20170406, 20170501, 20170502, 20170904,
  // 2018 (11)
  20180101, 20180214, 20180215, 20180216, 20180219, 20180220, 20180425, 20180430, 20180501, 20180903, 20181231,
  // 2019 (11)
  20190101, 20190204, 20190205, 20190206, 20190207, 20190208, 20190415, 20190429, 20190430, 20190501, 20190902,
  // 2020 (10)
  20200101, 20200123, 20200124, 20200127, 20200128, 20200129, 20200402, 20200430, 20200501, 20200902,
  // 2021 (11)
  20210101, 20210210, 20210211, 20210212, 20210215, 20210216, 20210421, 20210430, 20210503, 20210902, 20210903,
  // 2022 (11)
  20220103, 20220131, 20220201, 20220202, 20220203, 20220204, 20220411, 20220502, 20220503, 20220901, 20220902,
  // 2023 (11)
  20230102, 20230120, 20230123, 20230124, 20230125, 20230126, 20230501, 20230502, 20230503, 20230901, 20230904,
  // 2024 (12)
  20240101, 20240208, 20240209, 20240212, 20240213, 20240214, 20240418, 20240429, 20240430, 20240501, 20240902, 20240903,
  // 2025 (12)
  20250101, 20250127, 20250128, 20250129, 20250130, 20250131, 20250407, 20250430, 20250501, 20250502, 20250901, 20250902,
  // 2026 (14)
  20260101, 20260102, 20260216, 20260217, 20260218, 20260219, 20260220, 20260427, 20260430, 20260501, 20260831, 20260901,
  20260902, 20261124,
  // 2027 (12)
  20270101, 20270205, 20270208, 20270209, 20270210, 20270211, 20270416, 20270430, 20270503, 20270902, 20270903, 20271124,
  // 2028 (12)
  20280103, 20280125, 20280126, 20280127, 20280128, 20280131, 20280404, 20280501, 20280502, 20280901, 20280904, 20281124,
  // 2029 (12)
  20290101, 20290212, 20290213, 20290214, 20290215, 20290216, 20290423, 20290430, 20290501, 20290903, 20290904, 20291126,
  // 2030 (12)
  20300101, 20300201, 20300204, 20300205, 20300206, 20300207, 20300412, 20300430, 20300501, 20300902, 20300903, 20301125,
]

function binarySearchHoliday(packedYmd: number): boolean {
  let lo = 0
  let hi = VIETNAM_HOLIDAYS_V1.length - 1
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1
    const v = VIETNAM_HOLIDAYS_V1[mid]!
    if (v === packedYmd) return true
    if (v < packedYmd) lo = mid + 1
    else hi = mid - 1
  }
  return false
}

/** Monday = 0 .. Friday = 4, Saturday = 5, Sunday = 6 (matches Rust `weekday_from_days`). */
export function weekdayMon0FromDays(epochDays: number): number {
  const rem = ((epochDays + 3) % 7 + 7) % 7
  return rem
}

export function daysFromCivil(year: number, month: number, day: number): number {
  return Math.floor(Date.UTC(year, month - 1, day) / DAY_MS)
}

export function civilFromDays(epochDays: number): { year: number; month: number; day: number } {
  const dt = new Date(epochDays * DAY_MS)
  return {
    year: dt.getUTCFullYear(),
    month: dt.getUTCMonth() + 1,
    day: dt.getUTCDate(),
  }
}

export function formatYmd(year: number, month: number, day: number): string {
  return `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`
}

export function parseYmd(ymd: string): { year: number; month: number; day: number } | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(ymd.trim())
  if (!m) return null
  const year = Number(m[1])
  const month = Number(m[2])
  const day = Number(m[3])
  if (!Number.isFinite(year) || month < 1 || month > 12 || day < 1 || day > 31) return null
  return { year, month, day }
}

/** Formats a UTC epoch timestamp (ms or seconds) to `YYYY-MM-DD` in Vietnam ICT (`UTC+7`). */
export function toIctYmdString(tsMsOrSec: number | null | undefined): string {
  if (tsMsOrSec == null || !Number.isFinite(tsMsOrSec) || tsMsOrSec <= 0) return ''
  const ms = tsMsOrSec < 1e11 ? tsMsOrSec * 1000 : tsMsOrSec
  const dt = new Date(ms + ICT_OFFSET_MS)
  return formatYmd(dt.getUTCFullYear(), dt.getUTCMonth() + 1, dt.getUTCDate())
}

/** Exact 1:1 mirror of `sumi_core::journal::is_vn_exchange_holiday_ymd`. */
export function isVnExchangeHolidayYmd(year: number, month: number, day: number): boolean {
  const days = daysFromCivil(year, month, day)
  const wd = weekdayMon0FromDays(days)
  if (wd >= 5) return false
  if (year >= 2016 && year <= 2030) {
    const packed = year * 10000 + month * 100 + day
    return binarySearchHoliday(packed)
  }
  if ((month === 1 && day === 1) || (month === 4 && day === 30) || (month === 5 && day === 1) || (month === 9 && day === 2)) {
    return true
  }
  if (year >= 2026) {
    if (month === 11 && day === 24) return true
    if (month === 11 && day === 25) return weekdayMon0FromDays(daysFromCivil(year, 11, 24)) === 6
    if (month === 11 && day === 26) return weekdayMon0FromDays(daysFromCivil(year, 11, 24)) === 5
  }
  if (month === 1 && day === 2) return weekdayMon0FromDays(daysFromCivil(year, 1, 1)) === 6
  if (month === 1 && day === 3) return weekdayMon0FromDays(daysFromCivil(year, 1, 1)) === 5
  if (month === 5 && day === 2) {
    const wdApr30 = weekdayMon0FromDays(daysFromCivil(year, 4, 30))
    return wdApr30 === 5 || wdApr30 === 6
  }
  if (month === 5 && day === 3) {
    const wdApr30 = weekdayMon0FromDays(daysFromCivil(year, 4, 30))
    return wdApr30 === 4 || wdApr30 === 5
  }
  if (year >= 2021) {
    const wdSep2 = weekdayMon0FromDays(daysFromCivil(year, 9, 2))
    if (month === 9 && day === 3) return wdSep2 !== 5
    if (month === 9 && day === 4) return wdSep2 === 5 || wdSep2 === 6
    if (month === 9 && day === 1) return wdSep2 === 4 || wdSep2 === 5
  } else {
    const wdSep2 = weekdayMon0FromDays(daysFromCivil(year, 9, 2))
    if (month === 9 && day === 3) return wdSep2 === 6
    if (month === 9 && day === 4) return wdSep2 === 5
  }
  return false
}

export function isVnExchangeTradingDayDays(ictEpochDays: number): boolean {
  if (weekdayMon0FromDays(ictEpochDays) >= 5) return false
  const { year, month, day } = civilFromDays(ictEpochDays)
  return !isVnExchangeHolidayYmd(year, month, day)
}

export function isVnExchangeTradingDayYmd(ymd: string): boolean {
  const parsed = parseYmd(ymd)
  if (!parsed) return false
  return isVnExchangeTradingDayDays(daysFromCivil(parsed.year, parsed.month, parsed.day))
}

function resolveSessionDaysWithIctCutoff(nowUtcMs: number, cutoffMinutesIct: number): number {
  const ictMs = nowUtcMs + ICT_OFFSET_MS
  let ictDays = Math.floor(ictMs / DAY_MS)
  const remMs = ((ictMs % DAY_MS) + DAY_MS) % DAY_MS
  const ictMinutes = Math.floor(remMs / 60_000)
  if (ictMinutes < cutoffMinutesIct) {
    ictDays -= 1
  }
  let guard = 0
  while (!isVnExchangeTradingDayDays(ictDays) && guard < 30) {
    ictDays -= 1
    guard += 1
  }
  return ictDays
}

/**
 * Active or latest completed Vietnam session (`YYYY-MM-DD`), rolling forward at `09:00 ICT` on open trading days.
 * Used to clamp incoming WebSocket live quotes so weekends, `VIETNAM_HOLIDAYS_V1` holidays, and `< 09:00 ICT`
 * pre-open snapshots never fabricate a non-trading session date (e.g. `26/12` on Saturday).
 */
export function latestActiveOrCompletedVnSessionYmd(nowUtcMs: number = Date.now()): string {
  const d = resolveSessionDaysWithIctCutoff(nowUtcMs, VN_ACTIVE_OPEN_MINUTES_ICT)
  const c = civilFromDays(d)
  return formatYmd(c.year, c.month, c.day)
}

/**
 * Latest fully settled EOD Vietnam session (`YYYY-MM-DD`), rolling forward at `15:10 ICT` post-ATC close.
 * Used for `1D` SQLite bar freshness comparisons, post-ATC auto-settle triggers, and non-live Watchlist rows
 * so `09:00..15:09 ICT` intraday trading never falsely flags yesterday's EOD bars as stale.
 */
export function lastCompletedVnEodSessionYmd(nowUtcMs: number = Date.now()): string {
  const d = resolveSessionDaysWithIctCutoff(nowUtcMs, VN_COMPLETED_EOD_MINUTES_ICT)
  const c = civilFromDays(d)
  return formatYmd(c.year, c.month, c.day)
}

/** Returns `14:45:00 ICT` (`07:45:00 UTC`) epoch milliseconds for a `YYYY-MM-DD` VN session date. */
export function vnSessionClose1445IctUtcMs(ymd: string): number {
  const parsed = parseYmd(ymd)
  if (!parsed) return 0
  return Date.UTC(parsed.year, parsed.month - 1, parsed.day, 7, 45, 0, 0)
}

export function isVnExchangeTicker(tickerOrExchange: string): boolean {
  const up = tickerOrExchange.trim().toUpperCase()
  if (!up) return false
  if (
    up.startsWith('HOSE:') ||
    up.startsWith('HSX:') ||
    up.startsWith('HNX:') ||
    up.startsWith('UPCOM:')
  ) {
    return true
  }
  if (up.includes(':')) return false
  return (
    up === 'VNINDEX' ||
    up === 'VN30' ||
    up === 'VN100' ||
    up === 'VNXALL' ||
    up === 'HNXINDEX' ||
    up === 'UPCOMINDEX' ||
    up.startsWith('VN30F') ||
    /^[A-Z0-9]{3}$/.test(up)
  )
}

/**
 * Clamps a Vietnam quote timestamp (`ms`) so index/equity WebSocket snapshots lacking `lp_time` on weekends,
 * `VIETNAM_HOLIDAYS_V1` holidays, or `< 09:00 ICT` pre-open are anchored to `14:45 ICT` of the latest valid session.
 */
export function clampVnQuoteTimestampMs(
  tickerOrExchange: string,
  candidateTsMs: number | null | undefined,
  nowUtcMs: number = Date.now(),
): number {
  const rawMs =
    candidateTsMs != null && Number.isFinite(candidateTsMs) && candidateTsMs > 0
      ? candidateTsMs < 1e11
        ? candidateTsMs * 1000
        : candidateTsMs
      : 0
  if (!isVnExchangeTicker(tickerOrExchange)) {
    return rawMs > 0 ? rawMs : nowUtcMs
  }
  const activeYmd = latestActiveOrCompletedVnSessionYmd(nowUtcMs)
  if (rawMs <= 0) {
    return vnSessionClose1445IctUtcMs(activeYmd)
  }
  const candYmd = toIctYmdString(rawMs)
  if (!candYmd || candYmd > activeYmd || !isVnExchangeTradingDayYmd(candYmd)) {
    return vnSessionClose1445IctUtcMs(activeYmd)
  }
  return rawMs
}
