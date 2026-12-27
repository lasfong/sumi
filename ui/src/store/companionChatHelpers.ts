import type {
  BottomDockTab,
  ChartPaneConfig,
  CompanionFocusCard,
  CompanionRoutineStatusDto,
  IntervalKey,
  LabToolKey,
  ReplaySnapshotResponse,
  SymbolPlanNoteStance,
  SymbolPlanNoteV1,
  UiMode,
} from '../types/market'
import { isSyntheticFormulaTicker } from '../utils/vnMarket'

export const DEFAULT_COMPANION_SESSION_KEY = 'copilot:daily_companion'

export function normalizeCompanionFocusCard(raw: unknown): CompanionFocusCard {
  if (raw === 'portfolio') return 'portfolio'
  if (raw === 'opportunities' || raw === 'discipline' || raw === 'forensics') {
    return 'opportunities'
  }
  return 'plan'
}

export function normalizeCompanionSessionKey(sessionKey: string | null | undefined): string {
  const clean = (sessionKey ?? '').trim()
  return clean.startsWith('copilot:') && !clean.toLowerCase().startsWith('blind:')
    ? clean
    : DEFAULT_COMPANION_SESSION_KEY
}

export function isBlindDrillUnrevealedState(
  replay: ReplaySnapshotResponse | null | undefined,
  activeTicker?: string | null,
): boolean {
  if (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) {
    return true
  }
  return Boolean(activeTicker && activeTicker.trim().startsWith('MÃ ẨN'))
}

export function restorePanesExitingBlindDrill(
  panes: ReadonlyArray<ChartPaneConfig>,
  restore: {
    slotId: string
    ticker: string
    interval: IntervalKey
    showVnBands: boolean
  } | null,
  includeRestoreInterval = true,
): ChartPaneConfig[] {
  const fallbackTicker =
    restore?.ticker ?? panes.find((p) => !p.ticker.startsWith('MÃ ẨN'))?.ticker ?? 'HOSE:FPT'
  const fallbackIsVn =
    fallbackTicker.startsWith('HOSE:') ||
    fallbackTicker.startsWith('HNX:') ||
    fallbackTicker.startsWith('UPCOM:')
  return panes.map((p) => {
    if (includeRestoreInterval && restore && p.slotId === restore.slotId && p.ticker.startsWith('MÃ ẨN')) {
      return {
        ...p,
        ticker: restore.ticker,
        interval: restore.interval,
        showVnBands: restore.showVnBands,
      }
    }
    if (p.ticker.startsWith('MÃ ẨN')) {
      return { ...p, ticker: fallbackTicker, showVnBands: fallbackIsVn }
    }
    return p
  })
}

const VALID_PLAN_NOTE_STANCES: ReadonlySet<SymbolPlanNoteStance> = new Set([
  'BUY_WATCH',
  'HOLD',
  'TRIM_WATCH',
  'OBSERVE',
])

export function normalizePlanNoteTickerKey(ticker: string): string {
  return ticker.trim().replace(/^@+/, '').toUpperCase()
}

export function resolveSymbolPlanNote(
  notes: Record<string, SymbolPlanNoteV1> | null | undefined,
  ticker: string | null | undefined,
): SymbolPlanNoteV1 | null {
  if (!notes || !ticker) return null
  const clean = normalizePlanNoteTickerKey(ticker)
  if (!clean || clean.startsWith('MÃ ẨN') || clean.startsWith('###')) return null
  if (notes[clean]) return notes[clean]!
  const bare = clean.includes(':') ? (clean.split(':').pop() ?? clean) : clean
  if (notes[bare]) return notes[bare]!
  for (const [k, v] of Object.entries(notes)) {
    const kBare = k.includes(':') ? (k.split(':').pop() ?? k) : k
    if (kBare === bare) return v
  }
  return null
}

function sanitizeNullablePositiveVnd(raw: unknown): number | null {
  if (typeof raw !== 'number' || !Number.isFinite(raw) || raw <= 0) return null
  return Math.round(raw * 100) / 100
}

export function sanitizeSymbolPlanNoteTombstonesMap(raw: unknown): Record<string, number> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  const entries: Array<[string, number]> = []
  for (const [rawKey, val] of Object.entries(raw as Record<string, unknown>)) {
    if (typeof val !== 'number' || !Number.isFinite(val) || val <= 0) continue
    const clean = normalizePlanNoteTickerKey(rawKey)
    if (!clean || clean.startsWith('MÃ ẨN') || clean.startsWith('###')) continue
    const bare = clean.includes(':') ? (clean.split(':').pop() ?? clean) : clean
    if (!bare) continue
    entries.push([bare, Math.round(val)])
  }
  entries.sort((a, b) => b[1] - a[1])
  const out: Record<string, number> = {}
  for (const [bare, ts] of entries) {
    if (out[bare] === undefined) {
      out[bare] = ts
      if (Object.keys(out).length >= 128) break
    }
  }
  return out
}

export function sanitizeSymbolPlanNotesMap(raw: unknown): Record<string, SymbolPlanNoteV1> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  const out: Record<string, SymbolPlanNoteV1> = {}
  for (const [rawKey, val] of Object.entries(raw as Record<string, unknown>)) {
    if (!val || typeof val !== 'object') continue
    const rec = val as Record<string, unknown>
    const key = normalizePlanNoteTickerKey(
      typeof rec.ticker === 'string' && rec.ticker.trim() ? rec.ticker : rawKey,
    )
    if (!key || key.startsWith('MÃ ẨN') || key.startsWith('###')) continue
    const stance: SymbolPlanNoteStance = VALID_PLAN_NOTE_STANCES.has(
      rec.stance as SymbolPlanNoteStance,
    )
      ? (rec.stance as SymbolPlanNoteStance)
      : 'OBSERVE'
    const triggerPriceVnd = sanitizeNullablePositiveVnd(rec.triggerPriceVnd)
    const stopLossVnd = sanitizeNullablePositiveVnd(rec.stopLossVnd)
    const targetPriceVnd = sanitizeNullablePositiveVnd(rec.targetPriceVnd)
    const noteVi = typeof rec.noteVi === 'string' ? rec.noteVi.trim().slice(0, 280) : ''
    const updatedAtMs =
      typeof rec.updatedAtMs === 'number' && Number.isFinite(rec.updatedAtMs) && rec.updatedAtMs > 0
        ? Math.round(rec.updatedAtMs)
        : 0
    if (!noteVi && triggerPriceVnd === null && stopLossVnd === null && targetPriceVnd === null) {
      continue
    }
    out[key] = {
      ticker: key,
      stance,
      triggerPriceVnd,
      stopLossVnd,
      targetPriceVnd,
      noteVi,
      updatedAtMs,
    }
  }
  return out
}

export function computeUpsertedSymbolPlanNotes(
  currentNotes: Record<string, SymbolPlanNoteV1>,
  currentTombstones: Record<string, number>,
  input: Omit<SymbolPlanNoteV1, 'updatedAtMs'> & { updatedAtMs?: number },
  nowMs = Date.now(),
): {
  symbolPlanNotes: Record<string, SymbolPlanNoteV1>
  symbolPlanNoteTombstones: Record<string, number>
} | null {
  const cleanTicker = normalizePlanNoteTickerKey(input.ticker)
  if (
    !cleanTicker ||
    cleanTicker.startsWith('MÃ ẨN') ||
    cleanTicker.startsWith('###') ||
    isSyntheticFormulaTicker(cleanTicker)
  ) {
    return null
  }
  const stance: SymbolPlanNoteStance = VALID_PLAN_NOTE_STANCES.has(input.stance)
    ? input.stance
    : 'OBSERVE'
  const triggerPriceVnd = sanitizeNullablePositiveVnd(input.triggerPriceVnd)
  const stopLossVnd = sanitizeNullablePositiveVnd(input.stopLossVnd)
  const targetPriceVnd = sanitizeNullablePositiveVnd(input.targetPriceVnd)
  const noteVi = (input.noteVi ?? '').trim().slice(0, 280)
  const bare = cleanTicker.includes(':')
    ? (cleanTicker.split(':').pop() ?? cleanTicker)
    : cleanTicker

  const next: Record<string, SymbolPlanNoteV1> = {}
  for (const [k, v] of Object.entries(currentNotes)) {
    const kBare = k.includes(':') ? (k.split(':').pop() ?? k) : k
    if (kBare !== bare) {
      next[k] = v
    }
  }
  const nextTombs = { ...currentTombstones }
  const tsNow =
    typeof input.updatedAtMs === 'number' && input.updatedAtMs > 0
      ? Math.round(input.updatedAtMs)
      : nowMs
  if (noteVi || triggerPriceVnd !== null || stopLossVnd !== null || targetPriceVnd !== null) {
    delete nextTombs[bare]
    next[cleanTicker] = {
      ticker: cleanTicker,
      stance,
      triggerPriceVnd,
      stopLossVnd,
      targetPriceVnd,
      noteVi,
      updatedAtMs: tsNow,
    }
  } else {
    nextTombs[bare] = tsNow
  }
  return {
    symbolPlanNotes: next,
    symbolPlanNoteTombstones: sanitizeSymbolPlanNoteTombstonesMap(nextTombs),
  }
}

export function computeDeletedSymbolPlanNotes(
  currentNotes: Record<string, SymbolPlanNoteV1>,
  currentTombstones: Record<string, number>,
  ticker: string,
  delTs = Date.now(),
): {
  symbolPlanNotes: Record<string, SymbolPlanNoteV1>
  symbolPlanNoteTombstones: Record<string, number>
} | null {
  const clean = normalizePlanNoteTickerKey(ticker)
  if (!clean) return null
  const bare = clean.includes(':') ? (clean.split(':').pop() ?? clean) : clean
  const next: Record<string, SymbolPlanNoteV1> = {}
  let newestNoteTs = 0
  for (const [k, v] of Object.entries(currentNotes)) {
    const kBare = k.includes(':') ? (k.split(':').pop() ?? k) : k
    if (kBare !== bare) {
      next[k] = v
    } else if (v.updatedAtMs > newestNoteTs) {
      newestNoteTs = v.updatedAtMs
    }
  }
  const nextTombs = {
    ...currentTombstones,
    [bare]: Math.max(delTs, newestNoteTs + 1),
  }
  return {
    symbolPlanNotes: next,
    symbolPlanNoteTombstones: sanitizeSymbolPlanNoteTombstonesMap(nextTombs),
  }
}

export function resolveBottomDockTabLabRoute(
  bottomDockTab: BottomDockTab,
  replayActive: boolean,
): LabToolKey | null {
  if (bottomDockTab === 'strategy') return 'wfo'
  if (bottomDockTab === 'autonomous') return 'autonomous_16y'
  if (bottomDockTab === 'scorecard') return 'scorecard'
  if (bottomDockTab === 'paper' && !replayActive) return 'dojo_t2'
  return null
}

export type DeepLinkRouteAction =
  | { kind: 'open_lab'; labTool: LabToolKey }
  | {
      kind: 'set_state'
      uiMode?: UiMode
      cachedUiMode?: UiMode
      rightPanelOpen?: boolean
      rightTab?: 'watchlist' | 'alerts' | 'objects' | 'copilot' | 'yumeko'
      bottomDockOpen?: boolean
      bottomDockTab?: BottomDockTab
      userPickedDockTab?: boolean
      companionCard?: CompanionFocusCard
      companionCardExpanded?: boolean
      activeSlotId?: string
    }

export function resolveDeepLinkTabRoute(
  tab: string | null | undefined,
  currentUiMode: UiMode,
  replayActive: boolean,
): DeepLinkRouteAction {
  if (tab === 'yumeko' || tab === 'kt01') {
    return {
      kind: 'set_state',
      uiMode: 'pro',
      cachedUiMode: 'pro',
      rightPanelOpen: true,
      rightTab: 'yumeko',
    }
  }
  if (tab === 'screener') {
    return {
      kind: 'set_state',
      uiMode: 'pro',
      cachedUiMode: 'pro',
      bottomDockOpen: true,
      bottomDockTab: 'screener',
      userPickedDockTab: true,
    }
  }
  if (tab === 'breadth') {
    return {
      kind: 'set_state',
      uiMode: 'pro',
      cachedUiMode: 'pro',
      bottomDockOpen: true,
      bottomDockTab: 'breadth',
      userPickedDockTab: true,
    }
  }
  if (tab === 'real_portfolio' || tab === 'portfolio') {
    return {
      kind: 'set_state',
      uiMode: 'pro',
      cachedUiMode: 'pro',
      bottomDockOpen: true,
      bottomDockTab: 'real_portfolio',
      userPickedDockTab: true,
    }
  }
  if (tab === 'plan' || tab === 'companion' || tab === 'checklist') {
    return {
      kind: 'set_state',
      uiMode: 'companion',
      cachedUiMode: 'companion',
      companionCard: 'plan',
      companionCardExpanded: true,
      activeSlotId: 'pane-0',
    }
  }
  if (tab === 'opportunities' || tab === 'watchlist') {
    return {
      kind: 'set_state',
      uiMode: 'companion',
      cachedUiMode: 'companion',
      companionCard: 'opportunities',
      companionCardExpanded: true,
      activeSlotId: 'pane-0',
    }
  }
  if (tab === 'backtest' || tab === 'strategy' || tab === 'wfo') {
    return { kind: 'open_lab', labTool: 'wfo' }
  }
  if (tab === 'autonomous' || tab === 'autonomous_16y') {
    return { kind: 'open_lab', labTool: 'autonomous_16y' }
  }
  if (tab === 'scorecard') {
    return { kind: 'open_lab', labTool: 'scorecard' }
  }
  if (tab === 'arena') {
    return { kind: 'open_lab', labTool: 'arena' }
  }
  if (tab === 'skills' || tab === 'ai_skill_lab') {
    return { kind: 'open_lab', labTool: 'ai_skill_lab' }
  }
  if (tab === 'paper' || tab === 'dojo' || tab === 'dojo_t2') {
    if (replayActive && tab === 'paper') {
      return {
        kind: 'set_state',
        ...(currentUiMode === 'lab' ? { uiMode: 'pro', cachedUiMode: 'pro' } : {}),
        bottomDockOpen: true,
        bottomDockTab: 'paper',
        userPickedDockTab: true,
      }
    }
    return { kind: 'open_lab', labTool: 'dojo_t2' }
  }
  const rescueFromLab = currentUiMode === 'lab'
  return {
    kind: 'set_state',
    ...(rescueFromLab ? { uiMode: 'pro', cachedUiMode: 'pro' } : {}),
    rightPanelOpen: true,
    rightTab: 'yumeko',
  }
}

export function mergeCompanionRoutineWithUnacknowledgedReminders(
  incomingRoutine: CompanionRoutineStatusDto | null,
  previousRoutine: CompanionRoutineStatusDto | null,
  dismissedReminderIds: Set<string>,
): CompanionRoutineStatusDto | null {
  if (!incomingRoutine) return previousRoutine
  for (const rem of incomingRoutine.dueReminders ?? []) {
    dismissedReminderIds.delete(rem.reminderId)
  }
  const prevUnacknowledged = (previousRoutine?.dueReminders ?? []).filter(
    (prev) =>
      !dismissedReminderIds.has(prev.reminderId) &&
      !(incomingRoutine.dueReminders ?? []).some((cur) => cur.reminderId === prev.reminderId),
  )
  if (prevUnacknowledged.length === 0) return incomingRoutine
  return {
    ...incomingRoutine,
    dueReminders: [...(incomingRoutine.dueReminders ?? []), ...prevUnacknowledged],
  }
}
