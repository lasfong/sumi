# ĐẶC TẢ KỸ THUẬT TỔNG THỂ HỆ THỐNG `SUMI v3.2 UNIFIED TRADING WORKSTATION + SUMI AGENT`
**(`QMV Flow/VPA × Medio Important Keylevel × Nukida 123BO × Antigravity ACP`)**

- **Mã tài liệu:** `SUMI-UNIFIED-V3.2-TECH-SPEC`
- **Phiên bản nền tảng:** Nâng cấp trực tiếp từ `Sumi v3.1.0` (`Pure Rust + Tauri v2 + KLineChart v10.1.1`) lên `v3.2.0`
- **Phạm vi thực thi:** Toàn trình `Phase 0 -> Milestones M1..M7 -> Final Holistic Verification Gate`

---

## 1. BẤT BIẾN AN NINH, NHÂN QUẢ & TƯƠNG THÍCH NGƯỢC (`NON-NEGOTIABLE INVARIANTS`)

1. **Ranh giới Bảo mật Chủ sở hữu (`AGENTS.md`):**
   - Tuyệt đối không truy cập Portainer, SSH, VPS, Cloudflare R2 hay gọi live endpoints `*.hieupb.io.vn`.
   - Tuyệt đối không tạo `.github/workflows`.
   - Tuyệt đối không đọc, in, log hay commit `.env`, `secrets/`, `alerts_secrets.json`, hoặc bất kỳ file thật nào trong `~/.config/sumi/*` và `~/.config/yumeko/*`. Toàn bộ kiểm thử của `sumi-desktop`, `sumi-yumeko-bridge`, `sumi-agent-memory`, `sumi-agent-acp` và `sumi-cli` bắt buộc chạy trong `tempfile::TempDir` cô lập.
   - Tuyệt đối Read-Only với SQLite của Yumeko (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` + `PRAGMA query_only = ON` + `PRAGMA trusted_schema = OFF`), đi kèm **Graceful Standalone Fallback** khi máy không cài Yumeko.
2. **Tương thích Ngược 100% với `Sumi v3.1.0`:**
   - Mở rộng trực tiếp `crates/sumi-yumeko-bridge` (không nhân bản sang `sumi-data`).
   - Giữ nguyên 100% tên, input schema và cấu trúc output của 5 MCP tools `v3.1.0` trong `crates/sumi-cli/src/mcp.rs`: `sumi_kt01_analyze_symbol`, `sumi_mtf_screen`, `sumi_run_backtest`, `sumi_market_breadth_rrg`, `sumi_export_kt01_verdict`; đăng ký nối tiếp 14 MCP tools chuyên sâu `< 6 KB` của `Sumi Agent` (tổng 19 tools).
   - Đường dẫn đa nền tảng luôn đi qua `sumi_data::paths::{sumi_config_dir, sumi_data_dir, yumeko_config_dir, yumeko_data_dir}`.
3. **Nhân quả Tuyệt đối (`DEF-001` / `Causal <= t`) & Khóa Cách ly `True Blind Replay Drill`:**
   - `crates/sumi-core` thuần tính toán `f64`/`i64` (`wasm32-unknown-unknown`-clean, không I/O, không SQLite, không `tokio`), độ phức tạp $O(N)$.
   - Mọi phép tính trên `candles[..=t]` khớp từng bit (`bit-exact`) với phần tử `t` khi tính trên `candles[..N]` ($\forall t < N$).
   - Khi `replay.blind_drill` bật và `!revealed`, toàn bộ panel mới (`QMV/PA Co-Pilot`, `Fox DNA`, `9-Ball Radar`, `Trade Planner`, `Sumi Agent Drawer`) bắt buộc ẩn mã thật (`alias_code`), ẩn ngày/năm thật, khóa truy vấn cơ bản Yumeko, chỉ tính trên dữ liệu nhân quả `<= cutoff`, và đính kèm `steering/mode_blind_dojo.md`.

---

## 2. KIẾN TRÚC WORKSPACE CRATES (`SUMI v3.2.0`)

```text
/Users/mizuhara/workspace/sumi/
├── agent_pack/                   # Gói tri thức gốc nhúng & đồng bộ sang <SUMI_DATA_DIR>/agent_brain/
│   ├── CONSTITUTION.md           # Hiến pháp bất biến QMV × Medio × Nukida (Byte-Stable System Prompt)
│   ├── TRADER_PROFILE.md         # Khẩu vị rủi ro & rổ mã sở trường của chủ hệ thống
│   ├── steering/                 # 5 tệp Kiro-style Context-Matched Steering
│   └── skills/canonical/         # 12 gói SKILL.md chuẩn giáo trình QMV + Medio + Nukida
├── crates/
│   ├── sumi-core/                # 09 Custom Indicators, Fox DNA, 9-Ball, Per-Tranche T+2 & Two-Way T+0, S1..S11, Dojo, Nukida MFE/Quarantine
│   ├── sumi-data/                # SQLite OHLCV (Splits + Unadjusted Raw auto-ensure), Intraday/Weekly Pre-warm
│   ├── sumi-yumeko-bridge/       # Read-only Yumeko SQLite: Cổng "Không được chết" (5 tiêu chí), Beneish M-Score, qmv_division_daily (>1.000 mã), Proxy Calibration
│   ├── sumi-agent-memory/        # [MỚI] SQLite FTS5 unicode61, Progressive Skills + .skill_ledger.jsonl SHA-256, Bi-Temporal PIT Memory, WFO Skill Gate
│   ├── sumi-agent-acp/           # [MỚI] Pooled `agy acp` stdio worker, 13 scrubbed API keys, oauth-personal, Fail-Closed `reject_once`, Deterministic Offline Fallback
│   ├── sumi-cli/                 # Headless CLI (`sumi mcp` 5+14 tools, `sumi sync`, `sumi prewarm`)
│   └── sumi-desktop/             # Tauri v2 Commands (Co-Pilot, Radar, Strategy Lab v2, Dojo, Sumi Agent Drawer & Twin-Track Arena)
└── ui/                           # React 19 + TypeScript + KLineChart v10.1.1 + webFallback.ts đầy đủ
```

---

## 3. ĐẶC TẢ CƠ SỞ DỮ LIỆU SQLITE (`SCHEMAS`)

### 3.1. `sumi_market.db` (`crates/sumi-data`)
- Giữ nguyên `SCHEMA_VERSION = 3` (`bars`, `series_meta`, `symbols`, `fundamentals`, `symbol_quarterly_fundamentals`).
- **Đảm bảo chuỗi `Adjustment::Unadjusted` (`CafeF Raw`):**
  - Bổ sung `SqliteMarketStore::count_series_by_adjustment(adj: Adjustment) -> Result<usize>` và `CafeFImporter::ensure_raw_unadjusted_imported(dir, store) -> Result<Option<CafeFImportSummary>>`.
  - Khi `AppState::initialize` khởi động, nếu DB đã có `Adjustment::Splits` (`>= 100` mã) nhưng thiếu `Adjustment::Unadjusted` (`< 50` mã) và tìm thấy `CafeF.SolieuGD.Raw*.csv` trong `seed_candidate_roots()`, tự động nạp bổ sung riêng tệp `Raw` mà không ghi đè dữ liệu `Splits` mới hơn.
  - Bổ sung `SqliteMarketStore::load_vn_unadjusted_close_map(as_of_ms: Option<i64>) -> Result<HashMap<String, f64>>` phục vụ lọc mệnh giá thật cổ phiếu `Trà đá (< 10.000đ)` chuẩn PIT.

### 3.2. `sumi_workspace.db` (`crates/sumi-desktop/src/workspace_db.rs` — nâng lên `WORKSPACE_SCHEMA_VERSION = 8`)
Bổ sung tương thích tiến (`CREATE TABLE IF NOT EXISTS` + `ALTER TABLE` an toàn):
```sql
CREATE TABLE IF NOT EXISTS nukida_journal_audits (
    trade_id                     INTEGER NOT NULL,
    ticker                       TEXT    NOT NULL,
    internal_factor_bits         INTEGER NOT NULL DEFAULT 0,
    external_factor_bits         INTEGER NOT NULL DEFAULT 0,
    entry_execution_mode         TEXT    NOT NULL DEFAULT 'close_breakout',
    max_favorable_r_before_sl    REAL    NOT NULL DEFAULT 0.0,
    is_rule_violation_quarantined INTEGER NOT NULL DEFAULT 0,
    playbook_id                  TEXT    NOT NULL DEFAULT '',
    updated_at_ms                INTEGER NOT NULL,
    PRIMARY KEY (ticker, trade_id)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS dojo_completed_runs (
    run_id               TEXT    PRIMARY KEY,
    scenario_id          TEXT    NOT NULL,
    playbook_focus       TEXT    NOT NULL,
    actor                TEXT    NOT NULL, -- 'human' | 'sumi_agent'
    ticker               TEXT    NOT NULL,
    cut_date             TEXT    NOT NULL,
    net_r_multiple       REAL    NOT NULL,
    discipline_score     REAL    NOT NULL,
    quarantined_count    INTEGER NOT NULL DEFAULT 0,
    trades_json          TEXT    NOT NULL,
    scorecard_json       TEXT    NOT NULL,
    completed_at_ms      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dojo_static_samples (
    sample_id            TEXT    PRIMARY KEY,
    ticker               TEXT    NOT NULL,
    interval             TEXT    NOT NULL,
    signal_timestamp_ms  INTEGER NOT NULL,
    side                 TEXT    NOT NULL,
    internal_factor_bits INTEGER NOT NULL,
    external_factor_bits INTEGER NOT NULL,
    entry_execution_mode TEXT    NOT NULL,
    max_r_capped_10      REAL    NOT NULL,
    is_quarantined       INTEGER NOT NULL DEFAULT 0,
    note                 TEXT    NOT NULL DEFAULT '',
    created_at_ms        INTEGER NOT NULL
);
```

### 3.3. `<SUMI_DATA_DIR>/agent_brain/sumi_agent_memory.sqlite` (`crates/sumi-agent-memory`)
```sql
-- 1. Kho tri thức FTS5 unicode61 trên toàn bộ docs/qmv_research/ (01..10, lecture_digests/, pa_digests/)
CREATE TABLE IF NOT EXISTS knowledge_chunks (
    chunk_id      TEXT PRIMARY KEY,
    doc_path      TEXT NOT NULL,
    module_tag    TEXT NOT NULL, -- 'qmv_core' | 'qmv_strategy' | 'qmv_indicator' | 'pa_medio' | 'pa_nukida' | 'unified_pa'
    heading       TEXT NOT NULL,
    content       TEXT NOT NULL,
    content_sha256 TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS knowledge_chunks_fts USING fts5(
    chunk_id UNINDEXED,
    module_tag,
    heading,
    content,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- 2. Sổ cái Ký ức Kép chống du hành thời gian (Bi-Temporal PIT Memory: resolved_date <= as_of)
CREATE TABLE IF NOT EXISTS agent_decisions (
    decision_id     TEXT PRIMARY KEY,
    actor           TEXT NOT NULL, -- 'sumi_agent' | 'human'
    symbol          TEXT NOT NULL,
    interval        TEXT NOT NULL,
    decision_date   TEXT NOT NULL, -- YYYY-MM-DD
    strategy_id     TEXT NOT NULL,
    stance          TEXT NOT NULL, -- 'LONG' | 'SHORT' | 'WATCH' | 'AVOID' | 'EXIT'
    entry_price     REAL,
    stop_loss       REAL,
    target_price    REAL,
    thesis_summary  TEXT NOT NULL,
    fox_advocate    TEXT NOT NULL,
    created_at_ms   INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_settled_outcomes (
    outcome_id      TEXT PRIMARY KEY,
    decision_id     TEXT NOT NULL REFERENCES agent_decisions(decision_id),
    horizon_tag     TEXT NOT NULL, -- 'T+3' | 'T+5' | 'T+20' | 'DOJO_END'
    resolved_date   TEXT NOT NULL, -- YYYY-MM-DD (KHÓA CỨNG PIT: chỉ lộ diện khi resolved_date <= query_as_of!)
    realized_r      REAL NOT NULL,
    max_favorable_r REAL NOT NULL,
    max_adverse_r   REAL NOT NULL,
    discipline_score REAL NOT NULL,
    outcome_note    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_lessons (
    lesson_id       TEXT PRIMARY KEY,
    decision_id     TEXT,
    symbol          TEXT,
    pattern_tag     TEXT NOT NULL,
    created_date    TEXT NOT NULL,
    resolved_date   TEXT NOT NULL, -- YYYY-MM-DD (KHÓA CỨNG PIT: resolved_date <= query_as_of!)
    lesson_markdown TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'episodic' -- 'episodic' | 'candidate' | 'promoted' | 'rejected'
);

-- 3. Hàng đợi Phê duyệt Kỹ năng Thực nghiệm Đã Qua Cổng WFO (Dual-Gate Skill Promotion)
CREATE TABLE IF NOT EXISTS wfo_validation_runs (
    wfo_run_id          TEXT PRIMARY KEY,
    hypothesis_title    TEXT NOT NULL,
    playbook_id         TEXT NOT NULL,
    sample_trades       INTEGER NOT NULL,
    folds               INTEGER NOT NULL,
    wfe_pct             REAL NOT NULL,
    oos_profit_factor   REAL NOT NULL,
    oos_max_dd_pct      REAL NOT NULL,
    constitution_ok     INTEGER NOT NULL,
    passed_gate         INTEGER NOT NULL,
    evidence_json       TEXT NOT NULL,
    created_at_ms       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS skill_evolution_proposals (
    proposal_id         TEXT PRIMARY KEY,
    skill_name          TEXT NOT NULL,
    wfo_run_id          TEXT NOT NULL REFERENCES wfo_validation_runs(wfo_run_id),
    patch_markdown      TEXT NOT NULL,
    patch_sha256        TEXT NOT NULL,
    prev_sha256         TEXT,
    status              TEXT NOT NULL DEFAULT 'pending_human', -- 'pending_human' | 'approved' | 'rejected' | 'rolled_back'
    created_at_ms       INTEGER NOT NULL,
    reviewed_at_ms      INTEGER
);
```

---

## 4. ĐẶC TẢ CHI TIẾT CÁC MODULE RUST (`M1` $\rightarrow$ `M7`)

### 4.1. Milestone M1 — `sumi-data` & `sumi-yumeko-bridge`
1. **`sumi-data::prewarm` (`prewarm_priority_universe`):**
   - Hỗ trợ tải & lưu đệm lịch sử đa khung `["5m", "15m", "30m", "1h", "1W"]` cho rổ ưu tiên: `HOSE:VNINDEX`, `HOSE:VN30`, `HNX:VN30F1!`, và `QMV60_SYMBOLS`.
   - Tích hợp `TokenBucketRateLimiter`, tôn trọng `offline_mode = true` (trả về báo cáo `OfflineSkipped` 0 lỗi panic khi mất mạng), xuất `PrewarmReportDto`.
2. **Mở rộng `crates/sumi-yumeko-bridge` (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`):**
   - Hỗ trợ đọc kết hợp cả `yumeko-app.sqlite` và tùy chọn `qmv-shared.sqlite` (qua kết nối chỉ đọc độc lập, tuyệt đối không tạo view ghi hay migrate).
   - **`CorporateSafetyAuditDto` (Cổng `"Không được chết"` 5 tiêu chí + `Beneish M-Score`):**
     - 5 tiêu chí `"Không được chết"`: (1) Không lỗ ròng 2 năm liên tiếp (`net_income_loss_2y`); (2) Lỗ lũy kế $\le$ Vốn góp (`retained_deficit_gt_capital`); (3) VCSH $> 0$ (`negative_equity`); (4) Không thuộc diện cảnh báo/đình chỉ/chậm BCTC (`trading_restriction_flag`); (5) Không có ROE âm liên tục 5 năm (`roe_negative_5y`).
     - **`Beneish M-Score` 8 biến** (`DSRI`, `GMI`, `AQI`, `SGI`, `DEPI`, `SGAI`, `LVGI`, `TATA` từ `metrics_json` của `symbol_valuation_snapshots` / `doraemi_company_fundamentals`, hoặc xấp xỉ bảo thủ có gắn cờ `partial_inputs` khi chỉ có chỉ số tóm tắt):
       $$M = -4.84 + 0.920\,\text{DSRI} + 0.528\,\text{GMI} + 0.404\,\text{AQI} + 0.892\,\text{SGI} + 0.115\,\text{DEPI} - 0.172\,\text{SGAI} + 4.679\,\text{TATA} - 0.327\,\text{LVGI}$$
       Phân vùng: `Safe (< -2.22)`, `WatchZone (-2.22 ..= -1.78)`, `ManipulationRisk (> -1.78)`.
   - **`read_division_daily_map(as_of: Option<&str>) -> BridgeResult<HashMap<String, DivisionDailyDto>>`:** Giải mã toàn bộ bảng `division_current` (`> 1.000` mã) sang `QmvSectorGroup`, `QmvMoneyTier` (`DT1/DT2/DT3`) và cờ `is_tra_da_under_10k`.
   - **`calibrate_blackbox_proxy(symbol, ohlcv_bars, as_of) -> BridgeResult<BlackboxCalibrationReportDto>`:** Đối chiếu tương quan Pearson & độ đồng thuận pha `BB Status` giữa chuỗi `QmvStockBbPointDto` thật từ Yumeko và chuỗi `QMV_BLACKBOX_PROXY` v2 của `sumi-core`, gợi ý hệ số `demand_asymmetry` tối ưu.

### 4.2. Milestone M2 — 07 Chỉ báo Cấp Mã (`5 QMV + 2 PA`), `Fox DNA` & `QMV/PA Co-Pilot`
1. **Sửa lỗi nền `sumi-core::indicators::patterns`:**
   - Bổ sung `QmvCandleRule13Class` (`SolidBullCeiling`, `SolidBearFloor`, `OneThirdTopBull`, `OneThirdBottomBear`, `MarubozuBull`, `MarubozuBear`, `MidNeutralIgnore`, `DojiPin`) và hàm `classify_qmv_vn_candle(bar, prev_close, venue_limit_pct, vol_sma5)`:
     - Phiên khóa trần `O == H == L == C >= ref * (1 + band - tol)` $\rightarrow$ `structure_score = +100.0` (`SolidBullCeiling`).
     - Phiên khóa sàn `O == H == L == C <= ref * (1 - band + tol)` $\rightarrow$ `structure_score = -100.0` (`SolidBearFloor`).
     - Quy tắc `1/3`: `body_bot_pos >= 2/3` $\rightarrow$ `OneThirdTopBull` bất kể thân xanh hay đỏ; `body_top_pos <= 1/3` $\rightarrow$ `OneThirdBottomBear` bất kể thân xanh hay đỏ; thân trong `(1/3, 1/2)` với vị trí giữa $\rightarrow$ `MidNeutralIgnore`.
     - Lọc bẫy vẽ nến `ATO 100 cổ`: phát hiện mở cửa sát trần/sàn nhưng thanh khoản yếu và đóng cửa quay lại tham chiếu (`ato_paint_trap = true`).
2. **05 Chỉ báo QMV Cấp Mã (`crates/sumi-core/src/indicators/`):**
   - `qmv_vpa.rs` (`QMV_MERGED_VPA`): Ghép nến động `k in {1, 2, 3}` chỉ tại vùng đặc biệt (`GhostMergedCandle`), `SMA(Vol, 5)`, máy trạng thái VPA chuỗi `T+3` (`ChristmasTreeClimax`, `TietCung2A2`, `StallingHighVol`, `ShakeoutStageD`, `DistOnWayDown`, `CanCungExhaust`, `HealthyAbsorption`, `NormalPullback`), `Spring`, `Upthrust`, `UpthrustNegated3Bar`, `KillRed`, `KillGreen`.
   - `qmv_zones.rs` (`QMV_ZONE_3TOUCH`): Gọt râu hoảng loạn (`clip_panic_wicks`), gom cụm vùng ngang + `Đỉnh Tháng == Đỉnh Quý`, đếm chạm nhân quả `Touch #1/#2/#3`, hộp 3 độ nghiêng (`SlopeUpBearish`, `SlopeDownBullish`, `FlatCont12`, `FlatRev3`), `breakout_body_2_3`, chặn lãi `2/3` sóng và `causal_rr_ratio[t]`.
   - `qmv_cycle.rs` (`QMV_SMART_MONEY_CYCLE`): Sơ đồ nút nhân quả `0..8` (`Node0Accumulation` .. `Node8MarkdownPanic`, phân biệt chặt `Node2Reaccum` vs `Node7Redistrib` sau khi gãy nền `Node6`) & 5 pha `Cáo–Thỏ` + khoảng cách tới `Weekly EMA200`.
   - `qmv_regime_div.rs` (`QMV_REGIME_RIBBON_DIV`): Chuyển mạch tự động `TrendingUp / TrendingDown / SidewaysBox` (khóa bán non `RSI > 70` khi `TrendingUp`; tắt giao cắt `MA` khi `SidewaysBox`), `BB(15, 2.0)` 2nd band re-entry, `Ichimoku (6,18,36,18)` Bear-Trap/Bull-Trap & mỏng mây, `CCI(14) + SMA(CCI, 5)`, phá trendline trên `RSI/CCI`, phân kỳ 2–3 đáy `MACD` & 4 loại phân kỳ nhân quả (`C[t] > H[lowest_bar]` / `C[t] < L[highest_bar]`).
   - `proxy_bb.rs` v2 (`QMV_BLACKBOX_PROXY`): Giữ nguyên API v1 và mở rộng `QmvBlackboxBarV2` với `TMC`, `TMA20`, `TMA50`, `QmvBbStatus::{TienDuyTri, TienKhoe, TienBaoHoa, TienYeu}`, `SP = TM_norm - TS_norm`, `DSPI [-1, +1]`, `MPICP [0, 100]`, bộ giảm chấn `compute_damped_z50_horizon` (`Z50_Safe` chặn đứng `Dead-Amplitude Trap` & `High-Anchor Trap`), thang `0..=5★` + `StarMomentum::{TotHon, OnDinh, KemHon}`, và `BullishSignal 1..4` / `BearishSignal 1..3` (không có Bearish Signal 4).
3. **02 Chỉ báo Price Action Nguyên bản (`pa_medio.rs` & `pa_nukida.rs`):**
   - `pa_medio.rs` (`PA_MEDIO_KEYLEVEL_STRUCTURE`): Máy trạng thái $O(N)$ xác định `imp_keylevel` (`Đáy tạo Đỉnh cao nhất` / `Đỉnh tạo Đáy thấp nhất`), đủ 8 lọc nhiễu (Inside/Pause box, `2-Bar True Break vs False Break`, tách `Sóng hồi` vs `Xu hướng hồi` có `pullback_imp_keylevel`, bỏ giật nội bộ, lọc `GAP` lấp ngược ngay `filled_gap_noise`, mượn `SL`, hợp lưu kim cương `Đỉnh cũ == Fibo 0.5–0.618`), `pullback_ended_trigger`, `in_no_mans_land`, `late_trend_paradox_warning` (`impulse_leg_count >= 3`).
   - `pa_nukida.rs` (`PA_NUKIDA_123BO_ENGINE`): `CausalSwingBuffer` dung lượng hằng số $O(1)$, cập nhật `Vùng Bò/Gấu` vs `Vùng Mua/Bán`, dò mẫu hình `1 - 1' - 2 - 3 - Đường chạm ngang - BO` cả 2 chiều `Long & Short` (`|P1 - P2|/|P1 - P1'| <= 0.20`, `0.50 <= depth_3/depth_1p <= 1.00`, không đóng vượt `P1` trước `t`), `Nested 123BO`, `Finger Spire`, chấm điểm 13 yếu tố Nội/Ngoại + `VPA SMA5`, `room_to_opp_r`, 3 cò `Early / Market / Limit` và tự hủy Limit khi giá phóng `>= 1.5R` (`CancelledRunaway`) hoặc quá hạn nến (`CancelledStale`).
4. **Hồ sơ `Fox DNA` (`crates/sumi-core/src/fox_dna.rs`):**
   - `compute_fox_dna_profile(candles, vnindex_candles, unadjusted_close_opt)`: Phân lớp hành vi (`DT1 / DT2 / DT3 / TraDa / BoCungMM`), $\beta^+ / \beta^-$, tỷ lệ Breakout thật vs Bull-trap tại `T+3`, tần suất `Spring`, tỷ lệ nhiễu `ATO`, phân phối `Max R (MFE)` để chọn `Optimal Fixed R`, đường `MA` (`MA10/20/50`) đỡ giá chuẩn nhất và chỉ báo dao động hợp vía nhất (`RSI` vs `CCI` vs `MACD`).

### 4.3. Milestone M3 — Độ Rộng `BB`, Bàn Cờ 9 Quả Bóng & Lọc Bo Cung
- `scanner/qmv_breadth.rs` (`QMV_MARKET_BREADTH_BB`): Tính chuỗi lịch sử nhân quả `MBA`, `MBZ`, `BBA_M`, `BBS20 / BBS50 / BBS200`, `SentimentGauge`, `MarketExposureCeiling` (`3/3 = 100%`, `2/3 = 67%`, `1/3 = 33%`, `0/3 = 0%`), khóa về `0%` khi `BBS200 > 80%` kèm `BBS20` gãy phân kỳ âm hoặc có cờ `"Đổi gác"`.
- `scanner/qmv_9ball.rs` (`QMV_9BALL_ROTATION` & `detect_bo_cung_manipulation`): Ma trận `3 Nhóm ngành × DT1/DT2/DT3` + ô `Trà đá (< 10.000đ)`, gia tốc 5 phiên, `euphoria_peak_warning` (Đỉnh #1) và `guard_change_cash_alert` (Báo động Đỏ #2 `"Đổi gác" DT3 -> DT1`); hàm `detect_bo_cung_manipulation` (`CV_30(Volume) < 0.18` + râu đối xứng nhân tạo).
- Mở rộng `scanner/catalog.rs` thêm các tín hiệu nhân quả `qmv.v2.*` và `pa.*`.

### 4.4. Milestone M4 — Sổ Cái Đa Lô `T+2`, Phái Sinh `T+0` 2 Chiều, `S1..S11` & Đảo Kho 6 Phần
- Nâng cấp `sumi-core::backtest`:
  - `PositionTranche` & `PendingStrategyOrder`: Bổ sung `PendingStrategyOrder::PartialExit { sell_fraction_of_holdings, only_settled_lots, reason, signal_bar }` và `PendingStrategyOrder::LimitEntry { side, limit_price, cancel_runaway_price, expire_bar, stop_loss, one_r, signal_bar }`.
  - Cổng trước lệnh `min_pre_trade_rr` $\rightarrow$ từ chối với `UnfilledReason::InsufficientRewardRisk`.
  - Cắt lỗ thời gian `setup_time_stop_bars` (`T+3 / T+4`) $\rightarrow$ thoát với `BacktestExitReason::SetupExpiredTimeStop`.
  - Quy tắc cứu tài khoản `"Cắt 1/2"` (`cut_half_on_support_break`): Khi giữ $\ge 2$ lô mà đóng cửa gãy hỗ trợ, bán ngay các cổ phiếu đã mở khóa `T+2` (tương ứng `1/2` lượng đang giữ = Lô 1 đã về tài khoản) tại `Open[t+1]`, giữ nguyên lô chưa về theo đúng luật VSD.
  - Chặn lãi lai `HybridMedioQmvTrail`: `max(medio.imp_keylevel, QMV 2/3 parabolic lock)`.
  - `SixPartInventorySimulator` (`backtest/rebalance_6part.rs`): Mô phỏng kho lõi `4/6..5/6` + phần đảo `1/6..2/6`, bắt buộc cover đủ cổ phiếu khi chỉnh về hỗ trợ hoặc vượt đỉnh retest thành công, đối chiếu trực tiếp với `Buy & Hold`.
  - `TwoWayDerivativesEngine` (`S11`): Căn chỉnh đa khung nhân quả (`HTF` đã đóng hoàn toàn `htf_close_ts <= ltf_close_ts`), đánh `Long & Short` `T+0`, hệ số nhân `100.000đ` + bước giá `0.1` cho `HNX:VN30F1!`, định cỡ `1%–2% NAV` theo `1R`, tự kéo `Breakeven` ở `+1.0R`, tự hủy `Limit` chạy xa `>= 1.5R`, cầu dao tâm lý `-2R/ngày` & tối đa `3 lệnh/ngày`.
  - Đủ **11 Playbook (`S1..S11`)**, bộ công tắc tách lớp `AblationToggles`, và bảng `NukidaOptimalFixedRTable`.

### 4.5. Milestone M5 — `1-Click Trade Planner`, Nhật Ký Thống Kê Nukida & `Trading Dojo`
- `journal::planner`: Thích ứng tự động giữa Cổ phiếu cơ sở VN (cổng cứng `RR > 1.0`, chia 3 lô `1/3 – 1/3 – 1/3` làm tròn lô `100` cổ, nhắc lịch kiểm định `T+3`) và Phái sinh `VN30F1M` / Crypto `T+0` (Long/Short, tính số hợp đồng theo `1%–2% NAV` trên `1R`, mốc kéo `Breakeven +1R` & hủy `Limit >= 1.5R`).
- `journal::ledger`: Bổ sung `NukidaFactorAuditRecord` (`internal_factor_bits`, `external_factor_bits`, `entry_execution_mode`, `max_favorable_r_before_sl` trần `10.0R`, `is_rule_violation_quarantined: bool`) và hàm `compute_nukida_optimal_fixed_r_table` tách riêng hoàn toàn các lệnh gắn cờ `"Vào sai quy tắc"` sang `quarantined_summary`!
- `sumi-core::dojo`: Trình tạo đề thi lịch sử mù theo chủ đề (`Scenario Packs S1..S11`), chế độ Thống kê Tĩnh (`Static Sample Tagging`) và **Giám khảo Chấm Điểm Kỷ Luật QMV/PA (`0–100đ`)**.

### 4.6. Milestone M6 — `Sumi Agent` Core (`sumi-agent-memory`, `sumi-agent-acp`, 14 MCP Tools & Drawer `⌘J`)
1. **`crates/sumi-agent-memory`:**
   - Tự động khởi tạo `<SUMI_DATA_DIR>/agent_brain/` từ `agent_pack/` gốc (gồm `CONSTITUTION.md` byte-stable, `TRADER_PROFILE.md`, 5 tệp `steering/`, **12 `Canonical Skills`**, thư mục `skills/learned/`, `.skill_ledger.jsonl`).
   - Đánh chỉ mục toàn văn `FTS5 unicode61` toàn bộ tài liệu trong `docs/qmv_research/`.
   - Sổ cái Ký ức Kép PIT-gated: mọi truy vấn bài học/kết quả tại mốc `as_of` ép cứng `resolved_date <= as_of`.
2. **14 MCP Tools `< 6 KB` trong `crates/sumi-cli/src/mcp.rs` (bên cạnh 5 tools `v3.1.0` giữ nguyên):**
   1. `sumi_market_topdown_radar`
   2. `sumi_symbol_6step_diagnosis`
   3. `sumi_symbol_fox_dna`
   4. `sumi_screener_scan`
   5. `sumi_strategy_fit_ranker`
   6. `sumi_propose_trade_plan_overlay`
   7. `sumi_backtest_run`
   8. `sumi_wfo_and_ablation`
   9. `sumi_compare_with_user`
   10. `sumi_dojo_step_session`
   11. `sumi_knowledge_search`
   12. `sumi_skill_view`
   13. `sumi_memory_recall_and_record`
   14. `sumi_skill_propose_evolution`
   *(Mọi kết quả MCP tool đều được kiểm tra độ dài UTF-8 `< 6_144` bytes trước khi trả về).*
3. **`crates/sumi-agent-acp`:**
   - `PooledAgyAcpWorker` quản lý tiến trình `agy acp` qua `stdio`, xóa sạch 13 biến môi trường API key ngoại lai (`GEMINI_API_KEY`, `GOOGLE_API_KEY`, `GOOGLE_APPLICATION_CREDENTIALS`, `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_LOCATION`, `GOOGLE_CLOUD_QUOTA_PROJECT`, `GOOGLE_GENAI_USE_VERTEXAI`, `GCLOUD_PROJECT`, `CLOUDSDK_CORE_PROJECT`, `AGY_ACP_CCPA_PROJECT`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `VERTEX_API_KEY`), chỉ xác thực `oauth-personal`.
   - Hỗ trợ chọn model + `thought_level`, `session/resume`, cô lập stream theo phiên (`0` bleed), `PermissionPolicy::sumi_mcp_allowlist()` Fail-Closed luôn chọn `reject_once` khi từ chối tool lạ (tuyệt đối không gửi `cancelled` khi có tùy chọn từ chối).
   - `DeterministicOfflineAdvisor`: khi `offline_mode = true` hoặc máy chưa cài `agy`, tổng hợp trực tiếp bản phân tích chuẩn Tam Hợp `QMV × Medio × Nukida` + thẻ hành động `[📐 Vẽ Lên Biểu Đồ]` bằng Rust tất định trong `< 15 ms`!

### 4.7. Milestone M7 — Tự Thực Hành Dojo, Đấu Trường `Bạn vs. Sumi Agent` & Cổng Phong Thần `WFO`
- **Autonomous Dojo Sparring:** Vòng lặp Rust/Agent giải đề thi mù khóa cứng `<= cutoff`, nộp lệnh qua `TradingSession` riêng của Agent, chấm `R-Multiple` & điểm kỷ luật `0–100đ`, tự động sinh `Lesson Candidate` khi điểm `< 80` hoặc lỗ `> 1.0R`.
- **Twin-Track Arena (`Bạn vs. Sumi Agent`):**
  - *Strategy Benchmark Duel:* Đối chiếu trực diện kết quả Backtest của Người dùng vs Playbook của `Sumi Agent` trên cùng vốn/phí/thuế/`T+2` (tách riêng lệnh `"Vào sai quy tắc"`).
  - *Blind Dojo Duel:* Giải cùng một đề Dojo mù và trả về mảng tọa độ điểm vào/ra của cả hai bên để vẽ đè trực quan lên cùng `KLineViewport`.
- **Dual-Gate WFO Skill Promotion:** `propose_skill_evolution` kiểm tra cứng `wfo_run`: `sample_trades >= 30`, `wfe_pct >= 50.0`, `constitution_ok == true` (từ chối tuyệt đối mọi bản vá khuyên bỏ `Stop-Loss`, nhồi giá xuống hoặc mua full Chạm #1 Vol xả); lưu vào hàng đợi chờ người dùng bấm `[Duyệt]` / `[Bác bỏ]` / `[Hoàn tác 1 chạm]` qua `.skill_ledger.jsonl` có băm `SHA-256`.

---

## 5. BẢNG ĐỐI CHIẾU KIỂM TOÁN 13 BÀI KIỂM THỬ BẤT BIẾN (`13/13 INVARIANT TESTS`)

| STT | Mã Kiểm thử Bất biến | Crate / Module chứa Test | Nội dung Khẳng định Toán học & Nghiệp vụ (`Assertion`) |
| :---: | :--- | :--- | :--- |
| 1 | `TEST-QMV-CAUSAL-PREFIX` | `sumi-core::indicators` & `scanner` | Kết quả của cả 7 chỉ báo QMV trên `candles[..=t]` khớp từng bit (`bit-exact`) với phần tử `t` của `candles[..N]`. |
| 2 | `TEST-QMV-VN-LIMIT-CANDLE` | `sumi-core::indicators::patterns` | Nến khóa trần `O=H=L=C=Ceiling` trả `+100.0` (`SolidBullCeiling`), khóa sàn trả `-100.0` (`SolidBearFloor`), quy tắc `1/3` độc lập màu nến. |
| 3 | `TEST-QMV-Z50-DEAD-SPAN` | `sumi-core::indicators::proxy_bb` | Chuỗi 60 phiên lịm thanh khoản biên độ chết `[0.001, 0.003]` bị bộ giảm chấn ép `Z50_Safe < 60.0` và khóa `uon_len_t_plus = false`. |
| 4 | `TEST-QMV-TRANCHE-T2-CUT-HALF` | `sumi-core::backtest` | Lô 1 khớp ở `t=10` (mở khóa `t=12`), Lô 2 khớp ở `t=12` (mở khóa `t=14`); gãy hỗ trợ cuối `t=12` kích hoạt `"Cắt 1/2"` bán đúng Lô 1 tại `Open[13]`, giữ nguyên Lô 2 chờ về. |
| 5 | `TEST-QMV-RR-AND-TIMESTOP` | `sumi-core::backtest` | Tín hiệu mua có `causal_rr_ratio < 1.0` bị chặn với `UnfilledReason::InsufficientRewardRisk`; lệnh Breakout sau 4 phiên không vượt `Entry + 0.5*ATR` tự thoát `SetupExpiredTimeStop`. |
| 6 | `TEST-QMV-GUARD-CHANGE-CASH` | `sumi-core::scanner::qmv_9ball` & `qmv_breadth` | Khi `BBS200 > 80%` kèm `BBS20` phân kỳ âm hoặc bật cờ `"Đổi gác" DT3 -> DT1`, `MarketExposureCeiling` lập tức khóa về `0%`. |
| 7 | `TEST-PA-01-CAUSAL-PREFIX-NO-REPAINT` | `sumi-core::indicators` (`pa_medio`, `pa_nukida`) | `PA_MEDIO_KEYLEVEL_STRUCTURE` và `PA_NUKIDA_123BO_ENGINE` trên `candles[..=t]` khớp từng bit với phần tử `t` của `candles[..N]`, 0% repaint. |
| 8 | `TEST-PA-02-MEDIO-GAP-AND-FALSE-BREAK-FILTER` | `sumi-core::indicators::pa_medio` | Nhảy `GAP` giảm rồi hồi lấp ngay về `prev_close` bắn `filled_gap_noise = true`, không sinh `imp_keylevel` giả; nến đâm đỉnh rồi nến 2 đóng ngược vào trong bắn `false_break_trap = true` và giữ nguyên `imp_keylevel` cũ. |
| 9 | `TEST-PA-03-NUKIDA-123BO-GEOMETRY-AND-STALE-LIMIT` | `sumi-core::indicators::pa_nukida` | Từ chối 100% mẫu hình có `Điểm 3 < 50%` hoặc `> 100% Điểm 1'` hoặc `Điểm 2` đóng vượt `Điểm 1`; lệnh `Limit` treo tại `Đường chạm` tự chuyển sang `CancelledRunaway` ngay khi giá chưa khớp đã chạy `>= 1.5R`. |
| 10 | `TEST-PA-04-NUKIDA-QUARANTINE-STATS-SEPARATION` | `sumi-core::journal` & `dojo` | Lệnh gắn cờ `is_rule_violation_quarantined = true` (`"Vào sai quy tắc"`) tách hoàn toàn khỏi bảng `Max R (MFE)` và `Expectancy` của phương pháp. |
| 11 | `TEST-QMV-ACP-FAIL-CLOSED-POLICY` | `sumi-agent-acp` | Xóa đủ 13 env API key ngoại lai, bắt buộc `oauth-personal`, từ chối cờ `--yolo`/`--dangerously-skip-permissions`, cho phép `sumi_*` MCP tools và trả `reject-once` (không bao giờ trả `cancelled` khi có reject) cho `bash_exec`/fs tools. |
| 12 | `TEST-QMV-AGENT-PIT-MEMORY` | `sumi-agent-memory` | Truy vấn bài học/kết quả tại `as_of = "2024-06-01"` tuyệt đối chỉ trả bản ghi có `resolved_date <= "2024-06-01"`, chặn 100% bài học có `resolved_date = "2024-06-15"`. |
| 13 | `TEST-QMV-SKILL-WFO-GATE` | `sumi-agent-memory` | Từ chối mọi đề xuất `Learned Skill` có `sample_trades < 30`, `wfe_pct < 50.0`, hoặc vi phạm `CONSTITUTION.md`; chấp nhận đề xuất hợp lệ vào hàng đợi `pending_human` và hỗ trợ `approve -> rollback` khớp mã băm `SHA-256` trong `.skill_ledger.jsonl`. |
