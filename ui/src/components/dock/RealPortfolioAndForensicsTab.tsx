import React, { useState } from 'react'
import {
  AlertTriangle,
  Briefcase,
  CheckCircle2,
  LogIn,
  MapPin,
  Play,
  RefreshCw,
  ShieldCheck,
} from 'lucide-react'
import * as api from '../../api/tauri'
import { useWorkspaceStore } from '../../store/workspaceStore'
import {
  formatMistakeChipVi,
  formatYmdShortDdMm,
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

export const RealPortfolioAndForensicsTab: React.FC = () => {
  const replay = useWorkspaceStore((s) => s.replay)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const personalForensics = useWorkspaceStore((s) => s.personalForensics)
  const syncStatus = useWorkspaceStore((s) => s.syncStatus)
  const syncingRealPortfolio = useWorkspaceStore((s) => s.syncingRealPortfolio)
  const syncRealPortfolioNow = useWorkspaceStore((s) => s.syncRealPortfolioNow)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const theme = useWorkspaceStore((s) => s.theme)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const [subTab, setSubTab] = useState<'holdings' | 'annual' | 'campaigns'>('holdings')
  const [yearFilter, setYearFilter] = useState<string>('ALL')
  const [mistakeFilter, setMistakeFilter] = useState<string>('ALL')
  const [oauthBusy, setOauthBusy] = useState<boolean>(false)

  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )

  const handleUpgradePersonalScopeOauth = async () => {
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
      {/* Sub-header Bar */}
      <div
        className="flex items-center justify-between px-3 py-1.5 shrink-0 gap-2 flex-wrap"
        style={{ borderBottom: '1px solid var(--tv-border)' }}
      >
        <div role="tablist" aria-label="Bảng Danh mục thật và Giải phẫu 2021–2026" className="flex items-center gap-1">
          {[
            {
              id: 'holdings' as const,
              label: isBlindMasked
                ? '💼 Danh Mục Thật (🔒 Thi mù)'
                : `💼 Danh Mục Thật (${shield?.holdings.length ?? 0})`,
            },
            { id: 'annual' as const, label: '📊 Bảng Năm 2021–2026 & Top 10 Bệnh M01–M10' },
            {
              id: 'campaigns' as const,
              label: isBlindMasked
                ? '🪞 Chiến Dịch Thật (🔒 Thi mù)'
                : `🪞 Chiến Dịch Thật (${campaigns.length})`,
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
              className="px-2.5 py-1 rounded text-[11px] font-semibold border-0 cursor-pointer"
              style={{
                backgroundColor: subTab === t.id ? '#2962FF' : 'transparent',
                color: subTab === t.id ? '#FFFFFF' : 'var(--tv-text-secondary)',
              }}
            >
              {t.label}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-2">
          {!isBlindMasked && shield?.synced && (
            <span className="text-[11px] tabular-nums">
              NAV: <strong>{fmtMillion(shield.navVnd)}</strong> · Tiền mặt:{' '}
              <strong>
                {fmtMillion(shield.cashVnd)} ({shield.cashRatioPct.toFixed(1)}%)
              </strong>{' '}
              · Học phí rò rỉ 2021–2026:{' '}
              <strong className="text-[#F23645]">
                -{fmtMillion(fp?.totalDisciplineLeakVnd ?? 0)}
              </strong>
            </span>
          )}
          {!isBlindMasked && realPortfolioOverview?.personalScopeUpgradeRequired && (
            <button
              type="button"
              disabled={oauthBusy}
              onClick={() => void handleUpgradePersonalScopeOauth()}
              className="flex items-center gap-1 px-2.5 py-1 rounded text-[11px] font-semibold bg-[#FF9800] text-black border-0 cursor-pointer disabled:opacity-50"
            >
              <LogIn className="w-3 h-3" />
              <span>Cấp quyền personal:read</span>
            </button>
          )}
          <button
            type="button"
            disabled={syncingRealPortfolio || isBlindMasked}
            onClick={() => void syncRealPortfolioNow(false)}
            className="flex items-center gap-1 px-2.5 py-1 rounded text-[11px] font-semibold bg-[#089981] text-white border-0 cursor-pointer disabled:opacity-50"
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
        className="flex-1 overflow-auto p-3"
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
            🔒 <strong>Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:</strong> Danh mục thật &amp; Chiến dịch lịch sử 2021–2026 tạm khóa chống lộ đề cho đến khi bạn bấm <strong>Lật mở đề</strong>!
          </div>
        ) : (
          <>
        {subTab === 'holdings' && (
          <div className="space-y-2">
            {!shield?.synced ? (
              <div className="p-4 rounded text-center opacity-80" style={{ backgroundColor: 'var(--tv-bg-chart)' }}>
                <Briefcase className="w-5 h-5 mx-auto mb-1 text-[#2962FF]" />
                <div>{shield?.summaryVi ?? 'Chưa đồng bộ Danh mục thật từ Doraemi/Yumeko.'}</div>
              </div>
            ) : (
              <>
                {!replay?.active && shield.holdings.some((h) => Boolean(h.candleLagsVnindex)) && (
                  <div
                    className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded text-[11px]"
                    style={{
                      backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 14%, var(--tv-bg-elevated))',
                      border: '1px solid color-mix(in srgb, var(--tv-warn-text) 45%, var(--tv-border))',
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
                      className="px-2.5 py-1 rounded text-[11px] font-semibold bg-[#089981] text-white border-0 cursor-pointer shrink-0 disabled:opacity-50"
                    >
                      {syncingEod ? 'Đang đồng bộ...' : 'Đồng bộ EOD ngay'}
                    </button>
                  </div>
                )}
                <table className="w-full border-collapse text-left tabular-nums text-[11px]">
                  <thead>
                    <tr className="text-[11px] uppercase opacity-75" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                      <th className="py-1.5 px-2 whitespace-nowrap">Mã</th>
                      <th className="py-1.5 px-2 whitespace-nowrap">Tầng Hành Động QMV</th>
                      <th className="py-1.5 px-2 text-right whitespace-nowrap">Khối lượng</th>
                      <th className="py-1.5 px-2 text-right whitespace-nowrap">Giá vốn Engine A</th>
                      <th className="py-1.5 px-2 text-right whitespace-nowrap">Thị giá</th>
                      <th className="py-1.5 px-2 text-right whitespace-nowrap">% NAV</th>
                      <th className="py-1.5 px-2 text-right whitespace-nowrap">SL Keylevel</th>
                      <th className="py-1.5 px-2 text-right whitespace-nowrap">Lãi / Lỗ</th>
                      <th className="py-1.5 px-2">Khuyến nghị Khiên Bảo Vệ</th>
                    </tr>
                  </thead>
                  <tbody>
                    {shield.holdings.map((h) => {
                      const tierMeta = resolveHoldingActionTierMeta(h, theme)
                      return (
                        /* unslop-anything-ignore clickable-div */
                        <tr
                          key={h.symbol}
                          onClick={() => {
                            inspectRealCampaignOnChart(null)
                            setActiveTicker(h.canonicalTicker)
                          }}
                          className="cursor-pointer hover:opacity-90"
                          style={{ borderBottom: '1px solid var(--tv-border)' }}
                        >
                          <td className="py-1.5 px-2 font-bold whitespace-nowrap">
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation()
                                  inspectRealCampaignOnChart(null)
                                  setActiveTicker(h.canonicalTicker)
                                }}
                                className="bg-transparent border-0 p-0 font-inherit text-inherit cursor-pointer text-left hover:underline"
                              >
                                {h.symbol}
                              </button>
                              {h.candleLagsVnindex && !replay?.active && (
                                <span
                                  className="px-1 rounded text-[11px] font-semibold"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)',
                                    color: 'var(--tv-warn-text)',
                                  }}
                                  title={`Dữ liệu nến dừng ở ${formatYmdShortDdMm(h.latestCandleDate)}, trễ so với VNINDEX`}
                                >
                                  ⚠ Nến {formatYmdShortDdMm(h.latestCandleDate)}
                                </span>
                              )}
                            </div>
                          </td>
                          <td className="py-1.5 px-2 whitespace-nowrap">
                            <span
                              className="px-1.5 py-0.5 rounded text-[11px] font-semibold"
                              style={{
                                backgroundColor: tierMeta.badgeBg,
                                color: tierMeta.badgeFg,
                              }}
                              title={tierMeta.fullLabelVi}
                            >
                              {tierMeta.shortBadgeVi}
                            </span>
                          </td>
                          <td className="py-1.5 px-2 text-right whitespace-nowrap">
                            <div>{h.quantity.toLocaleString('en-US')}</div>
                            {(h.lockedT2Qty ?? 0) > 0 && (
                              <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                                KD {(h.sellableQty ?? 0).toLocaleString('en-US')} / T+2.5 {(h.lockedT2Qty ?? 0).toLocaleString('en-US')}
                              </div>
                            )}
                          </td>
                          <td className="py-1.5 px-2 text-right whitespace-nowrap">{fmtVnd(h.avgCostVnd)}</td>
                          <td className="py-1.5 px-2 text-right whitespace-nowrap">{fmtVnd(h.marketPriceVnd)}</td>
                          <td className="py-1.5 px-2 text-right whitespace-nowrap">
                            <span
                              className={h.exceedsMaxWeightCap ? 'font-bold' : ''}
                              style={h.exceedsMaxWeightCap ? { color: 'var(--tv-warn-text)' } : undefined}
                            >
                              {h.navWeightPct.toFixed(1)}%
                            </span>
                          </td>
                          <td className="py-1.5 px-2 text-right font-semibold text-[#F23645] whitespace-nowrap">
                            {fmtVnd(h.stopLossKeylevelVnd)}
                          </td>
                          <td
                            className="py-1.5 px-2 text-right font-bold whitespace-nowrap"
                            style={{ color: h.unrealizedPnlPct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                          >
                            {h.unrealizedPnlPct >= 0 ? '+' : ''}
                            {h.unrealizedPnlPct.toFixed(2)}% ({fmtMillion(h.unrealizedPnlVnd)})
                          </td>
                          <td className="py-1.5 px-2 text-[11px]">{h.shieldNoteVi}</td>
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
                  <ShieldCheck className="w-3.5 h-3.5 text-[#089981]" />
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
                        <td className="py-1 px-1.5 text-right text-[#089981] font-semibold">
                          {row.complianceRatePct.toFixed(1)}%
                        </td>
                        <td className="py-1 px-1.5 text-right">{fmtMillion(row.validMethodPnlVnd)}</td>
                        <td className="py-1 px-1.5 text-right text-[#F23645] font-semibold">
                          -{fmtMillion(row.disciplineLeakCostVnd)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>

              <div className="space-y-1.5">
                <div className="font-bold text-[11.5px] flex items-center gap-1">
                  <AlertTriangle className="w-3.5 h-3.5 text-[#F23645]" />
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
                        <span className="text-[#F23645]">-{fmtMillion(b.financialDamageVnd)}</span>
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
                    <CheckCircle2 className="w-3.5 h-3.5 text-[#2962FF]" />
                    <span>
                      Đối Soát 6-Gap Replay ({personalForensics.sixGapAttribution.periodLabel}): Danh Mục Thật vs. Chuẩn Kỷ Luật Hệ Thống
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
                              ? '#089981'
                              : '#F23645',
                        }}
                      >
                        {fmtMillion(personalForensics.sixGapAttribution.realRealizedNetPnlVnd)}
                      </strong>
                    </span>
                    <span>
                      Chuẩn kỷ luật 1/3–1/3–1/3:{' '}
                      <strong className="text-[#089981]">
                        {fmtMillion(personalForensics.sixGapAttribution.systemDisciplinedBenchmarkPnlVnd)}
                      </strong>
                    </span>
                    <span>
                      Chênh lệch (Real − System):{' '}
                      <strong
                        style={{
                          color:
                            personalForensics.sixGapAttribution.totalGapRealMinusSystemVnd >= 0
                              ? '#089981'
                              : '#F23645',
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
                          style={{ color: bucket.impactVnd >= 0 ? '#089981' : '#F23645' }}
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
          <div className="space-y-2">
            <div className="flex items-center gap-2">
              <select
                aria-label="Lọc theo năm"
                value={yearFilter}
                onChange={(e) => setYearFilter(e.target.value)}
                className="px-2 py-1 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <option value="ALL">Tất cả năm (2021–2026)</option>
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
                className="px-2 py-1 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <option value="ALL">Mọi chiến dịch</option>
                <option value="QUARANTINED">Chỉ lệnh phạm quy (Quarantine)</option>
                {['M01', 'M02', 'M03', 'M04', 'M05', 'M06', 'M07', 'M08', 'M09', 'M10'].map((m) => (
                  <option key={m} value={m}>
                    Nhãn {m}
                  </option>
                ))}
              </select>
            </div>

            <table className="w-full border-collapse text-left tabular-nums text-[11px]">
              <thead>
                <tr className="opacity-75" style={{ borderBottom: '1px solid var(--tv-border)' }}>
                  <th className="py-1.5 px-2 whitespace-nowrap">Mã</th>
                  <th className="py-1.5 px-2 whitespace-nowrap">Ngày Mua → Bán</th>
                  <th className="py-1.5 px-2 text-right whitespace-nowrap">Giá mua gốc (Splits)</th>
                  <th className="py-1.5 px-2 text-right whitespace-nowrap">Lãi/Lỗ ròng</th>
                  <th className="py-1.5 px-2 text-right whitespace-nowrap">MAE / MFE</th>
                  <th className="py-1.5 px-2">Nhãn Tật Xấu</th>
                  <th className="py-1.5 px-2 text-right whitespace-nowrap">Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {campaigns.map((c) => (
                  <tr key={c.campaignId} style={{ borderBottom: '1px solid var(--tv-border)' }}>
                    <td className="py-1.5 px-2 font-bold whitespace-nowrap">{c.symbol}</td>
                    <td className="py-1.5 px-2 whitespace-nowrap">
                      {c.entryDate} → {c.exitDate ?? 'Đang mở'}
                    </td>
                    <td className="py-1.5 px-2 text-right whitespace-nowrap">
                      {fmtVnd(c.avgEntryPriceVnd)} ({Math.round(c.avgEntryPriceSplits).toLocaleString('en-US')})
                    </td>
                    <td
                      className="py-1.5 px-2 text-right font-bold whitespace-nowrap"
                      style={{ color: c.realizedNetPnlVnd >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                    >
                      <div>
                        {c.realizedNetPnlVnd >= 0 ? '+' : ''}
                        {fmtMillion(c.realizedNetPnlVnd)} ({c.realizedReturnPct.toFixed(1)}%)
                      </div>
                      {c.status === 'open' &&
                        (c.totalSellQtyNominal > 0 || (c.openUnrealizedPnlVnd ?? 0) !== 0) && (
                          <div
                            className="text-[11px] font-normal"
                            style={{ color: 'var(--tv-text-secondary)' }}
                          >
                            Đã chốt: {fmtMillion(c.realizedPartialPnlVnd ?? c.realizedNetPnlVnd)} ·
                            Đang cầm: {fmtMillion(c.openUnrealizedPnlVnd ?? 0)}
                            {c.cashDividendsVnd > 0
                              ? ` · Cổ tức: +${fmtMillion(c.cashDividendsVnd)}`
                              : ''}
                          </div>
                        )}
                    </td>
                    <td className="py-1.5 px-2 text-right">
                      <div>
                        {c.maePct.toFixed(1)}% / +{c.mfePct.toFixed(1)}%
                      </div>
                      {c.isRoundTripGiveback && (c.peakUnrealizedPnlVnd ?? 0) > 0 && (
                        <div className="text-[11px] text-[#FF9800] font-semibold">
                          🎢 Đỉnh bỏ lỡ +{fmtMillion(c.peakUnrealizedPnlVnd ?? 0)}
                        </div>
                      )}
                    </td>
                    <td className="py-1.5 px-2">
                      {c.mistakeCodes.length === 0 &&
                      !c.isRoundTripGiveback &&
                      !c.isLuckyQuarantineWin ? (
                        <span className="inline-flex items-center gap-1 text-[#089981] font-semibold">
                          <CheckCircle2 className="w-3 h-3" /> Chuẩn kỷ luật
                        </span>
                      ) : (
                        <div className="flex flex-wrap gap-1">
                          {c.mistakeCodes.map((mc) => (
                            <span
                              key={mc}
                              title={mc}
                              className="px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#F23645]/20 text-[#F23645]"
                            >
                              {formatMistakeChipVi(mc)}
                            </span>
                          ))}
                          {c.isRoundTripGiveback && (
                            <span className="px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#FF9800]/20 text-[#FF9800]">
                              🎢 Tàu lượn
                            </span>
                          )}
                          {c.isLuckyQuarantineWin && (
                            <span className="px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#FF9800]/20 text-[#FF9800]">
                              🍀 Ăn may Node 6–7 (Quarantine)
                            </span>
                          )}
                        </div>
                      )}
                    </td>
                    <td className="py-1.5 px-2 text-right whitespace-nowrap">
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => inspectRealCampaignOnChart(c)}
                          className="px-2 py-0.5 rounded text-[11px] font-semibold bg-[#089981]/20 text-[#089981] border-0 cursor-pointer inline-flex items-center gap-1"
                        >
                          <MapPin className="w-3 h-3" />
                          <span>Xem Chart</span>
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            void startRealCampaignDojoReplay(c.canonicalTicker, c.entryDate)
                          }
                          className="px-2 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1"
                        >
                          <Play className="w-3 h-3" />
                          <span>🥋 Dojo</span>
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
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
