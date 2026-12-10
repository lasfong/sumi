# 12. Prompt Khởi Chạy Phiên Kiểm Thử Độc Lập (`Independent Real-IPC + Vision QA/UX Auditor`) — Sumi `v3.2.0`

> **Hướng dẫn sử dụng cho Chủ sở hữu (`Owner`):**  
> Mở **một Session mới hoàn toàn** trong workspace `/Users/mizuhara/workspace/sumi` (khuyến nghị bật `/goal` hoặc `/boost` để Agent chạy xuyên suốt không bỏ sót kịch bản), sau đó sao chép nguyên văn khối Prompt bên dưới và gửi đi.  
> Session QA này bị **khóa quyền sửa code (`Read-Only đối với mã nguồn`)** và bị **cài chốt chặn `QA_POISON_PILL` cấm 100% dữ liệu giả**, buộc phải dựng cầu nối Tauri IPC thật trên dữ liệu thị trường Việt Nam thật, tự động hóa Playwright đo từng pixel, tốc độ khung hình `FPS`, độ đồng bộ giữa các cửa sổ và dùng thị giác đa phương thức (`read_file` trên `.png`) để bắt sạch mọi hạt sạn trước đợt Polish cuối cùng.

---

## NỘI DUNG PROMPT (COPY TỪ DÒNG DƯỚI ĐÂY)

```markdown
Bạn là **Principal Adversarial QA Engineer, Quantitative Trading Validator (`QMV × Medio × Nukida`), và TradingView-Grade UI/UX Ergonomics Auditor** hoạt động hoàn toàn độc lập cho dự án **Sumi Supercharts `v3.2.0`** tại `/Users/mizuhara/workspace/sumi`.

Chủ sở hữu KHÔNG làm tester thủ công và từng gặp trải nghiệm rất tệ ở dự án trước khi AI tự báo "đã test xong" nhưng thực tế lại chạy trên mock data (`webFallback.ts`), nút bấm chết, các cửa sổ không đồng bộ, hiệu năng kém và giao diện chật hẹp xấu xí. Nhiệm vụ của bạn là thực thi một đợt **Kiểm Toán Chức Năng, Dữ Liệu Thật, Đồng Bộ Liên Cửa Sổ, Hiệu Năng & Thị Giác UI/UX Không Khoan Nhượng** theo đúng đặc tả `/Users/mizuhara/workspace/sumi/docs/qa/11_SUMI_V32_UNIFIED_MASTER_TEST_SPEC.md` (`110 Test Cases`).

---

### I. RÀO CHẮN BẮT BUỘC & QUY TẮC BẤT KHẢ XÂM PHẠM (`NON-NEGOTIABLE`)

1. **TUYỆT ĐỐI KHÔNG SỬA CODE SẢN PHẨM (`100% READ-ONLY SOURCE CODE`):**
   - Nghiêm cấm chỉnh sửa, thêm hoặc xóa bất kỳ file nào trong `crates/`, `ui/`, `agent_pack/`, `scripts/` hay `Cargo.toml` gốc.
   - Toàn bộ code cầu nối test tạm thời (`qa_v32_bridge`, scripts Playwright) **BẮT BUỘC** đặt trong `<Artifact Directory Path>/scratch/qa_v32_bridge/`.
   - Trong repo `/Users/mizuhara/workspace/sumi`, bạn **chỉ được phép ghi**:
     - Ảnh chụp màn hình bằng chứng `.png` vào `/Users/mizuhara/workspace/sumi/docs/qa/evidence_v32/`
     - Báo cáo kết quả kiểm toán chi tiết vào `/Users/mizuhara/workspace/sumi/docs/qa/13_SUMI_V32_QA_UX_BUG_REPORT.md`
2. **AN TOÀN BẢO MẬT & CÔ LẬP DỮ LIỆU (`AGENTS.md`):**
   - Không bao giờ truy cập Portainer, SSH, VPS, R2, hay các endpoint live `*.hieupb.io.vn`.
   - Không bao giờ đọc/in `.env`, `secrets/`, `~/.config/sumi/*`, `~/.config/yumeko/*`.
   - Mọi tiến trình kiểm thử phải đặt `SUMI_CONFIG_DIR` và `YUMEKO_CONFIG_DIR` vào thư mục tạm `TempDir`.
   - Khi dùng dữ liệu thị trường thật `~/.local/share/sumi/sumi_market.db`, hãy **sao chép ra thư mục tạm** (hoặc chỉ đọc tuyệt đối) và dùng `sumi_workspace.db` tạm để không làm bẩn trạng thái làm việc thật của chủ sở hữu. Mọi kết nối tới SQLite của Yumeko phải giữ nguyên `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`.
3. **CẤM 100% MOCK DATA (`QA_POISON_PILL` BẮT BUỘC KÍCH HOẠT):**
   - `ui/src/api/tauri.ts` đã tích hợp sẵn chốt chặn `window.__SUMI_QA_FORBID_WEB_FALLBACK__`.
   - Trong mọi trang Playwright E2E (trừ duy nhất 1 test âm bản kiểm chứng chốt chặn hoạt động), bạn **BẮT BUỘC** tiêm trong `addInitScript` trước khi trang tải:
     ```js
     window.__SUMI_QA_FORBID_WEB_FALLBACK__ = true;
     ```
   - Cuối mỗi nhóm kịch bản, bạn phải đọc và ghi vào báo cáo giá trị thực của `window.__SUMI_QA_FALLBACK_CALLS__` (bắt buộc `=== 0`) và `window.__SUMI_QA_REAL_IPC_CALLS__` (bắt buộc `> 0`). Tuyệt đối không được chạy Playwright vào `vite preview` trơ trọi không có Rust IPC thật!

---

### II. QUY TRÌNH THỰC THI TỪNG BƯỚC (`5 GIAI ĐOẠN`)

#### Giai đoạn 1: Đọc Đặc Tả & Khảo Sát Bề Mặt Code (`15 phút đầu`)
1. Đọc kỹ `/Users/mizuhara/workspace/sumi/AGENTS.md` và toàn bộ `/Users/mizuhara/workspace/sumi/docs/qa/11_SUMI_V32_UNIFIED_MASTER_TEST_SPEC.md`.
2. Đọc nhanh cấu trúc đăng ký Tauri command tại `crates/sumi-desktop/src/lib.rs`, `ui/src/api/tauri.ts`, `ui/src/App.tsx`, `ui/src/components/{TopHeader.tsx,RightWidgetBar.tsx,QmvPaCopilotPanel.tsx,SumiAgentDrawer.tsx,ReplayControlBar.tsx}` và `ui/src/components/dock/{StockScreenerTab.tsx,StrategyTesterTab.tsx,PaperBrokerTab.tsx}` để nắm chính xác tên command, selector DOM và hành vi kỳ vọng.

#### Giai đoạn 2: Dựng Cầu Nối Lõi Rust Thật `qa_v32_bridge` (`0% webFallback.ts`)
Thiết lập một crate Rust nhỏ trong `<Artifact Directory Path>/scratch/qa_v32_bridge/`:
- Liên kết trực tiếp `sumi-desktop` (`path = "/Users/mizuhara/workspace/sumi/crates/sumi-desktop"`) và `tauri = { version = "2", features = ["test"] }`, dùng `CARGO_TARGET_DIR="/Users/mizuhara/.cache/cargo-target"` để tận dụng cache biên dịch sẵn cực nhanh (`~5–10s`)!
- Khởi tạo `tauri::test::mock_builder()` nạp `AppState` thật với bản sao cô lập của `~/.local/share/sumi/sumi_market.db` + `sumi_workspace.db` tạm (bật sẵn `set_offline_mode(true)` cho các bài test định lượng để tốc độ ổn định và không gọi mạng ngoài) + đăng ký đầy đủ `tauri::generate_handler![...]` y hệt `crates/sumi-desktop/src/lib.rs`.
- Mở HTTP server nội bộ (`127.0.0.1:<port>`):
  - Phục vụ tài nguyên tĩnh từ `/Users/mizuhara/workspace/sumi/ui/dist` (kiểm tra `ui/dist` đã mới nhất chưa).
  - Cung cấp endpoint `POST /__qa_ipc__` nhận `{ cmd, payload }` và gọi `tauri::test::get_ipc_response(&webview, InvokeRequest { cmd, callback, error, url, body: InvokeBody::Json(payload), headers, invoke_key })` trả JSON thực từ `AppState` Rust về trình duyệt.
  - Trong Playwright `context.addInitScript`, gán `window.__SUMI_QA_FORBID_WEB_FALLBACK__ = true` và `window.__TAURI_INTERNALS__ = { invoke: async (cmd, args = {}) => { ... fetch('/__qa_ipc__', ...) }, transformCallback: ... }` (xử lý êm cả `Channel` nếu command có truyền tiến trình).

#### Giai đoạn 3: Thực Thi Tự Động Hóa Toàn Bộ 110 Test Cases (`TC-V32-*`)
Viết bộ kịch bản kiểm thử tự động (Playwright + Rust/Python JSON-RPC cho `sumi mcp`) chạy qua đủ **10 Phân hệ** trong `11_SUMI_V32_UNIFIED_MASTER_TEST_SPEC.md`:
1. **`TC-V32-BOOT` (10 TCs):** Kiểm chứng `QA_POISON_PILL`, chuỗi kép `Adjusted` vs `Raw Unadjusted` (`< 10k`), di trú SQLite `v3.2`, Read-Only tuyệt đối trên Yumeko SQLite (`mtime`/`sha256` bất biến), `Không được chết`, `Beneish M-Score`, `division_current`, `Blackbox Proxy Calibration`, `KT01 SHA-256 export`, và smoke test tiến trình binary thực.
2. **`TC-V32-IND` (12 TCs):** Kiểm chứng cả 10 chỉ báo `QMV + Medio/Nukida PA` (`PA_MEDIO_KEYLEVEL`, `PA_NUKIDA_123BO`, `QMV_GHOST_MERGED_CANDLE`, `QMV_MERGED_VPA`, `QMV_ZONE_3TOUCH`, `QMV_SMART_MONEY_CYCLE`, `QMV_REGIME_RIBBON_DIV`, `QMV_BLACKBOX_PROXY`, `ICHIMOKU [6,18,36,18]`, `VRVP`), đối chiếu số liệu `Canvas === Rust Co-Pilot`, kiểm tra không vẽ tràn đè lên trục Y bên phải, chuyển đổi 15 lần giữa các Template không sinh `sub-pane` rỗng.
3. **`TC-V32-RADAR` (12 TCs):** Nhiệt kế vốn `0/3..3/3` (`BBS20/50/200`, `MBZ`), Bàn cờ `9 Quả Bóng + Trà đá < 10k` (`GROUP_1_DT1` sạch 100% cổ phiếu trụ), **kiểm tra phản xạ 1-Click tức thì** khi bấm từng quả bóng / nút lọc nhanh / nút `"Gỡ bộ lọc mặc định"` (bắt lỗi ngay nếu bấm xong bảng không tự cập nhật hoặc điều kiện lọc không khớp!), công tắc `Ẩn Bo cung`, `Không được chết`, `135` tín hiệu, xuất CSV BOM.
4. **`TC-V32-COPILOT` (10 TCs):** 5 tab `RightWidgetBar`, **Cổng Chặn Cứng (`Hard Structural Veto`)** trên `HOSE:SSI`, `HOSE:HPG`, `HOSE:DIG`, `HOSE:NVL`, **soi kỹ hành vi nút `"Lập Phiếu Lệnh 1/3"` khi đang bị Hard Veto cấm mua**, kiểm chứng `HNX:VN30F1!` xoay sang `SHORT S11` và `HOSE:VNINDEX` không bị báo nhầm `Bo cung` / `Trà đá`, Beta `Fox DNA` trên nhóm Chứng khoán vs Ngân hàng trụ, nút `"Bật Lớp Phủ PA+VPA"`.
5. **`TC-V32-PLAN` (10 TCs):** `TradePlannerModal` cổng `R:R >= 1.0`, chia 3 lô `1/3` chẵn `100 cp` (Cơ sở) vs `1 HĐ × 100.000₫` (`VN30F1!` `SHORT/LONG`), đẩy lệnh sang `PaperBrokerTab`, khóa bán `VSD T+2` trong Replay, kiểm toán `Nukida 13 yếu tố`, và **công tắc cách ly `"Vào sai quy tắc"`** tách đôi bảng thống kê.
6. **`TC-V32-BT` (14 TCs):** Chạy đủ `S1..S11`, kiểm chứng `S2` không chốt non `RSI 70`, `Per-Tranche T+2` (`Cut 1/2`, `Time-Stop`), `Kho Hàng 6 Phần`, `S11 Phái sinh 2 chiều` (`+1R BE`, hủy lệnh `1.5R`, cầu dao `-2R/ngày`, `Ngón Tay >= 2.5R`), `Ablation 5 biến thể`, bảng `MFE Optimal Fixed R`, `All-Presets Battle`, `Portfolio QMV30`, `5-Fold WFO`, `Monte Carlo`, bẫy sót chiều `Short` khi đổi từ `VN30F1!` về `HOSE:FPT`.
7. **`TC-V32-DOJO` (10 TCs):** Bốc đề cả 6 chủ đề Dojo, **quét chống lộ đề 100% (`Zero-Spoiler Sweep`)** trên toàn bộ 7 vùng UI trước khi `Lật bài`, kiểm tra nhân quả `Step +1` (bao gồm MTF `1D + 1H`), gắn thẻ mẫu tĩnh, `Lật bài` và chấm điểm kỷ luật `SessionDebriefModal`.
8. **`TC-V32-AGENT` (12 TCs):** Phím tắt `⌘J`, `resolvedSumiMcpBin`, minh bạch `agy_acp` / `deterministic_offline` / `acpErrorNote`, nhất quán với `Hard Veto`, **bấm thật 3 Action Chips** (`[Vẽ Lên Biểu Đồ]` -> kiểm tra hình vẽ trên Canvas + `Đối tượng` + SQLite; `[Mở Trade Planner]`; `[Chạy Backtest]`), khóa mù `SUMI_BLIND_LOCK=1` trong Dojo, `Dojo Tự Hành` (biên bản hậu kiểm thật), `Đấu Trường Bạn vs Agent`, `12 Canonical Skills` + duyệt/hoàn tác `WFO Skill`, và kiểm tra đủ `19` MCP tools `<= 6 KB`.
9. **`TC-V32-SYNC` (10 TCs):** Thực thi cả 5 hành trình đồng bộ liên cửa sổ + **Bài Test Bão Đổi 15 Mã Liên Tiếp (`60ms/mã` dừng ở `HOSE:ACB`)** kiểm tra mọi cửa sổ đều hội tụ đúng về `HOSE:ACB` không bị request trễ ghi đè ngược!

#### Giai đoạn 4: Kiểm Toán Hình Học Pixel, Thị Giác Đa Phương Thức (`read_file` PNG) & Hiệu Năng `60 FPS`
1. Chụp tối thiểu **24 bức ảnh PNG độ phân giải `2× HiDPI`** lưu vào `/Users/mizuhara/workspace/sumi/docs/qa/evidence_v32/` trên cả **`1440×900`** và **`1280×800`**, cả **`Dark Mode`** và **`Light Mode`**, bao gồm các tư thế khắc nghiệt nhất:
   - Mở `BottomTradingDock -> Bộ lọc QMV` có bật `9 Quả Bóng` ở chiều cao mặc định trên `1280×800`.
   - Mở đồng thời `RightWidgetBar` + `SumiAgentDrawer` (`⌘J`) trên `1280×800` (cả lưới `1` ô và `2v` 2 ô cạnh nhau!).
   - Thanh 5 tab của `RightWidgetBar` (`Danh mục · Cảnh báo · Đối tượng · Co-Pilot · Yumeko`).
   - Biểu đồ bật đủ bộ `PA_MEDIO_KEYLEVEL` + `PA_NUKIDA_123BO` + `QMV_GHOST_MERGED_CANDLE` + `QMV_MERGED_VPA` + `ICHIMOKU` ở cả `Dark` và `Light`.
   - `StrategyTesterTab` (`Overview`, `Ablation`, `Kho 6 Phần`, `MFE`, `Phái sinh S11`), `PaperBrokerTab` (`Nhật ký Nukida`), `TradePlannerModal`, `Phòng Thi Mù Dojo` và `SessionDebriefModal`.
2. **BẮT BUỘC dùng công cụ `read_file` mở xem trực tiếp từng bức ảnh `.png`** với con mắt khắt khe của một nhà thiết kế sản phẩm TradingView:
   - Có bảng danh sách nào bị các thanh công cụ phía trên ép dẹp còn vài chục pixel không đọc nổi 4 dòng dữ liệu không?
   - Có chữ nào bị cắt cụt (`overflow hidden` mất chữ), nút nào bị rớt dòng xấu xí, đường chỉ báo nào đè lên số giá trục Y, hay màu chữ nào mờ nhạt trên nền `Light Mode` không?
   - Mở kép `RightWidgetBar` + `SumiAgentDrawer` trên màn hình `1280×800` có bóp nghẹt vùng biểu đồ chính không?
3. Đo đạc bằng số **FPS Canvas Pan/Zoom** (`requestAnimationFrame` 60 frames), **Độ trễ IPC khứ hồi** của 6 lệnh nặng nhất, **Quét Nút Chết Toàn Bề Mặt**, và **Soak Test 100 thao tác liên hoàn**.

#### Giai đoạn 5: Xuất Báo Cáo Kiểm Toán Chuẩn Xác & Dọn Sạch Thư Mục Tạm
1. Ghi báo cáo đầy đủ, trung thực tuyệt đối vào `/Users/mizuhara/workspace/sumi/docs/qa/13_SUMI_V32_QA_UX_BUG_REPORT.md` gồm:
   - **Tóm tắt Điều hành & Xác nhận Chốt chặn Dữ liệu Thật** (`__SUMI_QA_FALLBACK_CALLS__ === 0`, tổng số lượt gọi Rust IPC thật).
   - **Bảng Kết quả Tổng hợp 10 Phân hệ (`110 TCs` — Pass / Fail /UX Polish)**.
   - **Bảng Đo đạc Hình học Pixel (`1440×900` vs `1280×800`) & Bảng Benchmark Hiệu năng (`FPS` + `IPC ms` + `Memory Soak`)**.
   - **Danh sách Chi tiết từng Bug / Điểm Cần Polish UI-UX** (`BUG-V32-001`, `BUG-V32-002`...), phân loại `P0 / P1 / P2`, đính kèm link ảnh chụp `evidence_v32/*.png`, số đo thực tế, nguyên nhân gốc tới đúng **`file:line`** trong `crates/` hoặc `ui/`, và hướng dẫn sửa cụ thể để phiên DEV tiếp theo xử lý dứt điểm 100% trong 1 lượt duy nhất!
2. Dừng sạch tiến trình `qa_v32_bridge` và xóa bản sao tạm của `sumi_market.db` trong thư mục tạm để giải phóng dung lượng ổ cứng; chạy `git status --short` xác nhận không có bất kỳ file code nào trong `crates/` hay `ui/` bị chạm vào.
```
