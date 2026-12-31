import React, { useCallback, useEffect, useState } from 'react'
import {
  Bookmark,
  Brain,
  Dice5,
  FlaskConical,
  HelpCircle,
  History,
  Maximize2,
  Minimize2,
  Play,
  RefreshCw,
  Scissors,
  ShieldCheck,
  Swords,
} from 'lucide-react'
import * as api from '../api/tauri'
import { KLineViewport } from '../chart/KLineViewport'
import { useWorkspaceStore } from '../store/workspaceStore'
import type { DojoStaticSampleTagDto, LabToolKey } from '../types/market'
import { ReplayControlBar } from './ReplayControlBar'
import { SumiAgentDrawer } from './SumiAgentDrawer'
import { AutonomousInspectorTab } from './dock/AutonomousInspectorTab'
import { ForwardScorecardTab } from './dock/ForwardScorecardTab'
import { PaperBrokerTab } from './dock/PaperBrokerTab'
import { StrategyTesterTab } from './dock/StrategyTesterTab'

export const LAB_DOJO_THEME_OPTIONS = [
  { value: 'all_random', label: 'Đề ngẫu nhiên' },
  { value: 'qmv_vpa_spring_accumulation', label: 'S1/S8: Cạn cung & Spring' },
  { value: 'qmv_bb15_trend_pullback', label: 'S3/S7: BB(15,2) & Mây V7' },
  { value: 'pa_medio_pullback_choch', label: 'S9: Medio Keylevel CHoCH' },
  { value: 'unified_tam_hop_123bo', label: 'Sumi v4 · S10: Tam Hợp 123BO' },
  { value: 'distribution_trap_defense', label: 'Phòng thủ Đỉnh / Upthrust' },
] as const

export interface LabToolDescriptor {
  key: LabToolKey
  group: 'A' | 'B'
  groupTitleVi: string
  shortLabelVi: string
  fullTitleVi: string
  descriptionVi: string
  Icon: React.ComponentType<{ className?: string }>
}

export const LAB_WORKSPACE_TOOLS: readonly LabToolDescriptor[] = [
  {
    key: 'dojo_t2',
    group: 'A',
    groupTitleVi: 'Nhóm A · Rèn Phản Xạ Cá Nhân',
    shortLabelVi: '🥋 Dojo & Giả Lập T+2',
    fullTitleVi: '🥋 Phòng Tập Mù Dojo & Giả Lập T+2',
    descriptionVi:
      'Che tên mã & chuẩn hóa giá về 100.00 để luyện đặt lệnh T+2, kéo SL/TP và rèn phản xạ Price Action không thiên kiến.',
    Icon: Dice5,
  },
  {
    key: 'arena',
    group: 'A',
    groupTitleVi: 'Nhóm A · Rèn Phản Xạ Cá Nhân',
    shortLabelVi: '⚔️ So Găng Người vs Máy',
    fullTitleVi: '⚔️ Đối Chiếu Thực Chiến vs Máy (So Găng)',
    descriptionVi:
      'Đặt lệnh khớp thực tế 2021–2026 của bạn cạnh máy kỷ luật Sumi trên cùng biểu đồ để thấy rõ điểm rò rỉ hiệu suất.',
    Icon: Swords,
  },
  {
    key: 'wfo',
    group: 'B',
    groupTitleVi: 'Nhóm B · Kiểm Định & Nghiên Cứu Hệ Thống',
    shortLabelVi: '🔬 Kiểm Định WFO/MC',
    fullTitleVi: '🔬 Kiểm Định Chiến Lược (WFO/MC)',
    descriptionVi:
      'Kiểm thử chiến lược qua 5 giai đoạn trượt (Walk-Forward) và 2.000 kịch bản xáo trộn Monte Carlo chống học vẹt quá khứ.',
    Icon: FlaskConical,
  },
  {
    key: 'autonomous_16y',
    group: 'B',
    groupTitleVi: 'Nhóm B · Kiểm Định & Nghiên Cứu Hệ Thống',
    shortLabelVi: '🏛️ Khảo Nghiệm 16 Năm',
    fullTitleVi: '🏛️ Đài Khảo Nghiệm 16 Năm (2010–2026)',
    descriptionVi:
      'Mổ xẻ từng bút toán và đường cong tài sản của hệ thống Sumi v4 qua 5 chu kỳ thị trường Việt Nam (2010–2026).',
    Icon: History,
  },
  {
    key: 'scorecard',
    group: 'B',
    groupTitleVi: 'Nhóm B · Kiểm Định & Nghiên Cứu Hệ Thống',
    shortLabelVi: '📜 Sổ Tiền Kiểm SHA-256',
    fullTitleVi: '📜 Sổ Tiền Kiểm Hàng Ngày (SHA-256)',
    descriptionVi:
      'Niêm phong dự báo bằng mã băm SHA-256 trước giờ mở cửa và tự động chấm điểm khách quan sau T+3, T+10, T+20.',
    Icon: ShieldCheck,
  },
  {
    key: 'ai_skill_lab',
    group: 'B',
    groupTitleVi: 'Nhóm B · Kiểm Định & Nghiên Cứu Hệ Thống',
    shortLabelVi: '🧬 Phòng Lab AI',
    fullTitleVi: '🧬 Phòng Lab Huấn Luyện AI (Tự Dojo & Skills WFO)',
    descriptionVi:
      'Cho AI tự giải đề mù nhân quả để đúc rút bài học và kiểm định kỹ năng mới qua cổng WFO 5-Fold trước khi trình bạn duyệt.',
    Icon: Brain,
  },
] as const

export const LabWorkspacePanel: React.FC = () => {
  const activeLabTool = useWorkspaceStore((s) => s.activeLabTool)
  const setActiveLabTool = useWorkspaceStore((s) => s.setActiveLabTool)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replay = useWorkspaceStore((s) => s.replay)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const startRandomBlindDrill = useWorkspaceStore((s) => s.startRandomBlindDrill)
  const startReplay = useWorkspaceStore((s) => s.startReplay)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setReplaySelectingCut = useWorkspaceStore((s) => s.setReplaySelectingCut)
  const stopReplay = useWorkspaceStore((s) => s.stopReplay)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const [blindTheme, setBlindTheme] = useState<string>('unified_tam_hop_123bo')
  const [chartCollapsedInLab, setChartCollapsedInLab] = useState<boolean>(false)
  const [staticSamples, setStaticSamples] = useState<DojoStaticSampleTagDto[]>([])
  const [staticSamplesOpen, setStaticSamplesOpen] = useState<boolean>(false)
  const [loadingStaticSamples, setLoadingStaticSamples] = useState<boolean>(false)

  const refreshStaticSamples = useCallback(async () => {
    setLoadingStaticSamples(true)
    try {
      const list = await api.listDojoStaticSamples(100)
      setStaticSamples(Array.isArray(list) ? list : [])
    } catch {
      // ignore offline / non-desktop runtime fallback errors
    } finally {
      setLoadingStaticSamples(false)
    }
  }, [])

  useEffect(() => {
    if (replay?.active && replayPlaying) return
    if (activeLabTool === 'dojo_t2') {
      void refreshStaticSamples()
    }
  }, [activeLabTool, replay?.active, replay?.cursorIndex, replayPlaying, refreshStaticSamples])

  const handleReviewStaticSample = (sample: DojoStaticSampleTagDto) => {
    const rawAlias = sample.aliasOrTicker.trim()
    const isBlindAlias =
      rawAlias.toUpperCase().startsWith('MÃ ẨN') || rawAlias.toUpperCase().startsWith('DOJO')
    const validThemeSet = new Set<string>(LAB_DOJO_THEME_OPTIONS.map((o) => o.value))
    const matchedTheme = validThemeSet.has(sample.patternTag) ? sample.patternTag : blindTheme
    setStaticSamplesOpen(false)
    if (!isBlindAlias && rawAlias) {
      setActiveTicker(rawAlias, 'pane-0')
      void startReplay(null).then(() => {
        pushToast(
          'info',
          `Đã mở ôn tập mẫu tĩnh ${rawAlias} (${sample.patternTag} · nến #${sample.cursorBarIndex + 1})`,
        )
      })
      return
    }
    setBlindTheme(matchedTheme)
    void startRandomBlindDrill(matchedTheme).then(() => {
      pushToast(
        'info',
        `Đã bốc đề ôn tập theo mẫu tĩnh ${sample.patternTag} (R:R mục tiêu ${sample.estimatedRr.toFixed(1)})`,
      )
    })
  }

  const mainPane =
    (replay?.active
      ? panes.find((p) => p.ticker === replay.ticker)
      : null) ??
    panes.find((p) => p.slotId === activeSlotId) ??
    panes[0]
  const activeDescriptor =
    LAB_WORKSPACE_TOOLS.find((t) => t.key === activeLabTool) ?? LAB_WORKSPACE_TOOLS[0]
  const groupA = LAB_WORKSPACE_TOOLS.filter((t) => t.group === 'A')
  const groupB = LAB_WORKSPACE_TOOLS.filter((t) => t.group === 'B')
  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )

  return (
    <div
      data-testid="lab-workspace-panel"
      className="flex flex-col flex-1 min-h-0 overflow-hidden"
      style={{ backgroundColor: 'var(--tv-bg-chart)', color: 'var(--tv-text-primary)' }}
    >
      {/* Top 2-Group Lab Tool Selector Strip */}
      <div
        className="flex items-center justify-between gap-2 px-2.5 py-1.5 shrink-0 overflow-x-auto no-scrollbar"
        style={{
          backgroundColor: 'var(--tv-bg-panel)',
          borderBottom: '1px solid var(--tv-border)',
        }}
      >
        <div
          role="tablist"
          aria-label="Công cụ Luyện Tập & Lab"
          className="flex items-center gap-1.5 shrink-0"
        >
          <span
            className="text-[11px] font-bold uppercase tracking-wide px-1.5 py-0.5 rounded shrink-0"
            style={{
              backgroundColor: 'rgba(8, 153, 129, 0.14)',
              color: 'var(--tv-up-text)',
            }}
          >
            Dojo &amp; Tập Lệnh
          </span>
          {groupA.map((tool) => {
            const selected = activeDescriptor.key === tool.key
            return (
              <button
                key={tool.key}
                type="button"
                role="tab"
                id={`lab-tab-${tool.key}`}
                data-testid={`lab-tool-tab-${tool.key}`}
                aria-selected={selected}
                title={`${tool.fullTitleVi} — ${tool.descriptionVi}`}
                onClick={() => setActiveLabTool(tool.key)}
                className="min-h-[26px] min-w-[24px] inline-flex items-center px-2.5 py-1 rounded text-[11px] font-bold border cursor-pointer whitespace-nowrap transition-colors"
                style={{
                  backgroundColor: selected ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: selected ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: selected ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                {tool.shortLabelVi}
              </button>
            )
          })}

          <div className="tv-divider-v mx-1" />

          <span
            className="text-[11px] font-bold uppercase tracking-wide px-1.5 py-0.5 rounded shrink-0"
            style={{
              backgroundColor: 'rgba(126, 34, 206, 0.16)',
              color: 'var(--tv-text-primary)',
            }}
          >
            Quant &amp; AI Lab
          </span>
          {groupB.map((tool) => {
            const selected = activeDescriptor.key === tool.key
            return (
              <button
                key={tool.key}
                type="button"
                role="tab"
                id={`lab-tab-${tool.key}`}
                data-testid={`lab-tool-tab-${tool.key}`}
                aria-selected={selected}
                title={`${tool.fullTitleVi} — ${tool.descriptionVi}`}
                onClick={() => setActiveLabTool(tool.key)}
                className="min-h-[26px] min-w-[24px] inline-flex items-center px-2.5 py-1 rounded text-[11px] font-bold border cursor-pointer whitespace-nowrap transition-colors"
                style={{
                  backgroundColor: selected ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: selected ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: selected ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                {tool.shortLabelVi}
              </button>
            )
          })}
        </div>
      </div>

      {/* Compact 1-Row Plain Vietnamese Explanation Bar + Contextual Quick Controls (`[P1-03]`, `[P2-04]`, `[P2-05]`) */}
      <div
        data-testid="lab-tool-description-bar"
        className="relative h-[34px] flex items-center justify-between gap-2 px-2.5 shrink-0 text-[11px] flex-nowrap"
        style={{
          backgroundColor: 'var(--tv-bg-elevated)',
          borderBottom: '1px solid var(--tv-border)',
        }}
      >
        <div
          className="min-w-0 flex-1 flex items-center gap-1.5 overflow-hidden"
          title={activeDescriptor.descriptionVi}
        >
          <strong className="shrink-0 whitespace-nowrap">{activeDescriptor.fullTitleVi}</strong>
          <HelpCircle
            aria-hidden="true"
            className="w-3.5 h-3.5 shrink-0"
            style={{ color: 'var(--tv-text-secondary)' }}
          />
          <span className="truncate" style={{ color: 'var(--tv-text-secondary)' }}>
            {activeDescriptor.descriptionVi}
          </span>
        </div>

        {activeDescriptor.key === 'dojo_t2' && (
          <div className="flex items-center gap-1.5 shrink-0">
            <select
              aria-label="Chuyên đề bài tập mù Dojo"
              value={blindTheme}
              onChange={(e) => setBlindTheme(e.target.value)}
              className="h-[24px] px-2 rounded text-[11px] max-w-[195px]"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            >
              {LAB_DOJO_THEME_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
            <button
              type="button"
              data-testid="lab-start-blind-drill-btn"
              onClick={() => void startRandomBlindDrill(blindTheme)}
              className="h-[24px] px-2.5 rounded text-[11px] font-bold bg-[#047857] hover:bg-[#065f46] text-white border-0 cursor-pointer inline-flex items-center gap-1 whitespace-nowrap"
            >
              <Dice5 className="w-3.5 h-3.5 shrink-0" />
              <span>Bốc Đề Thi Mù Mới</span>
            </button>
            <button
              type="button"
              data-testid="lab-dojo-static-samples-btn"
              aria-expanded={staticSamplesOpen}
              onClick={() => {
                const next = !staticSamplesOpen
                setStaticSamplesOpen(next)
                if (next) void refreshStaticSamples()
              }}
              className="h-[24px] px-2 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 whitespace-nowrap"
              style={{
                backgroundColor: staticSamplesOpen ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                borderColor: staticSamplesOpen ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: staticSamplesOpen ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
              }}
              title="Xem Kho Mẫu Thống Kê Tĩnh Đã Lưu (+Mẫu tĩnh từ thanh Dojo/Replay) và chọn ôn tập lại"
            >
              <Bookmark className="w-3 h-3 shrink-0" />
              <span>Kho Mẫu Tĩnh ({staticSamples.length})</span>
            </button>
            {!isBlindMasked && (
              <button
                type="button"
                onClick={() => setReplaySelectingCut(!replaySelectingCut)}
                className="h-[24px] px-2 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 whitespace-nowrap"
                style={{
                  backgroundColor: replaySelectingCut ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                  borderColor: replaySelectingCut ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <Scissors className="w-3 h-3 shrink-0" />
                <span>{replaySelectingCut ? 'Chọn nến cắt...' : 'Tua mã hiện tại'}</span>
              </button>
            )}
            {replay?.active && (
              <button
                type="button"
                onClick={() => void stopReplay()}
                className="h-[24px] px-2 rounded text-[11px] font-semibold border cursor-pointer bg-transparent whitespace-nowrap"
                style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-down-text)' }}
              >
                Thoát Replay
              </button>
            )}
          </div>
        )}

        {(activeDescriptor.key === 'wfo' || activeDescriptor.key === 'autonomous_16y') && (
          <button
            type="button"
            onClick={() => setChartCollapsedInLab((v) => !v)}
            className="h-[24px] px-2 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 shrink-0 whitespace-nowrap"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              borderColor: 'var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            {chartCollapsedInLab ? (
              <>
                <Minimize2 className="w-3 h-3" />
                <span>Hiện biểu đồ đối chiếu</span>
              </>
            ) : (
              <>
                <Maximize2 className="w-3 h-3" />
                <span>Mở rộng bảng toàn màn hình</span>
              </>
            )}
          </button>
        )}
      </div>

      {/* Collapsible Saved Dojo Static Samples Drawer (`[P2-04]`) */}
      {activeDescriptor.key === 'dojo_t2' && staticSamplesOpen && (
        <div
          data-testid="lab-dojo-static-samples-panel"
          className="px-3 py-2 shrink-0 text-[11px] space-y-1.5 max-h-[168px] overflow-y-auto tv-scroll"
          style={{
            backgroundColor: 'var(--tv-bg-panel)',
            borderBottom: '1px solid var(--tv-border)',
          }}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="font-bold">
              📚 Kho Mẫu Tĩnh Đã Lưu ({staticSamples.length}) — Gắn nhãn từ nút &ldquo;+Mẫu tĩnh&rdquo; khi tập Dojo
            </span>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => void refreshStaticSamples()}
                className="tv-btn h-6 px-2 text-[11px]"
                title="Làm mới danh sách mẫu tĩnh Dojo"
              >
                <RefreshCw className={`w-3 h-3 ${loadingStaticSamples ? 'animate-spin' : ''}`} />
                <span>Làm mới</span>
              </button>
              <button
                type="button"
                onClick={() => setStaticSamplesOpen(false)}
                className="tv-btn h-6 px-2 text-[11px]"
              >
                Đóng
              </button>
            </div>
          </div>
          {staticSamples.length === 0 ? (
            <div className="py-2 text-center" style={{ color: 'var(--tv-text-secondary)' }}>
              Chưa có mẫu tĩnh nào. Khi đang chạy Bar Replay hoặc Thi Mù Dojo, bấm nút <strong>+Mẫu tĩnh</strong> trên thanh điều khiển để lưu mẫu hình vào kho 100 biểu đồ.
            </div>
          ) : (
            <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-1.5">
              {staticSamples.map((sample) => (
                <div
                  key={sample.id}
                  className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded border tabular-nums"
                  style={{
                    backgroundColor: 'var(--tv-bg-elevated)',
                    borderColor: 'var(--tv-border)',
                  }}
                >
                  <div className="min-w-0">
                    <div className="font-semibold truncate">
                      {sample.aliasOrTicker} · Phiên #{sample.cursorBarIndex + 1} · R:R{' '}
                      {sample.estimatedRr.toFixed(1)}
                    </div>
                    <div className="truncate text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      [{sample.patternTag}] {sample.note}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleReviewStaticSample(sample)}
                    className="h-6 px-2 rounded text-[10.5px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1 shrink-0"
                    title="Mở ôn tập lại mẫu hình này"
                  >
                    <Play className="w-3 h-3" />
                    <span>Ôn tập</span>
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Active Lab Tool Workspace Body */}
      <div
        role="tabpanel"
        aria-labelledby={`lab-tab-${activeDescriptor.key}`}
        className="flex-1 min-h-0 overflow-hidden flex flex-col"
      >
        {/* TOOL A1: Blind Dojo & Paper Broker T+2 */}
        {activeDescriptor.key === 'dojo_t2' && (
          <div className="flex flex-col flex-1 min-h-0 overflow-hidden">
            {(replay?.active || replaySelectingCut) && (
              <ReplayControlBar dockPosition="top-strip" />
            )}
            <div className="flex-1 min-h-[220px] overflow-hidden">
              <KLineViewport
                pane={mainPane}
                isActive={true}
                isMultiPane={false}
                gridLayout="1"
                onActivate={() => {}}
              />
            </div>
            <div
              className="h-[268px] shrink-0 overflow-hidden flex flex-col"
              style={{
                backgroundColor: 'var(--tv-bg-panel)',
                borderTop: '1px solid var(--tv-border)',
              }}
            >
              <PaperBrokerTab />
            </div>
          </div>
        )}

        {/* TOOL A2: Human vs. Sumi Agent Arena Duel */}
        {activeDescriptor.key === 'arena' && (
          <div className="flex flex-1 min-h-0 overflow-hidden">
            <div
              className="w-[420px] max-w-[46vw] shrink-0 h-full overflow-hidden"
              style={{ borderRight: '1px solid var(--tv-border)' }}
            >
              <SumiAgentDrawer labModeSection="arena" />
            </div>
            <div className="flex-1 min-w-0 min-h-0 overflow-hidden">
              <KLineViewport
                pane={mainPane}
                isActive={true}
                isMultiPane={false}
                gridLayout="1"
                onActivate={() => {}}
              />
            </div>
          </div>
        )}

        {/* TOOL B1: Strategy Tester (Backtest / 5-Fold WFO / Monte Carlo / Ablation) */}
        {activeDescriptor.key === 'wfo' && (
          <div className="flex flex-col flex-1 min-h-0 overflow-hidden">
            {!chartCollapsedInLab && (
              <div
                className="h-[50%] min-h-[304px] shrink-0 overflow-hidden"
                style={{ borderBottom: '1px solid var(--tv-border)' }}
              >
                <KLineViewport
                  pane={mainPane}
                  isActive={true}
                  isMultiPane={false}
                  gridLayout="1"
                  onActivate={() => {}}
                />
              </div>
            )}
            <div className="flex-1 min-h-0 overflow-hidden" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
              <StrategyTesterTab />
            </div>
          </div>
        )}

        {/* TOOL B2: 16-Year Autonomous Trade Inspector (`2010–2026`) */}
        {activeDescriptor.key === 'autonomous_16y' && (
          <div className="flex flex-col flex-1 min-h-0 overflow-hidden">
            {!chartCollapsedInLab && (
              <div
                className="h-[50%] min-h-[304px] shrink-0 overflow-hidden"
                style={{ borderBottom: '1px solid var(--tv-border)' }}
              >
                <KLineViewport
                  pane={mainPane}
                  isActive={true}
                  isMultiPane={false}
                  gridLayout="1"
                  onActivate={() => {}}
                />
              </div>
            )}
            <div className="flex-1 min-h-0 overflow-hidden" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
              <AutonomousInspectorTab />
            </div>
          </div>
        )}

        {/* TOOL B3: Forward Shadow Scorecard (`SHA-256`) */}
        {activeDescriptor.key === 'scorecard' && (
          <div className="flex-1 min-h-0 overflow-hidden" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
            <ForwardScorecardTab />
          </div>
        )}

        {/* TOOL B4: AI Training Lab (Autonomous Dojo Sparring & Dual-Gate WFO Skill Lab) */}
        {activeDescriptor.key === 'ai_skill_lab' && (
          <div className="flex-1 min-h-0 overflow-hidden flex justify-center" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
            <div className="w-full max-w-4xl h-full overflow-hidden" style={{ borderLeft: '1px solid var(--tv-border)', borderRight: '1px solid var(--tv-border)' }}>
              <SumiAgentDrawer labModeSection="ai_skill_lab" />
            </div>
          </div>
        )}
      </div>
    </div>
  )
}
