---
name: qmv-validated-breakout-s4
description: Chiến lược Breakout & Dòng Tiền QMV (S4 Z50_Safe, S5 Tắc Nghẽn >=2/3 Thân Nến, S8 Vượt Cản & Retest 2A-2, Hộp 3 Độ Dốc & Quá Tam Ba Bận).
triggers: ["S4", "S5", "breakout", "vượt cản", "2/3 thân nến", "Z50_Safe", "retest 2A-2", "tắc nghẽn", "quá tam ba bận", "hộp dốc"]
---

# Vượt Cản Xác Thực, Retest `2A-2` & `Z50_Safe` (`qmv-validated-breakout-s4`)

## 1. Khắc Phục Bẫy Bull-Trap `T+2` Trên HOSE / HNX
- Tạo lập hay kéo rướn đầu phiên rồi xả cuối phiên tạo `Upthrust` nhốt `T+2`.
- Mọi lệnh `S4 / S5 / S8` phải vượt qua **4 Bộ Lọc Toán Học Cứng**.

## 2. Bốn Luật Thép Xác Thực Breakout & Dòng Tiền
1. **Nến Vượt Cản `>= 2/3` Thân Thực (`breakout_body_2_3`):**
   - Tối thiểu **`2/3` (`>= 66.67%`) thân thực** nằm hẳn trên trần hộp
     (`(Close - BoxHi) / (Close - Open) >= 2/3`) và đóng ở **`1/3` trên**.
2. **Nén Cạn Cung Trước Nổ Vol (`SMA(Vol, 5)`):**
   - `1..3` phiên trước có **`BB Squeeze <= 12%`** hoặc **`TietCung2A2`**
     (`Vol <= 0.72 * SMA5`, biên `<= 0.85 * ATR`).
   - Phiên bứt phá đạt **`rvol_sma5 >= 1.15..1.25`**.
3. **Ba Độ Dốc Hộp & "Quá Tam Ba Bận" (`QMV_ZONE_3TOUCH`):**
   - Gọt râu hoảng loạn `> 1.65 * ATR(14)` khi đo biên hộp.
   - `SlopeDownBullish` (cờ rũ) -> ưu tiên;
    `SlopeUpBearish` (nêm lên) -> tránh.
   - `FlatRev3` (chạm `#3+`) + `Tiền Khỏe >= 4★`
    -> xác suất vượt đỉnh cao.
4. **Dòng Tiền Đã Khử Bẫy `Z50_Safe` (`S4`):**
   - Dùng `z50_safe_t05 / t20` (đã khử bẫy Biên Độ Chết & Neo Đỉnh Cũ).
   - Mua `S4` khi `Close >= SMA50`,
    `TMC >= TMA50`, `Z50_Safe` uốn lên từ `<= 35`.

## 3. Đi Vốn 3 Lô `1/3` Cho `Breakout & Retest 2A-2` (`S8`)
1. **Lô 1 (`1/3`):** Tại hỗ trợ chạm `#2+` trong `Hộp 2` khi có `2A-2 / Spring`.
2. **Lô 2 (`1/3`):** Phiên **Breakout `>= 2/3` thân nến** kèm `rvol_sma5 >= 1.20`.
3. **Lô 3 (`1/3`):** Nhịp **Retest `2A-2`** lùi về trần hộp cũ cạn cung
   (`<= 0.75 * SMA5`) rồi bật xanh (`>= 1.10 * SMA5`).

## 4. Quản Trị Rủi Ro: `Blue-Sky R:R`, `Time-Stop T+4` & Cắt Lỗ
- **Cấm FOMO** khi giá đã vọt xa trần hộp `> 4%–5%`
  -> đợi nhịp `Retest 2A-2`.
- **Blue-Sky Breakout:** Khi vượt đỉnh 55 phiên,
  đo `Room-to-Left R` vùng trời mở.
- **`Time-Stop T+4`:** Sau `3–4` phiên vượt cản mà lình xình `<= +0.2%` -> thu hồi vốn.
- **Thoát dứt khoát:** Dính `Kill Nến Xanh`,
  thủng đáy hộp, hoặc 2 phiên `< SMA50`.

## 5. Chuỗi Kiểm Chứng MCP
1. `sumi_symbol_6step_diagnosis(symbol=...)`
  -> `Node 0..3`, `breakoutBody23`.
2. `sumi_backtest_run(symbol=...,
  playbook="S5")` (hoặc `"S8"`, `"S4"`).
3. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id="S8")`.

## 6. Thông Số Chuẩn Trong `sumi-core`
```text
S4 (QmvDualCycleFlow): Z50_Safe + TMC>=TMA50 + Close>=SMA50
S5 (QmvCongestionBreakout): BB Squeeze<=12%/2A-2 + Body>=2/3
S8 (QmvBreakoutRetest2A2): Node 0..3 + Breakout 2/3 | Retest 2A-2
Protection: SL ~8%/đáy hộp, TP=None, 3 lô 1/3, Time-Stop T+4
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Thân nến vượt hộp đạt **`>= 2/3`** và đóng ở **`1/3` trên cùng**?
- [ ] Khối lượng bứt phá đạt **`>= 1.15x–1.25x SMA(Vol, 5)`**?
- [ ] Đang ở **`Hộp 2` (`Node 2`)** chứ KHÔNG phải bẫy hồi **`Hộp 7` (`Node 7`)**?
- [ ] Hộp ngang/cờ rũ chứ không phải nêm dốc lên `SlopeUpBearish`?
- [ ] Đã đọc `Z50_Safe` thay vì `Z-50` thô?

## 8. Quan Sát Đồng Bộ Trên Biểu Đồ
- Bật `QMV_ZONE_3TOUCH` + `QMV_BLACKBOX_PROXY` soi nhãn `Chạm #3` và `R:R`.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`
- `3 Lô 1/3 + Cut 1/2`
- `Hard Structural Veto`
- `SMA(Vol, 5) Baseline`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- `S4` hợp nhất vào `M2 · Vượt Cản LVN` (↔ Signal 4): thân nến >= 2/3, `RVOL_SMA5 >= 1.25`, mở vào vùng `LVN`.
- `Action Ruler` (thước R:R) kẻ Entry/SL/TP trên biểu đồ và khóa cổng `R:R >= 1.2`.
