import React, { useEffect, useRef } from 'react'
import { Briefcase, CalendarClock, CheckCircle2, Database, FileCheck2, Star } from 'lucide-react'
import {
  hasPendingActiveTickerEnrich,
  resolveEffectiveActiveSlotId,
  useWorkspaceStore,
} from '../store/workspaceStore'
import { resolveEffectiveCausalAsOf } from '../utils/indicatorSeriesCache'
import {
  formatVietnameseEnumBadge,
  sanitizeAgentMarkdownForDisplay,
} from '../utils/vietnameseDisplaySanitizer'
import { formatWeeklyFocusRoleTagVi, isSyntheticFormulaTicker } from '../utils/vnMarket'

export const TopDownContextStrip: React.FC = () => {
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const yumekoStatus = useWorkspaceStore((s) => s.yumekoStatus)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const yumekoContext = useWorkspaceStore((s) => s.yumekoContext)
  const yumekoLoading = useWorkspaceStore((s) => s.yumekoLoading)
  const exportingKt01 = useWorkspaceStore((s) => s.exportingKt01)
  const replay = useWorkspaceStore((s) => s.replay)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const setYumekoAsOf = useWorkspaceStore((s) => s.setYumekoAsOf)
  const setRightTab = useWorkspaceStore((s) => s.setRightTab)
  const loadYumekoForActiveTicker = useWorkspaceStore((s) => s.loadYumekoForActiveTicker)
  const exportActiveKt01Verdict = useWorkspaceStore((s) => s.exportActiveKt01Verdict)
  const requestSeqRef = useRef(0)

  const effectiveSlotId = resolveEffectiveActiveSlotId({ uiMode, activeSlotId, replay })
  const activePane = panes.find((p) => p.slotId === effectiveSlotId) ?? panes[0]
  const effectiveAsOf = resolveEffectiveCausalAsOf(yumekoAsOf, replay)
  const latchedLoadAsOfRef = useRef<string | null>(effectiveAsOf)
  if (!replay?.active || !replayPlaying) {
    latchedLoadAsOfRef.current = effectiveAsOf
  }
  const loadTriggerAsOf = replay?.active && replayPlaying ? latchedLoadAsOfRef.current : effectiveAsOf

  const activeTickerRaw = activePane?.ticker ?? ''
  const isFormulaTicker = isSyntheticFormulaTicker(activeTickerRaw)
  const activeSymBare = isFormulaTicker
    ? ''
    : (activeTickerRaw.split(':').pop() ?? activeTickerRaw).trim().toUpperCase()
  const targetContextKey = activeSymBare ? `${activeSymBare}|${loadTriggerAsOf ?? 'LIVE'}` : ''
  const loadedRequestedAsOf = yumekoContext?.requestedAsOf?.trim() || null
  const contextMatchesSymbol =
    !isFormulaTicker &&
    Boolean(yumekoContext?.symbol && yumekoContext.symbol.trim().toUpperCase() === activeSymBare)
  const contextMatchesSymbolAndAsOf =
    contextMatchesSymbol && (loadedRequestedAsOf ?? 'LIVE') === (loadTriggerAsOf ?? 'LIVE')

  // Avoid duplicate `loadYumekoForActiveTicker()` when `workspaceStore` (`bootstrap`, `setActiveTicker`,
  // `setActiveSlotId`, `setYumekoAsOf`) already hydrated or scheduled the active symbol (`[P0-09]` / `Wave B F2`).
  useEffect(() => {
    const tk = activePane?.ticker
    if (!tk || isFormulaTicker) return
    if (tk.startsWith('MÃ ẨN') && !replay?.active) return
    if (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) return
    if (
      contextMatchesSymbolAndAsOf ||
      yumekoLoading ||
      hasPendingActiveTickerEnrich(targetContextKey)
    ) {
      return
    }
    const seq = ++requestSeqRef.current
    const timer = setTimeout(() => {
      if (seq !== requestSeqRef.current) return
      const cur = useWorkspaceStore.getState()
      const curLoadedAsOf = cur.yumekoContext?.requestedAsOf?.trim() || null
      const curMatches =
        Boolean(
          cur.yumekoContext?.symbol &&
            cur.yumekoContext.symbol.trim().toUpperCase() === activeSymBare,
        ) && (curLoadedAsOf ?? 'LIVE') === (loadTriggerAsOf ?? 'LIVE')
      if (curMatches || cur.yumekoLoading || hasPendingActiveTickerEnrich()) {
        return
      }
      void loadYumekoForActiveTicker()
    }, 24)
    return () => {
      clearTimeout(timer)
    }
  }, [
    activePane?.ticker,
    activeSymBare,
    isFormulaTicker,
    targetContextKey,
    contextMatchesSymbolAndAsOf,
    yumekoLoading,
    loadTriggerAsOf,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    loadYumekoForActiveTicker,
  ])

  // Suppress upstream Top-Down spoilers while an unrevealed True Blind Replay Drill is active!
  if (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) {
    return null
  }

  const bb = contextMatchesSymbol ? (yumekoContext?.hp01Blackbox ?? null) : null
  const isReal =
    contextMatchesSymbol &&
    yumekoContext?.flowProvenance === 'qmv_real' &&
    Boolean(bb?.isProviderProprietary)
  const rawLatestVal = contextMatchesSymbol ? (yumekoContext?.dn01Valuations?.[0] ?? null) : null
  const latestVal =
    rawLatestVal &&
    (!effectiveAsOf ||
      !rawLatestVal.contentDate ||
      rawLatestVal.contentDate.trim().slice(0, 10) <= effectiveAsOf)
      ? rawLatestVal
      : null
  const holding = contextMatchesSymbol ? (yumekoContext?.dm01RealHolding ?? null) : null
  const rawWl = contextMatchesSymbol ? (yumekoContext?.dm01YumekoWatchlist ?? null) : null
  const wl =
    rawWl &&
    (!effectiveAsOf || !rawWl.updatedAt || rawWl.updatedAt.trim().slice(0, 10) <= effectiveAsOf)
      ? rawWl
      : null
  const vm01 = contextMatchesSymbol ? (yumekoContext?.vm01Market ?? null) : null
  const asOfDates = yumekoStatus?.latestAsOfDates ?? []
  const weeklyPlanRaw = contextMatchesSymbol ? (yumekoContext?.activeWeeklyScenarioPlan ?? null) : null
  const weeklyPlanCreatedYmd = weeklyPlanRaw?.updated_at_utc
    ? weeklyPlanRaw.updated_at_utc.trim().slice(0, 10)
    : null
  const weeklyPlan =
    weeklyPlanRaw &&
    (!effectiveAsOf ||
      (weeklyPlanRaw.as_of <= effectiveAsOf &&
        (!weeklyPlanCreatedYmd || weeklyPlanCreatedYmd <= effectiveAsOf)))
      ? weeklyPlanRaw
      : null
  const activeBranch =
    weeklyPlan?.scenarios.find((s) => s.scenario_code === weeklyPlan.active_scenario_code) ??
    weeklyPlan?.scenarios[0] ??
    null
  const focusSymPlan =
    activeBranch?.focus_symbols.find((f) => f.symbol.toUpperCase() === activeSymBare) ?? null
  const rotationDt1Plan =
    activeBranch?.sector_rotations.find(
      (r) => r.rotate_to_dt1_symbol.toUpperCase() === activeSymBare,
    ) ?? null
  const isMarketIndexTicker =
    activeSymBare.startsWith('VNINDEX') ||
    activeSymBare.startsWith('VN30') ||
    activeSymBare.startsWith('HNXINDEX') ||
    activeSymBare.startsWith('HNX30') ||
    activeSymBare.startsWith('UPCOMINDEX')
  const shortPitAsOf =
    effectiveAsOf && /^\d{4}-\d{2}-\d{2}$/.test(effectiveAsOf)
      ? `${effectiveAsOf.slice(8, 10)}/${effectiveAsOf.slice(5, 7)}/${effectiveAsOf.slice(2, 4)}`
      : effectiveAsOf

  return (
    <div
      aria-label="Ngữ cảnh QMV Top-Down từ Yumeko"
      className="relative z-20 flex items-center justify-between gap-[4px] px-[6px] shrink-0 overflow-visible select-none text-[11px] tabular-nums"
      style={{
        minHeight: 30,
        height: 30,
        backgroundColor: 'var(--tv-bg-panel)',
        borderBottom: '1px solid var(--tv-border)',
        color: 'var(--tv-text-secondary)',
      }}
    >
      <div className="flex items-center gap-[4px] flex-1 min-w-0 overflow-hidden whitespace-nowrap">
        <button
          type="button"
          onClick={() => setRightTab('yumeko')}
          className="inline-flex items-center gap-1 min-h-[26px] px-[6px] py-0.5 rounded font-semibold border-0 cursor-pointer shrink-0"
          style={{
            backgroundColor: yumekoStatus?.available ? 'rgba(8, 153, 129, 0.16)' : 'rgba(251, 192, 45, 0.14)',
            color: yumekoStatus?.available ? 'var(--tv-up-badge-text)' : 'var(--tv-warn-text)',
          }}
          title={
            yumekoStatus?.available
              ? `Cầu nối Chỉ Đọc Yumeko SQLite đang hoạt động (${yumekoStatus.qmvTechnicalSymbols} mã QMV)`
              : 'Chưa phát hiện Yumeko SQLite — Sumi chạy chế độ độc lập (OHLCV Proxy)'
          }
        >
          <Database className="w-3 h-3 shrink-0" />
          <span>{yumekoStatus?.available ? 'Yumeko RO' : 'Standalone'}</span>
        </button>

        {replay?.active && effectiveAsOf && (
          <span
            data-testid="topdown-replay-pit-badge"
            className="inline-flex items-center gap-1 min-h-[26px] px-[6px] py-0.5 rounded font-semibold shrink-0"
            style={{
              backgroundColor: 'var(--tv-accent-soft)',
              color: 'var(--tv-accent-text)',
            }}
            title={`Đang khóa tường lửa nhân quả Point-in-Time theo con trỏ Bar Replay (${effectiveAsOf})`}
          >
            <span className="min-[1420px]:hidden">⏪ PIT {shortPitAsOf}</span>
            <span className="hidden min-[1420px]:inline">⏪ Replay PIT: {effectiveAsOf}</span>
          </span>
        )}

        {/* 3-Scenario Weekend Plan Active Badge (PIT <= effectiveAsOf) — truncated cleanly with 320px hover detail popover */}
        {weeklyPlan && activeBranch && (
          <div className="group/weekly relative flex items-center min-w-0 shrink">
            <button
              type="button"
              data-testid="topdown-weekly-scenario-badge"
              onClick={() => setRightTab('yumeko')}
              className={`inline-flex items-center gap-1 min-h-[26px] ${
                replay?.active ? 'max-w-[138px]' : 'max-w-[180px]'
              } min-[1440px]:max-w-[270px] 2xl:max-w-[390px] min-w-0 px-[6px] py-0.5 rounded font-semibold border-0 cursor-pointer`}
              style={{
                backgroundColor:
                  activeBranch.scenario_code === 'bull'
                    ? 'rgba(8, 153, 129, 0.16)'
                    : activeBranch.scenario_code === 'risk_off'
                      ? 'rgba(242, 54, 69, 0.16)'
                      : 'rgba(251, 192, 45, 0.16)',
                color:
                  activeBranch.scenario_code === 'bull'
                    ? 'var(--tv-up-text)'
                    : activeBranch.scenario_code === 'risk_off'
                      ? 'var(--tv-down-text)'
                      : 'var(--tv-warn-text)',
              }}
              title={`${weeklyPlan.title_vi} (${weeklyPlan.status === 'sealed' ? `Niêm phong #${weeklyPlan.plan_sha256.slice(0, 8)}` : 'Bản nháp'}) · ${activeBranch.vnindex_trigger_vi} · ${activeBranch.tm_ts_mbz_trigger_vi}`}
            >
              <span className="truncate">
                {weeklyPlan.week_id} {activeBranch.badge_vi} · ≤{Math.round(activeBranch.max_equity_exposure_pct)}%/{activeBranch.max_slots}mã
                {activeBranch.forbid_breakout_entries ? ' · Cấm BO' : ''}
                {focusSymPlan
                  ? ` · @${focusSymPlan.symbol} ${
                      focusSymPlan.second_touch_buy_low_vnd && focusSymPlan.second_touch_buy_high_vnd
                        ? `Chạm 2: ${Math.round(focusSymPlan.second_touch_buy_low_vnd).toLocaleString('en-US')}–${Math.round(focusSymPlan.second_touch_buy_high_vnd).toLocaleString('en-US')}đ`
                        : formatWeeklyFocusRoleTagVi(focusSymPlan.role_tag)
                    }`
                  : rotationDt1Plan
                    ? ` · @${rotationDt1Plan.rotate_to_dt1_symbol} ${rotationDt1Plan.tranche_label || 'Dịch ngồi 1/3'} (DT1)`
                    : activeSymBare && !isMarketIndexTicker
                      ? ' · Ngoài KH'
                      : ''}
              </span>
            </button>
            <div
              className="hidden group-hover/weekly:block group-focus-within/weekly:block pointer-events-none absolute left-0 top-[28px] w-[320px] rounded-md p-2.5 shadow-2xl z-50 whitespace-normal space-y-1 text-[11px]"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid var(--tv-border)',
                color: 'var(--tv-text-primary)',
              }}
            >
              <div className="font-bold">
                {weeklyPlan.week_id} · {weeklyPlan.title_vi}
              </div>
              <div style={{ color: 'var(--tv-text-secondary)' }}>
                {activeBranch.badge_vi} · Trần {Math.round(activeBranch.max_equity_exposure_pct)}% NAV ({activeBranch.max_slots} mã)
                {activeBranch.forbid_breakout_entries ? ' · Cấm mua Breakout' : ''}
              </div>
              <div style={{ color: 'var(--tv-text-secondary)' }}>
                Kích hoạt: {activeBranch.vnindex_trigger_vi} · {activeBranch.tm_ts_mbz_trigger_vi}
              </div>
            </div>
          </div>
        )}

        {/* VM01 Market Sentiment & BBM — `shrink-0` so "VM01 Sent ... BBM5 ..." NEVER truncates to "VM01 Se..." */}
        {vm01 && (vm01.marketSentiment !== null || vm01.marketBbm05 !== null) && (
          <button
            type="button"
            onClick={() => setRightTab('yumeko')}
            className="inline-flex items-center gap-1 min-h-[26px] px-[6px] py-0.5 rounded border-0 bg-transparent cursor-pointer hover:bg-[var(--tv-hover)] shrink-0"
            style={{ color: 'var(--tv-text-primary)' }}
            title="VM01: Tâm lý & Chu kỳ Dòng tiền Thị trường (Yumeko Blackbox)"
          >
            <span className="font-semibold text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
              VM01
            </span>
            {vm01.marketSentiment !== null && (
              <span className={replay?.active ? 'hidden min-[1360px]:inline' : undefined}>
                Sent {vm01.marketSentiment.toFixed(1)}
              </span>
            )}
            {vm01.marketBbm05 !== null && (
              <span style={{ color: vm01.marketBbm05 >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                BBM5 {vm01.marketBbm05.toFixed(1)}
              </span>
            )}
          </button>
        )}

        {/* HP01 QMV Blackbox vs Proxy Provenance Pill (or Synthetic Spread/Ratio Formula Pill) */}
        {isFormulaTicker ? (
          <span
            data-testid="topdown-formula-pill"
            className="inline-flex items-center gap-1 min-h-[26px] min-w-0 shrink px-[6px] py-0.5 rounded font-semibold"
            style={{
              backgroundColor: 'var(--tv-accent-soft)',
              color: 'var(--tv-accent-text)',
            }}
            title="Biểu đồ tổng hợp tỷ số / chênh lệch OHLCV — tự động ẩn thông số riêng lẻ của mã cũ"
          >
            <span className="truncate">📐 Biểu đồ Công thức Tỷ số / Spread ({activeTickerRaw})</span>
          </span>
        ) : (
          <button
            type="button"
            onClick={() => setRightTab('yumeko')}
            className="inline-flex items-center gap-1 min-h-[26px] px-[6px] py-0.5 rounded border-0 cursor-pointer shrink-0"
            style={{
              backgroundColor: isReal ? 'rgba(8, 153, 129, 0.13)' : 'rgba(251, 192, 45, 0.12)',
              color: isReal ? 'var(--tv-up-text)' : 'var(--tv-warn-text)',
            }}
            title={
              isReal
                ? `HP01: Dữ liệu QMV Blackbox gốc đọc chỉ-đọc từ Yumeko${bb?.moneyInToday ? ' · TIỀN VÀO' : ''}`
                : 'HP01: Không có dòng QMV Blackbox cho mã này — đang dùng BB nội bộ của Sumi'
            }
          >
            <span className="font-semibold">{isReal ? '✓ QMV Gốc' : '⚡ BB Nội bộ'}</span>
            {bb?.tmc != null && <span>TMC {bb.tmc.toFixed(1)}</span>}
            {bb?.dspi != null && (
              <span className="hidden min-[1440px]:inline">· DSPI {bb.dspi.toFixed(1)}</span>
            )}
            {bb?.moneyInToday && (
              <span
                className={`${
                  replay?.active ? 'hidden min-[1420px]:inline-block' : 'hidden min-[1260px]:inline-block'
                } px-1 rounded text-[10.5px] font-bold bg-[#047857] text-white`}
              >
                TIỀN VÀO
              </span>
            )}
          </button>
        )}

        {/* DN01 Latest Valuation */}
        {latestVal && (latestVal.pe !== null || latestVal.pb !== null) && (
          <button
            type="button"
            onClick={() => setRightTab('yumeko')}
            className="hidden min-[1360px]:inline-flex items-center gap-1 min-h-[26px] px-1.5 py-0.5 rounded border-0 bg-transparent cursor-pointer hover:bg-[var(--tv-hover)] shrink-0"
            style={{ color: 'var(--tv-text-primary)' }}
            title={`DN01 CSTC kỳ ${latestVal.period}`}
          >
            <span className="font-semibold text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
              DN01
            </span>
            {latestVal.pe !== null && <span>P/E {latestVal.pe.toFixed(1)}</span>}
            {latestVal.pb !== null && (
              <span className="hidden min-[1480px]:inline">· P/B {latestVal.pb.toFixed(2)}</span>
            )}
          </button>
        )}

        {/* DM01 Hard Guard F01: Holding strictly separated from Watchlist ★ */}
        {holding && (
          <button
            type="button"
            data-testid="topdown-dm01-holding-pill"
            onClick={() => setRightTab('yumeko')}
            className="inline-flex items-center gap-1 min-h-[26px] min-w-0 shrink max-w-[175px] 2xl:max-w-none px-1.5 py-0.5 rounded font-semibold border-0 cursor-pointer"
            style={{
              backgroundColor: 'rgba(8, 153, 129, 0.18)',
              color: 'var(--tv-up-text)',
            }}
            title={`DM01 Vị thế đang nắm giữ (SHA-256 ${holding.sha256Verified ? 'OK' : 'WARN'}) · ${holding.quantity.toLocaleString('en-US')} cp`}
          >
            <Briefcase className="w-3 h-3 shrink-0" />
            <span className="2xl:hidden truncate">
              Giữ {holding.weightPct.toFixed(1)}% ({holding.unrealizedPnlPct >= 0 ? '+' : ''}
              {holding.unrealizedPnlPct.toFixed(1)}%)
            </span>
            <span className="hidden 2xl:inline">
              Đang nắm {holding.weightPct.toFixed(1)}% ({holding.unrealizedPnlPct >= 0 ? '+' : ''}
              {holding.unrealizedPnlPct.toFixed(1)}%)
            </span>
            {holding.sha256Verified && (
              <span className="px-1 rounded text-[11px] font-bold bg-[#089981]/20 shrink-0">
                <span className="2xl:hidden">DM01 ✓</span>
                <span className="hidden 2xl:inline">DM01 · SHA-256 ✓</span>
              </span>
            )}
          </button>
        )}
        {wl && (
          <button
            type="button"
            onClick={() => setRightTab('yumeko')}
            className="hidden min-[1400px]:inline-flex items-center gap-1 min-h-[26px] px-[6px] py-0.5 rounded font-semibold border-0 cursor-pointer shrink-0"
            style={{
              backgroundColor: 'var(--tv-accent-soft)',
              color: 'var(--tv-accent-text)',
            }}
            title={`DM01 Watchlist Yumeko (${formatVietnameseEnumBadge(wl.strategyTag)}): ${sanitizeAgentMarkdownForDisplay(wl.note)}`}
          >
            <Star className="w-3 h-3 shrink-0" />
            <span>Theo dõi ★</span>
          </button>
        )}
        {yumekoLoading && <span className="text-[11px] opacity-70 shrink-0">Đang nạp...</span>}
      </div>

      {/* Right controls: PIT Date Lock + 1-click KT01 Verdict Export (`BUG-V32-006` shrink-0 pl-1.5) */}
      <div
        className="flex items-center gap-[4px] shrink-0 pl-[6px]"
        style={{ borderLeft: '1px solid var(--tv-border)' }}
      >
        <label className="inline-flex items-center gap-1" title="Khóa mốc Point-in-Time đồng bộ với Yumeko">
          <CalendarClock className="w-3 h-3 shrink-0" />
          <span className="hidden min-[2200px]:inline text-[11px]">Mốc PIT:</span>
          <select
            aria-label="Khóa ngày chốt Mốc PIT Point-in-Time"
            value={yumekoAsOf ?? ''}
            onChange={(e) => setYumekoAsOf(e.target.value || null)}
            className="min-w-[26px] min-h-[26px] max-w-[106px] min-[1420px]:max-w-[132px] 2xl:max-w-none px-[5px] py-0 rounded text-[11px] cursor-pointer"
            style={{
              height: 26,
              backgroundColor: effectiveAsOf ? 'var(--tv-accent-soft)' : 'var(--tv-bg-input)',
              color: effectiveAsOf ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
              border: `1px solid ${effectiveAsOf ? 'var(--tv-accent)' : 'var(--tv-border)'}`,
            }}
          >
            <option value="">
              {replay?.active && effectiveAsOf ? `⏪ Replay PIT (${effectiveAsOf})` : 'Mới nhất (Live)'}
            </option>
            {yumekoAsOf && !asOfDates.includes(yumekoAsOf) && (
              <option value={yumekoAsOf}>{yumekoAsOf} (Khóa PIT)</option>
            )}
            {asOfDates.slice(0, 20).map((d) => (
              <option key={d} value={d}>
                {d}
              </option>
            ))}
          </select>
        </label>

        <button
          type="button"
          disabled={exportingKt01}
          onClick={() => void exportActiveKt01Verdict(true)}
          className="inline-flex items-center gap-1 min-w-[26px] min-h-[26px] px-[7px] py-0 rounded font-semibold border-0 cursor-pointer text-white bg-[#2962FF] hover:bg-[#1E53E5] disabled:opacity-60 whitespace-nowrap"
          style={{ height: 26 }}
          title="Đánh giá & xuất gói bằng chứng kỹ thuật KT01 (JSON + Markdown có SHA-256) trả về Yumeko / agy acp"
        >
          {exportingKt01 ? <CheckCircle2 className="w-3 h-3 shrink-0" /> : <FileCheck2 className="w-3 h-3 shrink-0" />}
          <span>{exportingKt01 ? 'Đang xuất...' : 'Lưu KT01'}</span>
        </button>
      </div>
    </div>
  )
}
