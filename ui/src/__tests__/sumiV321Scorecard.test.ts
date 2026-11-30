import { describe, expect, it } from 'vitest'
import * as api from '../api/tauri'
import { useWorkspaceStore } from '../store/workspaceStore'

describe('Sumi v3.2.1 — Immutable SHA-256 Forward Shadow Scorecard & Calibration Contracts', () => {
  it('switches BottomDockTab to scorecard and exposes 5-Gate Live Capital Promotion dashboard', async () => {
    useWorkspaceStore.getState().setBottomDockTab('scorecard')
    expect(useWorkspaceStore.getState().bottomDockTab).toBe('scorecard')

    const liveDash = await api.forwardScorecardGetDashboard('live_eod')
    expect(liveDash.sealMode).toBe('live_eod')
    expect(liveDash.sha256AllVerified).toBe(true)
    expect(liveDash.gates).toHaveLength(5)
    expect(liveDash.gates[0].gateId).toBe('gate1_freshness')
    expect(liveDash.gates[4].gateId).toBe('gate5_dojo_sha')

    const auditDash = await api.forwardScorecardRun60dAudit()
    expect(auditDash.sealMode).toBe('replay_60d_audit')
    expect(auditDash.entries.length).toBeGreaterThanOrEqual(1)
    expect(auditDash.entries[0].sha256Valid).toBe(true)
    expect(auditDash.entries[0].payloadSha256).toHaveLength(64)

    const single = await api.forwardScorecardSealSingle({
      ticker: 'HOSE:FPT',
      sourceActor: 'copilot_manual',
    })
    expect(single.ticker).toBe('HOSE:FPT')
    expect(single.orderType).toBe('LIMIT_TOUCH_LINE')
    expect(single.payloadSha256).toHaveLength(64)

    const batch = await api.forwardScorecardSealBatch({ sealMode: 'live_eod' })
    expect(batch.sealedActionable).toBeGreaterThanOrEqual(1)
  })
})
