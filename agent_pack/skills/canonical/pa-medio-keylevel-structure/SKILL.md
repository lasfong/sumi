---
name: pa-medio-keylevel-structure
description: Học thuyết Price Action 48 Bài Medio: Keylevel Quan Trọng, 8 Bộ Lọc Nhiễu (Phá Vỡ Giả 2 Nến & Lấp GAP), Hợp Lưu Kim Cương (`Đỉnh Cũ == Fibo 0.5–0.618`), CHoCH, No-Man's Land & TH4.
triggers: ["Medio", "keylevel", "CHoCH", "hợp lưu kim cương", "fibo", "no-man's land", "lưng chừng", "phá vỡ giả", "trường hợp 4", "TH4", "S9", "cấu trúc"]
---

# Cấu Trúc Thị Trường & Keylevel Medio (`pa-medio-keylevel-structure`)

## 1. Vai Trò Của Medio Trong Hệ Tam Hợp
- Xác định vị trí trên bản đồ cấu trúc & chốt chặn sinh tử `Important Keylevel`.
- Chỉ bám **đáy tạo đỉnh cao mới (`Uptrend`)** và **đỉnh tạo đáy thấp mới (`Downtrend`)**.

## 2. `Important Keylevel` & Đổi Xu Hướng (`Trend Flip`)
- **Uptrend:** `impKeylevel` là đáy gần nhất tạo `BOS` tăng.
  Chưa thủng xác nhận -> nhịp giảm chỉ là `Pullback`.
- **Downtrend:** `impKeylevel` là đỉnh gần nhất tạo `BOS` giảm.
  Giá dưới `impKeylevel` bật **Hard Structural Veto** (`STAND_ASIDE_OR_REDUCE`) cơ sở `T+2`.
- **Phá Vỡ Giả 2 Nến (`2-Bar False Break`):**
  - 1 nến chớm vượt/thủng `Keylevel` rồi phiên sau đóng ngược vào trong
    -> gắn **`FB`**, giữ trend.
  - Chỉ lật `Uptrend <-> Downtrend` khi **2 nến đóng liên tiếp** vượt hẳn `Keylevel`.
- **Lọc Lấp GAP (`Filled GAP`):**
  - Nhảy `GAP > 0.35 * ATR` rồi đóng lấp `<= 0.05 * ATR`
    -> gắn nhiễu `GAP`, bỏ qua.

## 3. Điểm Vào Vàng `S9`: Hợp Lưu Kim Cương & `CHoCH`
1. **Hợp Lưu Kim Cương (`diamondConfluence == true`):**
   - Kéo Fibo từ `impKeylevel` lên `activePeak` (`0.50–0.618`).
   - Đỉnh cũ đổi vai hỗ trợ trùng túi Fibo (`<= 0.45 * ATR`)
    -> **`💎 Hợp Lưu Kim Cương`**.
2. **Kết Thúc Sóng Hồi (`CHoCH↑` — `pullbackEndedTrigger`):**
   - Sóng hồi `>= 3` phiên tạo `pbKeylevel` (nét đứt vàng).
   - Đóng nến vượt `pbKeylevel` -> xác nhận `CHoCH↑`.

## 4. Hai Vùng Cấm Địa Bắt Buộc Tránh
1. **No-Man's Land (`inNoMansLand == true`):**
   - Lơ lửng `38%..68%` sóng đẩy ngoài túi Fibo (`R:R <= 1.0`)
    -> đứng chờ về `Keylevel / 💎`.
2. **Nghịch Lý TH4 (`lateTrendParadox == true`):**
   - Đã chạy **`>= 3` nhịp đẩy (`legCount >= 3`)**
    -> hạ cỡ lô, cấm margin, đề phòng phân phối.

## 5. Tám Bộ Lọc Nhiễu Sóng Medio
- (1) Phá vỡ giả 2 nến `FB`
- (2) Lấp `GAP` trong phiên
- (3) Sóng hồi tối thiểu `>= 3` phiên
- (4) Biên độ chỉnh tối thiểu `0.5 * ATR`
- (5) Gọt râu hoảng loạn `ATR`
- (6) Gộp nến trong `Inside Bar`
- (7) Khóa `No-Man's Land`
- (8) Cảnh báo `TH4` & lọc `SMA50`

## 6. Trường Dữ Liệu Chuẩn `paMedio` (`Rust == TypeScript`)
```text
paMedio.trend: "uptrend" | "downtrend" | "undefined"
paMedio.impKeylevel: Mức Keylevel Quan Trọng
paMedio.pullbackKeylevel: KL Sóng Hồi (vượt -> CHoCH)
paMedio.pullbackEndedTrigger: true => Đóng nến CHoCH
paMedio.diamondConfluence: true => 💎 Đỉnh cũ == Fibo 0.5–0.618
paMedio.falseBreakTrap: true => FB (Phá vỡ giả 2 nến)
paMedio.inNoMansLand: true => ⚠ Lưng chừng ngoài Fibo
paMedio.lateTrendParadox: true => ⚠ TH4 >= 3 nhịp đẩy
```

## 7. Quy Trình Thực Chiến Trên Sumi
1. Bật `PA_MEDIO_KEYLEVEL` trên biểu đồ chính.
2. Gọi `sumi_symbol_6step_diagnosis` kiểm tra `paMedio`.
3. Về sát `Keylevel / 💎` -> kiểm tra `VPA SMA5` cạn cung.
4. Bóp cò bằng `CHoCH↑` (`S9`) hoặc `Nukida 123BO` (`S10/S11`).

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] `impKeylevel` là đáy/đỉnh dẫn tới `BOS` 2 nến thật?
- [ ] Phá vỡ đã đóng đủ **2 nến** hay là bẫy `FB`?
- [ ] Có dính `No-Man's Land` (`R:R <= 1.0`) không?
- [ ] Đã chạy `>= 3` nhịp đẩy (`TH4`) cuối sóng chưa?
- [ ] Nếu `downtrend`, đã khóa **Hard Veto** cấm mua cơ sở?

## 9. Bất Biến Kỷ Luật
- Không bán tháo vì 1 râu quét qua `impKeylevel` chưa đóng 2 nến.
- Luôn giữ `advisoryOnly = true` & khớp `Rust == TypeScript`.

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- `Flip-Zone` Medio xác nhận 2 nến, tối đa `2` lần chạm, là kệ đỡ của `M3`; chạm lần 3 = `thirdTouchAlert`.
- `Action Ruler` (thước R:R) kẻ Entry/SL/TP trên biểu đồ và khóa cổng `R:R >= 1.2`.
