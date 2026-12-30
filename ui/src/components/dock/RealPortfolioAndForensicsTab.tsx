import React, { useState } from 'react'
import {
  AlertTriangle,
  Briefcase,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  LogIn,
  MapPin,
  Play,
  RefreshCw,
  ShieldCheck,
  Target,
} from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import type { RealTradeCampaignDto } from '../../types/market'
import {
  formatMistakeChipVi,
  formatMistakeCodeShort,
  formatYmdShortDdMm,
  resolveEffectiveHoldingLiveMetrics,
  resolveHoldingActionTierMeta,
} from '../../utils/vnMarket'

function fmtVnd(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—'
  return `${Math.round(v).toLocaleString('en-US')} ₫`
}

function fmtMillion(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—'
  return `${(v / 1_000_000).toFixed(2)} tr`
}

export function isInteractiveRowChildTarget(
  target: EventTarget | null,
  selector = 'button, a, input, select, textarea',
): boolean {
  const raw = target as { closest?: (sel: string) => unknown; parentElement?: unknown } | null
  if (!raw) return false
  if (typeof raw.closest === 'function') {
    return Boolean(raw.closest(selector))
  }
  const parent = raw.parentElement as { closest?: (sel: string) => unknown } | null | undefined
  if (parent && typeof parent.closest === 'function') {
    return Boolean(parent.closest(selector))
  }
  return false
}

export function handleCampaignRowDoubleClick(
  target: EventTarget | null,
  campaign: RealTradeCampaignDto,
  onInspect: (campaign: RealTradeCampaignDto) => void,
): boolean {
  if (isInteractiveRowChildTarget(target)) return false
  onInspect(campaign)
  return true
}

export interface RealPortfolioAndForensicsTabProps {
  initialSubTab?: 'holdings' | 'annual' | 'campaigns'
}

export const RealPortfolioAndForensicsTab: React.FC<RealPortfolioAndForensicsTabProps> = ({
  initialSubTab = 'holdings',
}) => {
  const replay = useWorkspaceStore((s) => s.replay)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const quotesMap = useWorkspaceStore((s) => s.quotesMap)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const personalForensics = useWorkspaceStore((s) => s.personalForensics)
  const companionHydrating = useWorkspaceStore((s) => s.companionHydrating)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const syncStatus = useWorkspaceStore((s) => s.syncStatus)
  const syncingRealPortfolio = useWorkspaceStore((s) => s.syncingRealPortfolio)
  const rawSyncRealPortfolioNow = useWorkspaceStore((s) => s.syncRealPortfolioNow)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const theme = useWorkspaceStore((s) => s.theme)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setBottomDockFullTableMode = useWorkspaceStore((s) => s.setBottomDockFullTableMode)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const [subTab, setSubTab] = useState<'holdings' | 'annual' | 'campaigns'>(initialSubTab)
  const [yearFilter, setYearFilter] = useState<string>('ALL')
  const [mistakeFilter, setMistakeFilter] = useState<string>('ALL')
  const [expandedCampaignId, setExpandedCampaignId] = useState<string | null>(null)
  const [oauthBusy, setOauthBusy] = useState<boolean>(false)

  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )

  const syncRealPortfolioNow = async (force: boolean) => {
    if (dataStatus?.offlineMode) {
      pushToast(
        'warning',
        'Đang bật Chế độ Ngoại tuyến — hãy tắt Ngoại tuyến trong Trung tâm Dữ liệu trước khi đồng bộ Danh mục từ Doraemi/Yumeko.',
      )
      return
    }
    await rawSyncRealPortfolioNow(force)
  }

  const handleUpgradePersonalScopeOauth = async () => {
    if (dataStatus?.offlineMode) {
      pushToast(
        'warning',
        'Đang bật Chế độ Ngoại tuyến — hãy tắt Ngoại tuyến trước khi đăng nhập cấp quyền personal:read.',
      )
      return
    }
    setOauthBusy(true)
    try {
      const latestSync = syncStatus ?? (await api.syncGetStatus().catch(() => null))
      const preferredBaseUrl = latestSync?.doraemiTransport?.baseUrl?.trim() || null
      await api.syncDoraemiLoginOauth(preferredBaseUrl)
      await syncRealPortfolioNow(true)
    } catch (err) {
      pushToast('error', `Nâng cấp quyền personal:read lỗi: ${String(err)}`)
    } finally {
      setOauthBusy(false)
    }
  }

  const shield = realPortfolioOverview?.shield ?? null
  const fp = personalForensics?.fingerprint ?? null
  const campaigns = (personalForensics?.campaigns ?? []).filter((c) => {
    const yrOk = yearFilter === 'ALL' || c.entryDate.startsWith(yearFilter)
    const mcOk =
      mistakeFilter === 'ALL' ||
      (mistakeFilter === 'QUARANTINED' && c.isQuarantinedRuleViolation) ||
      c.mistakeCodes.some((k) => k.startsWith(mistakeFilter))
    return yrOk && mcOk
  })

  return (
    <div className="flex flex-col h-full min-h-0 overflow-hidden text-[11.5px]">
      {/* Consolidated 34px Single-Row Sub-header Bar */}
      <div
        className="min-h-[34px] flex items-center justify-between px-2.5 py-1 shrink-0 gap-2 flex-wrap"
        style={{
          backgroundColor: 'var(--tv-bg-toolbar)',
          borderBottom: '1px solid var(--tv-border)',
        }}
      >
        <div className="flex items-center gap-1.5 flex-wrap min-w-0">
          <div role="tablist" aria-label="Bảng Danh mục và Giải phẫu 2021–2026" className="flex items-center gap-1">
            {[
              {
                id: 'holdings' as const,
                label: isBlindMasked
                  ? '💼 Danh Mục (🔒 Thi mù)'
                  : `💼 Danh Mục (${shield?.holdings.length ?? 0})`,
              },
              { id: 'annual' as const, label: '📊 Bảng Năm 2021–2026 & M01–M10' },
              {
                id: 'campaigns' as const,
                label: isBlindMasked
                  ? '🪞 Lịch Sử Chiến Dịch (🔒 Thi mù)'
                  : `🪞 Lịch Sử Chiến Dịch (${campaigns.length})`,
              },
            ].map((t, idx, arr) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                id={`real-pf-tab-${t.id}`}
                tabIndex={subTab === t.id ? 0 : -1}
                aria-selected={subTab === t.id}
                aria-controls="real-pf-tabpanel"
                onClick={() => setSubTab(t.id)}
                onKeyDown={(e) => {
                  let nextIdx: number | null = null
                  if (e.key === 'ArrowRight') nextIdx = (idx + 1) % arr.length
                  else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + arr.length) % arr.length
                  if (nextIdx !== null) {
                    e.preventDefault()
                    const nextId = arr[nextIdx].id
                    setSubTab(nextId)
                    document.getElementById(`real-pf-tab-${nextId}`)?.focus()
                  }
                }}
                className="h-6 px-2 rounded text-[11px] font-semibold border-0 cursor-pointer whitespace-nowrap"
                style={{
                  backgroundColor: subTab === t.id ? '#2962FF' : 'transparent',
                  color: subTab === t.id ? '#FFFFFF' : 'var(--tv-text-secondary)',
                }}
              >
                {t.label}
              </button>
            ))}
          </div>

          {!isBlindMasked && subTab === 'campaigns' && (
            <div className="flex items-center gap-1">
              <select
                aria-label="Lọc theo năm"
                value={yearFilter}
                onChange={(e) => setYearFilter(e.target.value)}
                className="h-6 px-1.5 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <option value="ALL">Năm: 2021–2026</option>
                {['2026', '2025', '2024', '2023', '2022', '2021'].map((y) => (
                  <option key={y} value={y}>
                    Năm {y}
                  </option>
                ))}
              </select>
              <select
                aria-label="Lọc theo nhãn lỗi"
                value={mistakeFilter}
                onChange={(e) => setMistakeFilter(e.target.value)}
                className="h-6 px-1.5 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <option value="ALL">Lỗi: Tất cả</option>
                <option value="QUARANTINED">Chỉ phạm quy (Quarantine)</option>
                {['M01', 'M02', 'M03', 'M04', 'M05', 'M06', 'M07', 'M08', 'M09', 'M10'].map((m) => (
                  <option key={m} value={m}>
                    Nhãn {m}
                  </option>
                ))}
              </select>
            </div>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {!isBlindMasked && shield?.synced && (
            <span className="text-[11px] tabular-nums whitespace-nowrap">
              NAV: <strong>{fmtMillion(shield.navVnd)}</strong> · TM:{' '}
              <strong>
                {fmtMillion(shield.cashVnd)} ({shield.cashRatioPct.toFixed(1)}%)
              </strong>{' '}
              · Rò rỉ:{' '}
              <strong style={{ color: 'var(--tv-down-text)' }}>
                -{fmtMillion(fp?.totalDisciplineLeakVnd ?? 0)}
              </strong>
            </span>
          )}
          {!isBlindMasked && realPortfolioOverview?.personalScopeUpgradeRequired && (
            <button
              type="button"
              disabled={oauthBusy}
              onClick={() => void handleUpgradePersonalScopeOauth()}
              className="h-6 flex items-center gap-1 px-2 rounded text-[11px] font-semibold bg-[#FF9800] text-black border-0 cursor-pointer disabled:opacity-50 whitespace-nowrap"
            >
              <LogIn className="w-3 h-3" />
              <span>Cấp quyền personal:read</span>
            </button>
          )}
          <button
            type="button"
            disabled={syncingRealPortfolio || isBlindMasked}
            onClick={() => void syncRealPortfolioNow(false)}
            className="h-6 flex items-center gap-1 px-2 rounded text-[11px] font-semibold bg-[#047857] text-white border-0 cursor-pointer disabled:opacity-50 whitespace-nowrap"
          >
            <RefreshCw className={`w-3 h-3 ${syncingRealPortfolio ? 'animate-spin' : ''}`} />
            <span>{syncingRealPortfolio ? 'Đang đồng bộ...' : 'Đồng Bộ Read-Only'}</span>
          </button>
        </div>
      </div>

      {/* Tab Body */}
      <div
        id="real-pf-tabpanel"
        role="tabpanel"
        aria-labelledby={`real-pf-tab-${subTab}`}
        className={`flex-1 min-h-0 overflow-auto tv-scroll ${subTab === 'annual' || isBlindMasked ? 'p-3' : 'p-0'}`}
      >
        {isBlindMasked ? (
          <div
            data-testid="blind-dock-portfolio-spoiler-guard"
            className="p-4 rounded text-center leading-relaxed"
            style={{
              backgroundColor: 'rgba(251, 192, 45, 0.12)',
              border: '1px solid rgba(180, 83, 9, 0.45)',
              color: 'var(--tv-warn-text)',
            }}
          >
            🔒 <strong>Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:</strong> Danh mục &amp; Chiến dịch lịch sử 2021–2026 tạm khóa chống lộ đề cho đến khi bạn bấm <strong>Lật Mở Đề</strong>!
          </div>
        ) : (
          <>
        {subTab === 'holdings' && (
          <div>
            {!shield?.synced ? (
              <div className="m-3 p-4 rounded text-center opacity-85" style={{ backgroundColor: 'var(--tv-bg-chart)' }}>
                <Briefcase className="w-5 h-5 mx-auto mb-1" style={{ color: 'var(--tv-accent-text)' }} />
                <div>
                  {companionHydrating
                    ? 'Đang nạp Danh mục từ kho cục bộ...'
                    : (shield?.summaryVi ?? 'Chưa đồng bộ Danh mục từ Doraemi/Yumeko.')}
                </div>
              </div>
            ) : (
              <>
                {!replay?.active && shield.holdings.some((h) => Boolean(h.candleLagsVnindex)) && (
                  <div
                    className="flex items-center justify-between gap-2 px-3 py-1 text-[11px]"
                    style={{
                      backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 14%, var(--tv-bg-elevated))',
                      borderBottom: '1px solid color-mix(in srgb, var(--tv-warn-text) 45%, var(--tv-border))',
                      color: 'var(--tv-warn-text)',
                    }}
                  >
                    <span>
                      ⚠ Một số mã đang nắm giữ bị trễ nến EOD so với HOSE:VNINDEX — hãy đồng bộ để mốc SL Keylevel cập nhật phiên mới nhất.
                    </span>
                    <button
                      type="button"
                      disabled={syncingEod}
                      onClick={() => void syncUniverseEod()}
                      className="inline-flex items-center min-h-[24px] px-2 py-0.5 rounded text-[11px] font-semibold bg-[#047857] text-white border-0 cursor-pointer shrink-0 disabled:opacity-50"
                    >
                      {syncingEod ? 'Đang đồng bộ...' : 'Đồng bộ EOD ngay'}
                    </button>
                  </div>
                )}
                <table
                  data-testid="real-holdings-table"
                  className="w-full text-left tabular-nums text-[11px]"
                  style={{ borderCollapse: 'separate', borderSpacing: 0 }}
                >
                  <thead className="sticky top-0 z-20" style={{ backgroundColor: 'var(--tv-bg-toolbar)' }}>
                    <tr className="text-[10.5px] uppercase" style={{ color: 'var(--tv-text-secondary)' }}>
                      <th scope="col" className="h-[28px] px-1.5 2xl:px-2.5 whitespace-nowrap sticky left-0 z-20" style={{ backgroundColor: 'var(--tv-bg-toolbar)', borderBottom: '1px solid var(--tv-border)', borderRight: '1px solid color-mix(in srgb, var(--tv-border) 65%, transparent)' }}>Mã</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Tầng Hành Động QMV</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Khối lượng</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Giá vốn</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Thị giá</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>% NAV</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>SL Keylevel</th>
                      <th scope="col" className="h-[28px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Lãi / Lỗ</th>
                      <th scope="col" className="h-[28px] px-1 pr-1.5 2xl:px-2.5 2xl:pr-3 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }} title="Khuyến nghị Khiên Bảo Vệ">
                        <div className="max-w-[122px] 2xl:max-w-[280px] truncate">Khuyến nghị Khiên</div>
                      </th>
                      <th scope="col" className="h-[28px] px-1.5 2xl:px-2.5 text-right whitespace-nowrap sticky right-0 z-20" style={{ backgroundColor: 'var(--tv-bg-toolbar)', borderBottom: '1px solid var(--tv-border)', borderLeft: '1px solid var(--tv-border)' }}>Lệnh</th>
                    </tr>
                  </thead>
                  <tbody>
                    {shield.holdings.map((h) => {
                      const tierMeta = resolveHoldingActionTierMeta(h, theme)
                      const lockedQty = h.lockedT2Qty ?? 0
                      const eff = resolveEffectiveHoldingLiveMetrics(
                        h,
                        quotesMap[h.canonicalTicker],
                        Boolean(replay?.active),
                        yumekoAsOf,
                      )
                      return (
                        /* unslop-anything-ignore clickable-div */
                        <tr
                          key={h.symbol}
                          onClick={() => {
                            inspectRealCampaignOnChart(null)
                            setActiveTicker(h.canonicalTicker)
                          }}
                          onDoubleClick={(e) => {
                            if (
                              isInteractiveRowChildTarget(
                                e.target,
                                '[data-testid^="dock-holding-plan-order-"]',
                              )
                            ) {
                              return
                            }
                            inspectRealCampaignOnChart(null)
                            setActiveTicker(h.canonicalTicker)
                            setBottomDockFullTableMode(false)
                          }}
                          className="group h-[36px] cursor-pointer hover:bg-[var(--tv-hover)]"
                        >
                          <td
                            className="h-[36px] px-1.5 2xl:px-2.5 font-bold whitespace-nowrap sticky left-0 z-10 bg-[var(--tv-bg-panel)] group-hover:bg-[var(--tv-hover)]"
                            style={{ borderBottom: '1px solid var(--tv-border)', borderRight: '1px solid color-mix(in srgb, var(--tv-border) 65%, transparent)' }}
                          >
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation()
                                  inspectRealCampaignOnChart(null)
                                  setActiveTicker(h.canonicalTicker)
                                }}
                                className="inline-flex items-center min-w-[24px] min-h-[24px] bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                              >
                                {h.symbol}
                              </button>
                              {h.candleLagsVnindex && !replay?.active && (
                                <span
                                  className="px-1 rounded text-[10px] font-semibold"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)',
                                    color: 'var(--tv-warn-text)',
                                  }}
                                  title={`Dữ liệu nến dừng ở ${formatYmdShortDdMm(h.latestCandleDate)}, trễ so với VNINDEX`}
                                >
                                  ⚠ {formatYmdShortDdMm(h.latestCandleDate)}
                                </span>
                              )}
                            </div>
                          </td>
                          <td className="h-[36px] px-1 2xl:px-2 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                            <span
                              className="px-1.5 py-0.5 rounded text-[10.5px] font-semibold"
                              style={{
                                backgroundColor: tierMeta.badgeBg,
                                color: tierMeta.badgeFg,
                              }}
                              title={tierMeta.fullLabelVi}
                            >
                              {tierMeta.shortBadgeVi}
                            </span>
                          </td>
                          <td
                            className="h-[36px] px-1 2xl:px-2 text-right whitespace-nowrap"
                            style={{ borderBottom: '1px solid var(--tv-border)' }}
                            title={
                              lockedQty > 0
                                ? `Tổng ${h.quantity.toLocaleString('en-US')} CP · Khả dụng ${(h.sellableQty ?? 0).toLocaleString('en-US')} / Chờ T+2.5 ${lockedQty.toLocaleString('en-US')}`
                                : `${h.quantity.toLocaleString('en-US')} CP khả dụng`
                            }
                          >
                            <span>{h.quantity.toLocaleString('en-US')}</span>
                            {lockedQty > 0 && (
                              <span
                                className="ml-1 px-1 py-0.5 rounded text-[10px] font-semibold"
                                style={{
                                  backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 15%, transparent)',
                                  color: 'var(--tv-warn-text)',
                                }}
                              >
                                T+2.5: {lockedQty.toLocaleString('en-US')}
                              </span>
                            )}
                          </td>
                          <td className="h-[36px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>{fmtVnd(h.avgCostVnd)}</td>
                          <td className="h-[36px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>{fmtVnd(eff.effMarketPriceVnd)}</td>
                          <td className="h-[36px] px-1 2xl:px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                            <span
                              className={h.exceedsMaxWeightCap ? 'font-bold' : ''}
                              style={h.exceedsMaxWeightCap ? { color: 'var(--tv-warn-text)' } : undefined}
                            >
                              {h.navWeightPct.toFixed(1)}%
                            </span>
                          </td>
                          <td className="h-[36px] px-1 2xl:px-2 text-right font-semibold whitespace-nowrap" style={{ color: 'var(--tv-down-text)', borderBottom: '1px solid var(--tv-border)' }}>
                            {fmtVnd(h.stopLossKeylevelVnd)}
                          </td>
                          <td
                            className="h-[36px] px-1 2xl:px-2 text-right font-bold whitespace-nowrap"
                            style={{
                              color: eff.effUnrealizedPnlPct >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                              borderBottom: '1px solid var(--tv-border)',
                            }}
                          >
                            {eff.effUnrealizedPnlPct >= 0 ? '+' : ''}
                            {eff.effUnrealizedPnlPct.toFixed(2)}% ({fmtMillion(eff.effUnrealizedPnlVnd)})
                          </td>
                          <td
                            className="h-[36px] px-1 pr-1.5 2xl:px-2.5 2xl:pr-3 text-[11px]"
                            style={{ color: 'var(--tv-text-secondary)', borderBottom: '1px solid var(--tv-border)' }}
                            title={h.shieldNoteVi}
                          >
                            <div className="max-w-[122px] 2xl:max-w-[280px] truncate">{h.shieldNoteVi}</div>
                          </td>
                          <td
                            className="h-[36px] px-1.5 2xl:px-2 text-right whitespace-nowrap sticky right-0 z-10 bg-[var(--tv-bg-panel)] group-hover:bg-[var(--tv-hover)]"
                            style={{ borderBottom: '1px solid var(--tv-border)', borderLeft: '1px solid var(--tv-border)' }}
                          >
                            <button
                              type="button"
                              data-testid={`dock-holding-plan-order-${h.symbol}`}
                              onClick={(e) => {
                                e.stopPropagation()
                                inspectRealCampaignOnChart(null)
                                setActiveTicker(h.canonicalTicker)
                                openTradePlanner({
                                  ticker: h.canonicalTicker,
                                  stopLoss:
                                    h.stopLossKeylevelVnd &&
                                    h.stopLossKeylevelVnd > 0 &&
                                    (eff.effMarketPriceVnd <= 0 ||
                                      h.stopLossKeylevelVnd < eff.effMarketPriceVnd)
                                      ? h.stopLossKeylevelVnd
                                      : undefined,
                                })
                              }}
                              className="h-6 px-2 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1"
                              style={{
                                backgroundColor: 'rgba(41, 98, 255, 0.14)',
                                borderColor: 'rgba(41, 98, 255, 0.45)',
                                color: 'var(--tv-accent-text)',
                              }}
                              title={`Lập kế hoạch lệnh / Hạ tỷ trọng & Kiểm tra Gác cổng Deja-Vu cho ${h.symbol}`}
                            >
                              <Target className="w-3 h-3 shrink-0" />
                              <span>Lập lệnh</span>
                            </button>
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              </>
            )}
          </div>
        )}

        {subTab === 'annual' && (
          <div className="space-y-3">
            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1.5">
                <div className="font-bold text-[11.5px] flex items-center gap-1">
                  <ShieldCheck className="w-3.5 h-3.5" style={{ color: 'var(--tv-up-text)' }} />
                  <span>Tiến Bộ Kỷ Luật Theo Từng Năm (2021–2026)</span>
                </div>
                <table className="w-full border-collapse text-left tabular-nums text-[11px]">
                  <thead>
                    <tr className="opacity-75" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      <th className="py-1 px-1.5">Năm</th>
                      <th className="py-1 px-1.5 text-right">Chiến dịch</th>
                      <th className="py-1 px-1.5 text-right">Tuân thủ</th>
                      <th className="py-1 px-1.5 text-right">Lãi đúng chuẩn</th>
                      <th className="py-1 px-1.5 text-right">Rò rỉ kỷ luật</th>
                    </tr>
                  </thead>
                  <tbody>
                    {(fp?.annualBreakdown ?? []).map((row) => (
                      <tr key={row.year} style={{ borderBottom: '1px solid var(--tv-border)' }}>
                        <td className="py-1 px-1.5 font-bold">{row.year}</td>
                        <td className="py-1 px-1.5 text-right">{row.campaignCount}</td>
                        <td className="py-1 px-1.5 text-right font-semibold" style={{ color: 'var(--tv-up-text)' }}>
                          {row.complianceRatePct.toFixed(1)}%
                        </td>
                        <td className="py-1 px-1.5 text-right">{fmtMillion(row.validMethodPnlVnd)}</td>
                        <td className="py-1 px-1.5 text-right font-semibold" style={{ color: 'var(--tv-down-text)' }}>
                          -{fmtMillion(row.disciplineLeakCostVnd)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>

              <div className="space-y-1.5">
                <div className="font-bold text-[11.5px] flex items-center gap-1">
                  <AlertTriangle className="w-3.5 h-3.5" style={{ color: 'var(--tv-down-text)' }} />
                  <span>Bảng Xếp Hạng Tật Xấu Cảm Tính (M01 → M10)</span>
                </div>
                <div className="space-y-1">
                  {(fp?.topMistakes ?? []).map((b) => (
                    <div
                      key={b.shortCode}
                      className="p-2 rounded space-y-0.5"
                      style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                    >
                      <div className="flex items-center justify-between font-bold text-[11px]">
                        <span>
                          {b.shortCode} · {b.titleVi}
                        </span>
                        <span style={{ color: 'var(--tv-down-text)' }}>-{fmtMillion(b.financialDamageVnd)}</span>
                      </div>
                      <div className="text-[10px] opacity-80">
                        Vi phạm {b.campaignCount} chiến dịch (thua {b.losingCount}/{b.campaignCount}) · Thuốc trị:{' '}
                        {b.coachingRemedyVi}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            </div>

            {personalForensics?.sixGapAttribution && (
              <div
                className="p-2.5 rounded space-y-1.5"
                style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
              >
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="font-bold text-[11.5px] flex items-center gap-1">
                    <CheckCircle2 className="w-3.5 h-3.5" style={{ color: 'var(--tv-accent-text)' }} />
                    <span>
                      Đối Soát 6-Gap Replay ({personalForensics.sixGapAttribution.periodLabel}): Danh Mục Thực Tế vs. Chuẩn Kỷ Luật Hệ Thống
                    </span>
                  </div>
                  <div className="flex items-center gap-3 text-[10.5px] tabular-nums">
                    <span>
                      Vốn gốc tham chiếu:{' '}
                      <strong>{fmtMillion(personalForensics.sixGapAttribution.referenceInitialCapitalVnd)}</strong>
                    </span>
                    <span>
                      Lãi thực tế:{' '}
                      <strong
                        style={{
                          color:
                            personalForensics.sixGapAttribution.realRealizedNetPnlVnd >= 0
                              ? 'var(--tv-up-text)'
                              : 'var(--tv-down-text)',
                        }}
                      >
                        {fmtMillion(personalForensics.sixGapAttribution.realRealizedNetPnlVnd)}
                      </strong>
                    </span>
                    <span>
                      Chuẩn kỷ luật 1/3–1/3–1/3:{' '}
                      <strong style={{ color: 'var(--tv-up-text)' }}>
                        {fmtMillion(personalForensics.sixGapAttribution.systemDisciplinedBenchmarkPnlVnd)}
                      </strong>
                    </span>
                    <span>
                      Chênh lệch (Real − System):{' '}
                      <strong
                        style={{
                          color:
                            personalForensics.sixGapAttribution.totalGapRealMinusSystemVnd >= 0
                              ? 'var(--tv-up-text)'
                              : 'var(--tv-down-text)',
                        }}
                      >
                        {personalForensics.sixGapAttribution.totalGapRealMinusSystemVnd >= 0 ? '+' : ''}
                        {fmtVnd(personalForensics.sixGapAttribution.totalGapRealMinusSystemVnd)}
                      </strong>
                    </span>
                  </div>
                </div>

                <table className="w-full border-collapse text-left tabular-nums text-[10.5px]">
                  <thead>
                    <tr className="opacity-75" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      <th className="py-1 px-1.5">Ngăn</th>
                      <th className="py-1 px-1.5">Nguyên Nhân Gốc</th>
                      <th className="py-1 px-1.5 text-right">Chiến dịch</th>
                      <th className="py-1 px-1.5 text-right">Tác động ròng (VND)</th>
                      <th className="py-1 px-1.5 text-right">Tỷ trọng %</th>
                    </tr>
                  </thead>
                  <tbody>
                    {personalForensics.sixGapAttribution.buckets.map((bucket) => (
                      <tr key={bucket.gapId} style={{ borderBottom: '1px solid var(--tv-border)' }}>
                        <td className="py-1 px-1.5 font-bold whitespace-nowrap">{bucket.shortCode}</td>
                        <td className="py-1 px-1.5" title={bucket.noteVi}>
                          <div className="font-semibold">{bucket.titleVi}</div>
                          <div className="text-[9.5px] opacity-75">{bucket.noteVi}</div>
                        </td>
                        <td className="py-1 px-1.5 text-right">{bucket.affectedCampaigns}</td>
                        <td
                          className="py-1 px-1.5 text-right font-bold whitespace-nowrap"
                          style={{ color: bucket.impactVnd >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                        >
                          {bucket.impactVnd >= 0 ? '+' : ''}
                          {fmtVnd(bucket.impactVnd)} ({bucket.impactVnd >= 0 ? '+' : ''}
                          {fmtMillion(bucket.impactVnd)})
                        </td>
                        <td className="py-1 px-1.5 text-right font-semibold whitespace-nowrap">
                          {bucket.shareOfTotalGapPct.toFixed(1)}%
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}

        {subTab === 'campaigns' && (
          <div>
            <table
              data-testid="real-campaigns-table"
              className="w-full text-left tabular-nums text-[11px]"
              style={{ borderCollapse: 'separate', borderSpacing: 0 }}
            >
              <thead className="sticky top-0 z-20" style={{ backgroundColor: 'var(--tv-bg-toolbar)' }}>
                <tr className="text-[10.5px] uppercase" style={{ color: 'var(--tv-text-secondary)' }}>
                  <th scope="col" className="h-[28px] px-2.5 whitespace-nowrap sticky left-0 z-20" style={{ backgroundColor: 'var(--tv-bg-toolbar)', borderBottom: '1px solid var(--tv-border)', borderRight: '1px solid color-mix(in srgb, var(--tv-border) 65%, transparent)' }}>Mã</th>
                  <th scope="col" className="h-[28px] px-2 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Ngày Mua → Bán</th>
                  <th scope="col" className="h-[28px] px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Giá mua gốc (Splits)</th>
                  <th scope="col" className="h-[28px] px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Lãi/Lỗ ròng</th>
                  <th scope="col" className="h-[28px] px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>MAE / MFE</th>
                  <th scope="col" className="h-[28px] px-2 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>Nhãn Tật Xấu</th>
                  <th
                    scope="col"
                    className="h-[28px] px-2.5 text-right whitespace-nowrap sticky right-0 z-20"
                    style={{
                      backgroundColor: 'var(--tv-bg-toolbar)',
                      borderBottom: '1px solid var(--tv-border)',
                      borderLeft: '1px solid var(--tv-border)',
                    }}
                  >
                    Thao tác
                  </th>
                </tr>
              </thead>
              <tbody>
                {campaigns.map((c) => {
                  const hasOpen3Layer =
                    c.status === 'open' &&
                    (c.totalSellQtyNominal > 0 || (c.openUnrealizedPnlVnd ?? 0) !== 0)
                  const hasGiveback = c.isRoundTripGiveback && (c.peakUnrealizedPnlVnd ?? 0) > 0
                  const hasExtraDetail =
                    hasOpen3Layer || hasGiveback || c.mistakeCodes.length > 0 || c.isLuckyQuarantineWin
                  const isExpanded = expandedCampaignId === c.campaignId
                  const visibleMistakes = c.mistakeCodes.slice(0, 3)
                  const extraMistakeCount = Math.max(0, c.mistakeCodes.length - 3)
                  return (
                    <React.Fragment key={c.campaignId}>
                      {/* unslop-anything-ignore clickable-div */}
                      <tr
                        data-testid={`real-campaign-row-${c.campaignId}`}
                        onDoubleClick={(e) => {
                          handleCampaignRowDoubleClick(e.target, c, inspectRealCampaignOnChart)
                        }}
                        title={`Nhấp đúp dòng hoặc bấm Chart để soi chiến dịch ${c.symbol} (${c.entryDate}) trên biểu đồ`}
                        className="group h-[36px] cursor-pointer hover:bg-[var(--tv-hover)]"
                      >
                        <td
                          className="h-[36px] px-2.5 font-bold whitespace-nowrap sticky left-0 z-10 bg-[var(--tv-bg-panel)] group-hover:bg-[var(--tv-hover)]"
                          style={{ borderBottom: '1px solid var(--tv-border)', borderRight: '1px solid color-mix(in srgb, var(--tv-border) 65%, transparent)' }}
                        >
                          {c.symbol}
                        </td>
                        <td className="h-[36px] px-2 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {c.entryDate} → {c.exitDate ?? 'Đang mở'}
                        </td>
                        <td className="h-[36px] px-2 text-right whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {fmtVnd(c.avgEntryPriceVnd)} ({Math.round(c.avgEntryPriceSplits).toLocaleString('en-US')})
                        </td>
                        <td
                          className="h-[36px] px-2 text-right font-bold whitespace-nowrap"
                          style={{
                            color: c.realizedNetPnlVnd >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                            borderBottom: '1px solid var(--tv-border)',
                          }}
                          title={
                            hasOpen3Layer
                              ? `Đã chốt: ${fmtMillion(c.realizedPartialPnlVnd ?? c.realizedNetPnlVnd)} · Đang cầm: ${fmtMillion(c.openUnrealizedPnlVnd ?? 0)}${c.cashDividendsVnd > 0 ? ` · Cổ tức: +${fmtMillion(c.cashDividendsVnd)}` : ''}`
                              : undefined
                          }
                        >
                          <span>
                            {c.realizedNetPnlVnd >= 0 ? '+' : ''}
                            {fmtMillion(c.realizedNetPnlVnd)} ({c.realizedReturnPct.toFixed(1)}%)
                          </span>
                          {hasExtraDetail && (
                            <button
                              type="button"
                              aria-expanded={isExpanded}
                              aria-label={`Chi tiết chiến dịch ${c.symbol} ${c.entryDate}`}
                              onClick={() =>
                                setExpandedCampaignId((prev) =>
                                  prev === c.campaignId ? null : c.campaignId,
                                )
                              }
                              className="ml-1 inline-flex items-center justify-center w-4 h-4 rounded bg-transparent border-0 cursor-pointer align-middle opacity-75 hover:opacity-100"
                              style={{ color: 'var(--tv-text-secondary)' }}
                              title="Bấm xem chi tiết Lãi/Lỗ 3 lớp & nhãn tật xấu đầy đủ"
                            >
                              {isExpanded ? <ChevronUp className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
                            </button>
                          )}
                        </td>
                        <td
                          className="h-[36px] px-2 text-right whitespace-nowrap"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                          title={
                            hasGiveback
                              ? `🎢 Đỉnh lãi chưa chốt bỏ lỡ: +${fmtMillion(c.peakUnrealizedPnlVnd ?? 0)}`
                              : undefined
                          }
                        >
                          {c.maePct.toFixed(1)}% / +{c.mfePct.toFixed(1)}%
                        </td>
                        <td className="h-[36px] px-2 whitespace-nowrap" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                          {c.mistakeCodes.length === 0 &&
                          !c.isRoundTripGiveback &&
                          !c.isLuckyQuarantineWin ? (
                            <span
                              className="inline-flex items-center gap-1 font-semibold"
                              style={{ color: 'var(--tv-up-text)' }}
                            >
                              <CheckCircle2 className="w-3 h-3" /> Chuẩn kỷ luật
                            </span>
                          ) : (
                            <div className="inline-flex items-center gap-1 whitespace-nowrap">
                              {visibleMistakes.map((mc) => (
                                <span
                                  key={mc}
                                  title={formatMistakeChipVi(mc)}
                                  className="px-1.5 py-0.5 rounded text-[10.5px] font-semibold"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-down) 16%, transparent)',
                                    color: 'var(--tv-down-text)',
                                  }}
                                >
                                  {formatMistakeCodeShort(mc)}
                                </span>
                              ))}
                              {extraMistakeCount > 0 && (
                                <span
                                  title={c.mistakeCodes.map(formatMistakeChipVi).join(' · ')}
                                  className="px-1 py-0.5 rounded text-[10px] font-semibold"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-down) 12%, transparent)',
                                    color: 'var(--tv-down-text)',
                                  }}
                                >
                                  +{extraMistakeCount}
                                </span>
                              )}
                              {c.isRoundTripGiveback && (
                                <span
                                  title={`🎢 Tàu lượn trả lại đỉnh lãi${hasGiveback ? ` (+${fmtMillion(c.peakUnrealizedPnlVnd ?? 0)})` : ''}`}
                                  className="px-1 py-0.5 rounded text-[10.5px] font-semibold"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                                    color: 'var(--tv-warn-text)',
                                  }}
                                >
                                  🎢
                                </span>
                              )}
                              {c.isLuckyQuarantineWin && (
                                <span
                                  title="🍀 Ăn may Node 6–7 (Quarantine — cách ly khỏi thành tích phương pháp)"
                                  className="px-1 py-0.5 rounded text-[10.5px] font-semibold"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                                    color: 'var(--tv-warn-text)',
                                  }}
                                >
                                  🍀
                                </span>
                              )}
                            </div>
                          )}
                        </td>
                        <td
                          className="h-[36px] px-2.5 text-right whitespace-nowrap sticky right-0 z-10 bg-[var(--tv-bg-panel)] group-hover:bg-[var(--tv-hover)]"
                          style={{
                            borderBottom: '1px solid var(--tv-border)',
                            borderLeft: '1px solid var(--tv-border)',
                          }}
                        >
                          <div className="inline-flex items-center gap-1">
                            <button
                              type="button"
                              onClick={() => inspectRealCampaignOnChart(c)}
                              title="Đánh dấu điểm MUA / BÁN của chiến dịch này trên biểu đồ"
                              className="h-6 px-1.5 rounded text-[10.5px] font-semibold border-0 cursor-pointer inline-flex items-center gap-1"
                              style={{
                                backgroundColor: 'color-mix(in srgb, var(--tv-up) 15%, transparent)',
                                color: 'var(--tv-up-text)',
                              }}
                            >
                              <MapPin className="w-3 h-3" />
                              <span>Chart</span>
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                openLabTool('dojo_t2')
                                void startRealCampaignDojoReplay(c.canonicalTicker, c.entryDate)
                              }}
                              title="Mở Không gian Luyện Tập & Lab để đánh lại mù chiến dịch này trong Phòng Tập Dojo"
                              className="h-6 px-2 rounded text-[10.5px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1"
                            >
                              <Play className="w-3 h-3" />
                              <span>🥋 Dojo</span>
                            </button>
                          </div>
                        </td>
                      </tr>
                      {isExpanded && (
                        <tr style={{ backgroundColor: 'var(--tv-bg-elevated)' }}>
                          <td
                            colSpan={7}
                            className="px-3 py-1.5 text-[11px] space-y-1"
                            style={{ borderBottom: '1px solid var(--tv-border)' }}
                          >
                            {hasOpen3Layer && (
                              <div style={{ color: 'var(--tv-text-secondary)' }}>
                                <strong>Phân rã vị thế đang mở:</strong> Đã chốt từng phần{' '}
                                <strong>{fmtMillion(c.realizedPartialPnlVnd ?? c.realizedNetPnlVnd)}</strong> ·
                                Lô còn cầm <strong>{fmtMillion(c.openUnrealizedPnlVnd ?? 0)}</strong>
                                {c.cashDividendsVnd > 0
                                  ? ` · Cổ tức tiền mặt: +${fmtMillion(c.cashDividendsVnd)}`
                                  : ''}
                              </div>
                            )}
                            {hasGiveback && (
                              <div style={{ color: 'var(--tv-warn-text)' }}>
                                🎢 <strong>Tàu lượn bỏ lỡ đỉnh lãi:</strong> từng lãi chưa chốt{' '}
                                <strong>+{fmtMillion(c.peakUnrealizedPnlVnd ?? 0)}</strong> nhưng không khóa lãi kịp.
                              </div>
                            )}
                            {c.mistakeCodes.length > 0 && (
                              <div className="flex flex-wrap gap-1">
                                {c.mistakeCodes.map((mc) => (
                                  <span
                                    key={mc}
                                    className="px-1.5 py-0.5 rounded text-[10.5px] font-semibold"
                                    style={{
                                      backgroundColor: 'color-mix(in srgb, var(--tv-down) 15%, transparent)',
                                      color: 'var(--tv-down-text)',
                                    }}
                                  >
                                    {formatMistakeChipVi(mc)}
                                  </span>
                                ))}
                              </div>
                            )}
                          </td>
                        </tr>
                      )}
                    </React.Fragment>
                  )
                })}
              </tbody>
            </table>
          </div>
        )}
          </>
        )}
      </div>
    </div>
  )
}
