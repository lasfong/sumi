---
name: qmv-active-exit-rebalance-s8
description: Giao thức Phòng Thủ, Chốt Lời Chủ Động, Cắt 1/2 Cứu Tài Khoản T+2, Khoá Hộp 7 Tái Phân Phối, Đỉnh Cây Thông Noel & Kho 6 Phần (`4/6 + 2/6`).
triggers: ["chốt lời", "cắt lỗ", "phòng thủ", "cắt 1/2", "hộp 7", "phân phối", "tái phân phối", "cây thông noel", "kho 6 phần", "đứng ngoài", "hạ tỷ trọng"]
---

# Giao Thức Phòng Thủ, Cắt `1/2` & Kho 6 Phần (`qmv-active-exit-rebalance-s8`)

## 1. Triết Lý Bảo Toàn Vốn QMV
- Kẹt `Hộp 7 Tái Phân Phối` hoặc ôm qua đỉnh `Cây Thông Noel` xóa sạch lãi năm.
- Ưu tiên #1 khi `actionStance == "STAND_ASIDE_OR_REDUCE"` hoặc `guardChangeRedAlert`.

## 2. Năm Tín Hiệu Báo Động Đỏ Phải Hạ Tỷ Trọng Ngay
1. **Hard Structural Veto (`Node 6/7/8` hoặc `Medio Downtrend`):**
   - Cấm mua mới / bình quân giá xuống (trừ đáy dài hạn `S2`).
   - Đang kẹt hàng: canh hồi về `impKeylevel / SMA20` hạ về tiền mặt.
2. **Đỉnh Cây Thông Noel (`ChristmasTreeClimax`):**
   - Tăng `>= 18%`/20p + tiết cung `1–2`p rồi nổ Vol `>= 1.70*SMA5` đỏ/râu dài
    -> chốt `1/2..100%`.
3. **`Kill Nến Xanh` (`killGreen`) & `Upthrust` Thất Bại:**
   - Trong `<= 5` phiên sau breakout,
    nến đỏ thủng giá mở cửa nến xanh -> cắt ngay.
4. **Gãy Trung Hạn (`2 Phiên < SMA50`) & Đổi Gác (`guardChangeRedAlert`):**
   - Tiền rút khỏi `DT1` sang Penny `< 10k`
    -> hạ trần vốn `0/3..1/3`.
5. **Chặn Lãi `2/3` Sóng Parabolic (`qmv_wave_trailing_2_3`):**
   - Lãi `>= +24%` (`>= 6*ATR`)
    -> nâng chặn lãi lên **`Entry + 2/3*(Peak-Entry)`**.

## 3. Quy Tắc Sinh Tử `T+2`: `"Cầm 2/3 Hàng Gãy Nền -> Cắt Ngay 1/2"`
- **Tình huống:** Lô 1 (`1/3`) đã về `T+2`,
  Lô 2 (`1/3`) đang kẹt `T+1`,
  giá đóng đỏ thủng `SMA20` gần giá vốn hoặc lỗ `>= 2.5%`.
- **Lệnh cấp cứu (`PartialSupportRescue`):**
  - Bán ngay **`1/2` tổng vị thế** (= toàn bộ Lô 1 khả dụng `T+2`).
  - Xoay danh mục về **`2/3 Tiền mặt : 1/3 Cổ phiếu`** (`lỗ tối đa < 1.5% NAV`).

## 4. Chiến Thuật "Kho 6 Phần" (`4/6 Cốt Lõi + 2/6 Xoay Vòng`)
- Áp dụng cho đầu tàu `DT1` nắm dài hạn (`FPT, VCB, HPG`):
  - Giữ cố định **`4/6` cốt lõi** ăn trọn chu kỳ lớn.
  - Dùng **`2/6` sẵn kho** đảo swing `T+0` (bán ở vùng cản khi đà chững,
    mua lại tại hỗ trợ/`Spring`, giữ `cooldown >= 5` phiên).
- Mô phỏng bằng `sumi_backtest_run(symbol=...,
  six_part_inventory=true)`.

## 5. Chuỗi MCP Khi Báo Động Đỏ Sáng
1. `sumi_market_topdown_radar()` -> Đọc `guardChangeRedAlert`.
2. `sumi_symbol_6step_diagnosis(symbol=...)` -> Đọc `impKeylevel`.
3. Chỉ vẽ **đường `Keylevel` + Hỗ trợ phòng thủ** (cấm vẽ hộp Long xanh!).

## 6. Tham Số Phòng Thủ Trong `sumi-core`
```text
Hard Structural Veto: Node 6/7/8 | Medio Downtrend => Cấm Mua Mới
PartialSupportRescue: Cầm >= 2 lô gãy nền => Bán 50% FIFO T+2
qmv_wave_trailing_2_3: Lãi >= max(6*ATR, +24%) => Khóa 2/3 sóng
SixPartInventory: 4/6 giữ dài + 2/6 đảo swing (cooldown >= 5)
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Có viện cớ "cơ bản tốt" để gồng lỗ khi đã mất `impKeylevel`?
- [ ] Đã bán **`Cut 1/2`** phần hàng `T+2` ngay khi thủng nền hỗ trợ?
- [ ] Đã hạ tổng tỷ trọng xuống dưới `Exposure Ceiling`?
- [ ] Nhịp đảo `2/6` Kho 6 Phần có tránh bán non giữa sóng tăng mạnh?

## 8. Chuẩn Giao Tiếp Phòng Thủ Của Sumi Agent
1. Đặt cảnh báo **`⛔ ĐỨNG NGOÀI / HẠ TỶ TRỌNG`** ngay dòng đầu tiên.
2. Nêu số đo định lượng (`Close < impKeylevel`,
  `Node 7`, `Noel Climax`).
3. Chỉ rõ mốc hồi hạ tỷ trọng & mốc vượt lại để mở khóa kịch bản.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`
- `3 Lô 1/3 + Cut 1/2`
- `Hard Structural Veto`
- `SMA(Vol, 5) Baseline`
- `Quarantine Audit`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Bản đồ Chiến thuật 5 Pha: `0/2/4/6 Slot × 12.5% NAV`; Phase 4 (`U7`) khi `RS20 < 0%` -> khóa mua mới.
- Chốt `50%` ở `+24%`, nuôi `50% Core` bám `SMA50`; mỗi mã tối đa `1 Slot 12.5% NAV`.
- `Action Ruler` (thước R:R) kẻ Entry/SL/TP trên biểu đồ và khóa cổng `R:R >= 1.2`.
