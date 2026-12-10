# SỔ CÁI THEO DÕI TIẾN ĐỘ & NGHIỆM THU TỰ ĐỘNG CHẾ ĐỘ `/goal` (`SUMI v3.2 UNIFIED QMV × MEDIO × NUKIDA + SUMI AGENT`)

> **Quy tắc vận hành dành cho AI Agent trong phiên `/goal`:**
> - Tệp này là **Nguồn Sự Thật Tiến Độ Duy Nhất (`Persistent Execution Ledger`)** xuyên suốt phiên chạy tự động `/goal` (bảo toàn trạng thái ngay cả khi hệ thống tự động nén ngữ cảnh `context compaction`).
> - Ngay khi hoàn thành và kiểm thử xanh mỗi Phase / Milestone dưới đây, **BẮT BUỘC cập nhật `[ ]` $\rightarrow$ `[x]` kèm ghi chú ngắn kết quả test** vào tệp này trước khi chuyển sang Milestone kế tiếp.
> - **KHÔNG ĐƯỢC DỪNG PHIÊN LÀM VIỆC** cho tới khi **100% các mục từ `Phase 0` đến `Final Gate`** đều đạt `[x]` thực chất (không `TODO`, không `unimplemented!()`, không mock giả lập hời hợt).

---

## PHASE 0 — KHẢO SÁT `SUMI v3.1.0` & ĐẶC TẢ KỸ THUẬT CHI TIẾT (`TECH SPEC`)
- [x] Đọc đầy đủ bộ tài liệu gốc tại `docs/qmv_research/00..10*.md` và quy tắc bảo mật tại `AGENTS.md`.
- [x] Khảo sát kiến trúc thực tế của `Sumi v3.1.0` (`sumi-core`, `sumi-data`, `sumi-yumeko-bridge`, `sumi-cli`, `sumi-desktop`, `ui/src`) và tham chiếu Read-Only `yumeko-agent-acp` (`/Users/mizuhara/workspace/yumeko/crates/yumeko-agent-acp/src/lib.rs`).
- [x] Xuất bản tài liệu Đặc tả Kỹ thuật tổng thể tại `docs/specs/SUMI_UNIFIED_V3_2_TECH_SPEC.md` (Schema SQLite, Rust structs/traits, MCP schemas, Tauri IPC + `webFallback.ts`, UI architecture) và tự kiểm toán chéo với 13 bài test bất biến.

---

## MILESTONE M1 — HẠ TẦNG DỮ LIỆU BỔ SUNG & MỞ RỘNG `SUMI-YUMEKO-BRIDGE`
- [x] Kiểm tra & bổ sung cơ chế tự động đảm bảo chuỗi giá `Adjustment::Unadjusted` (`CafeF Raw`) được nạp song song với `Splits` trong `sumi_market.db` (phục vụ lọc mệnh giá thật cổ phiếu `Trà đá < 10.000đ` lịch sử).
- [x] Bổ sung lệnh/hàm `Pre-warm` tải & lưu đệm lịch sử đa khung (`5m, 15m, 30m, 1H, 1W`) cho rổ trọng điểm (`HOSE:VNINDEX`, `HOSE:VN30`, `HNX:VN30F1!`, `QMV60`) có cơ chế offline-safe graceful fallback.
- [x] Mở rộng `crates/sumi-yumeko-bridge` (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` tuyệt đối):
  - [x] Bộ tính tự động **Cổng `"Không được chết"` (5 tiêu chí an toàn tài chính)** & **`Beneish M-Score`** từ dữ liệu BCTC PIT của Yumeko (`fundamentals_pit` / `qmv_symbol_financials`).
  - [x] Bộ đọc đầy đủ bảng phân nhóm **`qmv_division_daily`** (>1.000 mã) phục vụ Ma trận 9 Quả Bóng & phân tầng `DT1/DT2/DT3/Trà đá`.
  - [x] Tiện ích đối chiếu & hiệu chỉnh tham số (`Blackbox Proxy Calibration`) giữa chuỗi `QmvStockBbPointDto` thật và `QMV_BLACKBOX_PROXY` của Sumi.
- [x] Cổng kiểm tra `M1`: `cargo test --workspace` & `cargo clippy --workspace --all-targets -- -D warnings` xanh 100% (0 cảnh báo; UI `typecheck` + `31/31` tests PASS).

---

## MILESTONE M2 — BỘ 07 CHỈ BÁO CẤP MÃ (`5 QMV + 2 PA`), HỒ SƠ `FOX DNA` & `QMV/PA CHART CO-PILOT`
- [x] Sửa lỗi nền trong `sumi-core::indicators::patterns` (`Trần cứng = +100`, `Sàn cứng = -100`, quy tắc nến `1/3` độc lập màu nến, lọc nhiễu vẽ nến `ATO 100 cổ`).
- [x] Triển khai 5 chỉ báo cấp cổ phiếu QMV nhân quả $O(N)$ trong `sumi-core`:
  - [x] `QMV_MERGED_VPA` (`qmv_vpa.rs`: bóng nến ghép động 2–3 phiên tại vùng đặc biệt, `SMA(Vol, 5)`, chuỗi `T+3`, `Kill Nến Đỏ/Xanh`, phủ định Upthrust 3 phiên, cảnh báo `Tiết cung -> Nổ Vol = Cây thông Noel` & `Đạp ga không chạy`).
  - [x] `QMV_ZONE_3TOUCH` (`qmv_zones.rs`: gọt râu hoảng loạn, đếm `Touch #1/#2/#3`, hợp lưu `MA/Fibo`, tính `causal_rr_ratio[t]`).
  - [x] `QMV_SMART_MONEY_CYCLE` (`qmv_cycle.rs`: máy trạng thái nhân quả sơ đồ nút `0..8` & 3 pha tâm lý, tách rõ `Hộp 2` vs `Hộp 7`).
  - [x] `QMV_REGIME_RIBBON_DIV` (`qmv_regime_div.rs`: tự động chuyển mạch `Trending vs Sideways`, khóa bán non `RSI > 70` khi Uptrend, `Weekly EMA200`, `BB(15, 2)` tụt dải lần 2, `CCI + SMA(CCI)` + phá trendline `RSI/CCI`, phân kỳ 3 đáy `MACD` & `Hidden Divergence`).
  - [x] `QMV_BLACKBOX_PROXY` (`proxy_bb.rs` v2: tách bất đối xứng `SP = TM - TS`, `TMC + TMA20 + TMA50`, `DSPI`, `MPICP`, khử 2 bẫy chuẩn hóa 50 phiên `Z50_Safe`, thang điểm `0–5★ + Tốt hơn/Ổn định/Kém hơn`, và nối vào fallback của `qmvRealIndicators.ts`).
- [x] Triển khai 2 chỉ báo Price Action nguyên bản nhân quả $O(N)$ trong `sumi-core`:
  - [x] `PA_MEDIO_KEYLEVEL_STRUCTURE` (`pa_medio.rs`: `Keylevel quan trọng`, 8 lọc nhiễu + lọc `GAP` lấp ngược ngay, `2-Bar True Break vs False Break`, tách `Sóng hồi` vs `Xu hướng hồi`, `CHoCH` kết thúc sóng hồi, hợp lưu kim cương `Đỉnh cũ == Fibo 0.5–0.618`, `No-Man's Land` & cảnh báo `Nghịch lý Trường hợp 4`).
  - [x] `PA_NUKIDA_123BO_ENGINE` (`pa_nukida.rs`: `CausalSwingBuffer` $O(1)$, `Vùng Mua/Bán` vs `Vùng Bò/Gấu`, `1 - 1' - 2 - 3 - Đường chạm ngang - BO` Long & Short, `Mô hình trong mô hình`, `Mô hình Ngón tay`, chấm điểm 13 yếu tố Nội/Ngoại + `VPA SMA5`, đo `Room-to-Left R`, cò `Early / Market / Limit` & hủy Limit `>= 1.5R`).
- [x] Xây dựng `sumi-core::fox_dna` (`FoxDnaProfiler`: phân lớp hành vi `DT1/2/3/Trà đá/Bo cung`, tỷ lệ Breakout thật vs Bull-trap `T+3`, phân phối `Max R (MFE)` chọn `Optimal Fixed R`, đường `MA`/dao động hợp vía nhất).
- [x] Đăng ký đủ các chỉ báo & overlays lên `KLineChart v10` (`ui/src/chart/indicators/`), tạo **04 `Chart Templates`** trên `TopHeader.tsx`, và tích hợp giao diện **`QMV/PA Co-Pilot & Fox DNA`** vào `RightWidgetBar.tsx` (tôn trọng tuyệt đối khóa cách ly `Blind Drill`!).
- [x] Cổng kiểm tra `M2`: Xanh 100% `TEST-QMV-CAUSAL-PREFIX`, `TEST-QMV-VN-LIMIT-CANDLE`, `TEST-QMV-Z50-DEAD-SPAN`, `TEST-PA-01-CAUSAL-PREFIX-NO-REPAINT`, `TEST-PA-02-MEDIO-GAP-AND-FALSE-BREAK-FILTER`, `TEST-PA-03-NUKIDA-123BO-GEOMETRY-AND-STALE-LIMIT` + `ui typecheck/test/build` (7/7 files, 34/34 tests PASS, 0 warnings).

---

## MILESTONE M3 — TRẠM RADAR TOP-DOWN, ĐỘ RỘNG `BB` & BÀN CỜ 9 QUẢ BÓNG
- [x] Triển khai `QMV_MARKET_BREADTH_BB` (`BBS20 / BBS50 / BBS200`, trần tỷ trọng `3/3..0/3`, cảnh báo bão hòa `BBS20 >= 80–85%` & bẫy phân phối hậu kiểm `BBS200 > 80%` kèm `BBS20` phân kỳ âm).
- [x] Triển khai `QMV_9BALL_ROTATION` (ma trận `3 Nhóm ngành × DT1/DT2/DT3` + ô `Trà đá`, gia tốc 5 phiên, Cảnh báo Đỉnh #1 `DT3 tăng nóng` & Báo động Đỏ #2 `"Đổi gác" DT3 -> DT1`) và hàm `detect_bo_cung_manipulation`.
- [x] Bổ sung bộ tín hiệu `qmv.v2.*` và `pa.*` vào `sumi-core::scanner::catalog` (nâng tổng danh mục lên `135` tín hiệu nhân quả).
- [x] Nâng cấp `StockScreenerTab.tsx`: Thanh Nhiệt kế Tổng vốn, Ma trận tương tác 9 Quả Bóng (click lọc tức thì), cột `0–5★ Tốt hơn/Kém hơn`, nhãn `Không được chết / M-Score` và công tắc `Ẩn mã Bo cung quay tay` (hoạt động nhân quả cả trong `Bar Replay` / `Dojo`).
- [x] Cổng kiểm tra `M3`: Xanh 100% `TEST-QMV-GUARD-CHANGE-CASH` + kiểm tra hiệu năng quét `< 25 ms` + `ui typecheck/test/build` (220/220 `sumi-core`, 35/35 UI tests PASS, 0 warnings).

---

## MILESTONE M4 — SỔ CÁI ĐA LÔ `T+2` & PHÁI SINH `T+0` 2 CHIỀU, 11 PLAYBOOK `S1..S11` & ĐẢO KHO 6 PHẦN
- [x] Nâng cấp `sumi-core::backtest` hỗ trợ:
  - [x] **Sổ cái Đa Lô `T+2` (`Per-Tranche T+2 Lot Ledger`):** Theo dõi `unlock_bar_abs` độc lập từng lô (`T+3` trước `29/08/2022`, `T+2` từ `29/08/2022`), khớp `ScaleIn (1/3–1/3–1/3)`, **`PartialExit` (`Cut 1/2` cứu hộ bán riêng các lô đã khả dụng)**, cổng trước lệnh **`RR > 1.0` (`InsufficientRewardRisk`)**, cắt lỗ thời gian **`T+3/T+4 Setup Time-Stop`**, và chặn lãi lai **`max(Medio Keylevel, 2/3 Sóng Parabolic)`**.
  - [x] **Trình mô phỏng Đảo Kho 6 Phần (`SixPartInventorySimulator`):** Kho lõi `4/6..5/6` + phần xoay vòng `1/6..2/6` bắt buộc cover đủ cổ phiếu khi chỉnh về hỗ trợ hoặc vượt cản retest thành công, đối chiếu trực tiếp với `Buy & Hold`.
  - [x] **Chế độ Phái sinh `VN30F1M` & Crypto `T+0` 2 Chiều (`TwoWayDerivativesEngine`):** Căn chỉnh đa khung nhân quả (`HTF` đã đóng), đánh `Long & Short`, hệ số nhân `100.000đ` (`VN30F`), định cỡ `1%–2% NAV` theo `1R`, tự dời `Breakeven` ở `+1R`, tự hủy `Limit` chạy xa `>= 1.5R`, cầu dao tâm lý `-2R/ngày`.
- [x] Cài đặt đầy đủ **11 Playbook chuẩn gốc (`S1..S8` QMV v2 + `S9` Medio Pullback End + `S10` QMV VPA × Nukida 123BO + `S11` Pure Medio/123BO Two-Way)**, bộ công tắc tách lớp `Ablation` và bảng phân phối `Max R (MFE)` tìm `Fixed R` tối ưu.
- [x] Nâng cấp `StrategyTesterTab.tsx` để cấu hình, chạy Backtest / `WFO 5-Fold` / `Monte Carlo` / `Ablation` / `Đảo kho 6 phần` và hiển thị chi tiết từng lô + bảng `Max R (MFE)`.
- [x] Cổng kiểm tra `M4`: Xanh 100% `TEST-QMV-TRANCHE-T2-CUT-HALF`, `TEST-QMV-RR-AND-TIMESTOP` + toàn bộ test workspace & UI (`222/222` `sumi-core`, `36/36` UI tests PASS, 0 warnings).

---

## MILESTONE M5 — `1-CLICK TRADE PLANNER`, NHẬT KÝ THỐNG KÊ NUKIDA & PHÒNG TẬP MÙ `TRADING DOJO`
- [x] Nâng cấp `TradePlannerModal.tsx` & liên kết khung vẽ `Long/Short R:R` $\leftrightarrow$ `PaperBrokerTab.tsx` $\leftrightarrow$ `Alerts`: tự động kiểm cổng `RR > 1.0`, chia 3 phiếu lệnh `1/3` chẵn lô `100` + chuông `T+3` cho Cổ phiếu cơ sở, hoặc tính số hợp đồng `1%–2% NAV` theo `1R` + nhắc `Breakeven +1R` cho `VN30F1M`/Crypto.
- [x] Nâng cấp Nhật ký giao dịch (`sumi-core::journal` + `PaperBrokerTab.tsx` + `workspace_db.rs`): lưu `NukidaFactorAuditRecord` (13 biến số Nội/Ngoại, `Early/Market/Limit`, `Max R` chạy trước `SL` cắt trần `10R`, và cờ **`is_rule_violation_quarantined` `"Vào sai quy tắc"`** tách biệt hoàn toàn khỏi hiệu suất phương pháp!), kèm bảng tính `Optimal Fixed R`.
- [x] Nâng cấp `ReplayControlBar.tsx` & `SessionDebriefModal.tsx` thành **`QMV/PA Trading Dojo`** hoàn chỉnh: Bộ đề thi tình huống lịch sử mù theo chủ đề (`Scenario Packs S1..S11`), chế độ Thống kê tĩnh (`Static Sample Tagging`), và **Giám khảo Chấm Điểm Kỷ Luật QMV/PA (`0–100đ`)**.
- [x] Cổng kiểm tra `M5`: Xanh 100% `TEST-PA-04-NUKIDA-QUARANTINE-STATS-SEPARATION` + kiểm tra cách ly chống lộ đề `Blind Drill` + `ui typecheck/test/build` (`224/224` `sumi-core`, `37/37` UI tests PASS, 0 warnings).

---

## MILESTONE M6 — `SUMI AGENT` CORE (`AGY ACP`, 12 CANONICAL SKILLS, MCP TOOLS & DRAWER `⌘J`)
- [x] Xây dựng crate `crates/sumi-agent-memory` (dùng `sumi_data::paths`, test trong `tempfile::TempDir`):
  - [x] Chỉ mục tìm kiếm toàn văn SQLite `FTS5` (`unicode61`) phủ trọn bộ `docs/qmv_research/01..10*.md`, `lecture_digests/01..15*.md` và `pa_digests/00..07*.md`.
  - [x] Gói `agent_pack/` hoàn chỉnh gồm `CONSTITUTION.md` (byte-stable), `TRADER_PROFILE.md`, 5 tệp `steering/` (`sector_bank_dt1.md`, `sector_bds_cyclical.md`, `tier_trada_penny.md`, `venue_vn30f_derivatives.md`, `mode_blind_dojo.md`), **đủ 12 `Canonical Skills` (`SKILL.md`)**, thư mục `skills/learned/` và sổ cái hoàn tác `.skill_ledger.jsonl` có băm `SHA-256`.
  - [x] Sổ cái Ký ức Kép chống du hành thời gian (`Decision -> Settled Outcome T+3/T+5/T+20 -> Lesson` lọc cứng `resolved_date <= as_of`).
- [x] Mở rộng MCP Server trong `crates/sumi-cli/src/mcp.rs` (hoặc module MCP dùng chung): **giữ tương thích ngược 100% cả 5 MCP tools `v3.1.0` hiện hữu**, đồng thời bổ sung trọn bộ 14 công cụ chuyên sâu `< 6 KB` của `Sumi Agent` (chẩn đoán hợp nhất `QMV + Medio + 123BO`, `Fox DNA`, xếp hạng chiến lược `S1..S11`, đề xuất & vẽ kịch bản lên biểu đồ, chạy Backtest/WFO/Ablation/MFE, bước Dojo, tra cứu FTS5/Skills/Memory).
- [x] Xây dựng crate `crates/sumi-agent-acp` kế thừa kiến trúc chuẩn `yumeko-agent-acp` / `OpenMausBot` (`PooledAgyAcpWorker` qua `stdio`, xóa 13 env API key ngoại lai để dùng `oauth-personal`, đa model + `thought_level`, `session/resume`, cô lập stream 0 bleed, `PermissionPolicy` Fail-Closed trả `reject_once`, cùng chế độ `Deterministic Offline Fallback` khi không có mạng/`agy`).
- [x] Tích hợp Tauri IPC commands vào `crates/sumi-desktop` và xây dựng giao diện **`Sumi Agent Co-Pilot Drawer` (`⌘J` / nút trên `TopHeader.tsx`)** có Action Chips vẽ trực tiếp `Keylevel Medio + 123BO + Khung R:R` lên `KLineViewport` và mở kết quả Backtest tại Dock.
- [x] Cổng kiểm tra `M6`: Xanh 100% `TEST-QMV-ACP-FAIL-CLOSED-POLICY`, `TEST-QMV-AGENT-PIT-MEMORY` + kiểm tra tương thích 5 MCP tools cũ + `ui typecheck/test/build`.

---

## MILESTONE M7 — TỰ THỰC HÀNH DOJO, ĐẤU TRƯỜNG `BẠN VS. SUMI AGENT` & TỰ TIẾN HÓA KỸ NĂNG QUA CỔNG `WFO`
- [x] Xây dựng vòng lặp **Tự Luyện Tập Mù (`Autonomous Dojo Sparring`)** cho `Sumi Agent` (giải các đề thi mù khóa cứng `<= cutoff`, tự chấm điểm `R-Multiple` & điểm kỷ luật `0–100đ`, tự viết bản kiểm điểm `Lesson Candidate` khi điểm `< 80` hoặc lỗ `> 1R`).
- [x] Xây dựng **Đấu trường Đối chiếu `Bạn vs. Sumi Agent` (`Co-Benchmark & Twin-Track Arena`)**:
  - [x] So sánh trực diện Chiến lược/Backtest của Người dùng vs Playbook của `Sumi Agent` dưới cùng điều kiện vốn/phí/thuế/`T+2` (có tách riêng các lệnh gắn cờ `"Vào sai quy tắc"` chuẩn Nukida).
  - [x] Giải song song cùng một đề thi mù `Dojo` và vẽ đè lệnh của Bạn cạnh lệnh của `Sumi Agent` trên cùng biểu đồ lịch sử.
- [x] Xây dựng **Cổng Phong Thần Kép cho `Learned Skills` (`Dual-Gate WFO Skill Promotion`)**: bắt buộc đính kèm bằng chứng kiểm định `WFO 5-Fold` (`N >= 30`, `WFE >= 50%`, không vi phạm `CONSTITUTION.md`), đưa vào hàng đợi chờ người dùng bấm `[Duyệt]` / `[Bác bỏ]` / `[Hoàn tác 1 chạm]` trên giao diện `Agent Lab & Brain`.
- [x] Cổng kiểm tra `M7`: Xanh 100% `TEST-QMV-SKILL-WFO-GATE` + toàn bộ kiểm thử E2E của `Sumi Agent` (`8/8` UI suites, `40/40` tests PASS, `vite build` 0 cảnh báo).

---

## CỔNG NGHIỆM THU CUỐI CÙNG (`FINAL HOLISTIC VERIFICATION GATE`)
- [x] Đủ **13/13 bài kiểm thử bất biến** (`6 QMV + 4 PA + 3 Agent`) đều tồn tại thực chất và PASS 100%.
- [x] Tuân thủ tuyệt đối `AGENTS.md`: 0 chỉnh sửa sang `yumeko` / `NotebookLM`, 0 truy cập `~/.config/sumi/*` hay `~/.config/yumeko/*` thật trong test, 0 `.github/workflows`, mọi kết nối SQLite Yumeko đều `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`.
- [x] Chạy xanh 100% không một cảnh báo trên cả 6 lệnh chuẩn của `Sumi`:
  1. `npm --prefix ui run typecheck` (`0` lỗi)
  2. `npm --prefix ui run test` (`8/8` files, `40/40` tests PASS)
  3. `npm --prefix ui run build` (`✓ built in 1.64s`, `0` cảnh báo)
  4. `cargo fmt --all -- --check` (`0` sai lệch định dạng)
  5. `cargo clippy --workspace --all-targets -- -D warnings` (`0` cảnh báo trên toàn bộ 7 crate `v3.2.0`)
  6. `cargo test --workspace` (`309/309` bài kiểm thử Rust PASS 100%)
- [x] Chạy kiểm chứng thực nghiệm đối chiếu trên dữ liệu thật `sumi_market.db` (`1.889.744` thanh nến `Splits + Unadjusted`, `empirical_real_sumi_market_db_end_to_end_verification_if_present` PASS trong `2.62s`, toàn bộ payload MCP `< 6 KB`) và ghi nhận tóm tắt kết quả nghiệm thu cuối cùng.
