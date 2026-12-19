---
name: pa-nukida-123bo-execution
description: Price Action 26 Bài Nukida: Hình Học `1-1'-2-3-Đường Chạm-BO`, 13 Nhân Tố, Độc Chiêu `Mô Hình Ngón Tay` (`isFingerPattern`), Quét Râu (`wickSweepPenalty`), Room R & Hủy Limit >= 1.5R.
triggers: ["Nukida", "123BO", "đường chạm", "điểm 3", "ngón tay", "finger pattern", "tòa tháp", "quét râu", "room-to-left", "1.5R", "limit", "S11", "S10"]
---

# Mẫu Hình `123BO`, 13 Nhân Tố & Ngón Tay Nukida (`pa-nukida-123bo-execution`)

## 1. Bốn Điều Kiện Hình Học Cứng `1 - 1' - 2 - 3 - BO`
Thiếu 1 điều kiện -> loại bỏ 100%:
1. **Cân xứng `P1–P2`:** `|P1 - P2| / |P1 - P1'| <= 20%`.
2. **Sạch trước BO:** Không nến nào trong `(P1'..BO-1)` đóng vượt `P1`.
3. **Điểm 3 (`[50%..100%]`):** Hồi đủ sâu **`>= 50%`** đoạn `1->1'`,
  không thủng `P1'`.
4. **Đường Chạm (`Touch Line`) & Phiên `BO`:**
   - `Long`: `Touch = max(bodyTop(P1), bodyTop(P2), min(P1,P2))`;
    `Close > Touch`; `SL = P3`.
   - `Short`: `Touch = min(bodyBot(P1), bodyBot(P2), max(P1,P2))`;
    `Close < Touch`; `SL = P3`.

## 2. Độc Chiêu `Mô Hình Ngón Tay (+)` vs `Quét Râu Xấu (-)`
- **`wickSweepPenalty` (`-8%`):** Râu chọc qua `Touch Line > 25%` biên sóng rồi rụt lại,
  hoặc nến trước `>= 2.4*ATR` râu từ chối `>= 1.2*ATR`
    -> gắn **`⚠ Quét Râu`**.
- **`isFingerPattern` (`+8%`):** Chóp tháp nhọn (`>= 1.6*ATR`),
  bật ngược dựng đứng
  (`>= 2.0*ATR` trong `1..8`p),
    cụm `123BO` quặp trong tháp (`1R <= 2.6*ATR`).
- **Quyền Năng Đảo Chiều (`counterTrendFingerAllowed`):**
  `isFingerPattern && roomToOppR >= 2.5R && !wickSweepPenalty`
  -> **NGOẠI LỆ DUY NHẤT** đánh ngược xu hướng trong `S10 / S11`!

## 3. Chấm Điểm 13 Nhân Tố (7 Nội Tại + 6 Ngoại Tại)
- **7 Nội Tại:** `P1–P2<=10%`;
  `P3∈[50%..78%]`; Nén `<=28`p; Thân `BO>=55%`;
  Sạch `wickSweepPenalty`; `Nested 123BO`; `1R <= 2.2*ATR`.
- **6 Ngoại Tại:** Thuận `MA50` hoặc `isFingerPattern`;
  Vùng hợp lệ; **`Room >= 2.0R`**;
  **`Vol >= 1.20*SMA(Vol,5)`**;
    Cách `MA50 <= 16%`; Thân `BO <= 2.2*ATR`.
- `winProbEst = clamp(32 + 4.2*factors + finger(8) - sweep(8), 20, 92)`.

## 4. Ba Chế Độ Khớp Lệnh & Tự Hủy `Limit >= 1.5R`
1. **`CloseBreakout`:** Thân `BO <= 1.6*ATR` -> khớp `Open[t+1]`.
2. **`RetestLimit`:** Thân `BO > 1.6*ATR`
  -> kê `Limit` tại `Touch Line`:
   - **`CancelledRunaway`:** Giá chạy xa **`>= 1.5R`** chưa khớp -> hủy ngay!
   - **`CancelledStale`:** Quá `8` nến chưa khớp -> tự hủy lệnh.
3. **`EarlyPoint3`:** Kết hợp `VPA Spring / Kill Nến Đỏ` ở Điểm 3.

## 5. Thực Thi 2 Chiều `S11` (`VN30F1M` & Crypto `T+0`)
- Thuận `HTF Medio Keylevel` khi `Room >= 2.0R`.
- Ngược `HTF` duy nhất khi `counterTrendFingerAllowed == true`.
- Chạm **`+1.0R`** dời `SL` về **`Breakeven`**;
  ký quỹ phái sinh `>= 17%`.

## 6. Trường Dữ Liệu Chuẩn `paNukida` (`Rust == TypeScript`)
```text
paNukida.active123bo: { direction, touchLine, stopLoss, oneR }
paNukida.isFingerPattern: true => 🖐 Ngón Tay (+8%)
paNukida.counterTrendFingerAllowed: true => Đảo chiều (Room>=2.5R)
paNukida.wickSweepPenalty: true => ⚠ Quét râu xấu (-8%)
paNukida.roomToOppR: Khoảng trống trái theo R (>= 2.0R)
paNukida.winProbEst: Xác suất ước lượng [20%..92%]
paNukida.recommendedEntryMode: "close_breakout" | "retest_limit"
paNukida.limitOrderState: "working_pending" | "cancelled_runaway"
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Điểm `3` hồi đủ **`50%..100%`** và chưa thủng Điểm `1'`?
- [ ] Sạch bóng **`wickSweepPenalty == false`**?
- [ ] `Room-to-Left` đạt **`>= 2.0R`** (`>= 2.5R` cho Ngón Tay)?
- [ ] Nến `BO > 1.6*ATR` đã đặt `RetestLimit` (tự hủy `1.5R`)?
- [ ] Khối lượng nến `BO` đạt **`>= 1.20 * SMA(Vol, 5)`**?

## 8. Kỷ Luật Thực Thi & Cách Ly `Quarantine`
- Cấm nới rộng `SL`; lệnh không có `SL` bị cách ly `Quarantine`.
- Bật `PA_NUKIDA_123BO` & kiểm chứng qua `sumi_symbol_6step_diagnosis`.
- Không FOMO mua đuổi khi lệnh `Limit` đã hủy ở `1.5R`.

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- `123BO` + `Ngón Tay >= 2.5R` chỉ dành cho Phái sinh `T+0 S11`; cổ phiếu cơ sở vào tại `M2/M3`.
- `Action Ruler` (thước R:R) kẻ Entry/SL/TP trên biểu đồ và khóa cổng `R:R >= 1.2`.
