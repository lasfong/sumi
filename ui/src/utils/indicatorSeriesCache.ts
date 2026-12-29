import type {
  MarketSlotGearboxSnapshotDto,
  QmvRealChartSeriesDto,
  SymbolFundamentalsResponse,
} from '../types/market'

const fundamentalsBySymbol = new Map<string, SymbolFundamentalsResponse>()
const qmvSeriesBySymbol = new Map<string, QmvRealChartSeriesDto>()

function bareSym(ticker: string): string {
  const up = ticker.trim().toUpperCase()
  const idx = up.lastIndexOf(':')
  return idx >= 0 ? up.slice(idx + 1) : up
}

export function setFundamentalsCache(ticker: string, data: SymbolFundamentalsResponse): void {
  fundamentalsBySymbol.set(bareSym(ticker), data)
}

export function getFundamentalsCache(ticker: string): SymbolFundamentalsResponse | undefined {
  return fundamentalsBySymbol.get(bareSym(ticker))
}

export function clearFundamentalsCache(): void {
  fundamentalsBySymbol.clear()
}

export function setQmvRealSeriesCache(ticker: string, series: QmvRealChartSeriesDto): void {
  const key = bareSym(ticker)
  const prev = qmvSeriesBySymbol.get(key)
  qmvSeriesBySymbol.set(
    key,
    series.marketSlotGearbox == null && prev?.marketSlotGearbox != null
      ? { ...series, marketSlotGearbox: prev.marketSlotGearbox }
      : series,
  )
}

export function ensureQmvFallbackSlotGearbox(
  ticker: string,
  gearbox: MarketSlotGearboxSnapshotDto | null | undefined,
): void {
  if (!ticker || !gearbox) return
  const key = bareSym(ticker)
  if (!key) return
  const existing = qmvSeriesBySymbol.get(key)
  if (!existing) {
    qmvSeriesBySymbol.set(key, {
      symbol: key,
      asOf: null,
      isProviderProprietary: false,
      sourceProvenance: 'local_proxy',
      stockBb: [],
      activeMoney: [],
      foreignFlow: [],
      marketSlotGearbox: gearbox,
    })
  } else if (existing.marketSlotGearbox == null) {
    qmvSeriesBySymbol.set(key, {
      ...existing,
      marketSlotGearbox: gearbox,
    })
  }
}

export function getQmvRealSeriesCache(ticker: string): QmvRealChartSeriesDto | undefined {
  return qmvSeriesBySymbol.get(bareSym(ticker))
}

export function clearQmvRealSeriesCache(): void {
  qmvSeriesBySymbol.clear()
}
