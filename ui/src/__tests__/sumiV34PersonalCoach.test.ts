import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it, vi } from 'vitest'

vi.mock('klinecharts', () => ({
  init: vi.fn(),
  dispose: vi.fn(),
  registerIndicator: vi.fn(),
  registerOverlay: vi.fn(),
  utils: {
    formatPrecision: (v: number | string, p = 2) => Number(v).toFixed(p),
    getLinearYFromCoordinates: () => 0,
  },
}))

import * as api from '../api/tauri'
import { buildRealHoldingOverlaySpecs } from '../chart/KLineViewport'
import { BottomTradingDock } from '../components/BottomTradingDock'
import { CompanionHomePanel } from '../components/CompanionHomePanel'
import { RightWidgetBar } from '../components/RightWidgetBar'
import { RealPortfolioAndForensicsTab } from '../components/dock/RealPortfolioAndForensicsTab'
import { HelpAndGuideModal } from '../components/modals/HelpAndGuideModal'
import { buildTradePlannerPretradeGuardQuery } from '../components/modals/TradePlannerModal'
import {
  FormattedAgentMarkdown,
  bumpCompanionChatHydrationEpoch,
  redactBlindLessonMarkdown,
  resolveActionChipTargetTicker,
} from '../components/SumiAgentDrawer'
import { parseIctMinutesSinceMidnight, useWorkspaceStore } from '../store/workspaceStore'

describe('Sumi v3.4.0 — Personal Trading Coach, 2021–2026 Forensics, Pre-Trade Guard & 2-Mode Companion UI', () => {
  it('defaults to Companion mode on startup and toggles cleanly between Companion and Supercharts Pro', () => {
    const st0 = useWorkspaceStore.getState()
    expect(st0.uiMode).toBe('companion')
    expect(st0.companionCard).toBe('checklist')

    st0.setCompanionCard('portfolio')
    expect(useWorkspaceStore.getState().companionCard).toBe('portfolio')

    st0.setUiMode('pro')
    expect(useWorkspaceStore.getState().uiMode).toBe('pro')

    st0.setUiMode('companion')
    expect(useWorkspaceStore.getState().uiMode).toBe('companion')
    st0.setCompanionCard('checklist')
  })

  it('serves all 5 Vietnamese user guides (guide_01..guide_05) and opens HelpAndGuideModal (F1)', async () => {
    const guides = await api.companionListGuides()
    expect(guides.length).toBe(5)
    expect(guides.map((g) => g.guideId)).toEqual([
      'guide_01',
      'guide_02',
      'guide_03',
      'guide_04',
      'guide_05',
    ])
    for (const g of guides) {
      expect(g.title.length).toBeGreaterThan(8)
      expect(g.markdown.length).toBeGreaterThan(80)
    }

    useWorkspaceStore.getState().setHelpGuideModalOpen(true, 'guide_03')
    expect(useWorkspaceStore.getState().helpGuideModalOpen).toBe(true)
    expect(useWorkspaceStore.getState().activeGuideId).toBe('guide_03')

    const modalHtml = renderToStaticMarkup(React.createElement(HelpAndGuideModal))
    expect(modalHtml).toContain('Cẩm Nang')

    useWorkspaceStore.getState().setHelpGuideModalOpen(false)
    expect(useWorkspaceStore.getState().helpGuideModalOpen).toBe(false)
  })

  it('loads Real Portfolio Shield + 2021–2026 Forensics and jumps chart to historical campaign with MUA THẬT / BÁN THẬT pins', async () => {
    await useWorkspaceStore.getState().refreshCompanionData()
    const st = useWorkspaceStore.getState()
    expect(st.realPortfolioOverview).not.toBeNull()
    expect(st.realPortfolioOverview!.shield.navVnd).toBeGreaterThan(0)
    expect(st.realPortfolioOverview!.shield.maxSymbolAllocationPct).toBe(20)
    expect(st.personalForensics).not.toBeNull()
    expect(st.personalForensics!.fingerprint.topMistakes.length).toBeGreaterThanOrEqual(1)
    expect(st.personalForensics!.campaigns.length).toBeGreaterThanOrEqual(1)

    const camp = st.personalForensics!.campaigns[0]
    useWorkspaceStore.setState({ yumekoAsOf: '2022-01-01' })
    useWorkspaceStore.getState().setActiveInterval('15m')

    useWorkspaceStore.getState().inspectRealCampaignOnChart(camp)
    const after = useWorkspaceStore.getState()
    const activePane = after.panes.find((p) => p.slotId === after.activeSlotId)!
    expect(activePane.ticker).toBe(camp.canonicalTicker)
    expect(activePane.interval).toBe('1D')
    expect(after.yumekoAsOf).toBeNull()
    expect(after.inspectedRealCampaign?.campaignId).toBe(camp.campaignId)
    expect(after.scrollToTimestampCmd?.timestampMs).toBe(camp.entryTimestampMs)

    useWorkspaceStore.getState().inspectRealCampaignOnChart(null)
    expect(useWorkspaceStore.getState().inspectedRealCampaign).toBeNull()
  })

  it('evaluates Pre-Trade Deja-Vu Guard (< 10ms) for 20% NAV cap, 0/3 macro HARD_VETO, and clean sizing', async () => {
    const clean = await api.companionEvaluatePretradeGuard({
      symbol: 'HOSE:ACB',
      side: 'BUY',
      entryPrice: 25_000,
      stopLoss: 23_500,
      targetPrice: 29_000,
      quantity: 1_000,
    })
    expect(clean.maxSymbolAllocationPct).toBe(20)
    expect(clean.passedClean).toBe(true)

    const overWeight = await api.companionEvaluatePretradeGuard({
      symbol: 'HOSE:FPT',
      side: 'BUY',
      entryPrice: 135_000,
      stopLoss: 126_000,
      targetPrice: 155_000,
      quantity: 2_500,
    })
    expect(overWeight.passedClean).toBe(false)
    expect(overWeight.projectedSymbolWeightPct).toBeGreaterThan(20)
    expect(['HIGH_RISK_DEJA_VU', 'HARD_VETO', 'CAUTION']).toContain(overWeight.severity)

    const macroVeto = await api.companionEvaluatePretradeGuard({
      symbol: 'HOSE:SSI',
      side: 'BUY',
      entryPrice: 27_000,
      quantity: 500,
      nineBallCeiling: '0/3',
    })
    expect(macroVeto.severity).toBe('HARD_VETO')
    expect(macroVeto.passedClean).toBe(false)
  })

  it('tracks VN-calendar Routine Status, Checklist actions, Natural Reminders, and Pro Mode disambiguated labels', async () => {
    const routine = await api.companionGetRoutineStatus()
    expect(routine.tradingDate).toMatch(/^\d{4}-\d{2}-\d{2}$/)
    expect(routine.checklist.totalRequiredSteps).toBeGreaterThanOrEqual(3)

    const prefs = await api.companionRecordChecklistAction({
      actionStep: 'step3_pledge',
      topMistakeCode: 'M02_FOMO_EXTENDED_CHASE',
    })
    expect(prefs.currentStreakDays).toBeGreaterThanOrEqual(0)

    const rem = await api.companionScheduleNaturalReminder({
      prompt: 'Nhắc tôi sáng mai 08:45 kiểm tra mã FPT vùng 128000',
      symbol: 'HOSE:FPT',
    })
    expect(rem.symbol).toBe('HOSE:FPT')
    expect(rem.status).toBe('pending')

    // Verify disambiguated labels in RightWidgetBar ("Theo dõi" + "Chẩn đoán Nhanh") and BottomTradingDock
    useWorkspaceStore.getState().setRightPanelOpen(true)
    useWorkspaceStore.getState().setBottomDockOpen(true)
    useWorkspaceStore.getState().setBottomDockTab('real_portfolio')

    const rightHtml = renderToStaticMarkup(React.createElement(RightWidgetBar))
    expect(rightHtml).toContain('Theo dõi')
    expect(rightHtml).toContain('Chẩn đoán Nhanh')

    const dockHtml = renderToStaticMarkup(React.createElement(BottomTradingDock))
    expect(dockHtml).toContain('Danh Mục Thật &amp; Giải Phẫu 2021–2026')

    const tabHtml = renderToStaticMarkup(React.createElement(RealPortfolioAndForensicsTab))
    expect(tabHtml).toContain('2021')
  })

  it('formats Pre-Trade Deja-Vu Guard markdown into clean HTML without raw ** or backtick tokens', async () => {
    const overWeight = await api.companionEvaluatePretradeGuard({
      symbol: 'HOSE:FPT',
      side: 'BUY',
      entryPrice: 135_000,
      stopLoss: 126_000,
      targetPrice: 155_000,
      quantity: 2_500,
    })
    const html = renderToStaticMarkup(
      React.createElement(FormattedAgentMarkdown, { text: overWeight.bannerMarkdownVi }),
    )
    expect(html).toContain('<strong')
    expect(html).not.toContain('**')
    expect(html).not.toContain('`')
  })

  it('renders labeled brokerOrderLine specs for Real Holdings in both Unadjusted and Splits modes', () => {
    const sampleHolding = {
      avgCostVnd: 66_600,
      marketPriceVnd: 50_000,
      currentCloseSplits: 25_000, // kLatest = 0.5 after 1:1 split
      stopLossKeylevelVnd: 62_000,
    }

    const unadjSpecs = buildRealHoldingOverlaySpecs(sampleHolding, false)
    expect(unadjSpecs).toHaveLength(2)
    expect(unadjSpecs[0].name).toBe('brokerOrderLine')
    expect(unadjSpecs[0].points).toEqual([{ value: 66_600 }])
    expect(unadjSpecs[0].extendData).toEqual({
      label: '💼 Giá vốn thật (66,600đ)',
      color: '#2962FF',
      dashed: false,
    })
    expect(unadjSpecs[1].name).toBe('brokerOrderLine')
    expect(unadjSpecs[1].points).toEqual([{ value: 62_000 }])
    expect(unadjSpecs[1].extendData).toEqual({
      label: '🛡️ Stop-Loss Keylevel (62,000đ)',
      color: '#F23645',
      dashed: true,
    })

    const splitsSpecs = buildRealHoldingOverlaySpecs(sampleHolding, true)
    expect(splitsSpecs).toHaveLength(2)
    expect(splitsSpecs[0].name).toBe('brokerOrderLine')
    expect(splitsSpecs[0].points[0].value).toBeCloseTo(33_300, 5)
    expect(splitsSpecs[1].points[0].value).toBeCloseTo(31_000, 5)

    const noSlSpecs = buildRealHoldingOverlaySpecs(
      { ...sampleHolding, stopLossKeylevelVnd: null },
      false,
    )
    expect(noSlSpecs).toHaveLength(1)

    // When `splitFactorK` is explicitly provided by the backend (`k = 1.0`, zero splits) while live
    // Doraemi `marketPriceVnd` (135,000) differs from yesterday's EOD `currentCloseSplits` (130,000),
    // `Splits` mode MUST plot at exact `1.0x` (`128,000` & `125,000`) without false `130/135` drift!
    const intradayDriftSpecs = buildRealHoldingOverlaySpecs(
      {
        avgCostVnd: 128_000,
        marketPriceVnd: 135_000,
        currentCloseSplits: 130_000,
        splitFactorK: 1.0,
        stopLossKeylevelVnd: 125_000,
      },
      true,
    )
    expect(intradayDriftSpecs[0].points[0].value).toBe(128_000)
    expect(intradayDriftSpecs[1].points[0].value).toBe(125_000)
  })

  it('prevents guardChangeAlert false-masking before hydration and blocks macro leaks when yumekoAsOf is historical', async () => {
    // 1. Before hydration (`routineStatus === null`), `guardChangeAlert` MUST be `undefined` (never `false`)
    const unhydrated = api.resolvePretradeRoutineMacroOverrides(null, null)
    expect(unhydrated.nineBallCeiling).toBeUndefined()
    expect(unhydrated.guardChangeAlert).toBeUndefined()

    const liveRoutine = {
      tradingDate: '2026-12-06',
      nineBallCeilingCode: '0/3',
      guardChangeAlert: true,
    }

    // 2. Historical `yumekoAsOf` (`PIT <= 2022-04-22`) MUST NOT leak today's `2026-12-06` ceiling/alert
    const historicalPit = api.resolvePretradeRoutineMacroOverrides(liveRoutine, '2022-04-22')
    expect(historicalPit.nineBallCeiling).toBeUndefined()
    expect(historicalPit.guardChangeAlert).toBeUndefined()

    // 3. Matching date or live (`yumekoAsOf === null`) forwards live macro state cleanly
    const liveMatch = api.resolvePretradeRoutineMacroOverrides(liveRoutine, null)
    expect(liveMatch).toEqual({ nineBallCeiling: '0/3', guardChangeAlert: true })

    const redGuardVerdict = await api.companionEvaluatePretradeGuard({
      symbol: 'HOSE:HPG',
      side: 'BUY',
      entryPrice: 27_450,
      quantity: 500,
      nineBallCeiling: '2/3',
      guardChangeAlert: true,
    })
    expect(redGuardVerdict.severity).toBe('HARD_VETO')
    expect(redGuardVerdict.passedClean).toBe(false)
  })

  it('resolves cross-symbol AgentActionChips to message symbolContext and syncs companion chat across Companion <-> Pro', async () => {
    await api.agentClearCompanionChat()
    useWorkspaceStore.getState().setCompanionChatMessages([])
    useWorkspaceStore.getState().setActiveTicker('HOSE:FPT', 'pane-0')

    // Ask about `HOSE:HPG` while `HOSE:FPT` is active on the chart
    const turn = await api.agentChatTurn({
      prompt: 'Tôi định mua HOSE:HPG hôm nay được không?',
      ticker: 'HOSE:FPT',
      interval: '1D',
    })
    expect(turn.symbolContext).toBe('HOSE:HPG')
    expect(turn.actionChips[0].ticker).toBe('HOSE:HPG')
    expect(
      resolveActionChipTargetTicker(turn.actionChips[0], turn.symbolContext, 'HOSE:FPT', false),
    ).toBe('HOSE:HPG')
    // In Blind Dojo, target ticker stays locked to the blind alias
    expect(
      resolveActionChipTargetTicker(turn.actionChips[0], turn.symbolContext, 'MÃ ẨN #01', true),
    ).toBe('MÃ ẨN #01')

    // Persisted companion chat history carries `symbolContext` + `agentActionChips` across mode switches
    const persisted = await api.agentListCompanionChat(120)
    expect(persisted.length).toBe(2)
    expect(persisted[1].symbolContext).toBe('HOSE:HPG')
    expect((persisted[1].agentActionChips ?? []).length).toBeGreaterThanOrEqual(2)

    useWorkspaceStore.getState().setCompanionChatMessages([
      {
        id: persisted[0].messageId,
        role: 'user',
        text: persisted[0].contentMarkdown,
        symbolContext: persisted[0].symbolContext,
      },
      {
        id: persisted[1].messageId,
        role: 'agent',
        text: persisted[1].contentMarkdown,
        symbolContext: persisted[1].symbolContext,
      },
    ])
    useWorkspaceStore.getState().setUiMode('pro')
    expect(useWorkspaceStore.getState().companionChatMessages).toHaveLength(2)
    useWorkspaceStore.getState().setUiMode('companion')
    expect(useWorkspaceStore.getState().companionChatMessages[1].symbolContext).toBe('HOSE:HPG')

    await api.agentClearCompanionChat()
    useWorkspaceStore.getState().setCompanionChatMessages([])
  })

  it('masks real portfolio, historical campaigns & recentLessons during unrevealed Blind Dojo and renders 1-click OAuth upgrade in RealPortfolioAndForensicsTab', async () => {
    const renderSsrWithState = (
      element: React.ReactElement,
      patch: Partial<ReturnType<typeof useWorkspaceStore.getState>>,
    ): string => {
      const initRef = useWorkspaceStore.getInitialState() as unknown as Record<string, unknown>
      const backup: Record<string, unknown> = {}
      for (const k of Object.keys(patch)) {
        backup[k] = initRef[k]
        initRef[k] = (patch as Record<string, unknown>)[k]
      }
      useWorkspaceStore.setState(patch)
      try {
        return renderToStaticMarkup(element)
      } finally {
        for (const k of Object.keys(patch)) {
          initRef[k] = backup[k]
        }
      }
    }

    await useWorkspaceStore.getState().refreshCompanionData()
    const stSynced = useWorkspaceStore.getState()
    const baseOverview = stSynced.realPortfolioOverview!
    const baseForensics = stSynced.personalForensics!
    expect(baseOverview.shield.holdings.length).toBeGreaterThanOrEqual(1)
    expect(baseForensics.campaigns.length).toBeGreaterThanOrEqual(1)

    // 1. Verify 1-click `Cấp quyền personal:read` button parity in `RealPortfolioAndForensicsTab`
    const upgradeHtml = renderSsrWithState(React.createElement(RealPortfolioAndForensicsTab), {
      replay: null,
      realPortfolioOverview: {
        ...baseOverview,
        hasPersonalReadScope: false,
        personalScopeUpgradeRequired: true,
      },
      personalForensics: baseForensics,
    })
    expect(upgradeHtml).toContain('Cấp quyền personal:read')
    expect(upgradeHtml).toContain(baseOverview.shield.holdings[0].symbol)

    // 2. Activate unrevealed Blind Dojo (`MÃ ẨN #01`) and verify ZERO real ticker/campaign spoilers leak
    const blindSnap = await api.replayStartRandomBlindDrill('1D')

    const compPortfolioHtml = renderSsrWithState(React.createElement(CompanionHomePanel), {
      realPortfolioOverview: baseOverview,
      personalForensics: baseForensics,
      replay: blindSnap,
      companionCard: 'portfolio',
    })
    expect(compPortfolioHtml).toContain('blind-portfolio-spoiler-guard')
    for (const h of baseOverview.shield.holdings) {
      expect(compPortfolioHtml).not.toContain(`<span>${h.symbol}</span>`)
    }

    const compForensicsHtml = renderSsrWithState(React.createElement(CompanionHomePanel), {
      realPortfolioOverview: baseOverview,
      personalForensics: baseForensics,
      replay: blindSnap,
      companionCard: 'forensics',
    })
    expect(compForensicsHtml).toContain('blind-forensics-spoiler-guard')
    for (const c of baseForensics.campaigns) {
      expect(compForensicsHtml).not.toContain(c.entryDate)
      expect(compForensicsHtml).not.toContain(`<span>${c.symbol}</span>`)
    }

    const dockBlindHtml = renderSsrWithState(React.createElement(RealPortfolioAndForensicsTab), {
      realPortfolioOverview: baseOverview,
      personalForensics: baseForensics,
      replay: blindSnap,
    })
    expect(dockBlindHtml).toContain('blind-dock-portfolio-spoiler-guard')
    for (const h of baseOverview.shield.holdings) {
      expect(dockBlindHtml).not.toContain(`>${h.symbol}<`)
    }

    // 3. Verify `redactBlindLessonMarkdown` strips ticker & date spoilers from `recentLessons`
    const redacted = redactBlindLessonMarkdown(
      '### Kiểm Điểm Thực Nghiệm Dojo (HOSE:FPT) · `2024-05-20` → `2024-05-27` — FPT hồi về Keylevel ngày 27/05/2024',
      'HOSE:FPT',
    )
    expect(redacted).not.toContain('HOSE:FPT')
    expect(redacted).not.toContain('FPT')
    expect(redacted).not.toContain('2024-05-20')
    expect(redacted).not.toContain('27/05/2024')
    expect(redacted).toContain('MÃ ẨN')

    await api.replayStop()
    useWorkspaceStore.setState({ replay: null, companionCard: 'checklist' })
  })

  it('clears inspectedRealCampaign on setActiveTicker so open holding brokerOrderLine overlays are never stuck suppressed', async () => {
    await useWorkspaceStore.getState().refreshCompanionData()
    const camp = useWorkspaceStore.getState().personalForensics!.campaigns[0]
    useWorkspaceStore.getState().inspectRealCampaignOnChart(camp)
    expect(useWorkspaceStore.getState().inspectedRealCampaign?.campaignId).toBe(camp.campaignId)

    // Navigating to a live symbol via `setActiveTicker` MUST clear `inspectedRealCampaign`
    useWorkspaceStore.getState().setActiveTicker('HOSE:FPT', 'pane-0')
    expect(useWorkspaceStore.getState().inspectedRealCampaign).toBeNull()

    // Monotonic hydration epoch increments cleanly on clear-chat invalidation
    const ep1 = bumpCompanionChatHydrationEpoch()
    const ep2 = bumpCompanionChatHydrationEpoch()
    expect(ep2).toBe(ep1 + 1)
  })

  it('[v3.4.1 B8] passes custom TradePlanner equity, maxPositionPct, and Splits vs Raw pricePlane to Pre-Trade Guard', async () => {
    const qSplits = buildTradePlannerPretradeGuardQuery({
      ticker: 'HOSE:HPG',
      side: 'LONG',
      entryPrice: '21360',
      stopLoss: '20400',
      targetPrice: '24500',
      plannedQuantity: 10_000,
      equity: '2000000000',
      maxPosPct: '25',
      paneAdjustment: 'splits',
      routineStatus: null,
      yumekoAsOf: '2025-01-15',
    })
    expect(qSplits.accountEquityVnd).toBe(2_000_000_000)
    expect(qSplits.maxPositionPct).toBe(25)
    expect(qSplits.pricePlane).toBe('splits')

    const qRaw = buildTradePlannerPretradeGuardQuery({
      ticker: 'HOSE:HPG',
      side: 'SHORT',
      entryPrice: '42720',
      stopLoss: '44000',
      targetPrice: '39000',
      plannedQuantity: 5_000,
      equity: '800000000',
      maxPosPct: '18',
      paneAdjustment: 'unadjusted',
      routineStatus: null,
      yumekoAsOf: null,
    })
    expect(qRaw.side).toBe('SELL')
    expect(qRaw.pricePlane).toBe('raw')
    expect(qRaw.accountEquityVnd).toBe(800_000_000)
    expect(qRaw.maxPositionPct).toBe(18)

    // Custom 2B equity + 25% cap must NOT trigger false M09 on a 213.6M order (10.68% <= 25%)
    const verdict = await api.companionEvaluatePretradeGuard(qSplits)
    expect(verdict.passedClean).toBe(true)
    expect(verdict.maxSymbolAllocationPct).toBe(25)
    expect(verdict.projectedSymbolWeightPct).toBeCloseTo(10.68, 2)
  })

  it('[v3.4.1 B10.1, B10.3, B10.4] defers dojo_done until Dojo reveal/completion, renders due-reminder banner, and runs post-ATC 15:10 sync at most 1x/day', async () => {
    const callOrder: string[] = []
    const spyChecklist = vi
      .spyOn(api, 'companionRecordChecklistAction')
      .mockImplementation(async (args) => {
        callOrder.push(`record:${args.actionStep}`)
        return {
          calmModeIntraday: true,
          macosNotificationsEnabled: true,
          telegramNotificationsEnabled: false,
          currentStreakDays: 3,
          bestStreakDays: 5,
          lastCompletedTradingDate: '2026-12-06',
          updatedAtMs: Date.now(),
        }
      })
    const spyRoutine = vi.spyOn(api, 'companionGetRoutineStatus')

    // 1. [B10.1]: Opening Dojo Replay MUST NOT mark `dojo_done` prematurely!
    await useWorkspaceStore.getState().startRealCampaignDojoReplay('HOSE:HPG', '2024-10-01')
    expect(spyChecklist).not.toHaveBeenCalledWith(
      expect.objectContaining({ actionStep: 'dojo_done' }),
    )

    // Revealing / completing the Blind Dojo session MUST sequentially await `dojo_done` BEFORE refreshing routine status
    spyRoutine.mockImplementationOnce(async () => {
      callOrder.push('refresh:routine')
      return {
        nowIctIso: '2026-12-07T15:12:00+07:00',
        tradingDate: '2026-12-07',
        isVnTradingDay: true,
        isVnHoliday: false,
        phase: 'PostClose1510',
        phaseCode: 'post_close_1510',
        phaseLabelVi: 'Sau ATC 15:10 · Phản tư 5 giây & Luyện Dojo',
        suppressNonUrgentAlerts: false,
        urgentOverrideActive: false,
        urgentOverrideReasonVi: null,
        nineBallCeilingCode: '2/3',
        guardChangeAlert: false,
        checklist: {
          tradingDate: '2026-12-07',
          isVnTradingDay: true,
          step1Macro9ballDone: true,
          step2PortfolioSlDone: false,
          step3TopMistakePledgeDone: false,
          topMistakeCode: 'M02',
          topMistakeTitleVi: 'FOMO',
          todayNewFillsCount: 1,
          eod5sChoice: null,
          dojoReplayDone: true,
          suggestedDojoReplay: null,
          completedStepsCount: 1,
          totalRequiredSteps: 3,
          dayCompleted: false,
          updatedAtMs: Date.now(),
        },
        prefs: {
          calmModeIntraday: true,
          macosNotificationsEnabled: true,
          telegramNotificationsEnabled: false,
          currentStreakDays: 3,
          bestStreakDays: 5,
          lastCompletedTradingDate: '2026-12-06',
          updatedAtMs: Date.now(),
        },
        pendingReminders: [],
        dueReminders: [
          {
            reminderId: 'rem_due_1510',
            title: 'Kiểm tra đóng nến ATC mã SSI',
            symbol: 'SSI',
            triggerPriceVnd: 26_000,
            scheduledAtIct: '2026-12-07T15:10:00+07:00',
            scheduledEpochMs: 1_796_631_000_000,
            recurrence: 'once',
            channels: ['in_app', 'macos'],
            status: 'fired',
            sourcePrompt: 'Chiều 15:10 nhắc kiểm tra SSI',
            createdAtMs: 1_796_600_000_000,
            firedAtMs: 1_796_631_005_000,
          },
        ],
        weeklyCompliancePct: 80,
        coachHeadlineVi: 'Đã lật mở đề Dojo!',
      }
    })

    await useWorkspaceStore.getState().revealBlindDrill()
    expect(callOrder).toEqual(['record:dojo_done', 'refresh:routine'])

    await api.replayStop()
    useWorkspaceStore.setState({ replay: null, debriefModalOpen: false })

    // 2. [B10.3]: Due reminder returned in `companionRoutineStatus.dueReminders` renders inline banner in CompanionHomePanel
    const initRef = useWorkspaceStore.getInitialState() as unknown as Record<string, unknown>
    const prevInitRoutine = initRef.companionRoutineStatus
    initRef.companionRoutineStatus = useWorkspaceStore.getState().companionRoutineStatus
    let bannerHtml = ''
    try {
      bannerHtml = renderToStaticMarkup(React.createElement(CompanionHomePanel))
    } finally {
      initRef.companionRoutineStatus = prevInitRoutine
    }
    expect(bannerHtml).toContain('companion-due-reminders-banner')
    expect(bannerHtml).toContain('Kiểm tra đóng nến ATC mã SSI')

    // 3. [B10.4]: Post-ATC >= 15:10 ICT auto-sync fires at most 1x per trading day when `personal:read` is active & not in Replay
    expect(parseIctMinutesSinceMidnight('2026-12-07T15:12:00+07:00')).toBe(15 * 60 + 12)
    const spySync = vi.spyOn(api, 'companionSyncRealPortfolio')
    useWorkspaceStore.setState({
      lastPostAtcPersonalSyncDate: null,
      dataStatus: { offlineMode: false } as never,
      realPortfolioOverview: {
        ...useWorkspaceStore.getState().realPortfolioOverview!,
        doraemiConnected: true,
        hasPersonalReadScope: true,
      },
    })

    // Simulate transient post-sleep network drop on first attempt: MUST NOT prematurely stamp `lastPostAtcPersonalSyncDate`!
    spySync.mockRejectedValueOnce(new Error('transient_post_sleep_network_drop'))
    const failedPostSleep = await useWorkspaceStore.getState().maybeRunPostAtcPersonalFillSync()
    expect(failedPostSleep).toBe(false)
    expect(useWorkspaceStore.getState().syncingRealPortfolio).toBe(false)
    expect(useWorkspaceStore.getState().lastPostAtcPersonalSyncDate).toBeNull()

    // Simulate `companionSyncRealPortfolio` succeeding, while `refreshCompanionData(false)` experiences a transient IPC failure:
    // MUST STILL return `false` and keep `lastPostAtcPersonalSyncDate` null so the next tick retries cleanly!
    spyRoutine.mockRejectedValueOnce(new Error('transient_routine_refresh_ipc_drop'))
    const failedRefreshStep = await useWorkspaceStore.getState().maybeRunPostAtcPersonalFillSync()
    expect(failedRefreshStep).toBe(false)
    expect(spySync).toHaveBeenCalledTimes(2)
    expect(useWorkspaceStore.getState().syncingRealPortfolio).toBe(false)
    expect(useWorkspaceStore.getState().lastPostAtcPersonalSyncDate).toBeNull()

    // Immediate retry after wake-up succeeds on BOTH `companionSyncRealPortfolio` AND `refreshCompanionData(false)`
    // and ONLY THEN stamps `lastPostAtcPersonalSyncDate`
    const ranFirst = await useWorkspaceStore.getState().maybeRunPostAtcPersonalFillSync()
    expect(ranFirst).toBe(true)
    expect(spySync).toHaveBeenCalledTimes(3)
    expect(spySync).toHaveBeenCalledWith({ forceFull: false, backfillCandles: false })
    expect(useWorkspaceStore.getState().lastPostAtcPersonalSyncDate).toBe('2026-12-07')

    // Subsequent periodic tick on the same trading date MUST be a no-op (max 1x/trading-day after success)
    const ranSecond = await useWorkspaceStore.getState().maybeRunPostAtcPersonalFillSync()
    expect(ranSecond).toBe(false)
    expect(spySync).toHaveBeenCalledTimes(3)

    // Verify WebFallback live stream + cancel contracts resolve safely without throwing in non-Tauri runtimes
    const unlistenStream = await api.listenSumiAgentStream(() => {})
    expect(typeof unlistenStream).toBe('function')
    unlistenStream()
    const cancelRes = await api.agentCancelChatTurn('copilot:daily_companion')
    expect(cancelRes).toBe(false)

    // 4. [B10.3 Persistence]: Even AFTER `maybeRunPostAtcPersonalFillSync` called `refreshCompanionData(false)`
    // (whose fallback returned `dueReminders: []`), the unacknowledged due reminder MUST STILL stay visible
    // until explicitly dismissed via `dismissDueCompanionReminder`!
    expect(
      useWorkspaceStore
        .getState()
        .companionRoutineStatus?.dueReminders.some((r) => r.reminderId === 'rem_due_1510'),
    ).toBe(true)

    await useWorkspaceStore.getState().dismissDueCompanionReminder('rem_due_1510')
    expect(
      useWorkspaceStore
        .getState()
        .companionRoutineStatus?.dueReminders.some((r) => r.reminderId === 'rem_due_1510'),
    ).toBe(false)

    spySync.mockRestore()
    spyRoutine.mockRestore()
    spyChecklist.mockRestore()
  })

  it('exposes 0-LLM Skill Curator pin, unpin, restore, and snapshot telemetry contracts cleanly', async () => {
    const snap = await api.agentListSkillsAndProposals()
    expect(snap.skills.length).toBe(14)
    expect(Array.isArray(snap.archivedSkills)).toBe(true)
    expect(Array.isArray(snap.curatorTelemetry)).toBe(true)

    const pinned = await api.agentPinLearnedSkill('learned-s10-guard', true, '2026-12-10')
    expect(pinned.skillName).toBe('learned-s10-guard')
    expect(pinned.pinned).toBe(true)
    expect(pinned.curatorState).toBe('active')

    const unpinned = await api.agentPinLearnedSkill('learned-s10-guard', false, '2026-12-10')
    expect(unpinned.pinned).toBe(false)

    const restored = await api.agentRestoreLearnedSkill('learned-s10-guard', '2026-12-11')
    expect(restored.curatorState).toBe('active')
    expect(restored.postApprovalEvalCount).toBe(0)
    expect(restored.lastUsedAsOf).toBe('2026-12-11')
  })
})
