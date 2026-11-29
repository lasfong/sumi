# 14. Prompt `/goal` Vá Dứt Điểm 24/24 Bug, Tái Kiểm Toán `110/110 PASS` & Đóng Gói `Sumi.app v3.2.0`

> **Hướng dẫn cho Chủ sở hữu (`Owner`):**  
> Mở một Session mới tại `/Users/mizuhara/workspace/sumi`, bật **`/goal`** (hoặc `/boost`) để Agent chạy bền bỉ tới đích cuối cùng, sau đó dán nguyên văn khối Prompt dưới đây.  
> Prompt này đã được thẩm định kiến trúc dựa trên báo cáo [13_SUMI_V32_QA_UX_BUG_REPORT.md](file:///Users/mizuhara/workspace/sumi/docs/qa/13_SUMI_V32_QA_UX_BUG_REPORT.md) và 28 ảnh chụp thực nghiệm tại `docs/qa/evidence_v32/`, đảm bảo **sửa sạch 100% cả 24 lỗi (`6 P0 + 12 P1 + 6 P2`)**, **chạy lại cầu nối Tauri IPC thật + duyệt ảnh PNG xác nhận `0 FAIL`**, và **đóng gói `~/Applications/Sumi.app v3.2.0` sẵn sàng sử dụng ngay**.

---

## NỘI DUNG PROMPT (COPY TỪ DÒNG DƯỚI ĐÂY)

```markdown
/goal Thực thi đợt **Vá Dứt Điểm 24/24 Lỗi Thực Nghiệm (`BUG-V32-001 .. BUG-V32-024`), Tái Kiểm Toán E2E Thực Chiến (`100% Real Rust IPC · 0% Mock · Multimodal Vision`) Đạt Chuẩn `GO (0 P0 · 0 P1 · 0 FAIL)` và Đóng Gói Chính Thức `~/Applications/Sumi.app v3.2.0`** cho workspace `/Users/mizuhara/workspace/sumi`.

---

### I. TÀI LIỆU NGUỒN & RÀO CHẮN AN TOÀN BẮT BUỘC (`AGENTS.md`)

1. **Đọc kỹ trước khi sửa bất kỳ dòng code nào:**
   - `/Users/mizuhara/workspace/sumi/AGENTS.md`
   - `/Users/mizuhara/workspace/sumi/docs/qa/13_SUMI_V32_QA_UX_BUG_REPORT.md` (toàn bộ 24 mã lỗi `BUG-V32-001 .. BUG-V32-024`, tọa độ `file:line` và số đo thực nghiệm)
   - `/Users/mizuhara/workspace/sumi/docs/qa/11_SUMI_V32_UNIFIED_MASTER_TEST_SPEC.md` (ngân sách pixel, SLA hiệu năng & 110 kịch bản nghiệm thu)
   - Mở xem trực tiếp qua `read_file` các ảnh lỗi tiêu biểu trong `docs/qa/evidence_v32/` (`04`, `05`, `08`, `09`, `11`, `12`, `13`, `14`, `18`) để thấy tận mắt hiện tượng trước khi sửa.
2. **Rào chắn bảo mật bất khả xâm phạm:**
   - Không bao giờ truy cập Portainer, SSH, VPS, R2, hay các endpoint live `*.hieupb.io.vn`.
   - Không tạo `.github/workflows`.
   - Không đọc/in/commit `.env`, `secrets/`, `~/.config/sumi/*`, `~/.config/yumeko/*` (mọi test chạy với `SUMI_CONFIG_DIR` & `YUMEKO_CONFIG_DIR` trỏ vào `TempDir`).
   - Giữ nguyên tuyệt đối `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` đối với mọi kết nối tới `~/.local/share/yumeko/yumeko-app.sqlite` và `/Users/mizuhara/workspace/yumeko/data/qmv-shared.sqlite`.
   - Tuyệt đối không gỡ hoặc làm yếu chốt chặn `[QA_POISON_PILL]` (`window.__SUMI_QA_FORBID_WEB_FALLBACK__`) trong `ui/src/api/tauri.ts`.
   - Môi trường chuẩn: `export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"`.

---

### II. ĐẶC TẢ KỸ THUẬT VÁ TRIỆT ĐỂ 24/24 LỖI (`WAVE A -> WAVE B -> WAVE C`)

#### WAVE A — XÓA SẠCH 6 LỖI `P0` BLOCKER (GIAO DIỆN, ĐỒNG BỘ HÌNH VẼ, CỔNG AN TOÀN & ĐUA BẤT ĐỒNG BỘ)

1. **`BUG-V32-001` (`RightWidgetBar.tsx` — Tràn thanh 5 tab `457/251px`, cắt đôi panel & 4 tab chết):**
   - Gắn `overflow-x-hidden` lên thẻ `<aside>` gốc của `RightWidgetBar` để trình duyệt **không bao giờ** cuộn ngang xén mất nửa trái nội dung panel khi focus tab.
   - Thiết kế lại `<div role="tablist">` thành lưới 5 cột gọn gàng không tràn ngang (`grid grid-cols-5 flex-1 min-w-0 gap-0.5`): mỗi nút tab dùng bố cục dọc hoặc компакт (`min-w-0 px-0.5 py-1 flex flex-col items-center justify-center gap-0.5 text-[9.5px] leading-none truncate`, icon `13px` sắc nét + nhãn ngắn `Danh mục | Cảnh báo | Đối tượng | Co-Pilot | Yumeko` + đầy đủ `title` & `aria-label`), giữ nút `Refresh` `shrink-0`. Đảm bảo `tablist.scrollWidth <= tablist.clientWidth` ở mọi độ rộng `>= 260px`!

2. **`BUG-V32-002` (`SumiAgentDrawer.tsx` & `drawingSyncBus.ts` — Chip `[Vẽ Lên Biểu Đồ]` & `overlayArenaMarkers` bỏ qua `activePane`):**
   - Trong `SumiAgentDrawer.tsx` (cả `handleActionChip` khi `chip.kind === 'draw_setup_on_chart'` VÀ `overlayArenaMarkers`), đổi `sourceSlotId` thành `'__sumi_agent__'` (tuyệt đối không truyền `activePane.slotId` vì `KLineViewport` bỏ qua sự kiện phát ra từ chính `slotId` của nó!). Gọi đầy đủ `drawingSyncBus.emit(..., true)` cho cả `overlayArenaMarkers`.
   - Trong `ui/src/chart/drawingSyncBus.ts`, khi `ev.sourceSlotId === '__sumi_agent__'` (hoặc `forceBroadcast === true`), cho phép phát thẳng tới listener của mọi ô cùng `ticker` bất kể công tắc `sync.drawings` đang bật hay tắt.
   - Đồng thời, khi mã cổ phiếu đang ở trạng thái phòng thủ cấm mua (`chip.side === 'STAND_ASIDE'` / `DEFENSE_S8`), nút vẽ chỉ vẽ **đường `Medio Keylevel` + đường Hỗ trợ/Kháng cự phòng thủ**, KHÔNG vẽ khung lãi `longPosition` màu xanh gây hiểu nhầm!

3. **`BUG-V32-003` (`StockScreenerTab.tsx` `0px` bảng & `StrategyTesterTab.tsx` `22px` nội dung tại Dock mặc định `276px`):**
   - **`StockScreenerTab.tsx`:** Tinh gọn toàn bộ phần đầu từ 5–6 tầng xuống **tối đa 2 thanh ngang gọn (`~64px` tổng cộng)** khi ở chiều cao dock mặc định:
     - *Thanh 1 (`32px`, `flex items-center gap-1.5 px-2.5 py-1 flex-nowrap overflow-x-auto no-scrollbar shrink-0`):* Rổ `<select>`, Nhóm ngành `<select>`, Ngành `<select>`, Thị giá `<select>`, pill `KL≥50k`, `Ẩn Bo cung`, `Không chết`, nút bật/tắt `9 Bóng`, `Gỡ bộ lọc mặc định`, ô `Tìm mã`, nút `Lọc QMV`, nút `⚙ Lọc sâu / Preset` (mở hàng nâng cao/quick-presets dạng popover hoặc chỉ bung khi bấm), `→ WL`, `CSV`.
     - *Thanh 2 (`30px`, `flex items-center gap-1.5 px-2.5 py-1 flex-nowrap overflow-x-auto no-scrollbar shrink-0`):* Hiển thị gọn trên **1 dòng trượt ngang duy nhất** gồm `Trần vốn 1/3 (BBS20..)` + 9 chip bóng `N1-DT1..N3-DT3` + `Trà đá <10k` + dropdown chọn nhanh `Bộ lọc nhanh QMV / Tín hiệu AND`! (Nếu có cảnh báo Đổi gác, hiện huy hiệu đỏ gọn ngay đầu dòng với tooltip đầy đủ).
     - **Cam kết toán học bắt buộc:** Tại `bottomDockHeight = 276px` (khi bật `9 Quả Bóng`), vùng cuộn bảng `<table>` phải đạt **`scrollRegionHeight >= 145px`** và **`visibleTbodyHeight >= 115px` (hiển thị rõ `>= 4` dòng dữ liệu click chuột thật 100%)** ở cả `1280×800` và `1440×900`!
   - **`StrategyTesterTab.tsx`:** Gom toàn bộ các khối cấu hình dày (`Playbook WFO Tối ưu`, `Pyramiding`, `Kỷ luật QMV`, `Dời thoát`, `Ngày bắt đầu/kết thúc`) vào một **Popover / Bảng xổ xuống `"⚙ Cấu hình & Playbook WFO"`** (mặc định đóng gọn, mở tức thì khi bấm nút `⚙ Cấu hình`), chỉ giữ cố định **1 thanh điều khiển chính `34px`** (`Chọn Chiến lược S1..S11`, `▷ Backtest`, `⚙ Cấu hình & Playbook`, dải KPI tóm tắt gọn, `HTML`) + **1 thanh Sub-tab `28px`** (`flex-nowrap overflow-x-auto`).
     - **Cam kết toán học bắt buộc:** Tại `bottomDockHeight = 276px`, vùng hiển thị nội dung của mọi sub-tab (`Overview`, `Trades`, `Max R (MFE)`, `Ablation`, `Đào Kho 6 Phần`, `Phái Sinh S11`, `WFO`, `MC`) phải đạt **`>= 165px` chiều cao thực tế**!

4. **`BUG-V32-004` (`QmvPaCopilotPanel.tsx`, `SumiAgentDrawer.tsx` & `sumi-agent-acp` — Khóa an toàn Cổng Chặn Cứng `Hard Structural Veto`):**
   - Trong `QmvPaCopilotPanel.tsx`: khi `diag.actionStance === 'STAND_ASIDE_OR_REDUCE'` hoặc `'AVOID'`, **khóa cứng (`disabled = true`)** nút lập phiếu lệnh và đổi nhãn thành `"⛔ Cấm Mua Mới (Hard Veto)"` (viền/chữ đỏ cảnh báo). Khi tài sản `T+0` (`VN30F1!`) có `diag.actionStance.includes('SHORT')`, đổi nhãn nút thành `"Lập Phiếu SHORT S11"` và mở `TradePlannerModal` với `side: 'SHORT'` (SL phía trên Entry, TP phía dưới Entry!).
   - Trong `crates/sumi-agent-acp/src/lib.rs` (`synthesize_offline_advisor_reply` / tạo `action_chips`) và `SumiAgentDrawer.tsx`: khi `recommended_side == "STAND_ASIDE"`, **KHÔNG tạo chip `open_trade_planner` chiều `LONG`**, đổi nội dung mục 3 sang hướng dẫn phòng thủ (*"Tuyệt đối đứng ngoài chưa mở mua mới; nếu đang kẹt hàng canh nhịp hồi về Keylevel/Kháng cự để hạ tỷ trọng và cắt dứt khoát nếu thủng đáy hỗ trợ"*), và chip vẽ mang nhãn `"📐 Vẽ Mốc Phòng Thủ Keylevel Lên Chart"`.

5. **`BUG-V32-005` (`QmvPaCopilotPanel.tsx`, `StockScreenerTab.tsx`, `TopDownContextStrip.tsx`, `YumekoQmvPanel.tsx` — Chống đua bất đồng bộ `requestSeqRef`):**
   - Bổ sung bộ đếm đơn điệu `const requestSeqRef = useRef(0)` vào cả 4 component trên: mỗi lần gọi IPC gán `const seq = ++requestSeqRef.current;`, sau `await` kiểm tra `if (seq !== requestSeqRef.current) return;` trước khi `setState` hay `setLoading(false)`. Đảm bảo bài test bão đổi 15 mã liên tiếp (`60ms/mã`) đạt **`3/3` vòng hội tụ đúng 100%** ở mọi cửa sổ!

6. **`BUG-V32-006` (`TopHeader.tsx`, `TopDownContextStrip.tsx` & `workspaceStore.ts` — Xóa 100% đè nút ở `1280×800` & Chống ép hẹp biểu đồ khi mở 2 ngăn phải):**
   - **`TopHeader.tsx`:** Đặt `min-w-0 flex-1 overflow-hidden` cho cụm trái và `shrink-0` cho cụm phải; thu gọn dải khung giờ nhanh thành `15m · 1H · 1D · 1W` + nút `▾` chọn mọi khung giờ; gom các nút phụ `TĐ / % / Log / T-TC-S / Phiên / Auto TZ` vào một menu gọn `"⚙ Trục & Phiên"` ngay trên `TopHeader`; tinh gọn nhãn nút để ở cả `1280×800` và `1440×900` có **`0` cặp nút va chạm hoặc tràn đè**!
   - **Tự động nhường không gian giữa `RightWidgetBar` và `SumiAgentDrawer` (`workspaceStore.ts`):** Khi mở `SumiAgentDrawer` (`setSumiAgentOpen(true)` / `toggleSumiAgentDrawer`) trên màn hình có `window.innerWidth < 1600`, tự động tạm đóng `RightWidgetBar` (lưu cờ `restoreRightPanelAfterAgent` để khi đóng `SumiAgentDrawer` thì tự mở lại `RightWidgetBar`; ngược lại nếu người dùng chủ động bấm mở `RightWidgetBar` khi `window.innerWidth < 1600` thì tự đóng `SumiAgentDrawer`), đồng thời giới hạn mặc định `sumiAgentWidth = 360`. Nhờ đó trên `1280×800`, vùng biểu đồ luôn rộng rãi **`>= 860px` (`>= 430px/ô` ở `2v`)**!
   - **`TopDownContextStrip.tsx`:** Bọc cụm chỉ số bên trái trong `flex-1 min-w-0 overflow-x-auto no-scrollbar whitespace-nowrap` và tách cụm phải (`as_of` + `Lưu KT01`) bằng `shrink-0 pl-2`, triệt tiêu hoàn toàn hiện tượng chữ đè lên `as_of:`.

---

#### WAVE B — VÁ TRIỆT ĐỂ 12 LỖI `P1` HIGH (PIT LOOKAHEAD, GOLDEN PARITY `TS == RUST`, HIỆU NĂNG `<150MS`, NGÂN SÁCH `6KB` & LIGHT MODE WCAG)

7. **`BUG-V32-007` (`crates/sumi-yumeko-bridge/src/corporate_safety.rs` — Chặn rò rỉ BCTC tương lai khi `content_date IS NULL`):**
   - Khi `as_of` được truyền vào `audit_corporate_safety_ro`, ngoài điều kiện SQL, bắt buộc phân tích `period` (`YYYY` hoặc `Q1..Q4/YYYY`) sang ngày công bố hợp lệ tối thiểu theo luật công bố thông tin TTCK VN (`Quý + 30 ngày`, `Năm + 90 ngày`, ví dụ `Q1/2024 -> 2024-04-30`, `2024 -> 2025-03-31`) và **loại bỏ mọi kỳ có ngày công bố `> as_of_date`** ngay cả khi `content_date IS NULL`! Viết unit test xác nhận `asOf = "2022-06-30"` tuyệt đối không nhìn thấy kỳ `2023–2025`.

8. **`BUG-V32-008` (`crates/sumi-yumeko-bridge/src/corporate_safety.rs` — Khôi phục `1,799` mã gồm `HPG` từ `qmv-shared.sqlite` trong `read_division_daily_map_ro`):**
   - Cho phép nạp bảng nền từ `qmv-shared.sqlite` kể cả khi cột `content_date IS NULL` (nếu có truyền `as_of`, kiểm tra ngày giao dịch bên trong JSON payload `<= as_of` nếu có, hoặc dùng snapshot `yumeko-app.sqlite` theo đúng `WHERE content_date <= ?1 ORDER BY content_date DESC`), sau đó hợp nhất lớp mới nhất từ `yumeko-app.sqlite` lên trên mà không bị cắt cụt bởi `ORDER BY content_date ASC LIMIT 8000`. Xác minh `HPG` có mặt đầy đủ (`GROUP_2 / DT1`)!

9. **`BUG-V32-009` (`ui/src/chart/indicators/qmvPaUnifiedIndicators.ts`, `KLineViewport.tsx` & `analytics.rs` — Đồng bộ `100%` Golden Parity `Canvas TS === Rust Co-Pilot`):**
   - Port chính xác **1:1 từng nhánh trạng thái** từ `crates/sumi-core/src/indicators/pa_medio.rs` sang `paMedioKeylevelIndicator` trong `qmvPaUnifiedIndicators.ts`: tách riêng `trend = 0 (Undefined)` với `trend = 1 (Uptrend)` và `trend = -1 (Downtrend)`, bổ sung đầy đủ `pendingTrendFlipDn`, `pendingTrendFlipUp`, `effHigh`/`effLow` (`filledGapNoise`), `insidePauseMerged`, và hàm `calcAtr14` dùng chuẩn Wilder RMA giống hệt `compute_atr` của `sumi-core`!
   - Đồng bộ số lượng nến nạp khởi tạo của `KLineViewport` (`1,000` nến giống `compute_qmv_pa_copilot_cmd`) và đảm bảo `compute_qmv_pa_copilot_cmd` đọc cùng tập nến mới nhất như `get_bars` (kiểm tra kỹ trường hợp `HOSE:VCB` lệch 1 nến).
   - Bổ sung bài test đối chiếu trực tiếp trên chuỗi 1,000 nến thật của `HOSE:HPG`, `HOSE:ACB`, `HOSE:VCB`, `HOSE:FPT`, `HOSE:SSI` xác nhận `trend`, `impKeylevel`, `pullbackImpKeylevel` và `active123bo` giữa TS và Rust khớp nhau **100% (`0` sai lệch)**!

10. **`BUG-V32-010` (`crates/sumi-desktop/src/{state.rs,commands/scanner.rs}` — Tăng tốc `run_stock_screener` từ `867ms` xuống `< 150ms`):**
    - Thêm bộ nhớ đệm an toàn luồng (`Mutex<Option<CachedScreenerAuxMaps>>` có khóa `(as_of, yumeko_mtime, market_mtime)` và TTL `60s`) trong `AppState` để lưu 4 bản đồ đọc từ Yumeko (`valuation`, `qmv_bb`, `division`, `corporate_safety`) + bản đồ `unadjusted_close`, tránh mở lại file SQLite `3.9 GB` ở mỗi lần bấm lọc!
    - Song song hóa vòng lặp tính chỉ báo & 135 tín hiệu trên ~471 mã trong `scanner.rs` bằng `rayon::prelude::*` (`par_iter`). Kiểm chứng thực tế độ trễ quét ấm đạt **`<= 180ms`** (nhanh hơn gấp đôi ngưỡng SLA `400ms`).

11. **`BUG-V32-011` (`SumiAgentDrawer.tsx`, `workspaceStore.ts` & `StrategyTesterTab.tsx` — Đổ đầy đủ KPI Backtest từ Agent Chip xuống Dock):**
    - Ánh xạ đúng `'DEFENSE_S8': 'qmv_s8'` trong `presetMap`.
    - Thêm trường `agentBacktestSync: { preset: StrategyPresetSlug; result: StrategyBacktestResponse; nonce: number } | null` vào `workspaceStore`; khi bấm chip `[Kiểm Định Backtest]` trong `SumiAgentDrawer`, cập nhật cả `backtestOverlay` lẫn `agentBacktestSync`, và trong `StrategyTesterTab` dùng `useEffect` nhận `agentBacktestSync` để hiển thị ngay toàn bộ KPI, biểu đồ vốn và danh sách lệnh!

12. **`BUG-V32-012` (`agent_pack/skills/canonical/*` & `crates/sumi-cli/src/mcp.rs` — 100% `SKILL.md` và `19/19` MCP Tools `<= 6 KB` JSON hợp lệ):**
    - Tách bớt phần bảng tra cứu/ví dụ dài trong cả 12 file `agent_pack/skills/canonical/*/SKILL.md` sang file phụ `references/PLAYBOOK_NOTES.md` cùng thư mục, giữ file `SKILL.md` chính súc tích trong khoảng **`80–115` dòng và dung lượng `< 4,800 bytes`** để phản hồi JSON của `sumi_skill_view` luôn `<= 5,800 bytes` (`< 6,144 B`) nguyên vẹn không bị cắt!
    - Trong `crates/sumi-cli/src/mcp.rs`, áp dụng chế độ tóm tắt định lượng gọn `< 6,000 bytes` cho cả 4 tool `v3.1` (`sumi_market_breadth_rrg`, `sumi_kt01_analyze_symbol`, `sumi_export_kt01_verdict`, `sumi_mtf_screen` — giữ trọn các KPI cốt lõi, phán quyết KT01, RRG ngành & Top mã dẫn dắt, lược bỏ mảng hàng trăm dòng nến thô), VÀ sửa hàm bảo vệ trần dung lượng để **luôn xuất JSON hợp lệ 100%** (không bao giờ cắt cụt giữa chừng chuỗi JSON `compact[..cut]`).

13. **`BUG-V32-013` (`index.css`, Components & `qmvPaUnifiedIndicators.ts` — Chuẩn tương phản Light Mode `>= 4.5:1` & Chống đè nhãn Canvas):**
    - Khai báo biến màu ngữ nghĩa thích ứng Sáng/Tối trong CSS (`--tv-warn-text`: `#FBC02D` ở Dark / `#92400E` ở Light; `--tv-amber-text`: `#FF9800` ở Dark / `#B45309` ở Light; `--tv-cyan-text`: `#00BCD4` ở Dark / `#0E7490` ở Light) và thay thế toàn bộ các chỗ gắn cứng `#FBC02D` / `#FF9800` / `#00BCD4` trên chữ ở `StockScreenerTab`, `QmvPaCopilotPanel`, `SumiAgentDrawer`, `ReplayControlBar` và hàm `draw` của `qmvPaUnifiedIndicators.ts` (đọc theme hiện tại để chọn bảng màu Dark/Light đạt tương phản `>= 4.5:1`).
    - Sửa tên `shortName` của `QMV_MERGED_VPA` tránh lặp `QMV VPA (SMA5)(5)`; hạ tọa độ vẽ nhãn `2A-2 / SPR / KILL` xuống dưới thanh legend (`y >= bounding.top + 28` hoặc kẹp `Math.max(28, yBar - 6)`); hạ banner `⚠ Medio TH4` xuống `y = 34px` (dưới cụm `Trần/TC/Sàn Offline`); dịch huy hiệu `D/S/E` sang trái cách nút `ADJ` tối thiểu `8px`.

14. **`BUG-V32-014` (`ReplayControlBar.tsx`, `RightWidgetBar.tsx`, `App.tsx` & `replay.rs` — Khóa 1 dòng `ReplayControlBar` & Chống lộ đề Dojo 100%):**
    - Khóa `ReplayControlBar` nằm gọn trên **1 dòng ngang duy nhất (`h-[36px] flex items-center gap-1.5 overflow-x-auto no-scrollbar whitespace-nowrap`)** với đầy đủ `shrink-0` trên các nút và nhãn nến ngắn gọn `Nến X/Y · Phiên #X`, xóa sổ hoàn toàn lỗi vỡ 10 dòng dọc ở `1280×800` & `1440×900`!
    - Khi đang ở chế độ Thi Mù chưa lật bài (`replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed`):
      1. Che danh sách `Watchlist` & `Yumeko` trong `RightWidgetBar` bằng tấm khiên `"🔒 Đang Thi Mù Dojo — Ẩn Danh Mục Chống Lộ Đề"` (không lộ `PVS` hay bất kỳ mã thật nào!),
      2. Trong `App.tsx`, tự động chỉ hiển thị ô biểu đồ đang thi mù (tương tự `maximizedSlotId`) để ô phụ trong `2v` không hiện mã thật bên cạnh,
      3. Hiện thông báo khóa chống lộ đề rõ ràng trong `StockScreenerTab`, VÀ
      4. Đặt `enforce_t2 = true` cho cổ phiếu VN trong `replay_start_random_blind_drill` để rèn đúng kỷ luật `T+2`!

15. **`BUG-V32-015` (`crates/sumi-yumeko-bridge/src/evidence.rs` — Xuất kèm `manifest.json` SHA-256 chuẩn xác):**
    - Cập nhật `export_kt01_verdict` để mỗi lần xuất gói bằng chứng KT01 đều tự động tạo/cập nhật nguyên tử tệp `manifest.json` trong thư mục đích đúng định dạng mà `verify_research_export` kiểm định (`files` + `sha256` + `as_of`), đảm bảo gọi `yumeko_verify_research_export` ngay sau `yumeko_export_kt01_verdict` trả về `valid == true` 100%!

16. **`BUG-V32-016` (`SumiAgentDrawer.tsx`, `QmvPaCopilotPanel.tsx` & `workspaceStore.ts` — Đồng bộ Offline trực tiếp & Thoát Dojo nguyên tử không văng toast `'MÃ ẨN'`):**
    - Lắng nghe `dataStatus?.offlineMode` trong `SumiAgentDrawer.tsx` để huy hiệu Offline/ACP cập nhật tức thì khi bấm công tắc trên `TopHeader`.
    - Trong `stopReplay()` (`workspaceStore.ts`), khôi phục `ticker` gốc của `panes` trong **cùng một lệnh `set(...)` nguyên tử** với `replay: null`, đồng thời thêm chốt chặn đầu hàm trong `QmvPaCopilotPanel`, `TopDownContextStrip` và `YumekoQmvPanel`: nếu `ticker.startsWith('MÃ ẨN')` khi `!replay?.active` thì bỏ qua không gọi IPC!

17. **`BUG-V32-017` (`StockScreenerTab.tsx` — Bảo toàn đủ bộ lọc mới trong `SavedScreen` & `hasAnyActiveFilter`):**
    - Bổ sung đầy đủ `hideBoCung`, `onlySafeAntiDelisting` và `moneyTierFilter` vào cả 3 hàm `hasAnyActiveFilter`, `snapshotCurrentFilterJson` và `applySavedScreen`.

18. **`BUG-V32-018` (`commands/broker.rs`, `KLineViewport.tsx` & `StockScreenerTab.tsx` — Dọn sạch bản ghi mồ côi `nukida_journal_audits` & Chống phình DOM/Canvas):**
    - Trong `broker_reset_account`, xóa đồng bộ các bản ghi `nukida_journal_audits` của mã đó trong `sumi_workspace.db` để thống kê cách ly giữa `PaperBroker Journal` và `Sumi Agent Arena` khớp nhau tuyệt đối.
    - Trong `KLineViewport.tsx`, đảm bảo khi gỡ chỉ báo sub-pane thì hủy sạch pane trống trên `KLineChart` không để tồn dư hàng chục `<canvas>`.
    - Trong `StockScreenerTab.tsx`, giới hạn render DOM thông minh (ví dụ hiển thị mượt `120` dòng đầu và tự nạp nối tiếp khi cuộn chạm đáy `onScroll`) để giữ tổng DOM nodes nhẹ nhàng `< 6,000` ngay cả sau 100 lần quét liên tiếp!

---

#### WAVE C — POLISH `P2` HOÀN HẢO, TÁI KIỂM TOÁN `110/110` & ĐÓNG GÓI `Sumi.app v3.2.0`

19. **`BUG-V32-019` (`StrategyTesterTab.tsx` & `m4_unified.rs` — Bộ chọn khung `LTF/HTF` & Fallback Offline cho `S11`):**
    - Bổ sung dropdown chọn cặp khung `LTF / HTF` (`15m + 1H`, `5m + 15m`, `1H + 1D`, `1D + 1W`) trên sub-tab `Phái Sinh S11`; khi ở chế độ Offline hoặc mã `VN30F1!` chỉ có dữ liệu `1D`, tự động fallback êm sang `1D + 1W` (tổng hợp `1W` nhân quả từ `1D`) và tinh chỉnh điều kiện kích hoạt trên khung `1D` để sinh lệnh kiểm thử thực tế rõ ràng.
20. **`BUG-V32-020` (`crates/sumi-desktop/src/commands/scanner.rs` — Lọc rổ `QMV30/QMV60/CORE10` trước khi `.take(max_symbols)`):**
    - Áp bộ lọc vũ trụ/rổ cổ phiếu trước khi cắt giới hạn `max_symbols` để gọi `exchangeFilter = "QMV30", maxSymbols = 50` trả đủ tối đa 30 mã trụ QMV30.
21. **`BUG-V32-021` (`crates/sumi-core/src/backtest/m4_unified.rs` — Tinh chỉnh nhịp Đảo Kho `Kho Hàng 6 Phần`):**
    - Bổ sung điều kiện giữ hàng trong sóng tăng mạnh (`suppress_premature_rsi_sell` / đóng cửa trên `MA10` xung lực khỏe không bán non phần lướt) + khoảng nghỉ tối thiểu (`cooldown >= 5` phiên) giữa hai vòng đảo kho liên tiếp để giảm vòng quay nhiễu từ ~190 vòng xuống nhịp sóng thực tế chuẩn QMV, cải thiện rõ rệt Alpha và Max Drawdown trên `HOSE:FPT` & `HOSE:HPG`.
22. **`BUG-V32-022` (`SumiAgentDrawer.tsx` & `PaperBrokerTab.tsx` — Render Markdown Sắc Nét, Cuộn Tới Action Chips & Làm Tròn Bước Giá `Giá LO`):**
    - Viết component `FormattedAgentMarkdown` gọn nhẹ, an toàn XSS trong `SumiAgentDrawer.tsx` để hiển thị đẹp các tiêu đề `###`/`####`, chữ đậm `**...**`, thẻ mã `` `...` ``, danh sách gạch đầu dòng và khối trích dẫn `>`, đồng thời tự cuộn mượt để người dùng nhìn thấy cả nội dung trả lời lẫn dải Action Chips ngay bên dưới.
    - Trong `PaperBrokerTab.tsx`, làm tròn `broker.markPrice` theo đúng `tickSize` của sàn VN khi tự điền vào ô `Giá LO` (xóa bỏ hoàn toàn số thập phân lẻ `66181.818248`).
23. **`BUG-V32-023` (Việt hóa sạch 100% cảnh báo & gỡ dấu backtick thô trên UI):**
    - Việt hóa các thông báo biên độ trong `planner.rs` / `TradePlannerModal` và coaching callouts trong `SessionDebriefModal`; bỏ các dấu backtick Markdown thô `` `...` `` trong chuỗi tiêu đề/huy hiệu thuần văn bản trên `SessionDebriefModal` và tab `Skills WFO`.

---

### III. CỔNG TÁI KIỂM TOÁN BẮT BUỘC (`RE-VERIFICATION GATE`) & ĐÓNG GÓI `Sumi.app`

Sau khi hoàn thành đầy đủ 23 mục sửa code trên:

1. **Chạy sạch toàn bộ cổng kiểm tra biên dịch & unit/integration tests:**
   ```bash
   export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
   npm --prefix ui run typecheck
   npm --prefix ui run test
   npm --prefix ui run build
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   TMP_CFG=$(mktemp -d) && TMP_YCFG=$(mktemp -d)
   SUMI_CONFIG_DIR="$TMP_CFG" YUMEKO_CONFIG_DIR="$TMP_YCFG" cargo test --workspace
   rm -rf "$TMP_CFG" "$TMP_YCFG"
   ```
2. **Tái thực thi Kiểm thử E2E Lõi Rust Thật + Kiểm toán Thị giác Đa phương thức (`0% Mock`):**
   - Khởi chạy cầu nối Tauri IPC thật trong `<Artifact Directory Path>/scratch/qa_v32_reverify/` trên bản sao cô lập của `sumi_market.db` với cờ `window.__SUMI_QA_FORBID_WEB_FALLBACK__ = true` (`__SUMI_QA_FALLBACK_CALLS__ === 0`).
   - Kiểm chứng lại toàn bộ **27 kịch bản từng FAIL + 11 kịch bản từng WARN** (cùng bài test hồi quy các phân hệ còn lại), chụp bộ ảnh đối chứng sau khi vá lưu vào `/Users/mizuhara/workspace/sumi/docs/qa/evidence_v32_verified/` (trên cả `1280×800` & `1440×900`, `Dark` & `Light`), và **bắt buộc dùng `read_file` mở xem trực tiếp từng bức ảnh PNG mới** để xác nhận bằng mắt thường:
     - `RightWidgetBar` hiện đủ 5 tab rõ đẹp, `0px` bị cắt trái ở `Co-Pilot` & `Đối tượng`.
     - `BottomTradingDock` tại `276px` hiện rõ `>= 4` dòng cổ phiếu trong `StockScreenerTab` (khi bật `9 Quả Bóng`) và hiện rõ bảng kết quả `MFE / Ablation / Kho 6 Phần / S11` trong `StrategyTesterTab`.
     - `TopHeader`, `TopDownContextStrip` và `ReplayControlBar` nằm gọn 1 dòng sắc nét, `0` cặp nút đè nhau ở cả `1280×800` & `1440×900`.
     - Mở `SumiAgentDrawer` ở `1280×800` tự nhường không gian giúp biểu đồ `2v` hiển thị rõ nến; bấm `[Vẽ Lên Biểu Đồ]` hiện hình vẽ ngay lập tức trên ô biểu đồ chính; tin nhắn Agent render Markdown đẹp không còn `###`/`**` thô.
     - Light Mode chữ cảnh báo đậm rõ dễ đọc (`>= 4.5:1`), nhãn `QMV_VPA` không đè legend.
     - `TS === Rust` khớp 100% trên `HOSE:HPG` & `HOSE:ACB`; bão 15 mã đạt `3/3` vòng về đúng `HOSE:ACB`; `run_stock_screener` `< 250ms`; `12/12` `SKILL.md` và `19/19` MCP tools `<= 6 KB` JSON hợp lệ; CSDL Yumeko bất biến `0 byte`.
   - Nếu còn bất kỳ 1 điểm lệch hay lỗi thị giác nào trên ảnh chụp mới, sửa ngay lập tức và chụp/kiểm lại cho tới khi đạt **`100% GO`**.
3. **Đóng gói ứng dụng thực tế (`BUG-V32-024`) & Cập nhật Biên bản Nghiệm thu:**
   - Chạy `./scripts/build-macos-app.sh` để biên dịch release và ký gói `~/Applications/Sumi.app` (`v3.2.0`), kiểm tra mở/đóng nhanh `.app` mượt mà.
   - Ghi bổ sung phần **Phụ lục Tái Kiểm Toán Sau Bản Vá (`Post-Fix Verification Addendum — Release Verdict: ✅ GO`)** vào cuối `/Users/mizuhara/workspace/sumi/docs/qa/13_SUMI_V32_QA_UX_BUG_REPORT.md` và dọn sạch toàn bộ tiến trình/tệp tạm ngoài repo trước khi kết thúc.
```
