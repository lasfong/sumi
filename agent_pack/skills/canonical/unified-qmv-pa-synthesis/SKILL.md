---
name: unified-qmv-pa-synthesis
description: Phễu 2 Bước Sumi v4.2 (BB v4.1 × Medio Flip-Zone × Rolling VP60 × VPA): Điểm mua M2 (QMV Signal 4) & M3 (QMV Signal 3), Hộp số 0/2/4/6 Slot × 12.5% NAV, U6 BCTC PIT & S11 T+0.
triggers: ["sumi v4", "phễu 2 bước", "M1", "M2", "M3", "flip-zone", "VP60", "BB v4.1", "hộp số slot", "S11", "quarantine", "tổng hợp", "tờ lệnh sáng", "BCTC PIT", "U6"]
---

# Tổng Hợp Phễu 2 Bước `Sumi v4.2` (`unified-qmv-pa-synthesis`)

> Chi tiết `sumiV4Signature`, `marketSlotGearbox`, cổng `U6/U3` & `S11 T+0`: `references/PLAYBOOK_NOTES.md`.

## 1. Kiến Trúc Phễu 2 Bước (`Một Bộ Não: Chart == Screener == Co-Pilot == Backtest == MCP`)
1. **Bước 1 — Dòng Tiền & Hộp Số Thị Trường (`Sumi Native BB v4.1` + `marketSlotGearbox`):**
   - `marketSlotGearbox`: Cấp trần **`0 / 2 / 4 / 6 Slot × 12.5% NAV`** (`0%..75% NAV`) từ:
     - `VNINDEX vs SMA20/SMA50`
     - Biến động thực tế `RV20` (`<= 12.5% / 16.5% / 20.5%`)
     - Độ rộng `PIT DT1+DT2 >= SMA50` (`>= 62% / 53% / 44%`, gắn cờ `breadthIsEstimated` minh bạch nếu thiếu rổ PIT).
   - Cổng `AND` `tier1OverallPass`:
     - `VNINDEX >= SMA50`
     - `!isBoCung` (`CausalStockDna` nhân quả `k + 3 <= t`)
     - `Close >= SMA50 (-0.5% dung sai)` & Chu kỳ Cáo–Thỏ `Node 0..3`
     - `(TienKhoe | TienDuyTri)` + `em03 >= -0.05` + khóa FOMO `!retailFomoVeto` (`mpicpV4 < 82`).
   - Rổ chọn lọc: Ưu tiên `PIT DT1/DT2`, lọc `U6 BCTC Quý PIT` (`IAS-33`, `<= 280d`) & xếp hạng theo `priorityScore` (`0..100`).

2. **Bước 2 — Cấu Trúc Giá–Khối Lượng & Chuẩn Hóa Điểm Mua `M1 – M2 – M3` (`sumiV4Signature`):**
   - **`TriggerM2BreakoutLvn` (`M2 · Vượt Cản LVN` ↔ `QMV Signal 4`):**
     - Bước 1 PASS (`tier1OverallPass == true`)
     - Breakout kháng cự `55d` thân nến `>= 2/3` kèm `RVOL_SMA5 >= 1.25`
     - Mở thẳng vào vùng mỏng khối lượng **`CausalRollingVp60` `LVN / Open Air`** (`[t-60..t-1]`, `0` lookahead)
     - Dư địa `causalRrToHvn >= 1.2` trước nút cản `vp60NextHvnAbove` (hoặc `Open Air`).
   - **`TriggerM3FlipRetest` (`M3 · Retest Tiết Cung` ↔ `QMV Signal 3`):**
     - Bước 1 PASS (`tier1OverallPass == true`)
     - Retest **`Medio 2-Bar Confirmed Flip-Zone` chạm `1..=2`** (`!thirdTouchAlert`) trên kệ đỡ `VP60 [VAL..VAH]`
     - Tiết cung `2A-2 / supplyDryupBull / RVOL[t-1] <= 0.75` + cầu xanh quay lại đóng vượt phiên trước
     - Dư địa `causalRrToHvn >= 1.2` & không vi phạm kéo nóng `3` phiên sát `HVN`.
   - **`WatchM1Support` (`Vùng Nền Tham Chiếu M1` ↔ `QMV Signal 1–2`):**
     - Kiểm định đáy hộp đi ngang `20d` Chạm `#2–#3`
     - **Chỉ quan sát / thăm dò tay `<= 1/3` khi có bảo chứng cơ bản `DN01`**
     - **TUYỆT ĐỐI KHÔNG** nổ lệnh mua tự động `Full-Slot 12.5% NAV`!

3. **Phân Tách Sàn Phái Sinh `T+0` (`S11 VN30F1!`):**
   - Mẫu hình **`Nukida 123BO`** & đảo chiều `🖐 Ngón Tay (>= 2.5R)` chỉ dành riêng cho Phái sinh `T+0 S11`.
   - Tuyệt đối không dùng `S10 123BO` làm điểm mở mua cổ phiếu cơ sở `1D`.

## 2. Vi Cấu Trúc Đi Vốn & Quản Trị Thoát Lệnh (`T+2.5` vs `T+0`)
- **Cổ phiếu Cơ sở VN (`SUMI_V4`, `T+2.5` Long-Only, `0 / 2 / 4 / 6 Slot × 12.5% NAV`):**
  - Giải ngân **`1 Full Slot = 12.5% NAV`** (làm tròn lô `100` CP, `RAW VND`, trần trượt giá `ATO <= +1.5%`) tại điểm xác nhận **`M2` hoặc `M3`**.
  - Nếu giải ngân tay nửa slot tại `M2`, **`M3` là điểm Bồi lệnh hợp lệ duy nhất** khi vị thế `M2` đã có đệm lãi an toàn.
  - Quản trị nuôi sóng:
    - `SL -6%` (hoặc `recommendedStopLoss`, tự dời hòa vốn `+0.6%` khi lãi `>= +12%`)
    - **`Time-Stop >= T+5`** nếu chưa đạt `+4%` và quay đầu đỏ về giá vốn
    - Chốt `50%` tại mốc `waveTwoThirdsStop` (`2/3` sóng) khi lãi `>= +24%`, giữ `50% Core` bám `SMA50`.
  - Thoát chủ động ngay khi `exitSignal != "none"`:
    - `christmas_tree_climax` (cây thông phân phối đỉnh)
    - `extended_stalling_high_vol` (kéo xa `>= +20% SMA50` đạp ga không chạy)
    - `consensus_bear_div_outflow` (`Phân kỳ Âm >= 2/3` trong `3` phiên kèm `em05 < 0`)
    - `vnindex_bear_defense` hoặc `broken_sma50_or_node67`.
- **Phái sinh `VN30F1!` (`S11`, `T+0` 2 Chiều):**
  - Định cỡ rủi ro `1%–2% NAV / 1R`.
  - Chạm **`+1.0R`** dời `SL` về **`Breakeven`**; tự hủy lệnh chờ `Limit` lỡ tàu ở **`>= 1.5R`**.

## 3. Chuỗi Công Cụ MCP `Sumi v4.2` (`<= 6 KB`, `Zero Mental Math`)
1. `sumi_market_topdown_radar()`
   - Đọc `marketSlotGearbox` (`maxSlots`, `maxEquityExposurePct`, `pitBreadthAboveSma50Pct`), `9 Quả Bóng` & `BBS`.
2. `sumi_pit_bctc_and_armed_orders(symbol=...)`
   - Kiểm tra `BCTC PIT (U6)`, phân kỳ cơ bản–kỹ thuật `U7` & Tờ lệnh trực chiến `T+1`.
3. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")`
   - Đọc trực tiếp `sumiV4Signature`: `buySignal`, `qmvWebappSignalEquiv`, `flipZonePrice`, `flipZoneTouches`, `vp60Poc/Vah`, `vp60NextHvnAbove`, `causalRrToHvn`, `recommendedEntry/StopLoss/TargetHvn`, `vetoReason`, `exitSignal`.
4. `sumi_screener_scan(preset_or_rules="sumi_v4")` & `sumi_propose_trade_plan_overlay(strategy_id="SUMI_V4")`.

## 4. Trạng Thái Hành Động (`actionStance`) & Ánh Xạ `QMV Webapp V7`
```text
AVOID                 : Chặn cứng Bo cung / DT3 Trà đá / U6 BCTC PIT
STAND_ASIDE_OR_REDUCE : Hard Veto cấu trúc (Node 6/7/8 | Downtrend | 9-Ball 0/3 | U3)
DEFENSIVE_TRIM        : Cảnh báo đỉnh (Climax / Stalling >= +20% / PK Âm + EM05 < 0)
BOTTOM_PROBE_S2_1_3   : Ngoại lệ đáy S2 trụ DT1 (Weekly EMA200 + Phân kỳ + Kill Red)
STRONG_TRIGGER        : Nổ điểm mua M2 (↔ QMV Signal 4) hoặc M3 (↔ QMV Signal 3)
WAIT_AT_KEYLEVEL      : Quan sát nền M1 (↔ QMV Signal 1–2) hoặc chờ về Flip-Zone / R:R >= 1.2
SHORT_TRIGGER_S11     : Kịch bản Short T+0 trên VN30F1! / Crypto (S11 123BO)
```

## 5. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) & Khuôn Tư Vấn 4 Phần
- Kiểm đủ trước khi khuyến nghị:
  - `marketSlotGearbox.maxSlots > 0` và còn dư địa Slot
  - Sạch cổng `U6 / U3 / U7` và `mpicpV4 < 82` (không đu FOMO nhỏ lẻ)
  - `flipZoneTouches <= 2` và `causalRrToHvn >= 1.2` (hoặc `Open Air`)
  - Không bao giờ đánh tráo `WatchM1Support` (`Nền M1`) thành lệnh mua tự động Full-Slot.
- Trình bày cố định 4 phần:
  1. Phán quyết `actionStance` + ánh xạ `QMV Webapp Signal`
  2. Bằng chứng Bước 1 (`BB v4.1 + Hộp số Slot`) & Bước 2 (`Flip-Zone + VP60 + M2/M3`)
  3. Kịch bản lệnh `RAW VND` (`1 Slot 12.5% NAV`, `Entry`, `SL`, `2/3 Sóng`, `Target HVN · R:R`)
  4. `🦊 Phản biện Cáo` (rủi ro phủ nhận kịch bản & mốc vô hiệu hóa).

## 6. Bất Biến Kỷ Luật Hệ Thống
- `advisoryOnly = true` (mọi lệnh thực tế do Chủ nhân tự xác nhận)
- `SQLITE_OPEN_READ_ONLY` (`0-byte` ghi vào SQLite thị trường & Yumeko)
- `SUMI_BLIND_LOCK=1` (khóa chống lộ mã, ngày thực và `RS20` trong Phòng Tập Mù Dojo)
- `Rust == TypeScript` (`|Δ| <= 1e-12` trên `Causal Rolling VP60` & `30-Cut Bit-Exact`).
