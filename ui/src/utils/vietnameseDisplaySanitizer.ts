/**
 * Pure bottom-layer Display-Time Vietnamese Sanitizer (`0` upward imports, `100%` SSR-safe):
 * 1. `formatVietnameseEnumBadge`: translates raw Wyckoff / QMV / Co-Pilot / Yumeko `snake_case` and
 *    `UPPER_SNAKE_CASE` enum codes (`shakeout_stage_d`, `hold_core_favorable`, `trim_or_exit`, ...)
 *    into clean trader Vietnamese so raw `foo_bar_baz` codes never leak onto UI panels.
 * 2. `sanitizeAgentMarkdownForDisplay`: scrubs legacy internal JSON keys, `camelCase` flags, and
 *    raw enum constants stored in older SQLite `companion_chat_messages` rows before rendering in
 *    `FormattedAgentMarkdown`, while preserving stock tickers (`HOSE:FPT`, `VN30F1M`), technical
 *    indicator abbreviations (`SMA50`, `EMA20`, `RSI`, `MACD`, `VP60`, `VRVP`, `P/E`, `P/B`, `ROE`,
 *    `NAV`, `CAGR`, `WFO`, `WFE`), and GFM Markdown table pipes.
 */

const EXACT_ENUM_BADGE_MAP_VI: Readonly<Record<string, string>> = {
  // QMV VPA & Wyckoff Regime States (`QmvVpaRegimeStateTs`)
  shakeout_stage_d: 'Rũ bỏ Pha D',
  christmas_tree_climax: 'Cây thông Cao trào (Đỉnh)',
  tiet_cung2_a2: 'Tiết cung 2A-2',
  tiet_cung_2a2: 'Tiết cung 2A-2',
  stalling_high_vol: 'Chững đà Vol lớn',
  dist_on_way_down: 'Phân phối nhịp xuống',
  can_cung_exhaust: 'Cạn cung kiệt sức',
  healthy_absorption: 'Hấp thụ cung tốt',
  supply_dryup: 'Tiết cung',
  dry_up: 'Tiết cung',
  climax: 'Cao trào',
  selling_climax: 'Cao trào bán',
  buying_climax: 'Cao trào mua',
  spring: 'Rũ bỏ Spring',
  spring_test: 'Kiểm định Spring',
  upthrust: 'Bẫy tăng giả Upthrust',
  upthrust_after_distribution: 'Upthrust sau phân phối',
  utad: 'Upthrust sau phân phối',
  neutral: 'Trung tính',
  bullish: 'Tích cực',
  bearish: 'Tiêu cực',
  sideways: 'Đi ngang',
  uptrend: 'Xu hướng tăng',
  downtrend: 'Xu hướng giảm',
  recovery: 'Phục hồi',
  accumulation: 'Tích lũy',
  markup: 'Đẩy giá',
  distribution: 'Phân phối',
  markdown: 'Đè giá',
  stage_a: 'Pha A (Chặn đà rơi)',
  stage_b: 'Pha B (Xây nền tích lũy)',
  stage_c: 'Pha C (Rũ bỏ / Kiểm định)',
  stage_d: 'Pha D (Vào sóng xu hướng)',
  stage_e: 'Pha E (Bứt phá / Phân phối)',
  phase_1: 'Pha 1 · Phòng thủ 0-Slot',
  phase_2: 'Pha 2 · Thăm dò 2-Slot',
  phase_3: 'Pha 3 · Tấn công 4–6 Slot',
  phase_4: 'Pha 4 · Thu hẹp / Khóa lãi',
  phase_5: 'Pha 5 · Rút quân phòng thủ',

  // Yumeko Episodic Thesis, Portfolio & Weekly Plan Stances
  advisory_watch: 'Theo dõi quan sát',
  advisory_reduce: 'Khuyến nghị hạ tỷ trọng',
  advisory_trim: 'Khuyến nghị hạ tỷ trọng',
  advisory_buy: 'Khuyến nghị tích lũy',
  advisory_accumulate: 'Khuyến nghị tích lũy',
  advisory_hold: 'Khuyến nghị nắm giữ',
  advisory_avoid: 'Đứng ngoài quan sát',
  advisory_stand_aside: 'Đứng ngoài quan sát',
  advisory_exit: 'Khuyến nghị thoát vị thế',
  unrealized_pnl_percentage: '% Lãi/lỗ tạm tính',
  unrealized_pnl_pct: '% Lãi/lỗ tạm tính',
  unrealized_pnl_vnd: 'Lãi/lỗ tạm tính (VND)',
  unrealized_pnl: 'Lãi/lỗ tạm tính',
  realized_pnl_percentage: '% Lãi/lỗ đã chốt',
  realized_pnl_pct: '% Lãi/lỗ đã chốt',
  realized_pnl_vnd: 'Lãi/lỗ đã chốt (VND)',
  realized_pnl: 'Lãi/lỗ đã chốt',
  cost_basis: 'Giá vốn',
  market_value: 'Giá trị thị trường',
  portfolio_weight: 'Tỷ trọng danh mục',
  weight_pct: 'Tỷ trọng (%)',
  position_size: 'Quy mô vị thế',
  stop_loss: 'Cắt lỗ SL',
  take_profit: 'Chốt lời TP',
  target_price: 'Giá mục tiêu',
  entry_price: 'Giá vào',
  risk_reward: 'Tỷ lệ R:R',
  hold_core_favorable: 'Nắm giữ cốt lõi',
  hold_core: 'Nắm giữ cốt lõi',
  hold_favorable: 'Nắm giữ thuận lợi',
  hold_watch: 'Nắm giữ quan sát',
  hold_tight_sl: 'Nắm giữ khóa chặt SL',
  trailing_hold: 'Nắm giữ dời SL',
  keep_holding: 'Nắm giữ',
  hold: 'Nắm giữ',
  trim_or_exit: 'Canh hạ / Thoát',
  trim_exit: 'Canh hạ / Thoát',
  sell_or_exit: 'Canh hạ / Thoát',
  exit: 'Thoát vị thế',
  exit_all: 'Thoát toàn bộ',
  partial_trim: 'Hạ tỷ trọng từng phần',
  defensive_trim: 'Phòng thủ hạ tỷ trọng',
  reduce: 'Hạ tỷ trọng',
  trim: 'Hạ tỷ trọng',
  scale_down: 'Hạ tỷ trọng',
  buy_on_pullback: 'Canh mua nhịp rũ',
  pullback_buy: 'Canh mua nhịp rũ',
  second_touch_buy: 'Canh mua chạm 2',
  second_touch: 'Canh mua chạm 2',
  flip_zone_touch2: 'Canh mua chạm 2',
  accumulate: 'Tích lũy',
  accumulate_on_dip: 'Tích lũy nhịp chỉnh',
  scale_in: 'Tích lũy từng phần',
  add_on_pullback: 'Gia tăng nhịp rũ',
  rebalance_t0: 'Lướt T0 hạ giá vốn',
  t0_rebalance: 'Lướt T0 hạ giá vốn',
  leader_dt1: 'Dẫn dắt DT1',
  dt1_leader: 'Dẫn dắt DT1',
  rotate_in: 'Đón sóng xoay ngành',
  rotation_target: 'Đón sóng xoay ngành',
  hedge_short: 'Phòng vệ Short',
  watch: 'Quan sát',
  monitor: 'Quan sát',
  observe: 'Quan sát',
  wait: 'Quan sát chờ điểm',
  wait_pullback: 'Chờ nhịp hồi',
  wait_at_keylevel: 'Chờ tại vùng Keylevel',
  stand_aside: 'Đứng ngoài',
  stand_aside_or_reduce: 'Đứng ngoài / Hạ tỷ trọng',
  avoid: 'Đứng ngoài',
  veto: 'Chặn mua',
  do_not_buy: 'Đứng ngoài',
  forbid_buy: 'Đứng ngoài',
  cash_defense: 'Phòng thủ tiền mặt',
  defensive: 'Phòng thủ',

  // Co-Pilot Action Stances, Playbooks, Guard Severities & Shield Tiers
  strong_trigger: 'Điểm kích hoạt mạnh',
  diamond_trigger: 'Điểm mua Hợp lưu Kim cương',
  short_trigger_s11: 'Tín hiệu Short S11',
  defense_s8: 'Phòng thủ S8',
  hard_veto: 'Chặn mua (Hard Veto)',
  high_risk_deja_vu: 'Rủi ro lặp vết xe đổ',
  soft_warn: 'Lưu ý rủi ro',
  warn: 'Lưu ý',
  caution: 'Thận trọng',
  clean: 'Sạch / An toàn',
  pass: 'Đạt chuẩn',
  reject: 'Chưa đạt',
  insufficient_data: 'Chưa đủ BCTC 3 bảng',
  exempt_financial: 'Miễn trừ Tài chính',
  action_breach_sl: 'Tầng 1 · Chạm mốc cắt lỗ SL',
  action_overweight_trim: 'Tầng 2 · Vượt trần tỷ trọng',
  action_profit_lock: 'Tầng 3 · Khóa lãi bảo vệ thành quả',
  action_hold_or_t2_locked: 'Tầng 4 · Nắm giữ / Chờ hàng T+2.5',
  trigger_m2_breakout_lvn: 'M2 · Vượt cản LVN',
  trigger_m3_flip_retest: 'M3 · Retest Tiết cung',
  watch_m1_support: 'Nền M1 · Quan sát',

  // Macro & Price Adjustment Slugs
  node6_breakdown: 'Gãy nền Nút 6',
  node7_bear: 'Đè giá Nút 7',
  node7_markdown: 'Đè giá Nút 7',
  node8_capitulation: 'Hoảng loạn Nút 8',
  bb15_dip2_buy: 'Điểm mua rũ nhịp 2',
  tien_khoe: 'Tiền khỏe',
  tienkhoe: 'Tiền khỏe',
  tien_duy_tri: 'Tiền duy trì',
  tienduytri: 'Tiền duy trì',
  tien_bao_hoa: 'Tiền bão hòa',
  tienbaohoa: 'Tiền bão hòa',
  tien_yeu: 'Tiền yếu',
  tienyeu: 'Tiền yếu',
  vnindex_below_sma50: 'VNINDEX dưới SMA50',
  vnindex_bear_defense: 'VNINDEX pha phòng thủ',
  vnindex_uptrend: 'VNINDEX xu hướng tăng',
  splits_vnd: 'Giá điều chỉnh (VND)',
  unadjusted_vnd: 'Giá gốc (VND)',
  qmv_real: 'QMV Gốc',
  local_proxy: 'BB Nội bộ',
  sumi_native_bb_v41: 'Sumi Native BB v4.1',
  money_in_today: 'Tiền vào hôm nay',
  tienvao_today: 'Tiền vào hôm nay',
  reversal_up_swing: 'Đảo chiều tăng',
  breakout_pivot: 'Vượt điểm xoay Pivot',
  pocket_pivot: 'Điểm mua sớm trong nền',
  tight_base: 'Nền giá siết chặt',
}

const PRESERVED_UPPER_CODES: ReadonlySet<string> = new Set([
  'HOSE',
  'HNX',
  'UPCOM',
  'VNINDEX',
  'VN30',
  'HNX30',
  'HNXINDEX',
  'UPCOMINDEX',
  'VN30F1M',
  'VN30F2M',
  'SMA20',
  'SMA50',
  'SMA200',
  'EMA10',
  'EMA20',
  'EMA50',
  'RSI',
  'RSI14',
  'MACD',
  'VP60',
  'VRVP',
  'FRVP',
  'VWAP',
  'AVWAP',
  'ATR',
  'ATR14',
  'ADX',
  'DMI',
  'OBV',
  'MFI',
  'CCI',
  'CVD',
  'TPO',
  'AFC',
  'ROE',
  'ROA',
  'EPS',
  'BVPS',
  'NAV',
  'WAC',
  'CAGR',
  'MAR',
  'WFO',
  'WFE',
  'OOS',
  'PIT',
  'BCTC',
  'QMV',
  'QMV30',
  'QMV60',
  'DT1',
  'DT2',
  'DT3',
  'DT4',
  'TMC',
  'TMA20',
  'TMA50',
  'DSPI',
  'MPICP',
  'EM03',
  'EM05',
  'BBS20',
  'BBS50',
  'BBS200',
  'BBM5',
  'BBM20',
  'MBZ',
  'RS20',
  'RS60',
  'POC',
  'VAH',
  'VAL',
  'HVN',
  'LVN',
  'VPA',
  'RRG',
  'KT01',
  'DM01',
  'DN01',
  'HP01',
  'VM01',
  'ICB',
  'ATO',
  'ATC',
  'LO',
  'MP',
  'SL',
  'TP',
  'TP1',
  'TP2',
  'BE',
  'LONG',
  'SHORT',
  'BUY',
  'SELL',
])

const SNAKE_TOKEN_WORD_VI: Readonly<Record<string, string>> = {
  advisory: 'Khuyến nghị',
  unrealized: 'tạm tính',
  realized: 'đã chốt',
  pnl: 'Lãi/lỗ',
  percentage: '(%)',
  pct: '(%)',
  cost: 'Giá vốn',
  basis: '',
  market: 'thị trường',
  value: 'giá trị',
  buy: 'mua',
  sell: 'bán',
  target: 'mục tiêu',
  entry: 'điểm vào',
  stop: 'cắt',
  loss: 'lỗ',
  price: 'giá',
  volume: 'khối lượng',
  ratio: 'tỷ lệ',
  score: 'điểm',
  signal: 'tín hiệu',
  status: 'trạng thái',
  regime: 'trạng thái',
  tier: 'tầng',
  guard: 'chốt chặn',
  alert: 'cảnh báo',
  hold: 'Nắm giữ',
  holding: 'Nắm giữ',
  core: 'cốt lõi',
  favorable: 'thuận lợi',
  shakeout: 'Rũ bỏ',
  stage: 'Pha',
  phase: 'Pha',
  trim: 'Hạ tỷ trọng',
  reduce: 'Hạ tỷ trọng',
  exit: 'Thoát',
  stand: 'Đứng',
  aside: 'ngoài',
  avoid: 'Đứng ngoài',
  veto: 'Chặn mua',
  watch: 'Quan sát',
  wait: 'Chờ',
  pullback: 'nhịp hồi',
  retest: 'kiểm định',
  breakout: 'bứt phá',
  accumulate: 'Tích lũy',
  accumulation: 'Tích lũy',
  distribution: 'Phân phối',
  markup: 'Đẩy giá',
  markdown: 'Đè giá',
  spring: 'Spring',
  upthrust: 'Upthrust',
  defense: 'Phòng thủ',
  defensive: 'Phòng thủ',
  bullish: 'tích cực',
  bearish: 'tiêu cực',
  neutral: 'Trung tính',
  strong: 'mạnh',
  weak: 'yếu',
  warning: 'Cảnh báo',
  risk: 'rủi ro',
  high: 'cao',
  low: 'thấp',
  clean: 'Sạch',
  locked: 'khóa',
  profit: 'lãi',
  lock: 'khóa',
  breach: 'vi phạm',
  overweight: 'quá tỷ trọng',
  support: 'hỗ trợ',
  resistance: 'kháng cự',
  trend: 'xu hướng',
  momentum: 'động lượng',
  flow: 'dòng tiền',
  foreign: 'khối ngoại',
  money: 'tiền',
  active: 'chủ động',
  reversal: 'đảo chiều',
  leader: 'dẫn dắt',
  sector: 'ngành',
  rotation: 'xoay ngành',
  breakdown: 'gãy nền',
  dip2: 'rũ nhịp 2',
  dip: 'nhịp rũ',
  stars: 'sao',
  close: 'đóng cửa',
  last: 'gần nhất',
}

function humanizeFallbackSnakeCodeVi(raw: string): string {
  const parts = raw
    .trim()
    .toLowerCase()
    .split(/[_\s-]+/)
    .filter(Boolean)
  if (parts.length === 0) return raw

  // Special Wyckoff `..._stage_a..e` / `..._phase_1..5` / `node0..8` awareness
  const translated: string[] = []
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i]!
    const nodeMatch = /^node([0-8])$/.exec(p)
    if (nodeMatch) {
      translated.push(`Nút ${nodeMatch[1]}`)
      continue
    }
    if ((p === 'stage' || p === 'phase') && i + 1 < parts.length && /^[a-e1-5]$/.test(parts[i + 1]!)) {
      translated.push(`Pha ${parts[i + 1]!.toUpperCase()}`)
      i += 1
      continue
    }
    const vi = SNAKE_TOKEN_WORD_VI[p]
    if (vi !== undefined) {
      if (vi) translated.push(vi)
    } else if (/^(s\d{1,2}|m\d{1,2}|t\d+|q[1-4]|dt[1-4])$/.test(p)) {
      translated.push(p.toUpperCase())
    } else {
      translated.push(p.charAt(0).toUpperCase() + p.slice(1))
    }
  }
  const joined = translated.join(' ').replace(/\s+/g, ' ').trim()
  return joined.charAt(0).toUpperCase() + joined.slice(1)
}

/**
 * Translates any Wyckoff / QMV / Co-Pilot / Yumeko `snake_case` or `UPPER_SNAKE_CASE` code into
 * natural trader Vietnamese while keeping already-localized Vietnamese labels and preserved short
 * market codes (`DT1`, `S10`, `QMV60`, `VN30F1M`) untouched.
 */
export function formatVietnameseEnumBadge(code: string | null | undefined): string {
  const trimmed = (code ?? '').trim()
  if (!trimmed) return '—'
  if (PRESERVED_UPPER_CODES.has(trimmed.toUpperCase())) {
    return trimmed
  }
  const normKey = trimmed.toLowerCase().replace(/[\s-]+/g, '_')
  const exact = EXACT_ENUM_BADGE_MAP_VI[normKey]
  if (exact) return exact

  // Already contains Vietnamese diacritics or spaces without underscores -> preserve as-is!
  if (/[^\x00-\x7F]/.test(trimmed) && !trimmed.includes('_')) {
    return trimmed
  }

  // Raw `snake_case` or `UPPER_SNAKE_CASE` identifier (`foo_bar_baz`)
  if (/^[A-Za-z0-9]+(?:_[A-Za-z0-9]+)+$/.test(trimmed)) {
    return humanizeFallbackSnakeCodeVi(trimmed)
  }

  return trimmed
}

const INTERNAL_KEY_LABELS_VI: Readonly<Record<string, string>> = {
  actionStance: 'Khuyến nghị hành động',
  action_stance: 'Khuyến nghị hành động',
  actionTier: 'Tầng xử lý danh mục',
  action_tier: 'Tầng xử lý danh mục',
  shieldStance: 'Trạng thái bảo vệ',
  shield_stance: 'Trạng thái bảo vệ',
  cashBufferOk: 'Đệm tiền mặt an toàn',
  cash_buffer_ok: 'Đệm tiền mặt an toàn',
  lockedT2Qty: 'KL chờ về T+2.5',
  locked_t2_qty: 'KL chờ về T+2.5',
  sellableQty: 'KL khả dụng',
  sellable_qty: 'KL khả dụng',
  candleLagsVnindex: 'Trạng thái đồng bộ nến với VNINDEX',
  candle_lags_vnindex: 'Trạng thái đồng bộ nến với VNINDEX',
  nineBallMaxHoldings: 'Trần số mã 9-Ball',
  nine_ball_max_holdings: 'Trần số mã 9-Ball',
  pullbackEndedTrigger: 'Tín hiệu kết thúc nhịp hồi',
  pullback_ended_trigger: 'Tín hiệu kết thúc nhịp hồi',
  recommendedStopLoss: 'Mốc cắt lỗ khuyến nghị',
  recommended_stop_loss: 'Mốc cắt lỗ khuyến nghị',
  recommendedEntry: 'Vùng giá vào khuyến nghị',
  recommended_entry: 'Vùng giá vào khuyến nghị',
  recommendedTargetHvn: 'Mục tiêu cản HVN',
  recommendedWaitPriceVnd: 'Vùng giá chờ mua hợp lý',
  stopLossKeylevelVnd: 'Mốc cắt lỗ Keylevel',
  exceedsMaxWeightCap: 'Vượt trần tỷ trọng tối đa',
  maxSymbolAllocationPct: 'Trần tỷ trọng mỗi mã (%)',
  currentSymbolWeightPct: 'Tỷ trọng hiện tại (%)',
  projectedSymbolWeightPct: 'Tỷ trọng dự kiến (%)',
  openHoldingsCount: 'Số mã đang nắm giữ',
  cashRatioPct: 'Tỷ lệ tiền mặt (%)',
  avgCostVnd: 'Giá vốn TB (VND)',
  marketPriceVnd: 'Thị giá (VND)',
  marketValueVnd: 'Giá trị vị thế (VND)',
  navWeightPct: 'Tỷ trọng NAV (%)',
  unrealizedPnlVnd: 'Lãi/Lỗ tạm tính (VND)',
  unrealizedPnlPct: 'Lãi/Lỗ tạm tính (%)',
  passedClean: 'Qua cổng tiền kiểm Deja-Vu',
  isRoundTripGiveback: 'Đi tàu lượn trả lại lãi',
  retailFomoVeto: 'Cảnh báo FOMO nhỏ lẻ',
  stealthAccumulation: 'Gom ngầm nền hẹp',
  thirdTouchWeakened: 'Chạm lần 3+ suy yếu',
  tier1OverallPass: 'Đạt Tầng 1 Dòng tiền',
  legARetestReady: 'Điểm mua Retest (M3)',
  legBBreakoutReady: 'Điểm mua Vượt cản (M2)',
  vpaClimaxWarning: 'Cảnh báo Cao trào VPA',
  veto3dayOrRr: 'Khóa kéo nóng 3 phiên / R:R thấp',
  advisoryOnly: 'Chế độ tham vấn',
  borrowedFromYumekoVault: 'Đồng bộ kho phiên Yumeko',
  vpaState: 'Trạng thái VPA',
  vpa_state: 'Trạng thái VPA',
  blackboxStars: 'Sao tín hiệu QMV',
  blackbox_stars: 'Sao tín hiệu QMV',
  bbStatus: 'Trạng thái dòng tiền',
  bb_status: 'Trạng thái dòng tiền',
  bb15Dip2Buy: 'Điểm mua rũ nhịp 2',
  bb15_dip2_buy: 'Điểm mua rũ nhịp 2',
  lastClose: 'Giá đóng cửa gần nhất',
  last_close: 'Giá đóng cửa gần nhất',
}

function formatBooleanForKeyVi(rawKey: string, boolVal: boolean): string {
  const k = rawKey.trim()
  if (k === 'cashBufferOk' || k === 'cash_buffer_ok') {
    return boolVal ? 'Đệm tiền mặt: Đạt chuẩn' : 'Đệm tiền mặt: Chưa đạt'
  }
  if (k === 'candleLagsVnindex' || k === 'candle_lags_vnindex') {
    return boolVal ? 'Nến mã đang trễ hơn VNINDEX' : 'Nến đồng bộ với VNINDEX'
  }
  if (k === 'exceedsMaxWeightCap') {
    return boolVal ? 'Vượt trần tỷ trọng: Có' : 'Vượt trần tỷ trọng: Không'
  }
  if (k === 'passedClean') {
    return boolVal ? 'Cổng tiền kiểm: An toàn' : 'Cổng tiền kiểm: Cần lưu ý'
  }
  if (k === 'pullbackEndedTrigger' || k === 'pullback_ended_trigger') {
    return boolVal ? 'Kết thúc nhịp hồi: Đã xác nhận' : 'Kết thúc nhịp hồi: Chưa xác nhận'
  }
  const label = INTERNAL_KEY_LABELS_VI[k]
  if (label) {
    return `${label}: ${boolVal ? 'Có' : 'Không'}`
  }
  return `${k}: ${boolVal ? 'Có' : 'Không'}`
}

const KNOWN_INTERNAL_KEYS_PATTERN = Object.keys(INTERNAL_KEY_LABELS_VI)
  .sort((a, b) => b.length - a.length)
  .join('|')

const KNOWN_ENUM_TOKENS_PATTERN = Object.keys(EXACT_ENUM_BADGE_MAP_VI)
  .filter((k) => k.includes('_') || k === 'hard_veto' || k === 'soft_warn')
  .sort((a, b) => b.length - a.length)
  .map((k) => k.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
  .join('|')

const KEY_BOOL_RE = new RegExp(
  `\`?\\b(${KNOWN_INTERNAL_KEYS_PATTERN})\\b\`?\\s*[:=]\\s*\`?\\b(true|false)\\b\`?`,
  'g',
)

const KEY_ENUM_OR_VAL_RE = new RegExp(
  `\`?\\b(${KNOWN_INTERNAL_KEYS_PATTERN})\\b\`?\\s*[:=]\\s*\`?([A-Za-z0-9_.-]+)?\`?`,
  'g',
)

const STANDALONE_KNOWN_KEY_RE = new RegExp(
  `\`?\\b(${KNOWN_INTERNAL_KEYS_PATTERN})\\b\`?`,
  'g',
)

const STANDALONE_KNOWN_ENUM_RE = new RegExp(
  `\`?\\b(${KNOWN_ENUM_TOKENS_PATTERN})\\b\`?`,
  'gi',
)

/**
 * Scrubs raw internal developer identifiers, JSON keys, boolean assignments, and enum slugs from
 * legacy SQLite chat markdown at display time (`FormattedAgentMarkdown`), while strictly preserving
 * stock tickers (`HOSE:FPT`, `VN30F1M`), technical indicators (`SMA50`, `RSI`, `VP60`, `P/E`), and
 * GFM Markdown table structure (`| ... |`).
 */
export function sanitizeAgentMarkdownForDisplay(raw: string): string {
  if (!raw) return ''
  let out = raw

  // 1. Replace `knownKey: true/false` or `knownKey = true/false` (including optional backticks)
  out = out.replace(KEY_BOOL_RE, (_m, key: string, boolStr: string) =>
    formatBooleanForKeyVi(key, boolStr.toLowerCase() === 'true'),
  )

  // 2. Replace `knownKey: VALUE` or `knownKey = VALUE` (including trailing `nineBallMaxHoldings =`)
  out = out.replace(KEY_ENUM_OR_VAL_RE, (_m, key: string, rawVal?: string) => {
    const label = INTERNAL_KEY_LABELS_VI[key] ?? key
    if (!rawVal) {
      return `${label}:`
    }
    if (rawVal === 'true' || rawVal === 'false') {
      return formatBooleanForKeyVi(key, rawVal === 'true')
    }
    const localizedVal = formatVietnameseEnumBadge(rawVal)
    return `${label}: ${localizedVal}`
  })

  // 3. Replace standalone known enum constants (`STAND_ASIDE_OR_REDUCE`, `vnindex_below_sma50`,
  //    `ACTION_BREACH_SL`, `DEFENSE_S8`, `shakeout_stage_d`, `hold_core_favorable`, etc.)
  out = out.replace(STANDALONE_KNOWN_ENUM_RE, (fullMatch, token: string) => {
    if (PRESERVED_UPPER_CODES.has(token.toUpperCase())) {
      return fullMatch
    }
    const mapped = EXACT_ENUM_BADGE_MAP_VI[token.toLowerCase()]
    return mapped ?? fullMatch
  })

  // 4. Replace any remaining standalone known internal camelCase field names (`lockedT2Qty`, `cashBufferOk`, ...)
  out = out.replace(STANDALONE_KNOWN_KEY_RE, (_m, key: string) => INTERNAL_KEY_LABELS_VI[key] ?? key)

  // 5. Generic fallback for unknown internal `camelCaseFlag = true/false`
  out = out.replace(
    /`?\b([a-z][a-z0-9]+(?:[A-Z][a-z0-9]+)+)\b`?\s*[:=]\s*`?\b(true|false)\b`?/g,
    (_m, camelKey: string, boolStr: string) => {
      const label = INTERNAL_KEY_LABELS_VI[camelKey] ?? camelKey
      return `${label}: ${boolStr === 'true' ? 'Có' : 'Không'}`
    },
  )

  // 6. Legacy UI & PIT phrasing polish (`Tại Dock Dưới` -> `Tại Phòng Lab`, `as_of:` / `asOf:` -> `Mốc PIT:`)
  out = out.replace(/Tại Dock Dưới/gi, 'Tại Phòng Lab')
  out = out.replace(/`?\b(?:prior_as_of|priorAsOf)\b`?\s*[:=]\s*/gi, 'Mốc PIT trước: ')
  out = out.replace(/`?\b(?:as_of|asOf)\b`?\s*[:=]\s*/gi, 'Mốc PIT: ')

  // 7. Safe prose catch-all for any remaining lowercase/digit-bearing `snake_case` identifier (`node6_breakdown`, `bb15_dip2_buy`, etc.),
  //    skipping URL paths (`/foo_bar`) and filenames with extensions (`sumi_market.db`, `*.sqlite`, `*.json`).
  out = out.replace(
    /(^|[^A-Za-z0-9_./:-])`?([a-z][a-z0-9]{1,}_[a-z0-9_]{2,})`?(?![A-Za-z0-9_]|(?:\.(?:db|sqlite|sqlite3|json|md|csv|rs|ts|tsx|js|html|png|pdf|toml|sh|ps1)\b))/g,
    (full, prefix: string, snakeToken: string) => {
      if (PRESERVED_UPPER_CODES.has(snakeToken.toUpperCase())) {
        return full
      }
      return `${prefix}${formatVietnameseEnumBadge(snakeToken)}`
    },
  )

  return out
}
