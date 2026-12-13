---
name: qmv-strategy-router
description: Bộ Định Tuyến Chiến Lược Sumi v4.0 (SUMI_V4 + S1..S11): Ưu tiên Trụ cột vượt 7/7 cổng 2010–2026 (`sumi_v4_pa_vp_vpa`, `S8`, `S11`) & hạ `S3` xuống Tham chiếu.
triggers: ["chọn chiến lược", "playbook", "router", "SUMI_V4", "sumi_v4_pa_vp_vpa", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "fit ranker"]
---

# Bộ Định Tuyến Chiến Lược Thực Chứng `Sumi v4.0` (`qmv-strategy-router`)

> Chuẩn phân tầng sau kiểm định 7 Cổng `2010–2026` (kể cả `Sealed Holdout 2025–2026`).

## 1. Phân Tầng 3 Nhóm Chiến Lược Trung Thực (`Sumi v4.0`)
1. **Nhóm 1 — Trụ Cột Chủ Lực (Đã vượt `7/7` Cổng `2010–2026`):**
   - **`SUMI_V4` (`sumi_v4_pa_vp_vpa`) — Mặc định số 1 cho Cổ phiếu cơ sở:**
     *Bước 1 (Tiền vào):* `VNINDEX >= SMA50`, không Bo cung, `Close >= SMA50`, `Node 0..3`,
     Cổng `AND` `Sumi Native BB v4.1` (`Tiền Khỏe | Tiền Duy Trì`, `EM03 >= -0.05`, `!FOMO Veto`).
     *Bước 2 (Giá & KL):* Chân A Retest `Flip-Zone / Rolling VP60` chạm `1..=2` cạn cung
     `RVOL_5 <= 0.75` đóng xanh, hoặc Chân B Breakout thân `>= 2/3` (`RVOL_5 >= 1.25`)
     mở vào `LVN`; khóa `R:R >= 1.2` trước cản `HVN > Close × 1.015`.
     *Quản trị:* `SL -6%` (lãi `+12%` dời `+0.6%`), `Time-Stop T+5`, chốt `50%` ở `+24%`,
     nuôi `50% Core` bám `SMA50` (`Holdout 2025–2026: PF = 1.772, MaxDD = 6.62%`).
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
- **Midcap nhạy sóng `DT2`:** Ưu tiên **`SUMI_V4`** (Chân A Retest cạn cung) & **`S8`**.
- **Hàng `Bo cung / Trà đá < 10k / DT3`:** Chặn cứng `AVOID` ngay từ Bước 1.
- **Phái sinh `VN30F1M` (`T+0`):** Ưu tiên **`S11`** (`BE +1.0R`, cầu dao `-2.0R/ngày`).

## 4. Quy Trình Định Tuyến Thực Chiến (MCP)
1. Gọi `sumi_market_topdown_radar()` & kiểm tra `VNINDEX >= SMA50` (`Hộp số != 0 Slot`).
2. Gọi `sumi_symbol_6step_diagnosis(symbol=...)`: đọc trực tiếp khối `sumiV4TwoStep`
   (*Câu 1: `tier1OverallPass`* & *Câu 2: `legARetestReady / legBBreakoutReady`*).
3. Gọi `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)` trên đủ `6–10 năm`
   (nạp đầy đủ `1D unadjusted` & `HOSE:VNINDEX`) để đối chiếu `SUMI_V4` và `S8`.
4. Xác thực độ bền ngoài mẫu qua `sumi_wfo_and_ablation(playbook="SUMI_V4")`.

## 5. Trường Dữ Liệu Chuẩn `sumiV4TwoStep` & `sumi_strategy_fit_ranker`
```text
sumiV4TwoStep.tier1OverallPass       : Đạt Bước 1 (SMA50 + Node 0..3 + BB v4.1)
sumiV4TwoStep.nativeBbStatusLabelVi  : Tiền Khỏe / Tiền Duy Trì / Bão Hòa / Tiền Yếu
sumiV4TwoStep.tieBreakerPriorityScore: Điểm ưu tiên vốn 0..100 khi đầy Slot
sumiV4TwoStep.retailFomoVeto         : Cờ khóa mua đuổi MPICP_v4 >= 82
sumiV4TwoStep.legARetestReady        : Chân A Retest Flip-Zone/VP60 <=2 chạm cạn cung
sumiV4TwoStep.legBBreakoutReady      : Chân B Breakout >=2/3 thân mở vào LVN
sumiV4TwoStep.vp60CausalRr           : Tỷ lệ R:R nhân quả trước nút cản HVN (>=1.2)
bestPlaybook                         : Mã chiến lược đứng đầu (SUMI_V4, S8, S11...)
rankings[]                           : { playbook, returnPct, maxDdPct, profitFactor }
```

## 6. Chuẩn Trình Bày Khuyến Nghị Định Tuyến (`4 Dòng Rõ Ràng`)
1. **Hộp Số Thị Trường:** Nêu rõ `0 / 2 / 4 / 6 Slot` và trạng thái `VNINDEX vs SMA50`.
2. **Câu 1 (Tiền Vào) & Câu 2 (Giá – Lượng):** Trích trực tiếp `sumiV4TwoStep`.
3. **Chiến lược & Kỷ luật lệnh:** Nêu `SUMI_V4` / `S8` / `S11`, `SL -6%`, `Time-Stop T+5`, `+24%`.
4. **Phản biện Cáo (`🦊 Devil's Advocate`):** Nêu rõ mốc hủy kịch bản.

## 6. Bảng Kiểm Phản Biện Cáo (`🦊 Devil's Advocate`)
- [ ] Hộp số thị trường `> 0 Slot` (`VNINDEX >= SMA50`) và sạch `Đổi gác`?
- [ ] Mã đạt Bước 1 (`Close >= SMA50`, `Tiền Khỏe / Duy Trì`, `EM03 >= -0.05`, `!FOMO`)?
- [ ] Chạm kệ `Flip-Zone / VP60` `<= 2` lần và `Causal R:R >= 1.2` trước cản `HVN`?
- [ ] Khóa cứng `SL -6%`, `Time-Stop T+5`, không trung bình giá xuống khi lỗ?

## 7. Rào Chắn An Toàn Bất Biến
- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `7-Gate Sealed Holdout Verified`
- `Zero Lookahead`
