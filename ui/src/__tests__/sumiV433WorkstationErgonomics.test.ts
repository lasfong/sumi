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
import { webFallbackApi } from '../api/webFallback'
import {
  ADJ_CONTROLS_KEEP_OUT_RIGHT_PX,
  VN_BAND_SECONDARY_LANE_RIGHT_PX,
  contrastingPillTextColor,
  resolveRightOverlayPillAnchorX,
} from '../chart/overlays/tradingViewOverlays'
import { BottomTradingDock } from '../components/BottomTradingDock'
import { LabWorkspacePanel } from '../components/LabWorkspacePanel'
import { RightWidgetBar } from '../components/RightWidgetBar'
import {
  CommandPaletteModal,
  filterPaletteCommands,
  type PaletteCommandItem,
} from '../components/modals/CommandPaletteModal'
import { HelpAndGuideModal } from '../components/modals/HelpAndGuideModal'
import {
  clampCompanionLeftWidth,
  clampCompanionTopCardHeight,
  clampSumiAgentDrawerWidth,
  defaultCompanionLeftWidth,
  useWorkspaceStore,
} from '../store/workspaceStore'
import { SUMI_WORKSTATION_VERSION } from '../utils/platform'
import {
  formatMistakeChipVi,
  formatMistakeCodeShort,
  matchesViQuery,
  normalizeViSearch,
  shouldShowDailyVnPriceBands,
} from '../utils/vnMarket'

describe('Sumi v4.3.3 — Workstation Ergonomics, 2-Tier Deja-Vu, Dual-Lane Pills & Vi Search', () => {
  it('normalizes NFC/NFD Vietnamese diacritics & đ/Đ across Command Palette, Guides, and Symbol Search', () => {
    expect(SUMI_WORKSTATION_VERSION).toBe('v4.5.1')
    expect(normalizeViSearch('')).toBe('')
    expect(normalizeViSearch('   ')).toBe('')
    expect(normalizeViSearch('Ngân hàng TMCP Đầu tư & Phát triển (BIDV)')).toBe(
      'ngan hang tmcp dau tu phat trien bidv',
    )
    // NFD decomposed combining marks
    expect(normalizeViSearch('Kê\u{0301} hoa\u{0323}ch đi vô\u{0301}n 12.5%')).toBe(
      'ke hoach di von 12 5',
    )
    expect(matchesViQuery('ke hoach di von', 'Mở Kế hoạch Lệnh & Đi Vốn (Trade Planner)')).toBe(true)
    expect(matchesViQuery('ngan hang', 'HOSE:VCB', 'Ngân hàng TMCP Ngoại thương Việt Nam')).toBe(
      true,
    )
    expect(matchesViQuery('ngan hang dau khi', 'HOSE:VCB', 'Ngân hàng TMCP Ngoại thương')).toBe(
      false,
    )

    const sampleCommands: PaletteCommandItem[] = [
      {
        id: 'cmd-trade-planner',
        category: 'Thực thi',
        title: 'Mở Kế hoạch Lệnh & Đi Vốn (Trade Planner · Lô 100 / R:R)',
        subtitle: 'Tính khối lượng 1 Slot 12.5% NAV chuẩn sàn VN',
        keywords: 'trade planner ke hoach lenh ke hoach di von',
        run: () => {},
      },
      {
        id: 'cmd-scorecard',
        category: 'Kiểm định',
        title: 'Mở Sổ Tiền Kiểm Hàng Ngày (Forward Shadow Scorecard SHA-256)',
        subtitle: 'Niêm phong dự báo trước phiên',
        keywords: 'scorecard so tien kiem sha256',
        run: () => {},
      },
      {
        id: 'cmd-autonomous-16y',
        category: 'Kiểm định',
        title: 'Mở Đài Khảo Nghiệm Tự Hành 16 Năm (2010–2026 & Tờ Lệnh Sáng T+1)',
        subtitle: 'Đường cong NAV 5 chu kỳ lịch sử VN',
        keywords: 'autonomous inspector dai khao nghiem 16 nam 16n',
        run: () => {},
      },
    ]
    expect(filterPaletteCommands(sampleCommands, 'ke hoach di von').map((c) => c.id)).toEqual([
      'cmd-trade-planner',
    ])
    expect(filterPaletteCommands(sampleCommands, '> sổ tiền kiểm').map((c) => c.id)).toEqual([
      'cmd-scorecard',
    ])
    expect(filterPaletteCommands(sampleCommands, 'khao nghiem 16').map((c) => c.id)).toEqual([
      'cmd-autonomous-16y',
    ])

    const bankHits = webFallbackApi.searchSymbols('ngan hang')
    expect(bankHits.length).toBeGreaterThan(0)
    expect(bankHits.some((h) => h.symbol === 'VCB' || h.symbol === 'TCB')).toBe(true)
  })

  it('suppresses daily TRẦN/TC/SÀN bands on 1W/1M and separates right-edge overlay pill lanes', () => {
    expect(shouldShowDailyVnPriceBands('1D', true)).toBe(true)
    expect(shouldShowDailyVnPriceBands('1h', true)).toBe(true)
    expect(shouldShowDailyVnPriceBands('15m', true)).toBe(true)
    expect(shouldShowDailyVnPriceBands('1W', true)).toBe(false)
    expect(shouldShowDailyVnPriceBands('1M', true)).toBe(false)
    expect(shouldShowDailyVnPriceBands('1D', false)).toBe(false)

    // Mid-canvas (`y = 220` inside `height = 480`): primary order (`width - 14`) and secondary VN band (`width - 248`) are >= 230px apart!
    const primaryMidX = resolveRightOverlayPillAnchorX('primary_order', 800, 220, 480)
    const secondaryMidX = resolveRightOverlayPillAnchorX('secondary_band', 800, 220, 480)
    expect(primaryMidX).toBe(786)
    expect(secondaryMidX).toBe(800 - VN_BAND_SECONDARY_LANE_RIGHT_PX)
    expect(primaryMidX - secondaryMidX).toBeGreaterThanOrEqual(230)

    // Bottom-right corner (`y = 455 >= height - 40`): BOTH lanes co-shift left past `[D/S/E] [ADJ]` without colliding!
    const primaryCornerX = resolveRightOverlayPillAnchorX('primary_order', 800, 455, 480)
    const secondaryCornerX = resolveRightOverlayPillAnchorX('secondary_band', 800, 455, 480)
    expect(primaryCornerX).toBe(800 - ADJ_CONTROLS_KEEP_OUT_RIGHT_PX)
    expect(primaryCornerX).toBeLessThan(650)
    expect(primaryCornerX - secondaryCornerX).toBeGreaterThanOrEqual(230)

    // Narrow multi-pane slot (`width = 220`): right-aligned pill anchor stays >= 76px so text never clips off-canvas!
    expect(resolveRightOverlayPillAnchorX('secondary_band', 220, 455, 480)).toBeGreaterThanOrEqual(76)

    // WCAG AA pill foreground selector
    expect(contrastingPillTextColor('#FBC02D')).toBe('#131722')
    expect(contrastingPillTextColor('#047857')).toBe('#FFFFFF')
    expect(contrastingPillTextColor('#C81E1E')).toBe('#FFFFFF')
  })

  it('clamps device-local layout geometry safely across 1280×760, 1440×780, and 1920×1080 viewports', () => {
    expect(defaultCompanionLeftWidth(1280)).toBe(480)
    expect(defaultCompanionLeftWidth(1440)).toBe(520)
    expect(defaultCompanionLeftWidth(1920)).toBe(560)

    // Never crushes right KLineChart below 34% width or left column below 320px
    expect(clampCompanionLeftWidth(9999, 1280)).toBeLessThanOrEqual(Math.round(1280 * 0.66))
    expect(clampCompanionLeftWidth(120, 1280)).toBe(320)
    expect(clampCompanionTopCardHeight(20, 720)).toBe(105)
    expect(clampCompanionTopCardHeight(900, 720)).toBe(360)
    expect(clampSumiAgentDrawerWidth(950, 1280)).toBe(760)
    expect(clampSumiAgentDrawerWidth(180, 1280)).toBe(300)
  })

  it('renders crisp v4.3.3 tab labels with semantic title tooltips, compact M01..M10 codes, and F1 text input', () => {
    expect(formatMistakeCodeShort('M08_PENNY_BOCUNG_CORP_RISK')).toBe('M08')
    expect(formatMistakeChipVi('M08_PENNY_BOCUNG_CORP_RISK')).toContain('M08')

    useWorkspaceStore.setState({ bottomDockOpen: false, rightPanelOpen: true, replay: null })
    const dockHtml = renderToStaticMarkup(React.createElement(BottomTradingDock))
    for (const shortLabel of [
      'Danh Mục &amp; 141 Chiến Dịch',
      'Bộ Lọc QMV',
      'Bản Đồ Ngành RRG',
    ]) {
      expect(dockHtml).toContain(shortLabel)
    }
    expect(dockHtml).toContain('title="Danh Mục Thật &amp; Giải Phẫu 2021–2026 (141 Chiến Dịch)"')

    const labHtml = renderToStaticMarkup(React.createElement(LabWorkspacePanel))
    for (const labLabel of [
      'Dojo &amp; Giả Lập T+2',
      'So Găng Thật vs Máy',
      'Kiểm Định WFO/MC',
      'Khảo Nghiệm 16 Năm',
      'Sổ Tiền Kiểm SHA-256',
      'Phòng Lab AI',
    ]) {
      expect(labHtml).toContain(labLabel)
    }

    const rightHtml = renderToStaticMarkup(React.createElement(RightWidgetBar))
    for (const rightLabel of ['Theo dõi', 'Cảnh báo', 'Nét vẽ', 'Co-Pilot', 'Yumeko']) {
      expect(rightHtml).toContain(rightLabel)
    }
    expect(rightHtml).not.toContain('>Đối tượng<')
    expect(rightHtml).not.toContain('>Vật thể<')
    expect(rightHtml).toContain('Chẩn đoán Nhanh 6 bước QMV')

    const helpHtml = renderToStaticMarkup(React.createElement(HelpAndGuideModal))
    expect(helpHtml).toContain('Sumi v4.5.1')
    expect(helpHtml).toContain('type="text"')
    expect(helpHtml).not.toContain('type="search"')

    const paletteHtml = renderToStaticMarkup(React.createElement(CommandPaletteModal))
    expect(paletteHtml).toContain('Sumi v4.5.1 Command Palette')
  })

  it('opens unified wide Slide-Over Sumi AI on Alt+C while preserving Companion Balanced width and exits Pro Zen Mode on panel open', () => {
    useWorkspaceStore.setState({
      uiMode: 'companion',
      companionPreset: 'balanced',
      companionLeftWidth: 480,
      companionTopCardHeight: 185,
      companionCardExpanded: true,
      companionPrePresetSnapshot: null,
      sumiAgentOpen: false,
      sumiAgentWidth: 380,
      sumiAgentPreWideWidth: null,
    })

    // Alt+C (`toggleCompanionFocusAi`) opens unified Slide-Over Sumi AI in Wide Reader mode without shrinking left cockpit!
    useWorkspaceStore.getState().toggleCompanionFocusAi()
    expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
    expect(useWorkspaceStore.getState().sumiAgentWidth).toBeGreaterThan(600)
    expect(useWorkspaceStore.getState().companionLeftWidth).toBe(480)

    useWorkspaceStore.getState().toggleCompanionFocusAi()
    expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(false)
    expect(useWorkspaceStore.getState().sumiAgentWidth).toBe(380)
    expect(useWorkspaceStore.getState().companionLeftWidth).toBe(480)

    // Enter Pro Zen Mode -> opening Bottom Dock or Right Panel must exit proZenMode so panels render!
    useWorkspaceStore.setState({
      uiMode: 'pro',
      proZenMode: false,
      bottomDockOpen: true,
      rightPanelOpen: true,
    })
    useWorkspaceStore.getState().toggleZenChartMode()
    expect(useWorkspaceStore.getState().proZenMode).toBe(true)
    expect(useWorkspaceStore.getState().bottomDockOpen).toBe(false)

    useWorkspaceStore.getState().setBottomDockTab('screener')
    expect(useWorkspaceStore.getState().proZenMode).toBe(false)
    expect(useWorkspaceStore.getState().bottomDockOpen).toBe(true)
    expect(useWorkspaceStore.getState().bottomDockTab).toBe('screener')

    useWorkspaceStore.getState().toggleZenChartMode()
    expect(useWorkspaceStore.getState().proZenMode).toBe(true)
    useWorkspaceStore.getState().setRightTab('copilot')
    expect(useWorkspaceStore.getState().proZenMode).toBe(false)
    expect(useWorkspaceStore.getState().rightPanelOpen).toBe(true)
    expect(useWorkspaceStore.getState().rightTab).toBe('copilot')
  })
})
