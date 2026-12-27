import React, { useState } from 'react'
import {
  Brain,
  Dice5,
  FlaskConical,
  History,
  Maximize2,
  Minimize2,
  Scissors,
  ShieldCheck,
  Swords,
} from 'lucide-react'
import { KLineViewport } from '../chart/KLineViewport'
import { useWorkspaceStore } from '../store/workspaceStore'
import type { LabToolKey } from '../types/market'
import { ReplayControlBar } from './ReplayControlBar'
import { SumiAgentDrawer } from './SumiAgentDrawer'
import { AutonomousInspectorTab } from './dock/AutonomousInspectorTab'
import { ForwardScorecardTab } from './dock/ForwardScorecardTab'
import { PaperBrokerTab } from './dock/PaperBrokerTab'
import { StrategyTesterTab } from './dock/StrategyTesterTab'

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
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const startRandomBlindDrill = useWorkspaceStore((s) => s.startRandomBlindDrill)
  const setReplaySelectingCut = useWorkspaceStore((s) => s.setReplaySelectingCut)
  const stopReplay = useWorkspaceStore((s) => s.stopReplay)

  const [blindTheme, setBlindTheme] = useState<string>('unified_tam_hop_123bo')
  const [chartCollapsedInLab, setChartCollapsedInLab] = useState<boolean>(false)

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
                className="px-2.5 py-1 rounded text-[11px] font-bold border cursor-pointer whitespace-nowrap transition-colors"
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
                className="px-2.5 py-1 rounded text-[11px] font-bold border cursor-pointer whitespace-nowrap transition-colors"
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

      {/* 1-Line Plain Vietnamese Explanation Banner + Contextual Quick Controls */}
      <div
        data-testid="lab-tool-description-bar"
        className="flex items-center justify-between gap-2 px-3 py-1.5 shrink-0 text-[11px] flex-wrap"
        style={{
          backgroundColor: 'var(--tv-bg-elevated)',
          borderBottom: '1px solid var(--tv-border)',
        }}
      >
        <div className="min-w-0 flex items-center gap-2">
          <strong className="shrink-0">{activeDescriptor.fullTitleVi}:</strong>
          <span style={{ color: 'var(--tv-text-secondary)' }}>
            {activeDescriptor.descriptionVi}
          </span>
        </div>

        {activeDescriptor.key === 'dojo_t2' && (
          <div className="flex items-center gap-1.5 shrink-0">
            <select
              aria-label="Chuyên đề bài tập mù Dojo"
              value={blindTheme}
              onChange={(e) => setBlindTheme(e.target.value)}
              className="px-2 py-0.5 rounded text-[11px]"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            >
              <option value="unified_tam_hop_123bo">Chuyên đề: Tam Hợp S10 (Chạm 2)</option>
              <option value="pa_medio_pullback_choch">Chuyên đề: Medio S9 (CHoCH)</option>
              <option value="qmv_vpa_spring_accumulation">Chuyên đề: QMV Spring &amp; Tiết Cung</option>
              <option value="distribution_trap_defense">Chuyên đề: Phòng Thủ Đỉnh Phân Phối</option>
            </select>
            <button
              type="button"
              data-testid="lab-start-blind-drill-btn"
              onClick={() => void startRandomBlindDrill(blindTheme)}
              className="px-2.5 py-1 rounded text-[11px] font-bold bg-[#089981] hover:bg-[#067f6b] text-white border-0 cursor-pointer inline-flex items-center gap-1"
            >
              <Dice5 className="w-3.5 h-3.5" />
              <span>Bốc Đề Thi Mù Mới</span>
            </button>
            {!isBlindMasked && (
              <button
                type="button"
                onClick={() => setReplaySelectingCut(!replaySelectingCut)}
                className="px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1"
                style={{
                  backgroundColor: replaySelectingCut ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                  borderColor: replaySelectingCut ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <Scissors className="w-3 h-3" />
                <span>{replaySelectingCut ? 'Chọn nến cắt...' : 'Tua mã hiện tại'}</span>
              </button>
            )}
            {replay?.active && (
              <button
                type="button"
                onClick={() => void stopReplay()}
                className="px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer bg-transparent"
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
            className="px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 shrink-0"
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

      {/* Active Lab Tool Workspace Body */}
      <div
        role="tabpanel"
        aria-labelledby={`lab-tab-${activeDescriptor.key}`}
        className="flex-1 min-h-0 overflow-hidden flex flex-col"
      >
        {/* TOOL A1: Blind Dojo & Paper Broker T+2 */}
        {activeDescriptor.key === 'dojo_t2' && (
          <div className="flex flex-col flex-1 min-h-0 overflow-hidden">
            {(replay?.active || replaySelectingCut) && <ReplayControlBar />}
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
