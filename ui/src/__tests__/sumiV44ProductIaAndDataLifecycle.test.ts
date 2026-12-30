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
import { BottomTradingDock } from '../components/BottomTradingDock'
import {
  CompanionHomePanel,
  isWeeklyPlanCurrentForReferenceDate,
  resolveMarketGearboxSummary,
} from '../components/CompanionHomePanel'
import { LAB_WORKSPACE_TOOLS, LabWorkspacePanel } from '../components/LabWorkspacePanel'
import {
  TradePlannerModal,
  computeRealHoldingTrimPlanVi,
  resolveTradePlannerHydrationDefaults,
} from '../components/modals/TradePlannerModal'
import { RealPortfolioAndForensicsTab } from '../components/dock/RealPortfolioAndForensicsTab'
import { SumiAgentDrawer } from '../components/SumiAgentDrawer'
import { TopHeader } from '../components/TopHeader'
import { useWorkspaceStore } from '../store/workspaceStore'
import type { LabToolKey, WeeklyScenarioPlanV1 } from '../types/market'
import { SUMI_WORKSTATION_VERSION } from '../utils/platform'

function renderSsrWithStorePatch(
  element: React.ReactElement,
  patch: Partial<ReturnType<typeof useWorkspaceStore.getState>>,
): string {
  const initRef = useWorkspaceStore.getInitialState() as unknown as Record<string, unknown>
  const prevState = useWorkspaceStore.getState()
  const backupInit: Record<string, unknown> = {}
  const restoreLive: Record<string, unknown> = {}
  for (const k of Object.keys(patch)) {
    backupInit[k] = initRef[k]
    restoreLive[k] = (prevState as unknown as Record<string, unknown>)[k]
    initRef[k] = (patch as Record<string, unknown>)[k]
  }
  useWorkspaceStore.setState(patch)
  try {
    return renderToStaticMarkup(element)
  } finally {
    for (const k of Object.keys(patch)) {
      initRef[k] = backupInit[k]
    }
    useWorkspaceStore.setState(restoreLive as Partial<ReturnType<typeof useWorkspaceStore.getState>>)
  }
}

const SAMPLE_SEALED_WEEKLY_PLAN: WeeklyScenarioPlanV1 = {
  schema_version: 'weekly_scenario_plan_v1',
  week_id: '2026-W52',
  as_of: '2026-12-22',
  status: 'sealed',
  active_scenario_code: 'bull',
  title_vi: 'Kịch bản Tuần 52 — Mở sóng chọn lọc',
  gate_summary_vi: 'VNINDEX giữ trên SMA50, ưu tiên Chạm 2 tiết cung',
  scenarios: [
    {
      scenario_code: 'bull',
      badge_vi: 'Tích cực · Mở Sóng',
      vnindex_trigger_vi: 'VNINDEX > 1,265 điểm',
      vnindex_floor: 1265,
      vnindex_ceiling: 1310,
      tm_ts_mbz_trigger_vi: 'MB20 dương · DT1 dẫn dắt',
      max_equity_exposure_pct: 50,
      max_slots: 4,
      forbid_breakout_entries: true,
      focus_symbols: [
        {
          symbol: 'VNM',
          sector: 'Thực phẩm',
          money_tier: 'DT1',
          role_tag: 'Chạm 2 Flip-Zone',
          second_touch_buy_low_vnd: 64_200,
          second_touch_buy_high_vnd: 65_000,
          stop_loss_vnd: 61_200,
          tranche_fraction_label: '1 Slot (12.5% NAV)',
          tranche_fraction: 0.125,
        },
        {
          symbol: 'FPT',
          sector: 'Công nghệ',
          money_tier: 'DT1',
          role_tag: 'Leader RS20',
          second_touch_buy_low_vnd: 131_000,
          second_touch_buy_high_vnd: 132_500,
          stop_loss_vnd: 125_000,
          tranche_fraction_label: '1 Slot (12.5% NAV)',
          tranche_fraction: 0.125,
        },
      ],
      sector_rotations: [
        {
          trim_from_sector: 'Bất động sản yếu',
          trim_from_symbol: null,
          rotate_to_sector: 'Công nghệ & Bán lẻ DT1',
          rotate_to_dt1_symbol: 'FPT',
          tranche_label: 'Dịch ngồi 1/3',
          rationale_vi: 'Ưu tiên nhóm RS20 > 0',
        },
      ],
      vn30f1m_t2_hedge: {
        locked_t2_notional_vnd: 220_000_000,
        portfolio_beta: 1.05,
        vn30f1m_ref_points: 1345,
        hedge_coverage_ratio_min: 0.3,
        hedge_coverage_ratio_max: 0.5,
        recommended_short_contracts_min: 1,
        recommended_short_contracts_max: 2,
        trigger_and_unwind_rule_vi: 'Mở Short phòng vệ nếu VNINDEX thủng 1,255 trước T+2.5',
      },
      action_playbook_vi: 'Chỉ giải ngân tại Chạm 2 tiết cung',
    },
  ],
  prior_week_adherence: null,
  source_device_id: 'macos-workstation',
  updated_at_utc: '2026-12-22T08:00:00Z',
  sealed_at_utc: '2026-12-22T08:05:00Z',
  plan_sha256: 'a'.repeat(64),
}

describe('Sumi v4.4.0 — 3-Workspace IA, Daily Planning Hub, Pure Sumi AI & Data/Backup Lifecycle', () => {
  it('exposes 3 independent workspaces (`🧭 Hôm Nay`, `📈 Phân Tích & Lọc Mã`, `🧪 Luyện Tập & Lab`) and direct `🎯 Lập Lệnh` on TopHeader', () => {
    expect(SUMI_WORKSTATION_VERSION).toBe('v4.6')

    const headerHtml = renderSsrWithStorePatch(React.createElement(TopHeader), {
      uiMode: 'companion',
    })
    expect(headerHtml).toContain('🧭 Hôm Nay')
    expect(headerHtml).toContain('📈 Phân Tích &amp; Lọc Mã')
    expect(headerHtml).toContain('🧪 Luyện Tập &amp; Lab')
    expect(headerHtml).toContain('topheader-open-trade-planner-btn')
    expect(headerHtml).toContain('open-data-backup-center-btn')

    useWorkspaceStore.getState().setUiMode('lab')
    expect(useWorkspaceStore.getState().uiMode).toBe('lab')
    useWorkspaceStore.getState().setUiMode('pro')
    expect(useWorkspaceStore.getState().uiMode).toBe('pro')
    useWorkspaceStore.getState().setUiMode('companion')
    expect(useWorkspaceStore.getState().uiMode).toBe('companion')
  })

  it('renders `📋 Kế Hoạch` with Market Gearbox, sealed `WeeklyScenarioPlanV1`, honest Fallback sheet, direct holding `[Lập lệnh]`, and Blind Dojo anti-spoiler lock', async () => {
    expect(resolveMarketGearboxSummary(null, false).shortSlot).toBe('Đang nạp...')
    expect(resolveMarketGearboxSummary('0/3', false).shortSlot).toBe('0/6 Slot')
    expect(resolveMarketGearboxSummary('1/3', false).shortSlot).toBe('2/6 Slot')
    expect(resolveMarketGearboxSummary('2/3', false).shortSlot).toBe('4/6 Slot')
    expect(resolveMarketGearboxSummary('3/3', false).shortSlot).toBe('6/6 Slot')
    expect(resolveMarketGearboxSummary('3/3', true).shortSlot).toBe('0/6 Slot')

    expect(isWeeklyPlanCurrentForReferenceDate(SAMPLE_SEALED_WEEKLY_PLAN, '2026-12-24')).toBe(true)
    expect(isWeeklyPlanCurrentForReferenceDate(SAMPLE_SEALED_WEEKLY_PLAN, '2027-01-15')).toBe(false)
    expect(isWeeklyPlanCurrentForReferenceDate(null, '2026-12-24')).toBe(false)

    await useWorkspaceStore.getState().refreshCompanionData()
    const baseOverview = useWorkspaceStore.getState().realPortfolioOverview!

    // 1. Active sealed WeeklyScenarioPlanV1 view
    const activePlanHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      companionCard: 'plan',
      companionWeeklyPlan: SAMPLE_SEALED_WEEKLY_PLAN,
      yumekoAsOf: '2026-12-24',
      realPortfolioOverview: baseOverview,
      replay: null,
    })
    expect(activePlanHtml).toContain('weekly-scenario-plan-active')
    expect(activePlanHtml).toContain('2026-W52')
    expect(activePlanHtml).toContain('Niêm phong SHA ✓')
    expect(activePlanHtml).toContain('VNM')
    expect(activePlanHtml).toContain('64,200đ')
    expect(activePlanHtml).toContain('Hedge VN30F1M T+2')
    expect(activePlanHtml).toContain('planning-card-open-trade-planner-btn')

    // 2. Honest Fallback "Tờ Việc Cần Làm Hôm Nay" when current week has no sealed plan
    const fallbackHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      companionCard: 'plan',
      companionWeeklyPlan: null,
      yumekoAsOf: '2026-12-24',
      realPortfolioOverview: baseOverview,
      replay: null,
    })
    expect(fallbackHtml).toContain('daily-action-sheet-fallback')
    expect(fallbackHtml).toContain('Tờ Việc Cần Làm Hôm Nay')
    expect(fallbackHtml).toContain('Tuần này chưa có Kịch bản Tuần niêm phong từ Yumeko')

    // 3. Blind Dojo lock on `📋 Kế Hoạch` -> MUST mask focus symbols & week_id
    const blindSnap = await api.replayStartRandomBlindDrill('1D')
    const blindPlanHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      companionCard: 'plan',
      companionWeeklyPlan: SAMPLE_SEALED_WEEKLY_PLAN,
      realPortfolioOverview: baseOverview,
      replay: blindSnap,
    })
    expect(blindPlanHtml).toContain('blind-plan-spoiler-guard')
    expect(blindPlanHtml).not.toContain('2026-W52')
    expect(blindPlanHtml).not.toContain('64,200đ')
    await api.replayStop()
    useWorkspaceStore.setState({ replay: null })

    // 4. Direct `[Lập lệnh]` button on every row in `🛡️ Danh Mục` (both Companion & Pro Dock) + auto-expand `<details>` on due reminders
    const portfolioCardHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      companionCard: 'portfolio',
      realPortfolioOverview: baseOverview,
      replay: null,
    })
    const firstHoldingSym = baseOverview.shield.holdings[0].symbol
    expect(portfolioCardHtml).toContain(`holding-plan-order-${firstHoldingSym}`)

    const dockHoldingsHtml = renderSsrWithStorePatch(
      React.createElement(RealPortfolioAndForensicsTab),
      {
        realPortfolioOverview: baseOverview,
        replay: null,
      },
    )
    expect(dockHoldingsHtml).toContain(`dock-holding-plan-order-${firstHoldingSym}`)

    const baseRoutine = useWorkspaceStore.getState().companionRoutineStatus!
    const dueReminderHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      companionCard: 'plan',
      companionRoutineStatus: {
        ...baseRoutine,
        dueReminders: [
          {
            reminderId: 'rem_due_1',
            title: 'Kiểm tra SL Keylevel MBB',
            symbol: 'HOSE:MBB',
            triggerPriceVnd: 23_500,
            scheduledAtIct: '2026-12-24T14:30:00+07:00',
            scheduledEpochMs: 1_766_561_400_000,
            recurrence: 'once',
            channels: ['in_app'],
            status: 'due',
            sourcePrompt: '14:30 nhắc kiểm tra SL Keylevel MBB',
            createdAtMs: 1_766_561_000_000,
            firedAtMs: 1_766_561_400_000,
          },
        ],
      },
      replay: null,
    })
    expect(dueReminderHtml).toMatch(/data-testid="planning-routine-footer-details"[^>]*open=""/)
  })

  it('computes board-lot trim tickets for Tier-1 SL Breach & Tier-2 >20% Overweight holdings without crashing LONG stopLoss, and enforces immediate HARD_VETO [M03] on averaging down losers', () => {
    // 1. Tier-1 SL-breached holding (`marketPrice 22,000 < stopLossKeylevel 23,500`) must NEVER hydrate an invalid LONG stopLoss >= entryPrice
    const hydratedBreach = resolveTradePlannerHydrationDefaults({
      ticker: 'HOSE:MBB',
      draft: { ticker: 'HOSE:MBB', stopLoss: 23_500 },
      realShield: { navVnd: 800_000_000, cashVnd: 120_000_000, maxSymbolAllocationPct: 20 },
      userActualCapitalVnd: null,
      brokerEquity: 500_000_000,
      brokerCash: 500_000_000,
      matchedMarkPrice: 22_000,
      quoteLastPrice: 22_000,
      isBlindUnrevealed: false,
    })
    expect(Number(hydratedBreach.entryPrice)).toBe(22_000)
    expect(Number(hydratedBreach.stopLoss)).toBeLessThan(22_000)

    const breachHolding = {
      symbol: 'MBB',
      canonicalTicker: 'HOSE:MBB',
      instrumentKind: 'equity',
      quantity: 3_000,
      sellableQty: 2_400,
      lockedT2Qty: 600,
      avgCostVnd: 24_200,
      marketPriceVnd: 22_000,
      marketValueVnd: 66_000_000,
      navWeightPct: 8.25,
      exceedsMaxWeightCap: false,
      unrealizedPnlVnd: -6_600_000,
      unrealizedPnlPct: -9.09,
      currentCloseSplits: 22_000,
      stopLossKeylevelVnd: 23_500,
      sma20Vnd: 23_800,
      sma50Vnd: 24_000,
      distToStopLossPct: -6.38,
      shieldStance: 'VI_PHAM_CHAN_LAI',
      shieldNoteVi: 'Gãy SL Keylevel',
      actionTier: 'ACTION_BREACH_SL',
    }
    const breachTrim = computeRealHoldingTrimPlanVi(breachHolding, 800_000_000, 20)
    expect(breachTrim.tierKind).toBe('BREACH_SL')
    expect(breachTrim.recommendedSellShares).toBe(2_400)
    expect(breachTrim.lockedT2Qty).toBe(600)

    // 2. Tier-2 Overweight holding (`26.25% NAV > 20% cap` -> trims exact 1,000 CP board lot back to 20.0% NAV)
    const overweightTrim = computeRealHoldingTrimPlanVi(
      {
        ...breachHolding,
        symbol: 'FPT',
        canonicalTicker: 'HOSE:FPT',
        quantity: 4_200,
        sellableQty: 4_200,
        lockedT2Qty: 0,
        avgCostVnd: 46_000,
        marketPriceVnd: 50_000,
        marketValueVnd: 210_000_000,
        navWeightPct: 26.25,
        exceedsMaxWeightCap: true,
        unrealizedPnlVnd: 16_800_000,
        unrealizedPnlPct: 8.7,
        stopLossKeylevelVnd: 47_000,
        shieldStance: 'GIU_THEO_SONG',
        actionTier: 'ACTION_OVERWEIGHT_TRIM',
      },
      800_000_000,
      20,
    )
    expect(overweightTrim.tierKind).toBe('OVERWEIGHT_TRIM')
    expect(overweightTrim.recommendedSellShares).toBe(1_000)
    expect(overweightTrim.targetWeightPctAfterTrim).toBeCloseTo(20.0, 2)

    // 3. SSR TradePlannerModal on a -2.4% losing real holding immediately enforces HARD_VETO [M03] & renders trim/position box
    const losingModalHtml = renderSsrWithStorePatch(React.createElement(TradePlannerModal), {
      tradePlannerOpen: true,
      tradePlannerDraft: { ticker: 'HOSE:MBB' },
      realPortfolioOverview: {
        doraemiConnected: true,
        hasPersonalReadScope: true,
        personalScopeUpgradeRequired: false,
        borrowedFromYumekoVault: false,
        workspace: null,
        shield: {
          synced: true,
          workspaceRevision: 'rev_test',
          asOf: '2026-12-24',
          navVnd: 800_000_000,
          cashVnd: 150_000_000,
          cashRatioPct: 18.75,
          minCashBufferPct: 10,
          maxSymbolAllocationPct: 20,
          cashBufferOk: true,
          borrowedFromYumekoVault: false,
          syncedAtMs: 1_766_561_400_000,
          totalTransactions20212026: 120,
          urgentAlertCount: 1,
          summaryVi: 'Test shield',
          holdings: [
            {
              ...breachHolding,
              unrealizedPnlPct: -2.4,
              unrealizedPnlVnd: -1_800_000,
            },
          ],
        },
      },
      replay: null,
    })
    expect(losingModalHtml).toContain('real-holding-trim-ticket')
    expect(losingModalHtml).toContain('real-holding-recommended-sell-shares')
    expect(losingModalHtml).toContain('HARD_VETO')
  })

  it('removes 4-tab R&D clutter from Sumi AI on `🧭 Hôm Nay` & `⌘J`, and restricts `BottomTradingDock` to 3 live tabs (+ Replay-only 4th tab)', async () => {
    // 1. Pure Conversational Sumi AI in `🧭 Hôm Nay` & `📈 Phân Tích (⌘J)`
    const companionChatHtml = renderSsrWithStorePatch(
      React.createElement(SumiAgentDrawer, { embeddedInCompanion: true }),
      { uiMode: 'companion', sumiAgentOpen: false },
    )
    const proDrawerHtml = renderSsrWithStorePatch(React.createElement(SumiAgentDrawer), {
      uiMode: 'pro',
      sumiAgentOpen: true,
    })
    for (const html of [companionChatHtml, proDrawerHtml]) {
      expect(html).not.toContain('sumi-agent-modetabs')
      expect(html).not.toContain('>Tự Dojo<')
      expect(html).not.toContain('>So Găng<')
      expect(html).not.toContain('>Skills WFO<')
      expect(html).toContain('Kế hoạch hành động hôm nay của tôi là gì?')
      expect(html).not.toMatch(/text-\[(?:8|8\.5|9|9\.5|10|10\.5)px\]/)
    }

    // 2. Live `BottomTradingDock` has strictly 3 tabs when Replay is inactive
    const liveDockHtml = renderSsrWithStorePatch(React.createElement(BottomTradingDock), {
      replay: null,
      bottomDockOpen: false,
    })
    expect(liveDockHtml).toContain('Danh Mục &amp; 141 Chiến Dịch')
    expect(liveDockHtml).toContain('Bộ Lọc QMV')
    expect(liveDockHtml).toContain('Bản Đồ Ngành RRG')
    expect(liveDockHtml).not.toContain('Kiểm Định WFO')
    expect(liveDockHtml).not.toContain('Sổ Tiền Kiểm')
    expect(liveDockHtml).not.toContain('Khảo Nghiệm 16N')
    expect(liveDockHtml).not.toContain('Sổ Lệnh Tập Replay T+2')

    // 3. When Replay is active, 4th tab `Sổ Lệnh Tập Replay T+2` appears dynamically, and auto-resets on stopReplay()
    const blindSnap = await api.replayStartRandomBlindDrill('1D')
    const replayDockHtml = renderSsrWithStorePatch(React.createElement(BottomTradingDock), {
      replay: blindSnap,
      bottomDockOpen: false,
    })
    expect(replayDockHtml).toContain('Sổ Lệnh Tập Replay T+2')

    useWorkspaceStore.setState({ replay: blindSnap, uiMode: 'pro', bottomDockTab: 'paper' })
    await useWorkspaceStore.getState().stopReplay()
    expect(useWorkspaceStore.getState().bottomDockTab).toBe('real_portfolio')
  })

  it('organizes all 6 R&D tools inside `🧪 Luyện Tập & Lab` with plain Vietnamese descriptions and auto-routes `⌘K` / deep-links', () => {
    expect(LAB_WORKSPACE_TOOLS.map((t) => t.key)).toEqual([
      'dojo_t2',
      'arena',
      'wfo',
      'autonomous_16y',
      'scorecard',
      'ai_skill_lab',
    ])
    for (const tool of LAB_WORKSPACE_TOOLS) {
      expect(tool.descriptionVi.length).toBeGreaterThan(30)
    }

    const labTools: LabToolKey[] = [
      'dojo_t2',
      'arena',
      'wfo',
      'autonomous_16y',
      'scorecard',
      'ai_skill_lab',
    ]
    for (const key of labTools) {
      const labHtml = renderSsrWithStorePatch(React.createElement(LabWorkspacePanel), {
        uiMode: 'lab',
        activeLabTool: key,
      })
      expect(labHtml).toContain('lab-workspace-panel')
      expect(labHtml).toContain('lab-tool-description-bar')
    }

    // Deep-link & legacy dock-tab routing automatically switch `uiMode` to `'lab'`
    useWorkspaceStore.getState().applyDeepLink({
      rawUrl: 'sumi://symbol?ticker=HOSE:FPT&tab=backtest',
      action: 'symbol',
      symbol: 'FPT',
      ticker: 'HOSE:FPT',
      asOf: null,
      interval: '1D',
      tab: 'backtest',
    })
    expect(useWorkspaceStore.getState().uiMode).toBe('lab')
    expect(useWorkspaceStore.getState().activeLabTool).toBe('wfo')

    useWorkspaceStore.getState().setBottomDockTab('autonomous')
    expect(useWorkspaceStore.getState().uiMode).toBe('lab')
    expect(useWorkspaceStore.getState().activeLabTool).toBe('autonomous_16y')

    useWorkspaceStore.getState().setBottomDockTab('scorecard')
    expect(useWorkspaceStore.getState().uiMode).toBe('lab')
    expect(useWorkspaceStore.getState().activeLabTool).toBe('scorecard')

    // Inbound bare `sumi://inspect?symbol=...` deep-link while in a chartless Lab tool MUST rescue to `'pro'`
    useWorkspaceStore.getState().applyDeepLink({
      rawUrl: 'sumi://inspect?symbol=MBB&as_of=2026-12-24',
      action: 'inspect',
      symbol: 'MBB',
      ticker: 'HOSE:MBB',
      asOf: '2026-12-24',
      interval: '1D',
      tab: null,
    })
    expect(useWorkspaceStore.getState().uiMode).toBe('pro')
    expect(useWorkspaceStore.getState().rightPanelOpen).toBe(true)
    expect(useWorkspaceStore.getState().rightTab).toBe('yumeko')

    useWorkspaceStore.getState().applyDeepLink({
      rawUrl: 'sumi://inspect?symbol=VNM&tab=real_portfolio',
      action: 'inspect',
      symbol: 'VNM',
      ticker: 'HOSE:VNM',
      asOf: null,
      interval: '1D',
      tab: 'real_portfolio',
    })
    expect(useWorkspaceStore.getState().uiMode).toBe('pro')
    expect(useWorkspaceStore.getState().bottomDockTab).toBe('real_portfolio')

    useWorkspaceStore.getState().applyDeepLink({
      rawUrl: 'sumi://inspect?symbol=FPT&tab=plan',
      action: 'inspect',
      symbol: 'FPT',
      ticker: 'HOSE:FPT',
      asOf: null,
      interval: '1D',
      tab: 'plan',
    })
    expect(useWorkspaceStore.getState().uiMode).toBe('companion')
    expect(useWorkspaceStore.getState().companionCard).toBe('plan')
  })

  it('eliminates Split-Brain stale candle warnings via `notifySymbolBarsRefreshed`, guards Priority Mini-Sync in Blind Dojo, and manages Dual-DB backup snapshots', async () => {
    await useWorkspaceStore.getState().refreshCompanionData()
    const baseOverview = useWorkspaceStore.getState().realPortfolioOverview!
    const targetHolding = baseOverview.shield.holdings[0]
    const targetTicker = targetHolding.canonicalTicker

    // Seed stale Split-Brain state (`candleLagsVnindex = true` on 2026-12-23 while chart has 2026-12-24)
    const staleOverview = {
      ...baseOverview,
      shield: {
        ...baseOverview.shield,
        holdings: baseOverview.shield.holdings.map((h, idx) =>
          idx === 0
            ? { ...h, latestCandleDate: '2026-12-23', candleLagsVnindex: true }
            : h,
        ),
      },
    }
    useWorkspaceStore.setState({
      replay: null,
      realPortfolioOverview: staleOverview,
    })

    const freshTsMs = Date.UTC(2026, 11, 24, 0, 0, 0)
    const spySnaps = vi.spyOn(api, 'getWatchlistSnapshots').mockResolvedValueOnce([
      {
        ticker: targetTicker,
        exchange: 'HOSE',
        symbol: targetHolding.symbol,
        description: targetHolding.symbol,
        lastPrice: 134_500,
        prevClose: 132_000,
        open: 132_500,
        high: 135_000,
        low: 132_200,
        bid: null,
        ask: null,
        change: 2_500,
        changePercent: 1.89,
        volume: 2_400_000,
        pricePrecision: 0,
        vnBand: null,
        timestampMs: freshTsMs,
      },
    ])
    const spyShield = vi.spyOn(api, 'companionGetRealPortfolioShield').mockResolvedValueOnce({
      ...baseOverview,
      shield: {
        ...baseOverview.shield,
        holdings: baseOverview.shield.holdings.map((h, idx) =>
          idx === 0
            ? { ...h, latestCandleDate: '2026-12-24', candleLagsVnindex: false }
            : h,
        ),
      },
    })
    const spyStatus = vi.spyOn(api, 'getDataStatus')

    // Concurrent calls within 220ms MUST coalesce into a single `getWatchlistSnapshots` batch and refresh `dataStatus`
    await Promise.all([
      useWorkspaceStore.getState().notifySymbolBarsRefreshed([targetTicker]),
      useWorkspaceStore.getState().notifySymbolBarsRefreshed(['HOSE:SSI']),
    ])
    expect(spySnaps).toHaveBeenCalledTimes(1)
    expect(spySnaps).toHaveBeenCalledWith([targetTicker.toUpperCase(), 'HOSE:SSI'])
    expect(spyShield).toHaveBeenCalledTimes(1)
    expect(spyStatus).toHaveBeenCalledTimes(1)
    expect(useWorkspaceStore.getState().quotesMap[targetTicker]?.timestampMs).toBe(freshTsMs)
    expect(
      useWorkspaceStore.getState().realPortfolioOverview?.shield.holdings[0]?.candleLagsVnindex,
    ).toBe(false)

    // Priority Mini-Sync bumps eodSyncCompletedNonce when bars update, and never runs during Blind Dojo
    const spyMiniSync = vi.spyOn(api, 'refreshPrioritySymbolsEod').mockResolvedValueOnce({
      checkedSymbols: 12,
      updatedSplitsSymbols: 2,
      updatedUnadjustedSymbols: 3,
      updatedBars: 5,
      vnindexLatestDate: '2026-12-24',
      healedPostDividendBars: 0,
      elapsedMs: 420,
      skippedFresh: false,
      updatedTickers: ['HOSE:MBB', 'HOSE:VNM'],
    })
    const nonceBefore = useWorkspaceStore.getState().eodSyncCompletedNonce
    const miniRep = await useWorkspaceStore.getState().runPriorityMiniSync(true, true)
    expect(miniRep?.updatedUnadjustedSymbols).toBe(3)
    expect(useWorkspaceStore.getState().eodSyncCompletedNonce).toBe(nonceBefore + 1)

    const blindSnap = await api.replayStartRandomBlindDrill('1D')
    useWorkspaceStore.setState({ replay: blindSnap })
    const blindSkipped = await useWorkspaceStore.getState().runPriorityMiniSync(false, true)
    expect(blindSkipped).toBeNull()

    // Stopping Blind Dojo Replay must immediately re-hydrate companion portfolio shield & dataStatus
    const shieldCallsBeforeStop = spyShield.mock.calls.length
    const statusCallsBeforeStop = spyStatus.mock.calls.length
    await useWorkspaceStore.getState().stopReplay()
    expect(useWorkspaceStore.getState().replay).toBeNull()
    expect(spyShield.mock.calls.length).toBeGreaterThan(shieldCallsBeforeStop)
    expect(spyStatus.mock.calls.length).toBeGreaterThan(statusCallsBeforeStop)

    // Re-arm blindSnap to verify 1-click restore also stops active replay cleanly
    useWorkspaceStore.setState({ replay: blindSnap })

    // Dual-DB local backup snapshot creation, active replay stop & chatHydrationNonce + drawingsVersion bump on 1-click restore
    const createdSnap = await useWorkspaceStore.getState().createFullLocalBackupNow()
    expect(createdSnap).not.toBeNull()
    expect(createdSnap?.hasWorkspaceDb).toBe(true)
    expect(createdSnap?.hasAgentMemoryDb).toBe(true)
    expect(createdSnap?.osFamily).toBeTruthy()

    // Simulate unsaved debounced 4-pane layout change right before 1-click restore:
    // `cancelPendingPersistSettings()` MUST prevent post-restore `saveWorkspaceSettings` overwrite!
    const spySaveSettings = vi.spyOn(api, 'saveWorkspaceSettings')
    useWorkspaceStore.getState().setGridLayout('4')
    const chatNonceBefore = useWorkspaceStore.getState().chatHydrationNonce
    const drawingsVersionBefore = useWorkspaceStore.getState().drawingsVersion
    const restoredOk = await useWorkspaceStore
      .getState()
      .restoreLocalBackupNow(createdSnap!.snapshotId)
    expect(restoredOk).toBe(true)
    expect(useWorkspaceStore.getState().replay).toBeNull()
    expect(useWorkspaceStore.getState().chatHydrationNonce).toBeGreaterThan(chatNonceBefore)
    expect(useWorkspaceStore.getState().drawingsVersion).toBeGreaterThan(drawingsVersionBefore)
    await new Promise((r) => setTimeout(r, 400))
    expect(spySaveSettings).not.toHaveBeenCalled()

    // `syncAllDataOneClick` MUST re-hydrate workspace state & bump drawing/chat nonces when Doraemi merges remote edits
    const spySyncGetStatus = vi.spyOn(api, 'syncGetStatus').mockResolvedValueOnce({
      deviceId: 'mac-pro',
      syncFolder: null,
      syncBundleExists: false,
      autoSyncOnLaunch: false,
      lastSyncedAtMs: null,
      lastSyncedSha256: null,
      dataDir: '~/.local/share/sumi',
      configDir: '~/.config/sumi',
      preSyncBackupCount: 1,
      manualBackupCount: 1,
      doraemiTransport: {
        configured: true,
        sourceFile: null,
        baseUrl: 'https://ai.hieupb.io.vn',
        migration0006RequiredNote: 'ok',
        readyForCloudPush: true,
        borrowedFromYumeko: true,
        vaultEncrypted: true,
        hasRefreshToken: true,
        authMode: 'oauth',
        expiresAt: null,
        hasPersonalRead: false,
      },
    })
    const spyDoraemiPush = vi.spyOn(api, 'syncDoraemiPushNow').mockResolvedValueOnce({
      ok: true,
      baseUrl: 'https://ai.hieupb.io.vn',
      borrowedFromYumeko: true,
      headRevisionSeq: 9,
      inserted: 0,
      updated: 1,
      skippedIdentical: 0,
      verdictsPushed: 0,
      pushedSha256: 'a'.repeat(64),
      syncedAtMs: 1_766_561_400_000,
      pulledAndMergedBeforePush: true,
      mergeReport: null,
    })
    const spyLoadBoot = vi.spyOn(api, 'loadWorkspaceBootstrap')
    const spyEod = vi.spyOn(api, 'syncUniverseEod').mockResolvedValueOnce({
      scope: 'ALL_VN',
      completed: 10,
      total: 10,
      currentTicker: '',
      updatedSymbols: 0,
      updatedBars: 0,
      failedSymbols: 0,
      done: true,
    })
    const drawVerBeforeSyncAll = useWorkspaceStore.getState().drawingsVersion
    await useWorkspaceStore.getState().syncAllDataOneClick()
    expect(spyDoraemiPush).toHaveBeenCalledTimes(1)
    expect(spyLoadBoot).toHaveBeenCalled()
    expect(useWorkspaceStore.getState().drawingsVersion).toBeGreaterThan(drawVerBeforeSyncAll)

    spySaveSettings.mockRestore()
    spySyncGetStatus.mockRestore()
    spyDoraemiPush.mockRestore()
    spyLoadBoot.mockRestore()
    spyEod.mockRestore()
    spySnaps.mockRestore()
    spyShield.mockRestore()
    spyStatus.mockRestore()
    spyMiniSync.mockRestore()
  })
})
