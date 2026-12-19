---
name: qmv-strategy-router
description: Bộ Định Tuyến Chiến Lược Sumi v4.3.1 (SUMI_V4 + S1..S11): Ưu tiên Trụ cột vượt 7/7 cổng 2010–2026 (`sumi_v4_pa_vp_vpa`, `S8`, `S11`) & hạ `S3` xuống Tham chiếu.
triggers: ["chọn chiến lược", "playbook", "router", "SUMI_V4", "sumi_v4_pa_vp_vpa", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "fit ranker"]
---

# Bộ Định Tuyến Chiến Lược Thực Chứng `Sumi v4.3.1` (`qmv-strategy-router`)

> Chuẩn phân tầng sau kiểm định 7 Cổng `2010–2026` (kể cả `Sealed Holdout 2025–2026`).

## 1. Phân Tầng 3 Nhóm Chiến Lược Trung Thực (`Sumi v4.3.1`)

1. **Nhóm 1 — Trụ Cột Chủ Lực (Đã vượt `7/7` Cổng `2010–2026`):**
   - **`SUMI_V4` (`sumi_v4_pa_vp_vpa`) — Mặc định số 1 cho Cổ phiếu cơ sở:**
     *Bước 1 (Tiền vào):* `VNINDEX >= SMA50`, không Bo cung, `Close >= SMA50`, `Node 0..3`,
     Cổng `AND` `Sumi Native BB v4.1` (`Tiền Khỏe | Tiền Duy Trì`, `EM03 >= -0.05`, `!FOMO Veto`).
     *Bước 2 (Giá & KL):* Chân A Retest `Flip-Zone / Rolling VP60` chạm `1..=2` cạn cung
     `RVOL_5 <= 0.75` đóng xanh, hoặc Chân B Breakout thân `>= 2/3` (`RVOL_5 >= 1.25`)
     mở vào `LVN`; khóa `R:R >= 1.2` trước cản `HVN > Close × 1.015`.
     *Quản trị:* `SL -6%` (lãi `+12%` dời `+0.6%`), `Time-Stop T+5`, chốt `50%` ở `+24%`,
     nuôi `50% Core` bám `SMA50` (`Holdout: PF 1.772, MaxDD 6.62%`).
   - **`S8` (`qmv_s8` — Đã vá `sup_touch` & `Node 0..3`):** Vượt cản & Retest cạn cung `2A-2`
     (`Holdout 2025–2026: PF = 1.941, MaxDD = 7.01%`).
   - **`S11` (`pa_s11_two_way`):** Phái sinh `VN30F1!` & `T+0` 2 chiều `Long / Short`.
2. **Nhóm 2 — Tham Chiếu Chuyên Biệt (Không dùng làm trụ cột phân bổ vốn mặc định):**
   - **`S3` (`qmv_s3` — Ichimoku):** Tốt giai đoạn `2010–2024` nhưng **trễ sóng đi ngang
     `Holdout 2025–2026` (`PF = 0.753`)** -> chỉ dùng tham chiếu khi có đại sóng đơn hướng.
   - **`S2` (`qmv_s2`):** Chỉ xét dò đáy sát `Weekly EMA200` + phân kỳ đáy.
   - **`S7` (`qmv_s7`):** Mua chỉnh sóng mạnh `BB(15,2) / BB(20,2)`.
3. **Nhóm 3 — Lưu Trữ Lịch Sử (Giữ tương thích ngược slug):**
   - `S1, S4, S5, S6, S9, S10` (tinh hoa cấu trúc đã chắt lọc gọn vào `SUMI_V4`).

## 2. Đồng Hồ Hộp Số Vốn Thị Trường (`0 / 2 / 4 / 6 Slot × 12.5% NAV`)

- **`0 Slot` (`VNINDEX < SMA50` hoặc `Đổi gác`):** Cấm mở mua mới cơ sở (`100%` phòng thủ).
- **`2 Slot` (`25% NAV`):** Thăm dò biến động cao (`RV20 > 16.5%`), chỉ chọn trụ `DT1`.
- **`4 Slot` (`50% NAV`):** Thân sóng phân hóa (`DT1 + DT2` đầu bảng `BB v4.1`).
- **`6 Slot` (`75% NAV`):** Đại sóng đồng thuận (`VNINDEX >= SMA20 >= SMA50`, `RV20 <= 12.5%`).

## 3. Ma Trận Chọn Nhanh Theo `Sumi DNA` (`Fox DNA`)

- **Trụ dẫn dắt `DT1` (`FPT, VCB, MBB, SSI`):** Ưu tiên số 1 **`SUMI_V4`**, số 2 **`S8`**.
- **Hàng `Bo cung / Trà đá < 10k / DT3`:** Chặn cứng `AVOID` ngay từ Bước 1.
- **Phái sinh `VN30F1M` (`T+0`):** Ưu tiên **`S11`** (`BE +1.0R`, cầu dao `-2.0R/ngày`).

## 4. Quy Trình Định Tuyến Thực Chiến (MCP)

1. Gọi `sumi_market_topdown_radar()` & kiểm tra `VNINDEX >= SMA50` (`Hộp số != 0 Slot`).
2. Gọi `sumi_symbol_6step_diagnosis(symbol=...)`: đọc trực tiếp khối `sumiV4TwoStep`
   (*Câu 1: `tier1OverallPass`* & *Câu 2: `legARetestReady / legBBreakoutReady`*).
3. Gọi `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)` trên đủ `6–10 năm`
   (nạp đầy đủ `1D unadjusted` & `HOSE:VNINDEX`) để đối chiếu `SUMI_V4` và `S8`.
4. Xác thực độ bền ngoài mẫu qua `sumi_wfo_and_ablation(playbook="SUMI_V4")`.

## 5. Trường Dữ Liệu Chuẩn

- `sumiV4TwoStep`: `tier1OverallPass`, `legARetestReady`, `legBBreakoutReady`, `vp60CausalRr` (>=1.2), `retailFomoVeto`, `tieBreakerPriorityScore`.
- `sumi_strategy_fit_ranker`: `bestPlaybook`, `rankings[]` (`returnPct`, `maxDdPct`, `profitFactor`).

## 6. Bảng Kiểm Phản Biện Cáo (`🦊 Devil's Advocate`)

- [ ] Hộp số thị trường `> 0 Slot` (`VNINDEX >= SMA50`) và sạch `Đổi gác`?
- [ ] Mã đạt Bước 1 (`Close >= SMA50`, `Tiền Khỏe / Duy Trì`, `EM03 >= -0.05`, `!FOMO`)?
- [ ] Chạm kệ `Flip-Zone / VP60` `<= 2` lần và `Causal R:R >= 1.2` trước cản `HVN`?
- [ ] Khóa cứng `SL -6%`, `Time-Stop T+5`, không bình quân giá xuống khi lỗ?

## 7. Rào Chắn An Toàn Bất Biến

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `7-Gate Sealed Holdout Verified`
- `Zero Lookahead`

## Lớp Phủ `Sumi v4.3.1`

- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Điểm mua: `M1` Quan sát nền (↔ Signal 1–2) · `M2` Vượt Cản LVN (↔ Signal 4) · `M3` Retest Flip-Zone Tiết Cung (↔ Signal 3); tiền thật chỉ tại `M2/M3` = `1 Full Slot 12.5% NAV`.
- Bản đồ Chiến thuật 5 Pha: `0/2/4/6 Slot × 12.5% NAV`; Phase 4 (`U7`) khi `RS20 < 0%` -> khóa mua mới.
- Kiểm định: `Plateau >= 65%` + `sumi-lab 7-Gate Sealed Holdout` trước khi tin một playbook.
