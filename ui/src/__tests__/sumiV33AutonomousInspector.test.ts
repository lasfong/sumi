import { describe, expect, it } from 'vitest'
import type { KLineData } from 'klinecharts'
import * as api from '../api/tauri'
import { M2_UNIFIED_QMV_PA_INDICATORS } from '../chart/indicators/qmvPaUnifiedIndicators'
import { useWorkspaceStore } from '../store/workspaceStore'

describe('Sumi v3.3 — 16-Year Visual Autonomous Trade Inspector & Rust==TS U2b Parity', () => {
  it('loads 16-year AutonomousInspectorBundleDto with dual ADJ/RAW prices and switches BottomDockTab', async () => {
    useWorkspaceStore.getState().setBottomDockTab('autonomous')
    expect(useWorkspaceStore.getState().bottomDockTab).toBe('autonomous')

    const bundle = await api.autonomousInspectorLoad('winning_unified')
    expect(bundle.profileId).toBe('winning_unified')
    expect(bundle.availableProfiles.length).toBeGreaterThanOrEqual(3)
    expect(bundle.journal.length).toBeGreaterThanOrEqual(4)
    expect(bundle.campaigns.length).toBeGreaterThanOrEqual(1)

    const firstRow = bundle.journal[0]
    expect(firstRow.timestampMs).toBeGreaterThan(100_000_000_000)
    expect(firstRow.rawExecPriceVnd).toBeGreaterThan(firstRow.adjExecPrice)
    expect(firstRow.rawStopLossVnd).toBeGreaterThan(0)
    expect(firstRow.adjStopLoss).toBeGreaterThan(0)

    const camp = bundle.campaigns[0]
    expect(camp.slRatchetPoints.length).toBeGreaterThanOrEqual(2)
    expect(camp.rawTargetPriceVnd).toBeGreaterThan(camp.rawInitialEntryVnd)
    expect(camp.adjTargetPrice).toBeGreaterThan(camp.adjInitialEntry)
  })

  it('jumps active pane to 1D with requiredHistoryBars=7500, unlocks Yumeko As-Of, and steps campaign events', async () => {
    const bundle = await api.autonomousInspectorLoad('winning_unified')
    const camp = bundle.campaigns[0]
    const evs = bundle.journal.filter((j) => j.campaignId === camp.campaignId)

    // Simulate user being on a 15m chart with a restrictive 2020 Yumeko As-Of lock
    const st0 = useWorkspaceStore.getState()
    st0.setActiveInterval('15m', st0.activeSlotId)
    useWorkspaceStore.setState({ yumekoAsOf: '2020-06-01' })

    useWorkspaceStore.getState().inspectAutonomousJournalEntry(evs[1], camp, evs, bundle.profileId)

    const st1 = useWorkspaceStore.getState()
    const activePane = st1.panes.find((p) => p.slotId === st1.activeSlotId)!
    expect(activePane.interval).toBe('1D')
    expect(activePane.ticker).toBe('HOSE:FPT')
    expect(st1.yumekoAsOf).toBeNull()
    expect(st1.inspectedAutonomousCampaign?.focusedSeq).toBe(evs[1].seq)
    expect(st1.scrollToTimestampCmd?.timestampMs).toBe(evs[1].timestampMs)
    expect(st1.scrollToTimestampCmd?.requiredHistoryBars).toBe(7500)

    // Step forward and clamp at end
    st1.stepAutonomousCampaignEvent(1)
    expect(useWorkspaceStore.getState().inspectedAutonomousCampaign?.focusedSeq).toBe(evs[2].seq)
    expect(useWorkspaceStore.getState().scrollToTimestampCmd?.timestampMs).toBe(evs[2].timestampMs)

    st1.stepAutonomousCampaignEvent(1)
    st1.stepAutonomousCampaignEvent(1) // boundary clamp at last event
    expect(useWorkspaceStore.getState().inspectedAutonomousCampaign?.focusedSeq).toBe(
      evs[evs.length - 1].seq,
    )

    // Step backward to first event and clamp at 0
    for (let i = 0; i < 6; i++) {
      useWorkspaceStore.getState().stepAutonomousCampaignEvent(-1)
    }
    expect(useWorkspaceStore.getState().inspectedAutonomousCampaign?.focusedSeq).toBe(evs[0].seq)

    useWorkspaceStore.getState().clearAutonomousCampaignOverlay()
    expect(useWorkspaceStore.getState().inspectedAutonomousCampaign).toBeNull()
    expect(useWorkspaceStore.getState().scrollToTimestampCmd).toBeNull()
  })

  it('targets the 1D campaign pane in 2v multi-pane layout even when activeSlotId is on another pane, and preserves live profileIds', async () => {
    const bundle = await api.autonomousInspectorLoad('winning_unified')
    const camp = bundle.campaigns[0]
    const evs = bundle.journal.filter((j) => j.campaignId === camp.campaignId)

    useWorkspaceStore.getState().setGridLayout('2v')
    const panes0 = useWorkspaceStore.getState().panes
    const slot1 = panes0[0].slotId
    const slot2 = panes0[1].slotId
    useWorkspaceStore.getState().setActiveTicker('HOSE:VNINDEX', slot2)
    useWorkspaceStore.getState().setActiveInterval('15m', slot2)
    useWorkspaceStore.getState().setActiveSlotId(slot1)

    useWorkspaceStore.getState().inspectAutonomousJournalEntry(evs[0], camp, evs, bundle.profileId)
    expect(useWorkspaceStore.getState().scrollToTimestampCmd?.slotId).toBe(slot1)

    // User clicks pane 2 (`HOSE:VNINDEX 15m`), then clicks `[Sau ▶]` on pane 1's HUD
    useWorkspaceStore.getState().setActiveSlotId(slot2)
    useWorkspaceStore.getState().stepAutonomousCampaignEvent(1)
    expect(useWorkspaceStore.getState().scrollToTimestampCmd?.slotId).toBe(slot1)
    expect(useWorkspaceStore.getState().activeSlotId).toBe(slot1)
    expect(useWorkspaceStore.getState().inspectedAutonomousCampaign?.focusedSeq).toBe(evs[1].seq)

    // Live run preserves canonical profileIds (`cand_c_v321`, `baseline_v321`, `winning_unified`)
    const liveCandC = await api.autonomousInspectorRunLive('cand_c_v321')
    expect(liveCandC.profileId).toBe('cand_c_v321')
    const liveBase = await api.autonomousInspectorRunLive('baseline_v321')
    expect(liveBase.profileId).toBe('baseline_v321')

    useWorkspaceStore.getState().clearAutonomousCampaignOverlay()
    useWorkspaceStore.getState().setGridLayout('1')
  })

  it('registers and renders autonomousCampaignZone, autonomousSlRatchetLine, and autonomousEventPin overlays', async () => {
    if (typeof (globalThis as Record<string, unknown>).window === 'undefined') {
      ;(globalThis as Record<string, unknown>).window = {
        navigator: { userAgent: 'Macintosh', platform: 'MacIntel' },
      }
    }
    const {
      TRADINGVIEW_CUSTOM_OVERLAYS,
      autonomousCampaignZone,
      autonomousSlRatchetLine,
      autonomousEventPin,
    } = await import('../chart/overlays/tradingViewOverlays')

    const names = TRADINGVIEW_CUSTOM_OVERLAYS.map((o) => o.name)
    expect(names).toContain('autonomousCampaignZone')
    expect(names).toContain('autonomousSlRatchetLine')
    expect(names).toContain('autonomousEventPin')

    const zoneFigs = autonomousCampaignZone.createPointFigures!({
      chart: {} as never,
      coordinates: [
        { x: 100, y: 200 },
        { x: 260, y: 120 },
        { x: 100, y: 250 },
        { x: 260, y: 110 },
        { x: 100, y: 212 },
      ],
      bounding: { width: 800, height: 400, left: 0, right: 800, top: 0, bottom: 400 },
      overlay: {
        extendData: {
          headerText: 'S4 · DT1 · +16.7%',
          entryLabel: 'Giá vốn TB 108,017đ',
          tpLabel: 'TP 118,700đ',
          slLabel: 'SL đầu 99,800đ',
          isProfit: true,
          isOpen: false,
        },
      } as never,
      xAxis: null,
      yAxis: null,
    })
    expect(Array.isArray(zoneFigs)).toBe(true)
    expect((zoneFigs as unknown[]).length).toBeGreaterThanOrEqual(6)

    const ratchetFigs = autonomousSlRatchetLine.createPointFigures!({
      chart: {} as never,
      coordinates: [
        { x: 100, y: 250 },
        { x: 180, y: 200 },
        { x: 260, y: 200 },
      ],
      bounding: { width: 800, height: 400, left: 0, right: 800, top: 0, bottom: 400 },
      overlay: { extendData: { stepLabels: ['SL đầu', 'SL -> Hòa vốn', ''] } } as never,
      xAxis: null,
      yAxis: null,
    })
    expect((ratchetFigs as unknown[]).length).toBeGreaterThanOrEqual(3)

    const pinFigs = autonomousEventPin.createPointFigures!({
      chart: {} as never,
      coordinates: [{ x: 140, y: 220 }],
      bounding: { width: 800, height: 400, left: 0, right: 800, top: 0, bottom: 400 },
      overlay: {
        extendData: {
          actionKind: 'BUY_LO_1',
          badgeText: 'MUA Lô 1/3 @ 105,200đ',
          color: '#089981',
          placeBelow: true,
          isFocused: true,
        },
      } as never,
      xAxis: null,
      yAxis: null,
    })
    expect((pinFigs as unknown[]).length).toBeGreaterThanOrEqual(4)
  })

  it('maintains 1:1 Rust==TS QMV_SMART_MONEY_CYCLE Node 2 High-Tight-Flag parity (U2b)', () => {
    const cycleInd = M2_UNIFIED_QMV_PA_INDICATORS.find((ind) => ind.name === 'QMV_SMART_MONEY_CYCLE')
    expect(cycleInd).toBeDefined()

    const bars: KLineData[] = []
    const baseMs = Date.UTC(2024, 0, 2)
    for (let i = 0; i < 60; i++) {
      const c = 20_000 + ((i % 5) - 2) * 50
      bars.push({
        timestamp: baseMs + i * 86_400_000,
        open: c - 40,
        high: c + 80,
        low: c - 80,
        close: c,
        volume: 1_000_000,
      })
    }
    for (let k = 0; k < 30; k++) {
      const c = 20_180 + k * 180
      bars.push({
        timestamp: baseMs + (60 + k) * 86_400_000,
        open: c - 90,
        high: c + 120,
        low: c - 110,
        close: c,
        volume: 1_600_000,
      })
    }
    for (let m = 0; m < 22; m++) {
      const c = 25_420 + ((m % 4) - 1) * 45
      bars.push({
        timestamp: baseMs + (90 + m) * 86_400_000,
        open: c - 35,
        high: c + 70,
        low: c - 70,
        close: c,
        volume: 850_000,
      })
    }

    const out = cycleInd!.calc(bars, cycleInd as never) as Array<{ node?: number }>
    const last = out[out.length - 1]
    expect(last?.node).toBe(2)
  })

  it('exposes Chặng 2B 7-step U6 PIT BCTC ablation ladder, WFO candidate rankings, and PIT journal provenance', async () => {
    const bundle = await api.autonomousInspectorLoad('winning_unified')
    expect(bundle.ablationLadder?.steps.length).toBe(7)
    const u6Step = bundle.ablationLadder?.steps[6]
    expect(u6Step?.stepId).toBe('U6_PIT_BCTC_EPS_ROE_AND_ANTI_DILUTION')
    expect(u6Step?.dig2022Buys).toBe(0)
    expect(u6Step?.maxDrawdownPct).toBeLessThan(18.0)
    expect(u6Step?.deltaReturnVsPrevPct).toBeGreaterThan(80.0)

    expect(bundle.wfoReport?.winningCandidate.candidateId).toBe('CAND_K_U6_VETO_8_TS4_BUF12')
    expect(bundle.wfoReport?.stitchedOosSummary.alphaVsVnindexPct).toBeGreaterThan(10.0)
    expect(bundle.wfoReport?.stitchedOosSummary.maxDrawdownPct).toBeLessThan(20.0)
    expect(bundle.wfoReport?.candidateRankings.length).toBeGreaterThanOrEqual(2)
    expect(bundle.journal[0].rationaleVi).toContain('PIT Q4/2023')

    const liveU5 = await api.autonomousInspectorRunLive('u5_price_vol')
    expect(liveU5.profileId).toBe('u5_price_vol')
  })

  it('exposes Chặng 3A/4A Tờ Lệnh Sáng T+1 (armedNextSessionOrders), TradePlanner handoff, and 15:05 EOD sync nonce', async () => {
    const bundle = await api.autonomousInspectorLoad('winning_unified')
    const armed = bundle.armedNextSessionOrders ?? []
    expect(armed.length).toBeGreaterThanOrEqual(2)
    expect(bundle.availableCashT1Vnd).toBeGreaterThan(0)
    expect(bundle.latestNineBallCeiling).toBe('2/3')

    const buyOrd = armed.find((o) => o.actionKind === 'BUY_LO_1')!
    expect(buyOrd).toBeDefined()
    expect(buyOrd.ticker).toBe('HOSE:FPT')
    expect(buyOrd.rawOrderPriceVnd).toBe(45600)
    expect(buyOrd.nominalShares % 100).toBe(0)
    expect(buyOrd.rawMaxAtoChaseVnd).not.toBeNull()
    expect(buyOrd.rawMaxAtoChaseVnd!).toBeLessThanOrEqual(buyOrd.rawOrderPriceVnd * 1.0151)
    expect(buyOrd.rawStopLossVnd).toBeLessThan(buyOrd.rawOrderPriceVnd)
    expect(buyOrd.rawTargetPriceVnd).toBeGreaterThan(buyOrd.rawOrderPriceVnd)
    expect(buyOrd.rationaleVi).toContain('PIT Q3/2026')
    expect(buyOrd.rationaleVi).toContain('Dilution')

    const holdOrd = armed.find((o) => o.actionKind === 'HOLD_SL_RATCHET')!
    expect(holdOrd).toBeDefined()
    expect(holdOrd.settledSharesT1).toBe(18000)

    // 1-Click TradePlanner handoff
    useWorkspaceStore.getState().openTradePlanner({
      ticker: buyOrd.ticker,
      side: 'LONG',
      entryPrice: buyOrd.rawOrderPriceVnd,
      stopLoss: buyOrd.rawStopLossVnd,
      targetPrice: buyOrd.rawTargetPriceVnd,
    })
    expect(useWorkspaceStore.getState().tradePlannerOpen).toBe(true)
    expect(useWorkspaceStore.getState().tradePlannerDraft?.ticker).toBe('HOSE:FPT')
    expect(useWorkspaceStore.getState().tradePlannerDraft?.entryPrice).toBe(45600)
    useWorkspaceStore.getState().closeTradePlanner()

    // 1-Click PaperBroker handoff preserves exact 100-share lot quantity & SL/TP brackets
    await useWorkspaceStore.getState().handoffArmedOrderToPaperBroker(buyOrd)
    const buyDraft = useWorkspaceStore.getState().paperBrokerDraft
    expect(buyDraft).not.toBeNull()
    expect(buyDraft?.ticker).toBe('HOSE:FPT')
    expect(buyDraft?.side).toBe('BUY')
    expect(buyDraft?.quantity).toBe(Math.round(buyOrd.nominalShares))
    expect(buyDraft?.quantity).toBeGreaterThan(100)
    expect(buyDraft?.stopLoss).toBe(buyOrd.rawStopLossVnd)
    expect(buyDraft?.takeProfit).toBe(buyOrd.rawTargetPriceVnd)
    expect(useWorkspaceStore.getState().bottomDockTab).toBe('paper')

    await useWorkspaceStore.getState().handoffArmedOrderToPaperBroker(holdOrd)
    const holdDraft = useWorkspaceStore.getState().paperBrokerDraft
    expect(holdDraft?.ticker).toBe(holdOrd.ticker)
    expect(holdDraft?.stopLoss).toBe(holdOrd.rawStopLossVnd)
    expect(holdDraft?.takeProfit).toBe(holdOrd.rawTargetPriceVnd)

    // 1-Click 15:05 EOD sync bumps eodSyncCompletedNonce with maxSymbols=500
    const beforeNonce = useWorkspaceStore.getState().eodSyncCompletedNonce
    await useWorkspaceStore.getState().syncUniverseEod('ALL_VN', 500)
    expect(useWorkspaceStore.getState().eodSyncCompletedNonce).toBe(beforeNonce + 1)
  })

  it('launches Chặng 5A 1-click Dojo Replay masked at 100.00 before BUY_LO_1 and exposes Chặng 4B 60-session burn-in dashboard', async () => {
    const bundle = await api.autonomousInspectorLoad('winning_unified')
    const camp = bundle.campaigns[0]
    const evs = bundle.journal.filter((j) => j.campaignId === camp.campaignId)
    const buyEv = evs.find((e) => e.actionKind === 'BUY_LO_1')!

    useWorkspaceStore.getState().setActiveTicker('HOSE:VCB')
    useWorkspaceStore.getState().inspectAutonomousJournalEntry(buyEv, camp, evs, bundle.profileId)
    expect(useWorkspaceStore.getState().inspectedAutonomousCampaign).not.toBeNull()

    await useWorkspaceStore
      .getState()
      .startCampaignDojoBlindDrill(camp, buyEv.signalBarTsMs ?? null)

    const st = useWorkspaceStore.getState()
    expect(st.inspectedAutonomousCampaign).toBeNull()
    expect(st.replayBlindMode).toBe(true)
    expect(st.replay?.active).toBe(true)
    expect(st.replay?.ticker.startsWith('MÃ ẨN #')).toBe(true)
    expect(st.replay?.cutoffBar?.close).toBeCloseTo(100, 1)
    const activePane = st.panes.find((p) => p.slotId === st.activeSlotId)!
    expect(activePane.ticker).toBe(st.replay?.ticker)
    expect(activePane.showVnBands).toBe(false)

    // Also verify passing signalTimestampMs === entryTimestampMs still steps back 1 bar cleanly
    await useWorkspaceStore
      .getState()
      .startCampaignDojoBlindDrill(camp, camp.entryTimestampMs)
    expect(useWorkspaceStore.getState().replay?.cutoffBar?.close).toBeCloseTo(100, 1)

    // Chặng 4B: Forward Shadow Scorecard v2 60-session burn-in & Zero Stale-Bar fields
    const receipt = await api.forwardScorecardSealBatch({ sealMode: 'live_eod' })
    expect(receipt.pitUniverseScanned).toBeGreaterThanOrEqual(50)
    expect(receipt.candKArmedSealed).toBeGreaterThanOrEqual(1)
    const dash = await api.forwardScorecardGetDashboard('live_eod')
    expect(dash.burnInTargetSessions).toBe(60)
    expect(dash.staleBarsCount).toBe(0)
    expect(dash.sha256AllVerified).toBe(true)
  })
})
