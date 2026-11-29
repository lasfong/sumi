# PROMPT KIỂM TOÁN ĐỎ, SỬA DỨT ĐIỂM 07 LỖI NGHIỆP VỤ/KHỚP NỐI & NGHIỆM THU THỰC NGHIỆM 10 NĂM (`SUMI v3.2.1 QA HARDENING`)

> **Mục đích:** Sửa triệt để **07 lỗi logic học thuật, lệch dữ liệu thực nghiệm và đứt mạch khớp nối UI–ACP** được phát hiện qua phiên Kiểm toán Độc lập (Red-Team Forensic Audit) sau khi chạy `M1 -> M7`, đồng thời thiết lập **Bộ Kiểm Thử Thực Nghiệm Lịch Sử 10 Năm (`Golden Empirical Case Suite`)** để khóa chặt chất lượng `Sumi v3.2.1`.
> **Cách dùng:** Mở session mới (hoặc chạy tiếp với `/goal`), dán nội dung bên trong khối `markdown` dưới đây.

---

```markdown
Bạn đóng vai **Principal Quantitative QA Auditor, Chief Market Technician (QMV × Medio × Nukida) & Lead Rust/TypeScript Systems Engineer**.

Phiên triển khai `Sumi v3.2.0` (`M1 -> M7`) đã hoàn tất khung kiến trúc 7 crate và vượt qua các unit test giả lập, NHƯNG qua **Kiểm toán Mã nguồn & Bắn Thử Nghiệm Trực Tiếp Lên Dữ Liệu Thật `sumi_market.db` (`HOSE:SSI`, `HOSE:VCI`, `HOSE:FPT`, `VN30F1!`)**, chúng ta đã phát hiện **07 lỗi chất lượng thực chất về học thuật, tham số định lượng và khớp nối hệ thống**.

Nhiệm vụ của phiên `/goal` này là **sửa dứt điểm 100% cả 07 vấn đề dưới đây, bổ sung Bộ Kiểm Thử Thực Nghiệm Lịch Sử Thật (`Golden Empirical Suite`), và chỉ dừng lại khi mọi con số thực nghiệm trên dữ liệu thật đều chuẩn xác, hợp lý về mặt giao dịch học!**

Tuân thủ tuyệt đối mọi quy tắc bảo mật trong `/Users/mizuhara/workspace/sumi/AGENTS.md` (Read-Only với Yumeko SQLite, không đọc `~/.config/sumi/*` hay `~/.config/yumeko/*` thật, không tạo `.github/workflows`).

---

## DANH SÁCH 07 LỖI BẮT BUỘC SỬA TRIỆT ĐỂ

### 1. [FIX-01] Chặn Nghiêm Mâu Thuẫn Học Thuyết Trong `evaluate_qmv_pa_unified_diagnosis` & `agent_tools.rs` (Case thực tế: `HOSE:SSI`)
- **Lỗi hiện tại:** Trên `HOSE:SSI`, hệ thống nhận diện đúng `cycleNode = node7_redistrib` (*Hộp 7 Tái phân phối sau gãy nền 6*) và `paMedio.trend = downtrend` (`Close = 20,000 < impKeylevel = 21,600`), nhưng `actionStance` vẫn trả về `"ACCUMULATE_1_3"` (*Mua thăm dò 1/3 theo S9*) chỉ vì điểm Hộp đen ngắn hạn cao!
- **Yêu cầu sửa:**
  - Thiết lập **Cổng Chặn Cứng (`Hard Structural Veto`)**: Khi cổ phiếu cơ sở đang ở `Node 6 (Breakdown)`, `Node 7 (Re-distribution)` hoặc `Node 8 (Markdown)` — HOẶC `pa_medio.trend == Downtrend` mà chưa có tín hiệu bắt đáy đảo chiều hợp lệ `S2` (`Weekly EMA200 + Phân kỳ 3 đáy MACD / 2 đáy RSI + Kill Nến Đỏ`) — thì **TUYỆT ĐỐI CẤM** gán `actionStance` là Mua (`ACCUMULATE` / `BUY`); bắt buộc trả về `STAND_ASIDE_OR_REDUCE` (*Đứng ngoài / Canh hồi hạ tỷ trọng tránh bẫy Hộp 7*), trừ khi là tài sản `T+0` (`VN30F1M`/Crypto) thì chuyển sang canh `SHORT` theo `S11`.

### 2. [FIX-02] Sửa Tính Toán `Beta`, Phân Tầng `DT1/DT2/DT3` Trong `fox_dna.rs` & Ma Trận `9 Quả Bóng` (`qmv_9ball.rs`)
- **Lỗi hiện tại:**
  - Khi chạy `sumi_symbol_fox_dna("HOSE:VCI")`, cả `upsideBeta` lẫn `downsideBeta` đều bị kẹp ở `0.1` (do lệch đơn vị timestamp `seconds` vs `milliseconds` hoặc lệch ngày khi khớp chuỗi cổ phiếu với `HOSE:VNINDEX`), kéo theo phân loại nhầm `VCI` sang `dt3_speculative_high_beta` thay vì tra cứu chuẩn `qmv_universe::lookup_qmv_profile` + bảng `division_current` từ Yumeko Bridge!
  - Trên `sumi_market_topdown_radar`, ô `GROUP_1_DT1` đang xếp `TCH, HHV` làm leader thay vì đúng các mã Trụ/Ngân hàng `DT1` (`VCB, BID, CTG, TCB, MBB, ACB, HPG, FPT...`).
- **Yêu cầu sửa:**
  - Căn chỉnh ngày giao dịch (`UTC civil day = timestamp_sec / 86_400` đồng nhất đơn vị giữa `Candle` của cổ phiếu và `VNINDEX`) khi tính hồi quy `upside_beta` (những phiên `ret_vnindex > 0`) và `downside_beta` (những phiên `ret_vnindex < 0`); kiểm chứng thực tế trên `VCI / SSI` phải ra `beta ~ 1.3 – 2.0`, `VCB / GAS / REE` ra `beta ~ 0.6 – 1.1`.
  - Ưu tiên phân tầng `DT1 / DT2 / DT3` và `Sector Group 1/2/3` từ dữ liệu chuẩn `qmv_universe` + `Yumeko division_current` trước khi dùng heuristic thanh khoản, đảm bảo `9 Quả Bóng` phân đúng rổ mã chuẩn QMV 100%.

### 3. [FIX-03] Nâng Cấp Thực Chất Các Chiến Lược `S1..S8` Trong `backtest/engine.rs` & Chuẩn Hóa `sumi_strategy_fit_ranker` Trên Lịch Sử Dài Hạn (Case thực tế: `HOSE:FPT`)
- **Lỗi hiện tại:**
  - Trong `crates/sumi-core/src/backtest/engine.rs`, các preset `QmvSupportVpa..QmvMultiGateConfluence` (`S1..S6`) vẫn giữ nguyên code `v1` cũ: `QmvSafeBottomDiv` (`S2`, dòng `4064`) vẫn thoát non toàn bộ lệnh ngay khi `rsi >= 70.0` (vi phạm trực tiếp `GAP-B5`!), thiếu bệ đỡ `Weekly EMA200 + 3 Đáy MACD + Kill Nến Đỏ`; `QmvDualCycleFlow` vẫn đọc `z50_at` thô thay vì `z50_safe` đã khử bẫy `Z-50`; xác nhận khối lượng vẫn dùng `MA20` thay vì `SMA(Vol, 5)`.
  - Trong `sumi_strategy_fit_ranker`, cửa sổ dữ liệu bị cắt quá ngắn (`420` nến) và dùng cấu hình SL/TP mặc định cứng khiến cả 11 chiến lược chạy trên siêu cổ phiếu tăng trưởng `HOSE:FPT` đều ra lợi nhuận âm!
- **Yêu cầu sửa:**
  - Nâng cấp toàn bộ `S1..S8` trong `engine.rs` bám sát 100% đặc tả tại `docs/qmv_research/02_QMV_TRADING_STRATEGIES_PLAYBOOK.md` và `04_SUMI_GAP_ANALYSIS_AND_IMPLEMENTATION_ROADMAP.md`: bỏ hoàn toàn lệnh bán non `rsi >= 70.0` khi đang ở chế độ `TrendingUp`, dùng `z50_safe` của `QMV_BLACKBOX_PROXY` v2, dùng `SMA(Vol, 5)` + nến `1/3` / `>= 2/3` thân nến thực vượt hộp, bật chế độ chia vốn `3-Tranche (max_pyramiding = 3)`, `cut_half_rescue_on_support_break = true` và `Trailing Stop` theo `MA20/MA50/Kijun` hoặc `max(Medio Keylevel, 2/3 Sóng)`.
  - Mở rộng cửa sổ đánh giá của `sumi_strategy_fit_ranker` lên tối thiểu `1.500 – 2.500` phiên (`6–10 năm` lịch sử `1D`) để phản ánh đúng chu kỳ bò–gấu của từng mã. Kiểm chứng thực nghiệm trên `HOSE:FPT` (10 năm) các chiến lược xu hướng chủ lực (`S3 Ichimoku`, `S7/S9/S10`) bắt buộc phải bắt được sóng lớn với tổng lợi nhuận dương rõ rệt và `Profit Factor > 1.3`!

### 4. [FIX-04] Đảo Ngược Lại Đúng Học Thuyết Gốc Nukida Cho `"Mô Hình Ngón Tay"` (`Finger Pattern` — `pa_nukida.rs`)
- **Lỗi hiện tại:** Trong `crates/sumi-core/src/indicators/pa_nukida.rs` (`finger_spire_warning`), `"Mô hình Ngón tay"` đang bị hiểu sai thành một cây nến râu dài xấu làm trừ điểm xác suất!
- **Yêu cầu sửa:** Đọc kỹ Chương 8 (`Bài 20, 22, 24`) trong `docs/qmv_research/09_MEDIO_NUKIDA_COMPLETE_PRICE_ACTION_DOCTRINE.md` và Mục `2.2.2` & `2.6` trong `10_UNIFIED_QMV_PA_TRADING_SYSTEM_AND_SPECS.md`:
  - Tách bạch rõ **(a) `wick_sweep_penalty`** (nến quét râu dài hỗn loạn qua Đường chạm làm xấu mô hình — trừ điểm) với **(b) `is_finger_pattern: bool`** (**Độc chiêu `"Mô hình Ngón Tay / Tòa Tháp"`**: giá vọt tạo chóp tháp nhọn cực trị rồi lập tức sập/bật gắt tạo Sóng chủ đảo chiều mạnh + các nhịp sau quặp kết thành mô hình `123BO` nén chặt và còn khoảng trống `Room-to-Left >= 2.5R` — đây là **kịch bản cộng điểm xác suất cao DUY NHẤT được phép đánh đảo chiều ngược xu hướng cũ trong `S10 / S11`**!). Cập nhật đồng bộ cả `pa_nukida.rs`, `m4_unified.rs`, `qmvPaUnifiedIndicators.ts` và `SKILL.md`.

### 5. [FIX-05] Khớp Nối Thật 100% Cho `Sumi Agent` (`agy acp` + `sumi mcp` Binary Resolution + Minh Bạch Lỗi)
- **Lỗi hiện tại:**
  1. Trên `ui/src/components/SumiAgentDrawer.tsx`, `preferLiveAcp` đang mặc định `false` khiến người dùng mở `⌘J` chat chỉ nhận văn mẫu tĩnh từ Rust.
  2. Trong `crates/sumi-desktop/src/state.rs`, `PooledAgyAcpWorker` tìm `"sumi"` qua `PATH`, nên khi chạy `Sumi.app` hoặc `cargo tauri dev` (nơi binary `sumi` nằm cạnh `sumi-desktop` trong `target/debug` hoặc `target/release` chứ chưa copy vào `/usr/local/bin`), `agy acp` không khởi chạy được `sumi mcp`!
  3. Trong `crates/sumi-desktop/src/commands/agent.rs`, nếu `run_prompt_turn` gặp lỗi, nó âm thầm nuốt lỗi rơi về `deterministic_offline` mà không báo lý do, và đang cấm cứng `preferLiveAcp` khi bật `Blind Drill`.
- **Yêu cầu sửa:**
  - Trong `state.rs`, viết hàm `resolve_sumi_mcp_executable()` dò tìm chính xác theo thứ tự: biến môi trường `SUMI_CLI_BIN` $\rightarrow$ cùng thư mục với `std::env::current_exe()` (`sumi` / `sumi.exe`) $\rightarrow$ `target/release/sumi` & `target/debug/sumi` trong workspace $\rightarrow$ `PATH` hệ thống!
  - Trên `SumiAgentDrawer.tsx`, khi `status.agyProbe.available == true` và `!status.offlineMode`, bật mặc định **`preferLiveAcp = true`** (Chế độ AI Thật qua `agy acp`, hiển thị rõ huy hiệu `🟢 Live Antigravity ACP` vs `🟡 Offline Rust Engine`, và nếu ACP trả lỗi như hết phiên đăng nhập OAuth hoặc timeout thì hiện thông báo rõ ràng kèm bản phân tích dự phòng Rust chứ không giấu lỗi!).
  - Trong chế độ `Blind Drill` chưa lật mở: vẫn cho phép hỏi `agy acp` nhưng truyền `SUMI_BLIND_LOCK=1` (hoặc khóa không gắn MCP đọc DB thô, chỉ cung cấp gói JSON chẩn đoán đã ẩn mã `MÃ ẨN` + đính kèm `mode_blind_dojo.md`) để AI vẫn thảo luận Socratic thông minh mà 0% lộ tên mã!

### 6. [FIX-06] Đồng Bộ Hiển Thị Biểu Đồ `KLineChart` Với Động Cơ Rust & Vẽ Đầy Đủ `Ghost Merged Candle 2–3 Phiên`
- **Lỗi hiện tại:** Trong `ui/src/chart/indicators/qmvPaUnifiedIndicators.ts`, `QMV_MERGED_VPA` mới vẽ chữ `SPR / UT` trên khung Volume mà chưa vẽ hộp bóng mờ **Nến ghép động 2–3 phiên (`Ghost Merged Candle`)** trên khung giá khi giá chạm vùng đặc biệt, và `PA_NUKIDA_123BO` chưa hiển thị `Mô hình Ngón tay` / `Room-to-Left R` sát chuẩn Rust.
- **Yêu cầu sửa:** Bổ sung vẽ trực quan bóng mờ `Ghost Merged Candle` (khung viền nét đứt bao cụm 2–3 nến kèm thanh thân ghép bên phải cụm tại vùng Hỗ trợ/Kháng cự) và đồng bộ sát công thức nhận diện/nhãn giữa `qmvPaUnifiedIndicators.ts` với `sumi-core::indicators` (kèm bài test đối chiếu kết quả `TS == Rust` trên cùng một chuỗi nến thật!).

### 7. [FIX-07] Làm Giàu Chiều Sâu Cho `12 Canonical Skills` (`SKILL.md`) & Bản Kiểm Điểm Chi Tiết Khi Tự Luyện `Dojo`
- **Lỗi hiện tại:** 12 tệp `SKILL.md` trong `agent_pack/skills/canonical/` mới dài `~20 dòng` tóm tắt sơ lược; hàm `run_autonomous_dojo_sparring` trong `agent_tools.rs` đang ghi một câu nhận xét mẫu cố định cho mọi lệnh thua.
- **Yêu cầu sửa:**
  - Nâng cấp cả 12 tệp `SKILL.md` (`80–150 dòng / skill`) trích xuất đầy đủ quy trình từng bước, ngưỡng số học chính xác, các bẫy ngoại lệ thực chiến từ `docs/qmv_research/01..10*.md` và trình tự gọi MCP tools chuẩn mực.
  - Trong `run_autonomous_dojo_sparring`, phân tích đúng nguyên nhân thực tế của từng ván điểm thấp/thua lỗ từ `scorecard.violations_vi` và trạng thái chỉ báo tại `entry_bar / exit_bar` (ví dụ: lỗ do `SetupExpiredTimeStop T+4`, do dính `False Break 2 nến`, do `BBS20 > 80%`...) để ghi `AgentLessonRecord` trung thực, có giá trị học tập thật.

---

## CỔNG KIỂM ĐỊNH NGHIỆM THU BẮT BUỘC (`GOLDEN EMPIRICAL SUITE`)

Ngoài việc giữ xanh 100% toàn bộ 13 bài test bất biến cũ và 6 lệnh chuẩn trong `AGENTS.md`, bạn **BẮT BUỘC viết thêm bộ kiểm thử tích hợp thực nghiệm `tests/golden_empirical_audit.rs` chạy trực tiếp trên dữ liệu lịch sử thật** kiểm chứng bằng con số:
1. **`GOLDEN-01 (No False Buy on Node 7 / Downtrend)`:** Khi `cycle_node == Node7` hoặc `pa_medio.trend == Downtrend` (không có setup bắt đáy `S2`), `evaluate_qmv_pa_unified_diagnosis` không bao giờ trả `ACCUMULATE` / `BUY`.
2. **`GOLDEN-02 (Accurate Beta & 9-Ball Taxonomy)`:** Trên dữ liệu thật `sumi_market.db`, `Fox DNA` của `VCI` và `SSI` có `upside_beta > 1.1` và thuộc đúng nhóm Chứng khoán `DT1/DT2`; ô `GROUP_1_DT1` chỉ chứa các mã `DT1` chuẩn.
3. **`GOLDEN-03 (10-Year Trend Capture on FPT & No Premature RSI>=70 Exit)`:** Chiến lược `S2` trong Uptrend không thoát non ở `RSI = 70`; chạy `sumi_strategy_fit_ranker` trên lịch sử dài hạn `HOSE:FPT` cho kết quả Top Playbooks có lợi nhuận dương mạnh (`> +50%`) và `Profit Factor > 1.3`.
4. **`GOLDEN-04 (Nukida Finger Pattern Positive Counter-Trend Setup)`:** Chuỗi nến mẫu `Mô hình Ngón tay` chuẩn Nukida kích hoạt `is_finger_pattern = true`, cộng điểm xác suất và cho phép vào lệnh đảo chiều khi `Room-to-Left >= 2.5R`.
5. **`GOLDEN-05 (TS == Rust Indicator Parity & Executable Resolution)`:** Kiểm chứng `resolve_sumi_mcp_executable()` tìm thấy đúng binary `sumi` vừa build và kiểm thử khớp tín hiệu giữa UI & Rust.

Chạy đầy đủ `npm --prefix ui run typecheck && npm --prefix ui run test && npm --prefix ui run build && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` xanh 100% và xuất bảng báo cáo số liệu thực nghiệm trước/sau khi sửa!
```
