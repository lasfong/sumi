export interface LiveBarPulsePayload {
  slotId: string
  ticker: string
  interval: string
  timestamp: number
  close: number
  isNewBar: boolean
}

export type LiveBarPulseListener = (payload: LiveBarPulsePayload) => void

const listeners = new Set<LiveBarPulseListener>()

export function emitLiveBarPulse(payload: LiveBarPulsePayload): void {
  for (const fn of listeners) {
    fn(payload)
  }
}

export function subscribeLiveBarPulse(listener: LiveBarPulseListener): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}
