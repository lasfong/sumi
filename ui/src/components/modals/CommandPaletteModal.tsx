import React, { useEffect, useMemo, useRef, useState } from 'react'
import {
  Activity,
  Bot,
  Calculator,
  Command,
  Dice5,
  FileCheck2,
  Filter,
  Grid2x2,
  Maximize2,
  Moon,
  RefreshCw,
  Search,
  Sun,
  TrendingUp,
} from 'lucide-react'
import * as api from '../../api/tauri'
import {
  SUMI_DRAWING_REDO_EVENT,
  SUMI_DRAWING_UNDO_EVENT,
} from '../../chart/klineDrawingPersistence'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type { GridLayoutKind, IntervalKey, SymbolSearchResult } from '../../types/market'
import { SUMI_WORKSTATION_VERSION } from '../../utils/platform'
import { matchesViQuery, normalizeViSearch } from '../../utils/vnMarket'

export interface PaletteCommandItem {
  id: string
  category: string
  title: string
  subtitle: string
  shortcut?: string
  keywords: string
  run: () => void
}

/**
 * Scores a matching `PaletteCommandItem` so direct `title` matches (`+100`..`+250`) always rank
 * well ahead of incidental `subtitle` mentions (`+20`), preventing `> 141 Chiến Dịch` from opening
 * `F1 Cẩm Nang` above `Mở 🛡️ Danh Mục & 141 Chiến Dịch` (`[P2-06]`).
 */
export function scorePaletteCommandMatch(item: PaletteCommandItem, rawQuery: string): number {
  const qNorm = normalizeViSearch(rawQuery.replace(/^>\s*/, '').trim())
  if (!qNorm) return 0
  const tokens = qNorm.split(/\s+/).filter(Boolean)
  if (tokens.length === 0) return 0

  const titleNorm = normalizeViSearch(item.title)
  const subtitleNorm = normalizeViSearch(item.subtitle)
  const catNorm = normalizeViSearch(item.category)
  const kwNorm = normalizeViSearch(item.keywords)

  let score = 0
  if (titleNorm.startsWith(qNorm)) {
    score += 150
  } else if (titleNorm.includes(qNorm)) {
    score += 120
  }
  if (tokens.every((t) => titleNorm.includes(t))) {
    score += 100
  } else {
    for (const t of tokens) {
      if (titleNorm.includes(t)) score += 40
    }
  }

  if (catNorm.includes(qNorm) || tokens.every((t) => catNorm.includes(t))) {
    score += 35
  }
  if (kwNorm.includes(qNorm) || tokens.every((t) => kwNorm.includes(t))) {
    score += 30
  }
  if (subtitleNorm.includes(qNorm) || tokens.every((t) => subtitleNorm.includes(t))) {
    score += 20
  } else {
    for (const t of tokens) {
      if (subtitleNorm.includes(t)) score += 6
    }
  }
  return score
}

export function filterPaletteCommands(items: PaletteCommandItem[], rawQuery: string): PaletteCommandItem[] {
  const q = rawQuery.replace(/^>\s*/, '').trim()
  if (!q) return items
  return items
    .map((item, idx) => ({ item, idx }))
    .filter(({ item }) =>
      matchesViQuery(q, item.title, item.subtitle, item.category, item.keywords),
    )
    .map(({ item, idx }) => ({
      item,
      idx,
      score: scorePaletteCommandMatch(item, q),
    }))
    .sort((a, b) => b.score - a.score || a.idx - b.idx)
    .map(({ item }) => item)
}

export const CommandPaletteModal: React.FC = () => {
  const open = useWorkspaceStore((s) => s.commandPaletteOpen)
  const theme = useWorkspaceStore((s) => s.theme)
  const setCommandPaletteOpen = useWorkspaceStore((s) => s.setCommandPaletteOpen)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setActiveInterval = useWorkspaceStore((s) => s.setActiveInterval)
  const setGridLayout = useWorkspaceStore((s) => s.setGridLayout)
  const toggleMaximizeSlot = useWorkspaceStore((s) => s.toggleMaximizeSlot)
  const toggleTheme = useWorkspaceStore((s) => s.toggleTheme)
  const setIndicatorsModalOpen = useWorkspaceStore((s) => s.setIndicatorsModalOpen)
  const applyIndicatorTemplate = useWorkspaceStore((s) => s.applyIndicatorTemplate)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const setBottomDockTab = useWorkspaceStore((s) => s.setBottomDockTab)
  const setRightTab = useWorkspaceStore((s) => s.setRightTab)
  const startRandomBlindDrill = useWorkspaceStore((s) => s.startRandomBlindDrill)
  const exportActiveKt01Verdict = useWorkspaceStore((s) => s.exportActiveKt01Verdict)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const undoIndicatorChange = useWorkspaceStore((s) => s.undoIndicatorChange)
  const setUiMode = useWorkspaceStore((s) => s.setUiMode)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const setCompanionCard = useWorkspaceStore((s) => s.setCompanionCard)
  const setHelpGuideModalOpen = useWorkspaceStore((s) => s.setHelpGuideModalOpen)
  const syncRealPortfolioNow = useWorkspaceStore((s) => s.syncRealPortfolioNow)
  const syncAllDataOneClick = useWorkspaceStore((s) => s.syncAllDataOneClick)
  const setBottomDockOpen = useWorkspaceStore((s) => s.setBottomDockOpen)
  const toggleCompanionFocusAi = useWorkspaceStore((s) => s.toggleCompanionFocusAi)
  const toggleZenChartMode = useWorkspaceStore((s) => s.toggleZenChartMode)

  const dialogRef = useRef<HTMLDialogElement | null>(null)
  const backdropPointerDownOutsideRef = useRef<boolean>(false)
  const inputRef = useRef<HTMLInputElement | null>(null)
  const [query, setQuery] = useState('')
  const [symbolHits, setSymbolHits] = useState<SymbolSearchResult[]>([])
  const [activeIdx, setActiveIdx] = useState(0)

  const commands = useMemo<PaletteCommandItem[]>(() => {
    const close = () => setCommandPaletteOpen(false)
    const intervals: IntervalKey[] = ['15m', '1h', '4h', '1D', '1W', '1M']
    const layouts: Array<{ id: GridLayoutKind; label: string }> = [
      { id: '1', label: 'Bố cục 1 Biểu đồ đơn' },
      { id: '2v', label: 'Bố cục 2 Biểu đồ dọc (Trái / Phải)' },
      { id: '2h', label: 'Bố cục 2 Biểu đồ ngang (Trên / Dưới)' },
      { id: '3', label: 'Bố cục 3 Biểu đồ (1 Chính + 2 Phụ)' },
      { id: '4', label: 'Bố cục 4 Biểu đồ đa khung giờ' },
    ]
    return [
      {
        id: 'cmd-mode-companion',
        category: 'Không Gian v4.4',
        title: 'Chuyển sang Không Gian 🧭 Hôm Nay (Bàn điều hành 15 phút/ngày)',
        subtitle: 'Kế hoạch Tuần & Hộp số Slot + Danh mục + Kỷ luật + Sumi AI + 1 Biểu đồ sạch',
        keywords: 'companion hom nay dong hanh hang ngay ke hoach che do toi gian',
        run: () => {
          close()
          setUiMode('companion')
        },
      },
      {
        id: 'cmd-mode-pro',
        category: 'Không Gian v4.4',
        title: 'Chuyển sang Không Gian 📈 Phân Tích & Lọc Mã (Supercharts)',
        subtitle: 'Đa biểu đồ, 41 chỉ báo, 43 công cụ vẽ, Bộ lọc QMV & Bản đồ ngành RRG',
        keywords: 'pro supercharts phan tich loc ma chuyen sau ky thuat',
        run: () => {
          close()
          setUiMode('pro')
        },
      },
      {
        id: 'cmd-mode-lab',
        category: 'Không Gian v4.4',
        title: 'Chuyển sang Không Gian 🧪 Luyện Tập & Lab (Dojo · WFO · 16 Năm · AI Lab)',
        subtitle: 'Khu vực riêng biệt để luyện phản xạ mù T+2, So găng, Kiểm định WFO/MC & Sổ Tiền Kiểm',
        keywords: 'lab luyen tap dojo wfo so gang 16 nam ai skill lab',
        run: () => {
          close()
          setUiMode('lab')
        },
      },
      {
        id: 'cmd-sync-all-one-click',
        category: 'Dữ Liệu v4.4',
        title: '🔄 Làm Mới Toàn Bộ Dữ Liệu (1 Chạm)',
        subtitle: 'Kéo Kế hoạch Tuần & Danh mục + Đồng bộ EOD toàn sàn (Splits + Raw) + BCTC mùa công bố',
        keywords: 'sync all lam moi toan bo du lieu eod bctc ke hoach tuan',
        run: () => {
          close()
          void syncAllDataOneClick()
        },
      },
      {
        id: 'cmd-help-guide-f1',
        category: 'Cẩm Nang',
        title: 'Mở Cẩm Nang Hướng Dẫn Sử Dụng Sumi 5 Tập (Tiếng Việt Đời Thường)',
        subtitle: 'Quy trình 15p/ngày, Bản đồ 3 Không gian, Từ điển bình dân & Giải phẫu 141 Chiến dịch',
        shortcut: 'F1',
        keywords: 'f1 help guide cam nang huong dan tu dien bat dau',
        run: () => {
          close()
          setHelpGuideModalOpen(true)
        },
      },
      {
        id: 'cmd-sync-real-portfolio',
        category: 'Danh Mục',
        title: 'Đồng Bộ Danh Mục & Lịch Sử Khớp Lệnh 2021–2026 (Chỉ đọc)',
        subtitle: 'Kéo danh mục Engine A + giao dịch 6 năm từ Doraemi/Yumeko (0 quyền ghi)',
        keywords: 'sync portfolio danh muc that danh muc doraemi yumeko 2021',
        run: () => {
          close()
          void syncRealPortfolioNow(false)
        },
      },
      {
        id: 'cmd-companion-opportunities',
        category: 'Hôm Nay',
        title: 'Mở 🔭 Theo Dõi & Cơ Hội (Cần Chú Ý · Watchlist · Cơ Hội QMV)',
        subtitle: 'Xem cảnh báo sát SL / chạm mốc kế hoạch, Watchlist và ứng viên tiền vào QMV',
        keywords: 'opportunities theo doi co hoi can chu y watchlist qmv',
        run: () => {
          close()
          setUiMode('companion')
          setCompanionCard('opportunities')
        },
      },
      {
        id: 'cmd-dock-real-portfolio',
        category: 'Danh Mục',
        title: 'Mở 🛡️ Danh Mục & 141 Chiến Dịch (Giải Phẫu 10 Bệnh M01–M10 Dual-Plane)',
        subtitle: 'Xem bảng tiến bộ từng năm 2021..2026, lọc chiến dịch lịch sử & đánh lại lệnh sai trong Dojo',
        keywords: 'real portfolio dock danh muc that giai phau bang nam 141 chien dich forensics hoc phi m01 m02 fomo bagholding',
        run: () => {
          close()
          setUiMode('pro')
          setBottomDockOpen(true)
          setBottomDockTab('real_portfolio')
        },
      },
      {
        id: 'cmd-blind-drill',
        category: 'Luyện Tập & Lab',
        title: 'Bắt đầu Luyện Mù Ngẫu Nhiên (Phòng Tập Mù Dojo & Giả Lập T+2)',
        subtitle: 'Chọn ngẫu nhiên 1 mã QMV60, chuẩn hóa giá về 100.00 và luyện đặt lệnh T+2',
        keywords: 'blind replay drill luyen mu ngau nhien dojo',
        run: () => {
          close()
          openLabTool('dojo_t2')
          void startRandomBlindDrill()
        },
      },
      {
        id: 'cmd-lab-arena',
        category: 'Luyện Tập & Lab',
        title: 'Mở ⚔️ So Găng Người vs Máy (Đối Chiếu 2021–2026)',
        subtitle: 'Đặt lệnh thực tế của bạn cạnh máy kỷ luật Sumi trên cùng biểu đồ',
        keywords: 'arena so gang nguoi vs may doi chieu lenh that vs may sumi agent',
        run: () => {
          close()
          openLabTool('arena')
        },
      },
      {
        id: 'cmd-lab-ai-skills',
        category: 'Luyện Tập & Lab',
        title: 'Mở 🧬 Phòng Lab Huấn Luyện AI (Tự Dojo & Cổng Phong Thần Skills WFO)',
        subtitle: 'Cho AI tự giải đề mù nhân quả và kiểm định kỹ năng mới qua WFO 5-Fold',
        keywords: 'ai skill lab tu dojo wfo 5 fold ky nang hoc sha256',
        run: () => {
          close()
          openLabTool('ai_skill_lab')
        },
      },
      {
        id: 'cmd-kt01-export',
        category: 'Yumeko KT01',
        title: 'Xuất gói bằng chứng kỹ thuật KT01 (SHA-256)',
        subtitle: 'Chốt TechnicalEvidenceBundleV1 + KT01 Doraemi sync (kt01_verdicts, một chiều)',
        keywords: 'yumeko kt01 verdict export sha256',
        run: () => {
          close()
          void exportActiveKt01Verdict(true)
        },
      },
      {
        id: 'cmd-template-sumi-v4-t0',
        category: 'Biểu đồ',
        title: 'Bật mẫu T0 · Chuẩn Sumi v4 (1 chạm)',
        subtitle: 'Zero-Config Signature: SUMI_V4_PA_STRUCTURE + SUMI_V4_FLOW_PULSE (M1/M2/M3, Flip-Zone, VP60)',
        keywords: 't0 sumi v4 template chuan zero config signature flip zone vp60 m1 m2 m3',
        run: () => {
          close()
          applyIndicatorTemplate({
            id: 'builtin_sumi_v4_t0',
            name: 'T0 · Chuẩn Sumi v4',
            description: 'SUMI_V4_PA_STRUCTURE + SUMI_V4_FLOW_PULSE',
            indicators: [
              { id: 't0_pa', name: 'SUMI_V4_PA_STRUCTURE', paneId: 'candle_pane', isMain: true, calcParams: [], visible: true },
              { id: 't0_fp', name: 'SUMI_V4_FLOW_PULSE', paneId: 'pane_sumi_v4_flow', isMain: false, calcParams: [], visible: true },
            ],
            updatedAtMs: Date.now(),
          })
        },
      },
      {
        id: 'cmd-indicators',
        category: 'Biểu đồ',
        title: 'Mở Thư viện Chỉ báo (QMV Real, Kỹ thuật, DN01)',
        subtitle: 'Thêm Ichimoku V7, AFC, AVWAP, QMV_STOCK_BB, FIN_PE/ROE...',
        keywords: 'indicator chi bao ichimoku rsi macd avwap qmv',
        run: () => {
          close()
          setIndicatorsModalOpen(true)
        },
      },
      {
        id: 'cmd-trade-planner',
        category: 'Thực thi',
        title: 'Mở Kế hoạch Lệnh & Đi Vốn (Trade Planner · Lô 100 / R:R)',
        subtitle: 'Tính khối lượng 1 Slot 12.5% NAV chuẩn sàn VN & gửi thẳng Paper Broker',
        keywords: 'trade planner ke hoach lenh ke hoach di von quan tri rui ro slot 12.5 risk rr lot sl tp',
        run: () => {
          close()
          openTradePlanner()
        },
      },
      {
        id: 'cmd-paper-broker',
        category: 'Luyện Tập & Lab',
        title: 'Mở Phòng Tập Mù Dojo & Sổ Giao Dịch Giả Lập (VN T+2)',
        subtitle: 'Quản lý lệnh chờ LO/STOP, vị thế T+2 FIFO & nhật ký lệnh tập',
        keywords: 'paper broker gia lap t+2 so lenh nhap khop lenh dojo',
        run: () => {
          close()
          openLabTool('dojo_t2')
        },
      },
      {
        id: 'cmd-screener',
        category: 'Bộ lọc',
        title: 'Mở Bộ lọc Cổ phiếu QMV (MTF 1W/1D/1H + DN01 + BB v4.1)',
        subtitle: 'Tầm soát toàn thị trường theo dòng tiền DT1/DT2 & Pháp y BCTC PIT',
        keywords: 'screener bo loc co phieu qmv tam soat mtf',
        run: () => {
          close()
          setUiMode('pro')
          setBottomDockOpen(true)
          setBottomDockTab('screener')
        },
      },
      {
        id: 'cmd-strategy',
        category: 'Luyện Tập & Lab',
        title: 'Mở Kiểm Định Chiến Lược QMV (Backtest / WFO / Monte Carlo)',
        subtitle: 'Pyramiding, TP1 Scale-out, Bar Magnifier 1H, Heatmap Tháng',
        keywords: 'backtest strategy wfo monte carlo kiem dinh chien luoc',
        run: () => {
          close()
          openLabTool('wfo')
        },
      },
      {
        id: 'cmd-breadth',
        category: 'Thị trường',
        title: 'Mở Độ rộng Thị trường & Bản Đồ Ngành (Breadth / RRG)',
        subtitle: 'A/D Line, McClellan, % > MA50/200 & Bản đồ 11 Ngành QMV / RRG',
        keywords: 'breadth rrg ban do 11 nganh qmv do rong thi truong heatmap',
        run: () => {
          close()
          setUiMode('pro')
          setBottomDockOpen(true)
          setBottomDockTab('breadth')
        },
      },
      {
        id: 'cmd-scorecard',
        category: 'Luyện Tập & Lab',
        title: 'Mở Sổ Tiền Kiểm Hàng Ngày (Forward Shadow Scorecard SHA-256)',
        subtitle: 'Niêm phong dự báo trước phiên & tự động chấm điểm T+3 / T+10 / T+20',
        keywords: 'scorecard so tien kiem sha256 niem phong tien kiem',
        run: () => {
          close()
          openLabTool('scorecard')
        },
      },
      {
        id: 'cmd-autonomous-16y',
        category: 'Luyện Tập & Lab',
        title: 'Mở Đài Khảo Nghiệm Tự Hành 16 Năm (2010–2026 & Tờ Lệnh Sáng T+1)',
        subtitle: 'Đường cong NAV 5 chu kỳ lịch sử VN, Bút toán giải trình & Tờ Lệnh T+1',
        keywords: 'autonomous inspector dai khao nghiem 16 nam 16n to lenh sang t+1',
        run: () => {
          close()
          openLabTool('autonomous_16y')
        },
      },
      {
        id: 'cmd-watchlist-panel',
        category: 'Biểu đồ',
        title: 'Mở Danh Sách Mã Theo Dõi (Watchlist — Tách Biệt Danh Mục)',
        subtitle: 'Xem bảng báo giá trực tiếp, cờ màu và các nhóm danh mục theo dõi QMV',
        keywords: 'watchlist theo doi danh sach ma bao gia',
        run: () => {
          close()
          setUiMode('pro')
          setRightTab('watchlist')
        },
      },
      {
        id: 'cmd-alerts-panel',
        category: 'Biểu đồ',
        title: 'Mở Bảng Cảnh Báo Giá & Tín Hiệu Kỹ Thuật',
        subtitle: 'Quản lý chuông cảnh báo mức giá, đường vẽ và nhật ký kích hoạt',
        keywords: 'alerts canh bao gia chuong tin hieu',
        run: () => {
          close()
          setUiMode('pro')
          setRightTab('alerts')
        },
      },
      {
        id: 'cmd-objects-panel',
        category: 'Biểu đồ',
        title: 'Mở Cây Nét Vẽ & Chỉ Báo Trên Biểu Đồ (Object Tree)',
        subtitle: 'Ẩn/hiện, khóa hoặc xóa từng nét vẽ và lớp chỉ báo đang mở',
        keywords: 'objects net ve cay doi tuong hinh ve object tree',
        run: () => {
          close()
          setUiMode('pro')
          setRightTab('objects')
        },
      },
      {
        id: 'cmd-copilot-panel',
        category: 'Biểu đồ',
        title: 'Mở Bảng Chẩn Đoán Nhanh Co-Pilot (Phễu 2 Bước QMV × Medio × Nukida)',
        subtitle: 'Hồ sơ Tính nết Cáo (Fox DNA), Gác cổng Deja-Vu & Phễu dòng tiền v4',
        keywords: 'copilot chan doan nhanh fox dna pheu 2 buoc medio nukida',
        run: () => {
          close()
          setUiMode('pro')
          setRightTab('copilot')
        },
      },
      {
        id: 'cmd-yumeko-panel',
        category: 'Yumeko KT01',
        title: 'Mở bảng Ngữ cảnh Top-Down Yumeko (VM01 → DM01)',
        subtitle: 'Xem Blackbox QMV gốc, BCTC 8 quý, Vị thế DM01',
        keywords: 'yumeko topdown vm01 hp01 dn01 dm01',
        run: () => {
          close()
          setUiMode('pro')
          setRightTab('yumeko')
        },
      },
      {
        id: 'cmd-focus-ai-reader',
        category: 'Bố cục',
        title: 'Bật / Tắt Không Gian 🤖 Sumi AI Toàn Màn Hình 100% (Đa Phiên)',
        subtitle: 'Mở khung trò chuyện Sumi AI phủ kín 100% màn hình kèm cột trái Lịch sử Session & Cẩm nang',
        shortcut: 'Alt+C',
        keywords: 'focus ai toan man hinh doc rong chat sumi agent lich su session alt+c cmd+shift+j',
        run: () => {
          close()
          toggleCompanionFocusAi()
        },
      },
      {
        id: 'cmd-zen-chart',
        category: 'Bố cục',
        title: 'Bật / Tắt Chế Độ 📈 Zen Chart (Tập Trung 100% Biểu Đồ Nến)',
        subtitle: 'Thu gọn tạm thời các thanh bên & bảng dưới để soi nến toàn màn hình',
        shortcut: 'Alt+Z',
        keywords: 'zen chart toan man hinh tap trung bieu do alt+z',
        run: () => {
          close()
          toggleZenChartMode()
        },
      },
      {
        id: 'cmd-maximize-pane',
        category: 'Bố cục',
        title: 'Phóng to / Khôi phục ô biểu đồ hiện tại',
        subtitle: 'Chế độ toàn khung cho 1 ô trong bố cục đa biểu đồ',
        shortcut: 'Alt+Enter',
        keywords: 'maximize zoom full pane phong to o bieu do',
        run: () => {
          close()
          setUiMode('pro')
          toggleMaximizeSlot()
        },
      },
      {
        id: 'cmd-theme',
        category: 'Giao diện',
        title: theme === 'dark' ? 'Chuyển sang Giao diện Sáng (Light Mode)' : 'Chuyển sang Giao diện Tối (Dark Mode)',
        subtitle: 'Đổi bảng màu TradingView Supercharts',
        keywords: 'theme dark light sang toi giao dien',
        run: () => {
          close()
          toggleTheme()
        },
      },
      {
        id: 'cmd-sync-eod',
        category: 'Dữ liệu',
        title: 'Đồng Bộ Chốt Phiên 15:10 (VNINDEX + Splits/Raw VND + Tờ Lệnh Sáng T+1)',
        subtitle: 'Cập nhật chốt phiên 15:10 toàn thị trường VN (cả giá chia tách & giá gốc VND) và làm mới Tờ Lệnh Sáng T+1',
        keywords: 'sync eod 1510 1505 chot phien to lenh sang t+1 cap nhat du lieu nen',
        run: () => {
          close()
          void syncUniverseEod('ALL_VN', 1500)
        },
      },
      {
        id: 'cmd-undo-drawing',
        category: 'Biểu đồ',
        title: 'Hoàn tác nét vẽ gần nhất (Undo)',
        subtitle: 'Hoàn tác thao tác thêm, xóa hoặc di chuyển nét vẽ trên ô biểu đồ đang chọn',
        shortcut: 'Ctrl/Cmd+Z',
        keywords: 'undo drawing hoan tac net ve hinh ve',
        run: () => {
          close()
          if (typeof window !== 'undefined') {
            window.dispatchEvent(new CustomEvent(SUMI_DRAWING_UNDO_EVENT))
          }
        },
      },
      {
        id: 'cmd-redo-drawing',
        category: 'Biểu đồ',
        title: 'Làm lại nét vẽ vừa hoàn tác (Redo)',
        subtitle: 'Khôi phục lại nét vẽ hoặc chỉnh sửa vừa hoàn tác trên ô biểu đồ đang chọn',
        shortcut: 'Cmd+Shift+Z',
        keywords: 'redo drawing lam lai net ve hinh ve vua hoan tac',
        run: () => {
          close()
          if (typeof window !== 'undefined') {
            window.dispatchEvent(new CustomEvent(SUMI_DRAWING_REDO_EVENT))
          }
        },
      },
      {
        id: 'cmd-undo-ind',
        category: 'Biểu đồ',
        title: 'Hoàn tác thay đổi chỉ báo gần nhất (Undo Indicator)',
        subtitle: 'Khôi phục trạng thái chỉ báo trước đó trên ô hiện tại',
        keywords: 'undo indicator hoan tac chi bao',
        run: () => {
          close()
          undoIndicatorChange()
        },
      },
      ...intervals.map((iv) => ({
        id: `cmd-iv-${iv}`,
        category: 'Khung thời gian',
        title: `Chuyển khung thời gian → ${iv.toUpperCase()}`,
        subtitle: `Áp dụng khung ${iv} cho ô biểu đồ đang chọn`,
        keywords: `timeframe interval khung ${iv}`,
        run: () => {
          close()
          setActiveInterval(iv)
        },
      })),
      ...layouts.map((ly) => ({
        id: `cmd-layout-${ly.id}`,
        category: 'Bố cục',
        title: ly.label,
        subtitle: `Chuyển lưới biểu đồ Chuyên Sâu sang chế độ ${ly.id}`,
        keywords: `layout grid bo cuc luoi bieu do ${ly.id}`,
        run: () => {
          close()
          setUiMode('pro')
          setGridLayout(ly.id)
        },
      })),
    ]
  }, [
    theme,
    setCommandPaletteOpen,
    startRandomBlindDrill,
    exportActiveKt01Verdict,
    setIndicatorsModalOpen,
    openTradePlanner,
    setBottomDockTab,
    setRightTab,
    toggleMaximizeSlot,
    toggleTheme,
    syncUniverseEod,
    undoIndicatorChange,
    setActiveInterval,
    setGridLayout,
    setUiMode,
    setCompanionCard,
    setHelpGuideModalOpen,
    syncRealPortfolioNow,
    setBottomDockOpen,
    toggleCompanionFocusAi,
    toggleZenChartMode,
  ])

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    const onClose = () => setCommandPaletteOpen(false)
    dlg.addEventListener('close', onClose)
    return () => dlg.removeEventListener('close', onClose)
  }, [setCommandPaletteOpen])

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    if (open) {
      setQuery('')
      setSymbolHits([])
      setActiveIdx(0)
      if (!dlg.open) dlg.showModal()
      window.setTimeout(() => inputRef.current?.focus(), 20)
    } else if (dlg.open) {
      dlg.close()
    }
  }, [open])

  const trimmed = query.trim()
  const isCommandOnlyMode = trimmed.startsWith('>')
  const isExpression = !isCommandOnlyMode && /[/*+\-()]/.test(trimmed) && /[A-Za-z]/.test(trimmed)

  useEffect(() => {
    if (!open || isCommandOnlyMode || !trimmed || isExpression) {
      setSymbolHits([])
      return
    }
    let cancelled = false
    const timer = window.setTimeout(() => {
      void api
        .searchSymbols(trimmed, undefined, 8)
        .then((res) => {
          if (!cancelled) setSymbolHits(res)
        })
        .catch(() => {
          if (!cancelled) setSymbolHits([])
        })
    }, 90)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [open, isCommandOnlyMode, trimmed, isExpression])

  const matchedCommands = useMemo(() => filterPaletteCommands(commands, query), [commands, query])

  type RowEntry =
    | { kind: 'expr'; key: string; expr: string }
    | { kind: 'symbol'; key: string; sym: SymbolSearchResult }
    | { kind: 'cmd'; key: string; cmd: PaletteCommandItem }

  const rows = useMemo<RowEntry[]>(() => {
    const list: RowEntry[] = []
    if (isExpression) {
      list.push({ kind: 'expr', key: `expr:${trimmed.toUpperCase()}`, expr: trimmed.toUpperCase() })
    }
    if (!isCommandOnlyMode) {
      for (const s of symbolHits) {
        list.push({ kind: 'symbol', key: `sym:${s.ticker}`, sym: s })
      }
    }
    const commandRows =
      isCommandOnlyMode || !trimmed ? matchedCommands : matchedCommands.slice(0, 20)
    for (const c of commandRows) {
      list.push({ kind: 'cmd', key: c.id, cmd: c })
    }
    return list
  }, [isExpression, trimmed, isCommandOnlyMode, symbolHits, matchedCommands])

  useEffect(() => {
    setActiveIdx(0)
  }, [query, rows.length])

  const executeRow = (row: RowEntry | undefined) => {
    if (!row) return
    if (row.kind === 'expr') {
      setActiveTicker(row.expr)
      setCommandPaletteOpen(false)
    } else if (row.kind === 'symbol') {
      setActiveTicker(row.sym.ticker)
      setCommandPaletteOpen(false)
    } else {
      row.cmd.run()
    }
  }

  const renderIcon = (cat: string) => {
    switch (cat) {
      case 'Replay':
        return <Dice5 className="w-3.5 h-3.5 text-[#FBC02D]" />
      case 'Yumeko KT01':
        return <FileCheck2 className="w-3.5 h-3.5 text-[var(--tv-up-text)]" />
      case 'Thực thi':
        return <Calculator className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
      case 'Bộ lọc':
        return <Filter className="w-3.5 h-3.5 text-[#00BCD4]" />
      case 'Kiểm định':
        return <TrendingUp className="w-3.5 h-3.5 text-[#AB47BC]" />
      case 'Bố cục':
        return <Grid2x2 className="w-3.5 h-3.5 text-[#5B8DEF]" />
      case 'Giao diện':
        return theme === 'dark' ? <Sun className="w-3.5 h-3.5 text-[#FBC02D]" /> : <Moon className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
      case 'Dữ liệu':
        return <RefreshCw className="w-3.5 h-3.5 text-[var(--tv-up-text)]" />
      case 'Thị trường':
        return <Activity className="w-3.5 h-3.5 text-[#FF9800]" />
      default:
        return <Bot className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
    }
  }

  return (
    <dialog
      ref={dialogRef}
      aria-label="Bảng lệnh nhanh Command Palette"
      onCancel={(e) => {
        e.preventDefault()
        setCommandPaletteOpen(false)
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && !e.defaultPrevented) {
          e.preventDefault()
          e.stopPropagation()
          setCommandPaletteOpen(false)
        }
      }}
      onPointerDown={(e) => {
        const dlg = dialogRef.current
        if (!dlg || e.target !== dlg || (e.clientX === 0 && e.clientY === 0)) {
          backdropPointerDownOutsideRef.current = false
          return
        }
        const rect = dlg.getBoundingClientRect()
        backdropPointerDownOutsideRef.current =
          e.clientX < rect.left ||
          e.clientX > rect.right ||
          e.clientY < rect.top ||
          e.clientY > rect.bottom
      }}
      onPointerUp={(e) => {
        const dlg = dialogRef.current
        if (
          backdropPointerDownOutsideRef.current &&
          dlg &&
          e.target === dlg &&
          !(e.clientX === 0 && e.clientY === 0)
        ) {
          const rect = dlg.getBoundingClientRect()
          if (
            e.clientX < rect.left ||
            e.clientX > rect.right ||
            e.clientY < rect.top ||
            e.clientY > rect.bottom
          ) {
            setCommandPaletteOpen(false)
          }
        }
        backdropPointerDownOutsideRef.current = false
      }}
      {...({ closedby: 'any' } as Record<string, string>)}
      className="tv-dialog p-0 rounded-lg shadow-2xl w-[620px] overflow-hidden backdrop:bg-black/60"
      style={{
        maxWidth: 'min(94vw, 620px)',
        maxHeight: '78vh',
        backgroundColor: 'var(--tv-bg-elevated)',
        color: 'var(--tv-text-primary)',
        border: '1px solid var(--tv-border)',
      }}
    >
      <div className="flex flex-col max-h-[78vh]">
        <div
          className="flex items-center gap-2 px-3 py-2.5 shrink-0"
          style={{ borderBottom: '1px solid var(--tv-border)' }}
        >
          <Command className="w-4 h-4 text-[var(--tv-accent-text)] shrink-0" />
          <input
            ref={inputRef}
            type="text"
            aria-label="Tìm lệnh nhanh hoặc mã chứng khoán"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault()
                setActiveIdx((i) => Math.min(rows.length - 1, i + 1))
              } else if (e.key === 'ArrowUp') {
                e.preventDefault()
                setActiveIdx((i) => Math.max(0, i - 1))
              } else if (e.key === 'Enter') {
                e.preventDefault()
                executeRow(rows[activeIdx])
              }
            }}
            placeholder="Gõ lệnh (VD: > blind, > kt01, > 1h), mã CK (FPT) hoặc công thức (HOSE:SSI / HOSE:VNINDEX)..."
            className="flex-1 bg-transparent border-0 focus:outline-none focus-visible:ring-1 focus-visible:ring-[#2962FF] rounded text-[13px]"
            style={{ color: 'var(--tv-text-primary)' }}
          />
          <kbd
            className="px-1.5 py-0.5 rounded text-[10px]"
            style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-secondary)', border: '1px solid var(--tv-border)' }}
          >
            Esc
          </kbd>
        </div>

        <div className="flex-1 overflow-y-auto tv-scroll p-1.5 space-y-0.5">
          {rows.length === 0 ? (
            <div className="py-10 text-center text-[12px]" style={{ color: 'var(--tv-text-secondary)' }}>
              Không tìm thấy lệnh hoặc mã chứng khoán khớp "{query}".
            </div>
          ) : (
            rows.map((row, idx) => {
              const selected = idx === activeIdx
              if (row.kind === 'expr') {
                return (
                  <button
                    key={row.key}
                    type="button"
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={() => executeRow(row)}
                    className="w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded text-left border-0 cursor-pointer"
                    style={{
                      backgroundColor: selected ? 'var(--tv-accent-soft)' : 'transparent',
                      color: 'var(--tv-text-primary)',
                    }}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <Maximize2 className="w-3.5 h-3.5 text-[#E040FB]" />
                      <div className="min-w-0">
                        <div className="text-[12px] font-semibold truncate">Mở biểu đồ công thức: {row.expr}</div>
                        <div className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                          Synthetic Spread / Ratio OHLCV
                        </div>
                      </div>
                    </div>
                    <span className="px-1.5 py-0.5 rounded text-[9.5px] font-bold bg-[#E040FB]/20 text-[#E040FB]">
                      EXPR
                    </span>
                  </button>
                )
              }
              if (row.kind === 'symbol') {
                return (
                  <button
                    key={row.key}
                    type="button"
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={() => executeRow(row)}
                    className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded text-left border-0 cursor-pointer"
                    style={{
                      backgroundColor: selected ? 'var(--tv-accent-soft)' : 'transparent',
                      color: 'var(--tv-text-primary)',
                    }}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <Search className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
                      <div className="min-w-0">
                        <div className="text-[12px] font-semibold truncate">
                          {row.sym.symbol}{' '}
                          <span className="text-[10.5px] font-normal" style={{ color: 'var(--tv-text-secondary)' }}>
                            {row.sym.description}
                          </span>
                        </div>
                      </div>
                    </div>
                    <span
                      className="px-1.5 py-0.5 rounded text-[9.5px] font-semibold shrink-0"
                      style={{ backgroundColor: 'var(--tv-hover)', color: 'var(--tv-text-secondary)' }}
                    >
                      {row.sym.exchange}
                    </span>
                  </button>
                )
              }
              return (
                <button
                  key={row.key}
                  type="button"
                  data-palette-command-id={row.cmd.id}
                  onMouseEnter={() => setActiveIdx(idx)}
                  onClick={() => executeRow(row)}
                  className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded text-left border-0 cursor-pointer"
                  style={{
                    backgroundColor: selected ? 'var(--tv-accent-soft)' : 'transparent',
                    color: 'var(--tv-text-primary)',
                  }}
                >
                  <div className="flex items-center gap-2 min-w-0">
                    {renderIcon(row.cmd.category)}
                    <div className="min-w-0">
                      <div className="text-[12px] font-medium truncate">{row.cmd.title}</div>
                      <div className="text-[10.5px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                        {row.cmd.subtitle}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <span className="text-[9.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      {row.cmd.category}
                    </span>
                    {row.cmd.shortcut && (
                      <kbd
                        className="px-1.5 py-0.5 rounded text-[9.5px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          border: '1px solid var(--tv-border)',
                          color: 'var(--tv-text-secondary)',
                        }}
                      >
                        {row.cmd.shortcut}
                      </kbd>
                    )}
                  </div>
                </button>
              )
            })
          )}
        </div>

        <div
          className="flex items-center justify-between px-3 py-1.5 text-[11px] shrink-0"
          style={{ borderTop: '1px solid var(--tv-border)', color: 'var(--tv-text-secondary)' }}
        >
          <span>Mẹo: Gõ &gt; để lọc riêng câu lệnh · ↑↓ di chuyển · Enter thực thi</span>
          <span>Sumi {SUMI_WORKSTATION_VERSION} Command Palette</span>
        </div>
      </div>
    </dialog>
  )
}
