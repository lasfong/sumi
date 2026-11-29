# 06. MASTER PROMPT CHẠY 1 LẦN VỚI MODE `/goal`: PHÂN TÍCH, VIẾT SPEC & TRIỂN KHAI HOÀN THIỆN 100% `SUMI v3.2 UNIFIED WORKSTATION + SUMI AGENT`

> **Hướng dẫn khởi chạy 1 chạm cho bạn:**
> 1. Mở một Session mới trong workspace `/Users/mizuhara/workspace/sumi`.
> 2. Gõ lệnh **`/goal`** ở đầu khung chat, sau đó **copy nguyên văn toàn bộ nội dung bên trong khối `markdown` dưới đây** dán vào và nhấn Enter.
> 3. Prompt này đã được **tối ưu hóa chuyên biệt cho chế độ tự hành toàn trình `/goal`** (loại bỏ hoàn toàn điểm dừng chờ duyệt giữa chừng, đồng bộ chính xác 100% với mã nguồn **`Sumi v3.1.0` (`HEAD = 511be1d`)** và gắn chặt với sổ cái tiến độ bền vững [GOAL_EXECUTION_LEDGER.md](file:///Users/mizuhara/workspace/sumi/docs/specs/GOAL_EXECUTION_LEDGER.md) để Agent chạy xuyên suốt từ **Viết Tech Spec $\rightarrow$ `M1` $\rightarrow$ `M2` $\rightarrow$ `M3` $\rightarrow$ `M4` $\rightarrow$ `M5` $\rightarrow$ `M6` $\rightarrow$ `M7` $\rightarrow$ Nghiệm thu 100% Xanh** trong duy nhất 1 lần chạy!).

---

```markdown
Bạn đóng vai **Principal Quantitative Systems Architect, Chief Market Technician (QMV × Medio × Nukida) & Lead Rust/TypeScript/AI-Agent Engineer**.

MỤC TIÊU TỐI THƯỢNG CỦA PHIÊN `/goal` NÀY:
Thực thi **TỰ ĐỘNG TOÀN TRÌNH TRONG 1 LẦN CHẠY DUY NHẤT (ONE-SHOT END-TO-END AUTONOMOUS EXECUTION)** để nâng cấp nền tảng **Sumi `v3.1.0`** (`/Users/mizuhara/workspace/sumi`) lên **`Sumi v3.2 Unified Trading Workstation + Sumi Agent`** — hợp nhất trọn vẹn 100% tinh hoa của **Hệ thống Dòng tiền & VPA QMV**, **Phương pháp Cấu trúc Keylevel Medio (`48 bài`)** và **Phương pháp `123BO` & Thống kê Thực chiến Nukida (`26 bài`)**, phục vụ hoàn hảo cả:
1. **"Bàn Giao Dịch & Tầm Soát Thực Chiến Hàng Ngày"** + **"Lò Luyện Tay Nghề Mù & Phòng Thí Nghiệm Định Lượng"** (`Milestones M1 -> M5`, hỗ trợ cả **Cổ phiếu cơ sở Việt Nam `T+2.5` chia 3 lô `1/3`** lẫn **Phái sinh `HNX:VN30F1!` & Crypto `T+0` đánh 2 chiều `Long/Short`**); VÀ
2. **"Cộng Sự AI Phân Tích Kỹ Thuật, Tự Động Backtest, Tự Thực Hành Dojo & So Găng Cùng Chủ Nhân (`Sumi Agent`)"** (`Milestones M6 -> M7`, kết nối `Antigravity ACP` chuẩn `OpenMausBot / Yumeko`).

> **QUY TẮC TỰ HÀNH `/goal` BẤT BIẾN (KHÔNG DỪNG GIỮA CHỪNG!):**
> - **TUYỆT ĐỐI KHÔNG dừng lại xin phép hay chờ người dùng duyệt Plan sau khi viết Spec!** Sau khi hoàn tất `SUMI_UNIFIED_V3_2_TECH_SPEC.md`, bạn tự kiểm toán chéo với BRD + 13 Invariant Tests rồi **bắt tay ngay lập tức vào code và kiểm thử cuốn chiếu tuần tự từ `M1 -> M2 -> M3 -> M4 -> M5 -> M6 -> M7`**.
> - Sử dụng tệp `/Users/mizuhara/workspace/sumi/docs/specs/GOAL_EXECUTION_LEDGER.md` làm **Sổ cái Tiến độ Bền vững**: ngay khi xong và test xanh mỗi Milestone, cập nhật `[ ] -> [x]` trong tệp đó để bảo toàn trạng thái 100% xuyên suốt phiên chạy dài.
> - **Không dừng lại cho tới khi 100% hạng mục từ `Phase 0` đến `Final Holistic Verification Gate` trong `GOAL_EXECUTION_LEDGER.md` đều hoàn tất thực chất** (không `TODO`, không `unimplemented!()`, không stub giả lập, toàn bộ test Rust & UI xanh 100% với 0 cảnh báo).

---

## 1. BẮT BUỘC NẠP ĐẦY ĐỦ KHO TRI THỨC, BRD & HIẾN PHÁP BẢO MẬT TRƯỚC TIÊN

Trước khi thiết kế hay sửa bất kỳ dòng code nào, bạn **BẮT BUỘC đọc đầy đủ các tài liệu nền tảng sau**:

1. **Quy tắc Bảo mật & Kiến trúc Hiện hành của `Sumi v3.1.0`:**
   - `/Users/mizuhara/workspace/sumi/AGENTS.md`
   - `/Users/mizuhara/workspace/sumi/docs/specs/GOAL_EXECUTION_LEDGER.md`
2. **Cổng Chỉ mục, BRD Workstation (`M1..M5`), Hệ thống Hợp nhất `QMV × Medio × Nukida`, Đặc tả `Sumi Agent` (`M6..M7`) & Đối chiếu Mã nguồn:**
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/00_QMV_KNOWLEDGE_MASTER_INDEX.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/05_SUMI_QMV_WORKSTATION_BRD.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/10_UNIFIED_QMV_PA_TRADING_SYSTEM_AND_SPECS.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/07_SUMI_AGENT_ARCHITECTURE_AND_SPEC.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/04_SUMI_GAP_ANALYSIS_AND_IMPLEMENTATION_ROADMAP.md`
3. **Đặc tả Toán học 09 Chỉ báo Độc quyền (`7 QMV + 2 PA`), 11 Chiến lược (`S1..S11`) & Hai Bộ Toàn Thư Học thuyết Gốc:**
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/03_QMV_CUSTOM_INDICATORS_SPECIFICATION.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/02_QMV_TRADING_STRATEGIES_PLAYBOOK.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/01_QMV_TECHNICAL_ANALYSIS_COMPLETE_DOCTRINE.md`
   - `/Users/mizuhara/workspace/sumi/docs/qmv_research/09_MEDIO_NUKIDA_COMPLETE_PRICE_ACTION_DOCTRINE.md`
   *(Khi cài đặt từng module chỉ báo, chiến lược hoặc biên soạn 12 gói `SKILL.md` cho `Sumi Agent`, hãy tra cứu thêm ví dụ thực chiến & quy tắc biên trong `/Users/mizuhara/workspace/sumi/docs/qmv_research/lecture_digests/01..15*.md` và `/Users/mizuhara/workspace/sumi/docs/qmv_research/pa_digests/00..07*.md`; đồng thời đọc tham khảo mẫu `agy acp` đã chạy thực tế tại `/Users/mizuhara/workspace/yumeko/crates/yumeko-agent-acp/src/lib.rs` ở chế độ Read-Only).*

---

## 2. RANH GIỚI AN TOÀN & BẤT BIẾN KIẾN TRÚC TRÊN NỀN `SUMI v3.1.0` (KHÔNG ĐƯỢC VI PHẠM!)

1. **Tuân thủ tuyệt đối `AGENTS.md` (Owner Security Boundaries):**
   - **Tuyệt đối KHÔNG** truy cập Portainer, SSH, VPS, Cloudflare R2 hay gọi live endpoints `*.hieupb.io.vn`.
   - **Tuyệt đối KHÔNG** thêm `.github/workflows` GitHub Actions.
   - **Tuyệt đối KHÔNG** đọc, in, log hay commit `.env`, `secrets/`, `alerts_secrets.json`, hoặc bất kỳ file thật nào bên trong `~/.config/sumi/*` và `~/.config/yumeko/*`. Mọi bài kiểm thử liên quan tới vault, sync, workspace DB hay `sumi-agent-memory` / `sumi-agent-acp` **bắt buộc chạy trong `tempfile::TempDir` cô lập**.
   - **Tuyệt đối Read-Only với `/Users/mizuhara/workspace/yumeko`:** Không sửa đổi bất kỳ file hay DB nào của Yumeko. Mọi kết nối tới SQLite của Yumeko trong `crates/sumi-yumeko-bridge` bắt buộc dùng `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`, kèm **Graceful Standalone Fallback** khi máy không có Yumeko DB.
2. **Kế thừa & Tương thích Ngược 100% với Hạ tầng `Sumi v3.1.0` (`HEAD = 511be1d`):**
   - **Kế thừa `crates/sumi-yumeko-bridge`:** Đã có sẵn `YumekoReadOnlyBridge`, `kVND <-> VND` Scale Guard, `KT01GateVerdictV1` exporter và Twin IPC (`sumi://inspect` $\leftrightarrow$ `yumeko://ask`). Hãy **mở rộng trực tiếp crate này** (không tạo bridge trùng lặp trong `sumi-data`).
   - **Kế thừa & mở rộng `sumi mcp` trong `crates/sumi-cli/src/mcp.rs`:** Đã có sẵn 5 MCP tools (`sumi_kt01_analyze_symbol`, `sumi_mtf_screen`, `sumi_run_backtest`, `sumi_market_breadth_rrg`, `sumi_export_kt01_verdict`). Bắt buộc **giữ nguyên 100% tên và tương thích đầu vào/đầu ra của 5 tools này**, đồng thời mở rộng registry MCP để cung cấp trọn bộ 14 công cụ `< 6 KB` của `Sumi Agent`.
   - **Bảo toàn khóa cách ly `True Blind Replay Drill` (`!replay.blindDrill.revealed`):** Mọi panel mới (`QMV/PA Co-Pilot`, `Fox DNA`, `9-Ball Radar`, `Trade Planner`, và `Sumi Agent Drawer`) khi đang ở chế độ Luyện Mù chưa lật mở đều **cấm tuyệt đối làm lộ mã cổ phiếu thật, năm thật hay dữ liệu cơ bản Yumeko**, và chỉ được tính toán trên dữ liệu nhân quả `<= cutoff`.
   - **Đường dẫn đa nền tảng:** Luôn sử dụng `sumi_data::paths::{sumi_config_dir, sumi_data_dir, yumeko_config_dir, yumeko_data_dir}` (macOS + Windows 10/11 + Linux), không bao giờ hardcode `/Users/...` trong mã nguồn Rust.
3. **Nhân quả Tuyệt đối (`100% Causal <= t` / `DEF-001`), Độ phức tạp $O(N)$ & Vi cấu trúc Chuẩn xác:**
   - `crates/sumi-core` giữ nguyên tính chất thuần tính toán (`f64`/`i64`, không SQLite, không `tokio`, không network).
   - Mọi chỉ báo trong 09 chỉ báo (`7 QMV + 2 PA`), bộ đếm chạm, sơ đồ nút `0..8`, `Z50_Safe`, `Medio Important Keylevel`, `Nukida 123BO` (`CausalSwingBuffer` $O(1)$), căn chỉnh đa khung `HTF -> LTF`, `Fox DNA`, Bàn cờ 9 Quả Bóng và Sổ cái Backtest phải khớp từng bit (`bit-exact`) giữa `candles[..=t]` và phần tử `t` của `candles[..N]`.
   - Phân tách chính xác vi cấu trúc **(a) Cổ phiếu cơ sở VN** (`HOSE ±7% / HNX ±10% / UPCOM ±15%`, Long-Only, khóa Trần/Sàn cứng, bước giá `10/50/100đ`, lô `100`, mốc `2022-08-29` chuyển `T+3 -> T+2`, phí `0.15%`, thuế bán `0.10%`) và **(b) Phái sinh `HNX:VN30F1!` & Crypto** (`T+0` 2 chiều `Long & Short`, hệ số nhân `100.000đ/điểm`, bước giá `0.1` cho `VN30F`).

---

## 3. LỘ TRÌNH THỰC THI CUỐN CHIẾU TỰ ĐỘNG (`PHASE 0 -> M1..M7 -> FINAL GATE`)

Luôn đảm bảo `PATH` khi chạy lệnh shell:
`export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"`

### Phase 0 — Khảo sát Mã nguồn `v3.1.0` & Xuất bản `SUMI_UNIFIED_V3_2_TECH_SPEC.md`
- Đọc nhanh các điểm giao tiếp chính trong `sumi-core`, `sumi-data`, `sumi-yumeko-bridge`, `sumi-cli`, `sumi-desktop`, `ui/src` và `yumeko-agent-acp` (Read-Only).
- Viết bản đặc tả kỹ thuật chi tiết tại `/Users/mizuhara/workspace/sumi/docs/specs/SUMI_UNIFIED_V3_2_TECH_SPEC.md` định nghĩa rõ toàn bộ SQLite schemas, Rust structs/enums/traits, MCP tool schemas (`< 6 KB`), Tauri IPC commands + `ui/src/api/webFallback.ts`, và thiết kế UI components cho cả `M1..M7`.
- Đánh dấu `[x]` Phase 0 trong `GOAL_EXECUTION_LEDGER.md` và **chuyển ngay sang `M1`**.

### Milestone M1 — Hạ tầng Dữ liệu Bổ sung & Mở rộng `sumi-yumeko-bridge`
- Đảm bảo chuỗi giá `Adjustment::Unadjusted` (`CafeF Raw`) được kiểm tra/nạp bổ sung an toàn vào `sumi_market.db` phục vụ lọc mệnh giá thật cổ phiếu `Trà đá (< 10.000đ)` trong lịch sử.
- Bổ sung công cụ/command `Pre-warm` tải lịch sử nội ngày (`5m, 15m, 30m, 1H, 1W`) cho rổ trọng điểm (`HOSE:VNINDEX`, `HOSE:VN30`, `HNX:VN30F1!`, `QMV60`) có xử lý lỗi mạng mượt mà.
- Mở rộng `crates/sumi-yumeko-bridge` (giữ nghiêm `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`): thêm bộ tính tự động **Cổng `"Không được chết"` (5 tiêu chí)** & **`Beneish M-Score`** từ BCTC PIT của Yumeko, đọc trọn bảng phân nhóm **`qmv_division_daily`** (>1.000 mã) cho 9 Quả Bóng, và hàm `Blackbox Proxy Calibration`.
- Kiểm thử xanh workspace & cập nhật `GOAL_EXECUTION_LEDGER.md`.

### Milestone M2 — Bộ 07 Chỉ báo Cấp Mã (`5 QMV + 2 PA`), Hồ sơ `Fox DNA` & `QMV/PA Chart Co-Pilot`
- Sửa dứt điểm phân loại nến `Trần cứng (+100) / Sàn cứng (-100)`, ngưỡng quy tắc `1/3` độc lập màu nến và lọc nhiễu vẽ nến `ATO 100 cổ` trong `sumi-core`.
- Triển khai chuẩn toán học nhân quả $O(N)$ cho 7 chỉ báo cấp mã:
  1. `QMV_MERGED_VPA` (bóng nến ghép động 2–3 phiên tại vùng đặc biệt, `SMA(Vol, 5)`, chuỗi `T+3`, `Kill Nến Đỏ/Xanh`, phủ định Upthrust 3 phiên, cảnh báo `Tiết cung -> Nổ Vol = Cây thông Noel` & `Đạp ga không chạy`).
  2. `QMV_ZONE_3TOUCH` (gọt râu hoảng loạn, đếm `Touch #1/#2/#3`, hợp lưu `MA/Fibo`, `causal_rr_ratio[t]`).
  3. `QMV_SMART_MONEY_CYCLE` (sơ đồ nút `0..8` & 3 pha tâm lý, phân biệt `Hộp 2` vs `Hộp 7`).
  4. `QMV_REGIME_RIBBON_DIV` (tự động chuyển mạch `Trending vs Sideways`, khóa cảnh báo bán non `RSI > 70` trong Uptrend, `Weekly EMA200`, `BB(15, 2)` tụt dải lần 2, `CCI + SMA(CCI)` + phá trendline `RSI/CCI`, phân kỳ 3 đáy `MACD` & `Hidden Divergence`).
  5. `QMV_BLACKBOX_PROXY` (`SP = TM - TS`, `TMC + TMA20 + TMA50`, `DSPI`, `MPICP`, bộ giảm chấn `Z50_Safe` triệt tiêu 2 bẫy chuẩn hóa 50 phiên, thang `0–5★ + Tốt hơn/Kém hơn`, đồng thời nối vào fallback proxy của `qmvRealIndicators.ts`).
  6. `PA_MEDIO_KEYLEVEL_STRUCTURE` (`Keylevel quan trọng`, 8 lọc nhiễu + lọc `GAP` lấp ngược ngay, `2-Bar True Break vs False Break`, tách `Sóng hồi` vs `Xu hướng hồi`, `CHoCH` kết thúc sóng hồi, hợp lưu kim cương `Đỉnh cũ == Fibo 0.5–0.618`, `No-Man's Land` & cảnh báo `Nghịch lý Trường hợp 4`).
  7. `PA_NUKIDA_123BO_ENGINE` (`CausalSwingBuffer` $O(1)$, `Vùng Mua/Bán` vs `Vùng Bò/Gấu`, `1 - 1' - 2 - 3 - Đường chạm ngang - BO` Long & Short, `Mô hình trong mô hình`, `Mô hình Ngón tay`, chấm điểm 13 yếu tố Nội/Ngoại + `VPA SMA5`, `Room-to-Left R`, cò `Early / Market / Limit` & tự hủy Limit khi giá chạy `>= 1.5R`).
- Triển khai `FoxDnaProfiler` (phân lớp hành vi, tỷ lệ Breakout thật vs Bull-trap `T+3`, phân phối `Max R (MFE)` chọn `Optimal Fixed R`, chỉ báo hợp vía nhất).
- Tích hợp lên `KLineChart v10`, tạo **04 `Chart Templates`** trên `TopHeader.tsx` và mở rộng `RightWidgetBar.tsx` với bảng chẩn đoán **`QMV/PA Co-Pilot & Fox DNA`** (tuân thủ khóa `Blind Drill`).
- Viết & chạy xanh các bài test bất biến `M2`, cập nhật `GOAL_EXECUTION_LEDGER.md`.

### Milestone M3 — Trạm Radar Top-Down, Độ rộng `BB` & Bàn cờ 9 Quả Bóng
- Triển khai `QMV_MARKET_BREADTH_BB` (`BBS20 / BBS50 / BBS200`, trần tỷ trọng `3/3..0/3`, cảnh báo `BBS20 >= 80–85%` & bẫy hậu kiểm `BBS200 > 80%` phân kỳ âm), `QMV_9BALL_ROTATION` (ma trận `3×3` + ô `Trà đá`, Cảnh báo Đỉnh #1 & Báo động Đỏ #2 `"Đổi gác" DT3 -> DT1`), bộ lọc `detect_bo_cung_manipulation`, và mở rộng `scanner/catalog.rs` (`qmv.v2.*`, `pa.*`).
- Nâng cấp `StockScreenerTab.tsx` với Thanh Nhiệt kế Tổng vốn, Ma trận tương tác 9 Quả Bóng, cột `0–5★ Tốt hơn/Kém hơn`, cờ `Không được chết / M-Score` và nút gạt `Ẩn mã Bo cung quay tay`.
- Kiểm thử xanh (`< 25 ms` toàn sàn) & cập nhật `GOAL_EXECUTION_LEDGER.md`.

### Milestone M4 — Sổ cái Đa Lô `T+2` & Phái sinh `T+0` 2 Chiều, 11 Playbook `S1..S11` & Đảo Kho 6 Phần
- Nâng cấp `sumi-core::backtest` hỗ trợ trọn vẹn:
  - **Sổ cái Đa Lô `T+2` (`Per-Tranche T+2 Lot Ledger`):** Theo dõi mở khóa `T+2` (hoặc `T+3` trước `29/08/2022`) riêng từng lô, giải ngân `1/3 – 1/3 – 1/3`, **`PartialExit` (`Cut 1/2` cứu hộ bán riêng các lô đã về tài khoản)**, cổng trước lệnh **`RR > 1.0`**, cắt lỗ thời gian **`T+3/T+4 Setup Time-Stop`**, và chặn lãi lai **`max(Medio Keylevel, 2/3 Sóng Parabolic)`**.
  - **Trình mô phỏng `Đảo Kho 6 Phần` (`SixPartInventorySimulator`)** bắt buộc cover đủ cổ phiếu khi chỉnh về hỗ trợ hoặc vượt cản retest thành công, so sánh trực tiếp với `Buy & Hold`.
  - **Chế độ Phái sinh `VN30F1M` & Crypto `T+0` 2 Chiều (`TwoWayDerivativesEngine`):** Căn chỉnh đa khung nhân quả (`HTF` đã đóng), đánh `Long & Short`, hệ số nhân `100.000đ` (`VN30F`), định cỡ `1%–2% NAV` theo `1R`, tự kéo `Breakeven` ở `+1R`, tự hủy `Limit >= 1.5R`, cầu dao `-2R/ngày`.
- Cài đặt đầy đủ **11 Playbook (`S1..S8` QMV v2 + `S9` Medio Pullback End + `S10` QMV VPA × Nukida 123BO + `S11` Pure Medio/123BO Two-Way)**, bộ bật/tắt tách lớp `Ablation`, bảng phân phối `Max R (MFE)` chọn `Fixed R` tối ưu, và nâng cấp `StrategyTesterTab.tsx`.
- Kiểm thử xanh các bất biến `M4` & cập nhật `GOAL_EXECUTION_LEDGER.md`.

### Milestone M5 — `1-Click Trade Planner`, Nhật ký Thống kê Nukida & Phòng Tập Mù `Trading Dojo`
- Mở rộng `TradePlannerModal.tsx` & khung vẽ `Long/Short R:R`: kiểm cổng `RR > 1.0`, chia sẵn 3 phiếu lệnh lô `1/3` chẵn `100` cổ + chuông `T+3` cho Cơ sở, hoặc tính số hợp đồng `1%–2% NAV` theo `1R` + nhắc `Breakeven +1R` cho `VN30F1M`/Crypto.
- Nâng cấp Nhật ký giao dịch (`sumi-core::journal` + `PaperBrokerTab.tsx` + `workspace_db.rs`): lưu `NukidaFactorAuditRecord` (13 yếu tố Nội/Ngoại, `Early/Market/Limit`, `Max R (MFE)` cắt trần `10R`, và công tắc **Cô lập Lệnh `"Vào sai quy tắc"` (`Rule-Violation Quarantine`)** tách rời khỏi thống kê phương pháp!).
- Mở rộng `ReplayControlBar.tsx` & `SessionDebriefModal.tsx` thành **`QMV/PA Trading Dojo`** hoàn chỉnh: Bộ đề thi lịch sử mù theo chủ đề (`Scenario Packs S1..S11`), chế độ Thống kê tĩnh (`Static Sample Tagging`) và **Giám khảo Chấm Điểm Kỷ Luật (`0–100đ`)**.
- Kiểm thử xanh `TEST-PA-04-NUKIDA-QUARANTINE-STATS-SEPARATION` & cập nhật `GOAL_EXECUTION_LEDGER.md`.

### Milestone M6 — `Sumi Agent` Core (`agy acp`, 12 Canonical Skills, MCP Tools & Drawer `⌘J`)
- Tạo crate `crates/sumi-agent-memory`: chỉ mục `SQLite FTS5` (`unicode61`) trên toàn bộ kho `docs/qmv_research/` (`01..10`, `lecture_digests/`, `pa_digests/`), gói `agent_pack/` (`CONSTITUTION.md` byte-stable, `TRADER_PROFILE.md`, 5 tệp `steering/`, **trọn bộ 12 `Canonical Skills` (`SKILL.md`)** phủ kín QMV + Medio + Nukida, `skills/learned/` & `.skill_ledger.jsonl` có băm `SHA-256`), và sổ cái Ký ức Kép PIT-gated (`resolved_date <= as_of`).
- Mở rộng MCP Server trong `crates/sumi-cli/src/mcp.rs` (giữ nguyên 5 tools `v3.1.0` + bổ sung đầy đủ bộ 14 công cụ chuyên sâu `< 6 KB` của `Sumi Agent`).
- Tạo crate `crates/sumi-agent-acp` chuẩn `OpenMausBot / Yumeko` (`PooledAgyAcpWorker` qua `stdio`, xóa 13 env API key ngoại lai để dùng `oauth-personal`, chọn model + `thought_level`, `session/resume`, cô lập stream 0 bleed, `PermissionPolicy` Fail-Closed trả `reject_once`, kèm `Deterministic Offline Fallback`).
- Tích hợp Tauri IPC commands vào `crates/sumi-desktop` và xây dựng **`Sumi Agent Co-Pilot Drawer` (`⌘J` / nút trên `TopHeader.tsx`)** có Action Chips vẽ trực tiếp `Keylevel Medio + 123BO + Khung R:R` lên `KLineViewport` và mở kết quả Backtest tại Dock.
- Kiểm thử xanh `M6` & cập nhật `GOAL_EXECUTION_LEDGER.md`.

### Milestone M7 — Tự Thực Hành Dojo, Đấu Trường `Bạn vs. Sumi Agent` & Tự Tiến Hóa Kỹ Năng Qua Cổng `WFO`
- Hoàn thiện vòng lặp **Tự Luyện Tập Mù (`Autonomous Dojo Sparring`)** cho `Sumi Agent` (giải đề Dojo mù khóa cứng `<= cutoff`, chấm điểm `R-Multiple` & kỷ luật `0–100đ`, tự viết `Lesson Candidate` khi điểm `< 80` hoặc lỗ `> 1R`).
- Xây dựng **Đấu trường Đối chiếu `Bạn vs. Sumi Agent` (`Co-Benchmark & Twin-Track Arena`)** và tab/modal **`Agent Lab & Brain`** (so sánh Backtest cùng điều kiện phí/thuế/`T+2` có tách lỗi `"Vào sai quy tắc"`, giải cùng 1 đề Dojo mù và vẽ đè lệnh 2 bên lên cùng biểu đồ).
- Xây dựng **Cổng Phong Thần Kép cho `Learned Skills`** bắt buộc vượt kiểm định `WFO 5-Fold` (`N >= 30`, `WFE >= 50%`, không vi phạm `CONSTITUTION.md`), trình người dùng bấm `[Duyệt]` / `[Bác bỏ]` / `[Hoàn tác 1 chạm]` qua `.skill_ledger.jsonl`.
- Kiểm thử xanh `M7` & cập nhật `GOAL_EXECUTION_LEDGER.md`.

---

## 4. CỔNG NGHIỆM THU BẮT BUỘC TRƯỚC KHI KẾT THÚC PHIÊN `/goal` (`DEFINITION OF DONE`)

Bạn chỉ được phép kết thúc phiên `/goal` khi đã xác nhận thực tế cả 3 điều kiện sau:
1. **Đủ 13/13 Bài Kiểm Thử Bất Biến PASS 100%:**
   - `TEST-QMV-CAUSAL-PREFIX`, `TEST-QMV-VN-LIMIT-CANDLE`, `TEST-QMV-Z50-DEAD-SPAN`, `TEST-QMV-TRANCHE-T2-CUT-HALF`, `TEST-QMV-RR-AND-TIMESTOP`, `TEST-QMV-GUARD-CHANGE-CASH`
   - `TEST-PA-01-CAUSAL-PREFIX-NO-REPAINT`, `TEST-PA-02-MEDIO-GAP-AND-FALSE-BREAK-FILTER`, `TEST-PA-03-NUKIDA-123BO-GEOMETRY-AND-STALE-LIMIT`, `TEST-PA-04-NUKIDA-QUARANTINE-STATS-SEPARATION`
   - `TEST-QMV-ACP-FAIL-CLOSED-POLICY`, `TEST-QMV-AGENT-PIT-MEMORY`, `TEST-QMV-SKILL-WFO-GATE`
2. **Đủ 06 Lệnh Kiểm Định Toàn Trạm trong `AGENTS.md` XANH 100% (0 lỗi, 0 warning):**
   ```bash
   export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
   npm --prefix ui run typecheck
   npm --prefix ui run test
   npm --prefix ui run build
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
3. **Sổ cái `docs/specs/GOAL_EXECUTION_LEDGER.md` đã được tích `[x]` đầy đủ 100%**, kèm báo cáo nghiệm thu thực nghiệm chạy trên kho dữ liệu thật `sumi_market.db`.
```
