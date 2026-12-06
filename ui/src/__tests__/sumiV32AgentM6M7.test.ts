import { describe, expect, it } from 'vitest'
import * as api from '../api/tauri'
import { useWorkspaceStore } from '../store/workspaceStore'

describe('Sumi v3.2 Milestones M6 & M7 — Sumi Agent Co-Pilot, Blind Anti-Spoiler, Dojo & Arena', () => {
  it('exposes 14 canonical QMV × Medio × Nukida + Personal Coach skills and toggles ⌘J Sumi Agent drawer state', async () => {
    const st = await api.agentGetStatus()
    expect(st.canonicalSkillCount).toBe(14)
    expect(st.catalog.models.length).toBeGreaterThanOrEqual(3)

    const lab = await api.agentListSkillsAndProposals()
    expect(lab.skills.length).toBe(14)
    expect(lab.skills.some((s) => s.name === 'pa-medio-keylevel-structure')).toBe(true)
    expect(lab.skills.some((s) => s.name === 'pa-nukida-123bo-execution')).toBe(true)
    expect(lab.skills.some((s) => s.name === 'unified-qmv-pa-synthesis')).toBe(true)
    expect(lab.skills.some((s) => s.name === 'sumi-app-onboarding-mentor')).toBe(true)
    expect(lab.skills.some((s) => s.name === 'sumi-personal-habit-and-mistake-coach')).toBe(true)

    expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(false)
    useWorkspaceStore.getState().toggleSumiAgentDrawer()
    expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
    useWorkspaceStore.getState().setSumiAgentOpen(false)
  })

  it('masks real ticker identity in Sumi Agent replies and Action Chips during unrevealed Blind Dojo', async () => {
    await api.replayStartRandomBlindDrill('1D')
    const blindReply = await api.agentChatTurn({
      prompt: 'Đánh giá cấu trúc hiện tại',
      ticker: 'HOSE:FPT',
      interval: '1D',
    })
    expect(blindReply.blindMasked).toBe(true)
    expect(blindReply.steeringFiles).toContain('mode_blind_dojo.md')
    expect(blindReply.replyMarkdown).not.toContain('HOSE:FPT')
    expect(blindReply.actionChips.length).toBeGreaterThanOrEqual(2)
    expect(blindReply.actionChips[0].kind).toBe('draw_setup_on_chart')

    await api.replayRevealBlindDrill()
    const revealedReply = await api.agentChatTurn({
      prompt: 'Đánh giá sau khi lật mở',
      ticker: 'HOSE:FPT',
      interval: '1D',
    })
    expect(revealedReply.blindMasked).toBe(false)
    expect(revealedReply.replyMarkdown).toContain('HOSE:FPT')
    await api.replayStop()
  })

  it('runs Autonomous Dojo Sparring and Human vs. Sumi Agent Arena duel cleanly', async () => {
    const dojo = await api.agentRunDojoSparring({ scenarios: 3 })
    expect(dojo.scenariosCompleted).toBe(3)
    expect(dojo.avgDisciplineScore).toBeGreaterThan(0)

    const arena = await api.agentRunArenaDuel({
      ticker: 'HOSE:FPT',
      interval: '1D',
      userPlaybook: 'S4',
      agentPlaybook: 'S10',
    })
    expect(arena.symbol).toBe('HOSE:FPT')
    expect(arena.sumiAgent.tradeCount).toBeGreaterThan(0)
  })
})
