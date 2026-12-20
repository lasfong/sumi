---
name: unified-qmv-pa-synthesis
description: Sumi v4.3.1 (SUMI_V4_PA_STRUCTURE + SUMI_V4_FLOW_PULSE): Nền M1 Quan sát, M2 Vượt Cản LVN (QMV Signal 4), M3 Retest Flip-Zone Tiết Cung (Signal 3), Action Ruler, Hộp số 0/2/4/6 Slot × 12.5% NAV, U6/U7 BCTC PIT & S11 T+0.
triggers: ["sumi v4", "phễu 2 bước", "M1", "M2", "M3", "flip-zone", "VP60", "LVN", "HVN", "action ruler", "hộp số slot", "5 pha", "plugin 3 rổ", "S11", "tổng hợp", "tờ lệnh sáng", "BCTC PIT", "U6", "U7"]
---

# Tổng Hợp `Sumi v4.3.1` (`unified-qmv-pa-synthesis`)

> `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo, mẫu 1 chạm `T0 · Chuẩn Sumi v4`).

## 1. Bước 1 — Dòng Tiền & Hộp Số Thị Trường

- `marketSlotGearbox` cấp trần `0 / 2 / 4 / 6 Slot × 12.5% NAV` từ:
  - `VNINDEX vs SMA20/SMA50`
  - `RV20` (`<= 12.5% / 16.5% / 20.5%`)
  - Độ rộng `PIT DT1+DT2 >= SMA50` (`>= 62% / 53% / 44%`).
- Cổng `AND` `tier1OverallPass`:
  - `VNINDEX >= SMA50`, `!isBoCung`, `Close >= SMA50`, `Node 0..3`
  - `TienKhoe | TienDuyTri`, `em03 >= -0.05`, `!retailFomoVeto` (`mpicpV4 < 82`).
- Xếp hạng theo `priorityScore` (`0..100`) trên rổ `PIT DT1/DT2` sạch `U6`.

## 2. Bản Đồ Chiến Thuật 5 Pha (`Phase 1–5 · 0 / 2 / 4 / 6 Slot × 12.5% NAV`)

- `Phase 1` (`0→2 Slot` Phục hồi sớm rời đáy) · `Phase 2` (`4 Slot` Mở rộng chọn lọc) · `Phase 3` (`6 Slot` Đại sóng đồng thuận).
- `Phase 4 · U7` (`0..2 Slot` Đi ngang kéo trụ phân hóa): khóa mã yếu `RS20 < 0%` so với `VNINDEX`.
- `Phase 5` (`0 Slot` Cơ sở · Phân phối / Downtrend dưới `SMA50`): ưu tiên thoát chủ động & `S11 SHORT (T+0)`.
- Trần tuyệt đối `20% NAV` mỗi mã; thực tế `1 Full Slot = 12.5% NAV`.

## M1 · Quan Sát Nền (`WatchM1Support` ↔ Signal 1–2)

- Đáy hộp đi ngang `20d` chạm `#2–#3`.
- Chỉ quan sát hoặc thăm dò tay `<= 1/3` khi có bảo chứng `DN01`.
- **Tuyệt đối không** nổ lệnh tự động `Full Slot` tại `M1`.

## M2 · Vượt Cản LVN (`TriggerM2BreakoutLvn` ↔ Signal 4)

- Bước 1 PASS; breakout kháng cự `55d`, thân nến `>= 2/3`, `RVOL_SMA5 >= 1.25`.
- Mở vào vùng mỏng `CausalRollingVp60` `LVN / Open Air` (`[t-60..t-1]`, `0` lookahead).
- `causalRrToHvn >= 1.2` trước `vp60NextHvnAbove`.

## M3 · Retest Flip-Zone Tiết Cung (`TriggerM3FlipRetest` ↔ Signal 3)

- Bước 1 PASS; `Flip-Zone` Medio 2 nến chạm `1..=2` (`!thirdTouchAlert`) trên `VP60 [VAL..VAH]`.
- Tiết cung `2A-2 / supplyDryupBull / RVOL[t-1] <= 0.75`, cầu xanh quay lại.
- `causalRrToHvn >= 1.2`; không kéo nóng `3` phiên sát `HVN`.

## 6. Action Ruler & Quản Trị Lệnh

- `Action Ruler` (thước R:R) kẻ `Entry`, `SL`, `2/3 Sóng`, `Target HVN` và khóa `R:R >= 1.2`.
- Giải ngân `1 Full Slot = 12.5% NAV` (lô `100`, `RAW VND`, `ATO <= +1.5%`) tại `M2` hoặc `M3`.
- `SL -6%` (lãi `+12%` dời `+0.6%`), `Time-Stop T+5` nếu chưa `+4%`.
- Chốt `50%` ở `+24%`, nuôi `50% Core` bám `SMA50`.
- Thoát khi `exitSignal != "none"`: `christmas_tree_climax`, `extended_stalling_high_vol`, `consensus_bear_div_outflow`, `vnindex_bear_defense`, `broken_sma50_or_node67`.

## 7. Pháp Y BCTC & Plugin 3 Rổ

- `59-col 8-Shard PIT BCTC Forensics`: Beneish M + Dechow F + Altman Z'' + 27-Bank (CASA/NPL/LLR/NIM) + ICB L2–L4.
- Plugin 3 Rổ QMV: `💼` Danh mục · `⭐` Theo dõi · `💡` Ý tưởng.
- Kiểm định: `Plateau >= 65%` + `sumi-lab 7-Gate Sealed Holdout`.

## 8. Phái Sinh `T+0` (`S11 VN30F1!`)

- `Nukida 123BO` & `🖐 Ngón Tay (>= 2.5R)` chỉ cho `S11`; không dùng `S10 123BO` mở mua cổ phiếu cơ sở `1D`.
- Rủi ro `1%–2% NAV / 1R`; `+1.0R` dời `SL` về `Breakeven`; hủy `Limit` lỡ tàu ở `>= 1.5R`.

## 9. Chuỗi Công Cụ MCP (`<= 6 KB`, `Zero Mental Math`)

1. `sumi_market_topdown_radar()` đọc `marketSlotGearbox`, `9 Quả Bóng`, `BBS`.
2. `sumi_pit_bctc_and_armed_orders(symbol=...)` đọc `U6/U7` & Tờ lệnh `T+1`.
3. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")` đọc `sumiV4Signature`.
4. `sumi_screener_scan(preset_or_rules="sumi_v4")` & `sumi_propose_trade_plan_overlay(strategy_id="SUMI_V4")`.

## 10. `actionStance` ↔ `QMV Webapp V7`

```text
AVOID                 : Bo cung / DT3 Trà đá / U6 BCTC PIT
STAND_ASIDE_OR_REDUCE : Hard Veto (Node 6/7/8 | Downtrend | 9-Ball 0/3 | U3)
DEFENSIVE_TRIM        : Climax / Stalling >= +20% / PK Âm + EM05 < 0
STRONG_TRIGGER        : M2 (Signal 4) hoặc M3 (Signal 3)
WAIT_AT_KEYLEVEL      : M1 (Signal 1–2) hoặc chờ Flip-Zone / R:R >= 1.2
SHORT_TRIGGER_S11     : Short T+0 VN30F1! / Crypto
```

## 11. Phản Biện Cáo & Bất Biến

- Kiểm trước khi khuyến nghị:
  - `maxSlots > 0`, sạch `U6 / U3 / U7`, `mpicpV4 < 82`.
  - `flipZoneTouches <= 2`, `causalRrToHvn >= 1.2`.
- Khuôn 4 phần: phán quyết `actionStance` · bằng chứng Bước 1/2 · kịch bản `RAW VND` · `🦊 Phản biện Cáo`.
- `advisoryOnly = true`, `SQLITE_OPEN_READ_ONLY`, `SUMI_BLIND_LOCK=1`, `Rust == TypeScript`.
