---
name: pa-nukida-123bo-execution
description: Học thuyết Price Action 26 Bài Nukida: Hình Học Chuẩn `1-1'-2-3-Đường Chạm-BO`, 13 Nhân Tố Nội/Ngoại, Độc Chiêu Đảo Chiều `Mô Hình Ngón Tay / Tòa Tháp` (`isFingerPattern`), Bộ Lọc Quét Râu (`wickSweepPenalty`), Room-to-Left R & Tự Hủy Limit >= 1.5R.
triggers: ["Nukida", "123BO", "đường chạm", "điểm 3", "ngón tay", "finger pattern", "tòa tháp", "quét râu", "room-to-left", "1.5R", "limit", "S11", "S10"]
---

# Mẫu Hình `123BO`, 13 Nhân Tố & Độc Chiêu "Ngón Tay" Nukida (`pa-nukida-123bo-execution`)

## 1. Hình Học Chính Xác Tuyệt Đối Của Mẫu Hình `1 - 1' - 2 - 3 - Đường Chạm - BO`
- Một cụm sóng chỉ hợp lệ là **`123BO`** (`validate_nukida_123bo_geometry`) khi thỏa mãn đồng thời **4 điều kiện toán học cứng** (thiếu 1 điều kiện $\rightarrow$ loại bỏ 100%):
  1. **Đỉnh/Đáy 1 và 2 ngang tầm nhau:** `|P1 - P2| / |P1 - P1'| <= 20%` (`0.20`).
  2. **Không phá vỡ sớm trước BO:** Không có bất kỳ cây nến nào trong đoạn `(P1' .. BO - 1)` đóng cửa vượt hẳn qua `P1` (tôn trọng cấu trúc tích lũy sạch).
  3. **Chiều sâu Điểm 3 chuẩn mực (`[50% .. 100%]`):** Nhịp chỉnh về Điểm 3 **BẮT BUỘC** hồi đủ sâu **`>= 50%`** đoạn `1 -> 1'` (chứng tỏ phe ngược chiều đã dốc sức thử phá nhưng bất thành!) VÀ **TUYỆT ĐỐI KHÔNG vượt qua Điểm `1'`** (`<= 100%`, không phá vỡ cấu trúc gốc!). Điểm 3 nông `< 50%` bị loại bỏ ngay!
  4. **Đường Chạm Ngang (`Touch Line`) & Phiên Phá Vỡ (`BO`):**
     - `Long`: `Touch Line = max(bodyTop(P1), bodyTop(P2), min(P1, P2))`; phiên `BO` đóng cửa dứt khoát `Close > Touch Line` sau khi `Close[t-1] <= Touch Line`. `SL = P3`, `1R = Touch Line - P3`.
     - `Short` (`VN30F1M / Crypto`): Đối xứng hoàn toàn (`Touch Line = min(bodyBot(P1), bodyBot(P2), max(P1, P2))`, `Close < Touch Line`, `SL = P3`, `1R = P3 - Touch Line`).

## 2. Độc Chiêu Học Thuyết Gốc Chương 8 (Bài 20, 22, 24): `"Mô Hình Ngón Tay / Tòa Tháp"` vs `"Quét Râu Xấu"`
> **CẢNH BÁO HỌC THUẬT CỰC KỲ QUAN TRỌNG (ĐÃ CHUẨN HÓA `FIX-04`):** Tuyệt đối KHÔNG được nhầm lẫn giữa **bộ lọc trừ điểm quét râu** với **độc chiêu cộng điểm "Mô hình Ngón Tay"**!
- **(A) Bộ Lọc Xấu — `wickSweepPenalty` (TRỪ `-8%` xác suất, loại bỏ setup xấu):**
  - Xuất hiện cây nến râu dài hỗn loạn quét xuyên mạnh qua Đường Chạm Ngang (`> 25%` chiều cao sóng nhưng đóng cửa rút ngược về phía sau Đường Chạm) hoặc cây nến liền trước biên độ `>= 2.4 * ATR` kèm râu từ chối `>= 1.2 * ATR`. Đây là vùng thanh khoản hỗn loạn làm xấu mô hình `123BO`.
- **(B) Độc Chiêu Cộng Điểm — `isFingerPattern` (`"Mô Hình Ngón Tay / Tòa Tháp"`, CỘNG `+8%` xác suất!):**
  - **Cấu trúc nhận diện:** Trước Điểm `1`, giá lao mạnh tạo một **chóp tháp nhọn cực trị (`Spire / Tower`)** (biên độ lao vào chóp `>= 1.6 * ATR`), rồi **lập tức sập/bật ngược cực gắt** tạo thành Sóng Chủ đảo chiều (`guiding_height >= 2.0 * ATR` trong `1..8` phiên, độ dốc `>= 0.45 * ATR/phiên`), tiếp nối bởi cụm `123BO` các nhịp sau **quặp gọn bên trong tháp** (`P1'` nằm trên đỉnh/đáy tháp ít nhất `10%`, `P3` quặp cao hơn/thấp hơn tháp `>= 15%`, và khoảng SL `1R <= 2.6 * ATR`).
  - **Quyền Năng Đặc Biệt (`counterTrendFingerAllowed == true`):** Khi **`isFingerPattern == true` VÀ `roomToOppR >= 2.5R` VÀ `!wickSweepPenalty`**, đây là **KỊCH BẢN DUY NHẤT ĐƯỢC PHÉP ĐÁNH ĐẢO CHIỀU NGƯỢC XU HƯỚNG CŨ** trong **`S10` và `S11`** (cộng thêm Bit 0 Ngoại tại thay cho đồng thuận `MA50`, mở khóa phản công sớm tại đỉnh/đáy tháp)!

## 3. Hệ Thống Chấm Điểm 13 Nhân Tố (7 Nội Tại + 6 Ngoại Tại) & `Room-to-Left R`
- **7 Nhân Tố Nội Tại (`internalFactorBits`):**
  1. `P1–P2` cân xứng (`<= 10%`); 2. `P3` sâu chuẩn vàng `50%–78%`; 3. Độ nén thời gian gọn (`<= 28` nến từ `P1`); 4. Thân nến `BO` đặc `>= 55%` biên độ; 5. Sạch bóng không bị `wickSweepPenalty`; 6. `Nested 123BO` (mô hình lồng mô hình trong 15 phiên); 7. `SL` chặt `1R <= 2.2 * ATR`.
- **6 Nhân Tố Ngoại Tại (`externalFactorBits`):**
  1. Thuận xu hướng `MA50` HOẶC đạt độc chiêu **`isFingerPattern`**; 2. Nằm trong `Actionable Buy/Sell Zone`; 3. **Khoảng trống bên trái `Room-to-Left >= 2.0R`** (về vùng cản đối diện); 4. Khối lượng nến `BO` xác nhận **`Vol >= 1.20 * SMA(Vol, 5)`**; 5. Không quá dãn xa `MA50` (`<= 16%`); 6. Nến `BO` không quá dãn cực đoan (`body <= 2.2 * ATR`).
- **Xác suất ước lượng (`winProbEst`):** `clamp(32 + 4.2 * totalFactors + (isFinger ? 8 : 0) - (wickSweep ? 8 : 0), 20, 92)`.

## 4. Ba Cách Vào Lệnh & Luật Tự Hủy Lệnh `Limit` Lỡ Tàu (`>= 1.5R`)
1. **`CloseBreakout` (Chuẩn):** Khi thân nến `BO <= 1.6 * ATR` $\rightarrow$ vào ngay tại `Close BO / Open[t+1]`.
2. **`RetestLimit` (Khi nến `BO` quá dài `> 1.6 * ATR`):** Kê lệnh chờ `Limit` tại đúng `Touch Line` để tối ưu `1R`.
   - **Luật Tự Hủy Lỡ Tàu (`CancelledRunaway`):** Nếu giá chạy thẳng bỏ đi đạt **`>= 1.5R` tính từ `Touch Line`** mà chưa quay lại khớp lệnh $\rightarrow$ **TỰ ĐỘNG HỦY LỆNH LIMIT NGAY** (vì nếu sau khi chạy `1.5R` mà giá rơi ngược về `Touch Line` thì cấu trúc tăng đã suy yếu!).
   - **Luật Quá Hạn (`CancelledStale`):** Sau `8` nến không khớp $\rightarrow$ tự hủy.
3. **`EarlyPoint3`:** Dành riêng cho tài khoản giàu kinh nghiệm kết hợp `VPA Spring / Kill Nến Đỏ` ngay tại Điểm 3.

## 5. Kiểm Chứng Trên Sumi
1. Bật `PA_NUKIDA_123BO` trên khung giá: quan sát đường gấp khúc `1 - 1' - 2 - 3 - BO`, đường `Touch Line`, đường `SL Điểm 3`, nhãn **`🖐 Ngón Tay (+ · X.XR)`**, và cảnh báo **`⚠ Quét Râu`**.
2. Gọi `sumi_symbol_6step_diagnosis` kiểm tra `paNukida.active123bo`, `paNukida.isFingerPattern`, `paNukida.counterTrendFingerAllowed`, `paNukida.wickSweepPenalty`, `paNukida.roomToOppR`.

## 6. Case Study So Sánh Trực Quan: `"Mô Hình Ngón Tay (+)"` vs. `"Quét Râu Xấu (-)"`
- **Case A — Độc Chiêu `"Mô Hình Ngón Tay / Tòa Tháp"` (`isFingerPattern == true`, CỘNG ĐIỂM):**
  1. Cổ phiếu/Phái sinh đang giảm mạnh (`Downtrend`), lao thẳng xuống tạo mũi nhọn tháp cực trị (`spireLow = 100`, rơi `>= 1.6 * ATR`).
  2. Lập tức bật đảo chiều dựng đứng tạo Sóng Chủ lên `P1 = 111.2` trong `3` phiên (`guiding_height = 11.2 >= 2.0 * ATR`, tốc độ `>= 0.45 * ATR/phiên`).
  3. Các nhịp tiếp theo **quặp gọn bên trên đáy tháp**: `P1' = 105.0`, `P2 = 111.0`, `P3 = 107.0` (hồi `67.7% ∈ [50%, 100%]`, `1R = 4.0 <= 2.6 * ATR`).
  4. Nến `BO` đóng vượt `Touch Line = 111.0` tại `112.4` kèm `Vol >= 1.2 * SMA5`; khoảng trống về vùng cản cũ phía trên `Room-to-Left = 4.6R >= 2.5R`!
  5. **Kết quả động cơ Rust & KLineChart:** `isFingerPattern = true`, `wickSweepPenalty = false`, `winProbEst` được **cộng `+8%`** (đạt `>= 74%`), **`counterTrendFingerAllowed = true`** $\rightarrow$ Mở khóa quyền đánh đảo chiều sớm trong **`S10 / S11`**!
- **Case B — Bẫy `"Quét Râu Qua Đường Chạm"` (`wickSweepPenalty == true`, TRỪ ĐIỂM):**
  1. Giữa cụm `P1 -> P2 -> P3`, xuất hiện cây nến râu trên chọc vượt quá `Touch Line + 0.25 * legDepth` rồi đóng cửa rụt về dưới `Touch Line` (hoặc phiên `t-1` biên độ `>= 2.4 * ATR` kèm râu từ chối `>= 1.2 * ATR`).
  2. **Kết quả động cơ Rust & KLineChart:** `wickSweepPenalty = true`, **`winProbEst` bị trừ `-8%`**, **`counterTrendFingerAllowed = false`**, biểu đồ gắn nhãn cảnh báo **`⚠ Quét Râu`** $\rightarrow$ Hệ thống tự động loại bỏ không bóp cò!

## 7. Quy Trình Thực Thi Lệnh `S11` Trên Phái Sinh `VN30F1M` & Crypto (`T+0`)
1. Xác định xu hướng khung lớn (`HTF`: `1H` hoặc `1D` `Medio Keylevel`).
2. Trên khung vào lệnh (`LTF`: `5m/15m` hoặc `1D`):
   - **Đánh thuận chiều `HTF`:** Vào `Long` khi `HTF = Uptrend + 123BO Long`, vào `Short` khi `HTF = Downtrend + 123BO Short` (với `Room-to-Left >= 2.0R` và `!wickSweepPenalty`).
   - **Đánh ngược chiều `HTF` (NGOẠI LỆ DUY NHẤT):** Chỉ cho phép khi có **`isFingerPattern == true && roomToOppR >= 2.5R && !wickSweepPenalty`**!
3. Quản lý lệnh tự động:
   - Rủi ro cố định `1.0% NAV / 1R`, ký quỹ phái sinh VN luôn đảm bảo `>= 17%` (không vượt trần hợp đồng).
   - Khi giá đi đúng chiều đạt **`+1.0R`** $\rightarrow$ **Tự động dời `SL` về hòa vốn (`Breakeven`)**.
   - Nếu đặt lệnh chờ `RetestLimit` ở `Touch Line` mà giá chạy bỏ đi **`>= 1.5R`** chưa quay lại $\rightarrow$ **Hủy lệnh `Limit` ngay (`CancelledRunaway`)**!

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Trước Khi Bóp Cò `123BO`
- [ ] Điểm `3` đã hồi đủ sâu **`>= 50%`** và chưa hề phá vỡ Điểm `1'` (`<= 100%`) chưa?
- [ ] Đã kiểm tra sạch bóng **`wickSweepPenalty == false`** (không có cây râu hỗn loạn quét qua Đường Chạm)?
- [ ] **`Room-to-Left`** về vùng cản đối diện có đủ **`>= 2.0R`** (hoặc **`>= 2.5R`** nếu đánh đảo chiều bằng **Mô hình Ngón Tay**)?
- [ ] Nếu nến `BO` quá dài (`> 1.6 * ATR`), đã chuyển sang chế độ `RetestLimit` + khóa tự hủy ở `1.5R` thay vì mua đuổi `SL` xa?
- [ ] Khối lượng nến `BO` đã xác nhận **`Vol >= 1.20 * SMA(Vol, 5)`** chưa?

## 9. Chuẩn Đọc Nhanh Trường Dữ Liệu `paNukida` (Đồng Bộ 1:1 Rust == TypeScript)
```text
paNukida.active123bo               : { direction, p1..p3, touchLine, stopLoss, oneR, retraceRatioP3 }
paNukida.isFingerPattern           : true => 🖐 Mô hình Ngón Tay / Tòa Tháp (+8% winProbEst!)
paNukida.counterTrendFingerAllowed : true => isFingerPattern && roomToOppR >= 2.5 && !wickSweepPenalty
                                     (Kịch bản DUY NHẤT cho phép đảo chiều ngược trend trong S10/S11!)
paNukida.wickSweepPenalty          : true => ⚠ Quét râu dài hỗn loạn qua Đường Chạm (-8% winProbEst!)
paNukida.roomToOppR                : Khoảng trống bên trái tính theo đơn vị R (chuẩn >= 2.0R)
paNukida.winProbEst                : Xác suất ước lượng từ 13 nhân tố [20% .. 92%]
paNukida.recommendedEntryMode      : "close_breakout" | "retest_limit" | "early_point3"
paNukida.limitOrderState           : "working_pending" | "filled_on_retest" | "cancelled_runaway" | "cancelled_stale"
```

## 10. Nguyên Tắc Bất Biến Về Kỷ Luật Thực Thi Nukida
- **Không bao giờ nới rộng `Stop-Loss` sau khi vào lệnh:** `1R = |Touch Line - P3|` được khóa cứng ngay trước khi đặt lệnh; vi phạm SL hoặc mở lệnh không có SL sẽ tự động bị đẩy vào khu cách ly **`Quarantine`** trong Nhật ký và Đấu trường Arena!
- **Không bao giờ đuổi theo lệnh `Limit` đã lỡ tàu (`>= 1.5R`):** Nếu thị trường chạy bỏ đi `>= 1.5R` không quay lại test `Touch Line`, bình tĩnh chấp nhận bỏ qua và chờ mẫu hình `123BO` tiếp theo thay vì FOMO ở vùng `No-Man's Land`!
- **Kiểm toán 13 nhân tố đều đặn:** Ghi lại đầy đủ `internalFactorBits` (7 bit) và `externalFactorBits` (6 bit) trong Nhật ký giao dịch để tự phát hiện nhóm nhân tố nào mang lại lợi thế cao nhất cho phong cách của bản thân.
