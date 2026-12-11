import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { webFallbackApi } from '../api/webFallback'
import { StrategyTesterTab } from '../components/dock/StrategyTesterTab'
import { useWorkspaceStore } from '../store/workspaceStore'

describe('Sumi B -> A -> C Backtest Upgrade Suite', () => {
  it('Mũi B: populates Cost-to-Gross-Edge, DSR, 12-variant Plateau Stability, and WFO Return Degradation', () => {
    const input = {
      ticker: 'HOSE:FPT',
      interval: '1D',
      preset: 'pa_s10_tam_hop' as const,
      direction: 'long' as const,
      initialCash: 500_000_000,
      commissionBps: 15,
      taxSellBps: 10,
      slippageBps: 5,
      lotStep: 100,
      positionSizePct: 95,
    }

    const bt = webFallbackApi.runBacktest(input)
    expect(bt.tearsheet.gross_profit_before_costs).toBeDefined()
    expect(bt.tearsheet.deflated_sharpe_prob_pct).not.toBeNull()
    if ((bt.tearsheet.gross_profit_before_costs ?? 0) > 0) {
      expect(bt.tearsheet.cost_to_gross_edge_pct).toBeGreaterThan(0)
    } else {
      expect(bt.tearsheet.cost_to_gross_edge_pct).toBeNull()
    }

    const sweep = webFallbackApi.runParameterSweep(input, 'sharpe')
    expect(sweep.variants).toHaveLength(12)
    expect(sweep.plateau?.total_variants).toBe(12)
    expect(sweep.plateau?.profitable_variants_pct).toBeGreaterThanOrEqual(0)

    const wfo = webFallbackApi.runWfo(input)
    expect(wfo.fullWindowBestIsCurve?.length).toBeGreaterThan(1)
    expect(wfo.fullWindowIllusionReturnPct).toBeDefined()
    expect(wfo.returnDegradationPct).not.toBeNull()
    expect(wfo.plateau?.total_variants).toBe(12)

    // Render StrategyTesterTab with synced backtest result and verify Mũi B KPI labels appear without adding extra top-level tabs
    const prevSync = useWorkspaceStore.getState().agentBacktestSync
    useWorkspaceStore.setState({
      agentBacktestSync: {
        preset: 'pa_s10_tam_hop',
        result: bt,
        nonce: 1,
      },
    })
    try {
      const html = renderToStaticMarkup(React.createElement(StrategyTesterTab))
      expect(html).toContain('Phí / Lợi thế gộp')
      expect(html).toContain('DSR (Độ tin cậy Sharpe)')
    } finally {
      useWorkspaceStore.setState({ agentBacktestSync: prevSync })
    }
  })

  it('Mũi A: provides 6-step Sequential Rule-Stack + 5-variant Leave-One-Out Ablation with step deltas', () => {
    const input = {
      ticker: 'HOSE:FPT',
      interval: '1D',
      preset: 'pa_s10_tam_hop' as const,
      direction: 'long' as const,
      initialCash: 500_000_000,
      commissionBps: 15,
      taxSellBps: 10,
      slippageBps: 5,
      lotStep: 100,
      positionSizePct: 95,
    }
    const ablation = webFallbackApi.runStrategyAblation(input)
    expect(ablation.variants).toHaveLength(5)
    expect(ablation.stackSteps).toHaveLength(6)
    expect(ablation.stackSteps?.[0].variantId).toBe('STACK_1_CORE_TRIGGER')
    expect(ablation.stackSteps?.[0].deltaReturnVsPrevPct).toBe(0)
    expect(ablation.stackSteps?.[4].variantId).toBe('STACK_5_FULL_BASELINE')
    expect(ablation.stackSteps?.[5].variantId).toBe('STACK_6_EXP_DIALS')
    expect(ablation.stackSteps?.[5].deltaPfVsPrev).not.toBeNull()
    expect(ablation.stackSteps?.[5].deltaSharpeVsPrev).not.toBeNull()
  })

  it('Mũi C: exposes Advisory-Only Kill-Line Strategy Health and exact VND 6-Gap Replay attribution', () => {
    const dash = webFallbackApi.forwardScorecardGetDashboard('replay_60d_audit')
    expect(dash.strategyHealth?.length).toBeGreaterThan(0)
    const row = dash.strategyHealth![0]
    expect(row.advisoryOnly).toBe(true)
    expect(row.killLineDdPct).toBeCloseTo(2.0 * row.referenceOosMaxDdPct, 6)
    expect(row.watchLineDdPct).toBeCloseTo(1.0 * row.referenceOosMaxDdPct, 6)
    expect(row.distanceToKillLinePct).toBeCloseTo((row.liveDdPct / row.killLineDdPct) * 100, 6)

    const forensics = webFallbackApi.companionGetForensicsReport()
    const gap = forensics.sixGapAttribution
    expect(gap).toBeDefined()
    expect(gap!.buckets).toHaveLength(6)
    expect(gap!.buckets.map((b) => b.shortCode)).toEqual(['G1', 'G2', 'G3', 'G4', 'G5', 'G6'])

    const exactGapIdentityVnd = gap!.realRealizedNetPnlVnd - gap!.systemDisciplinedBenchmarkPnlVnd
    expect(gap!.totalGapRealMinusSystemVnd).toBe(exactGapIdentityVnd)
    const bucketSumVnd = gap!.buckets.reduce((acc, b) => acc + b.impactVnd, 0)
    expect(bucketSumVnd).toBe(gap!.totalGapRealMinusSystemVnd)

    const shareSumPct = gap!.buckets.reduce((acc, b) => acc + b.shareOfTotalGapPct, 0)
    expect(shareSumPct).toBeCloseTo(100.0, 6)
  })
})
