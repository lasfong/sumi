---
name: unified-qmv-pa-synthesis
description: Hệ Thống Tam Hợp QMV × Medio × Nukida v3.4 (S9..S11, U1..U7): Danh mục 0->10 CP, Time-Stop T+4, Node2 HTF, U6 BCTC PIT & Tờ Lệnh Sáng T+1.
triggers: ["tam hợp", "hợp nhất", "unified", "S9", "S10", "S11", "max R", "MFE", "vào sai quy tắc", "quarantine", "tổng hợp", "tờ lệnh sáng", "BCTC PIT", "U6"]
---

# Tổng Hợp Tam Hợp `QMV × Medio × Nukida` `v3.3` (`unified-qmv-pa-synthesis`)

> Chi tiết `actionStance`, cổng `U1..U7` & ACP: `references/PLAYBOOK_NOTES.md`.

## 1. Phân Vai 3 Trụ Cột (`Một Bộ Não: Backtest == Live`)
1. **`QMV Top-Down, Blackbox v2 & PIT BCTC (U6/U7)`:**
   Định trần vốn `0/3..3/3`, hạ trần khi `U7` phát hiện kéo trụ
   phân kỳ độ rộng (`Index-Breadth Divergence`), chọn `PIT DT1/DT2`,
   lọc `U6 BCTC Quý PIT` (`IAS-33`), đọc `Node 0..8` & VPA.
2. **`Medio Keylevel Structure`:**
   Định vị `impKeylevel` (lọc phá vỡ giả 2 nến), tìm
   `💎 Fibo 0.5–0.618` & `CHoCH`, tránh `No-Man's Land` & `TH4`.
3. **`Nukida 123BO & Empirical MFE`:**
   Bóp cò `123BO` (`Room >= 1.25R..2.0R`, Ngón Tay `>= 2.5R`),
   cắt lệnh lì bằng `Time-Stop T+4` & cách ly `Quarantine`.

## 2. Tháp Ưu Tiên Chủ – Tớ VN (`Zero-Contradiction v3.3`)
1. **Tầng 1 — Sinh Tồn, `PIT DT1/DT2` & `U6 QualityAndAntiDilutionVeto`:**
   - Vi phạm `Không Được Chết`, `Bo Cung`, `DT3 / Trà đá < 10k`,
     hoặc `guardChangeRedAlert` -> chặn mở mới ngay!
   - **Cổng `U6` (`IAS-33`, TT `96/2020` `+45d/+60d/+90d`):**
     Chặn lỗ TTM (`EPS_TTM <= 0` | `ROE <= 0%`) và in giấy pha loãng
     (`dilution >= 20%`, `ROE` yếu); ưu tiên ghế cho `EPS/ROE YoY` cao.
   - Danh mục **0 -> 10 CP** theo trần `9 Quả Bóng`
     (`0` ở `0/3`, `5` mã `DT1` ở `1/3`, `7` ở `2/3`, `10` ở `3/3`).
2. **Tầng 2 — `Hard Structural Veto`, `Node2Reaccum HTF [16%, 32%)`:**
   - **Cơ sở `T+2`:** Ở `Node 6/7/8` (gãy `SMA50`) HOẶC
     `paMedio.trend == "downtrend"` -> **KHÓA MUA MỚI**, trừ đáy
     `S2` hoặc `QMV Stage-D` sát `Keylevel <= 2.5%`.
   - **Cờ đuôi nheo (`U2 Node2Reaccum HTF`):** Mở ngoại lệ cho trụ
     `DT1 >= 4★` (`RS_20 >= +6%`, `RS_60 >= +10%`) trong dải
     **`[16%, 32%)` trên `SMA50` dốc lên**.
   - **Phái sinh `T+0` (`VN30F1!`):** Canh **`SHORT S11`**; chỉ
     đánh ngược chiều khi có **`🖐 Mô Hình Ngón Tay`** (`>= 2.5R`).
3. **Tầng 3 — Điều Phối Đa Chiến Thuật & Cổng `U3`:**
   - `U3`: `DT2` bắt buộc `RS_20 >= 0 & RS_60 >= 0`, chống mua đuổi
     `>= 12%` trên `SMA50` (trừ `HTF`), siết `DT2` ở pha hẹp `2/3`,
     mở `ADD_LO_3` cho trụ dẫn sóng (`+12%`, `4★`, `RS_20 >= +5%`).

## 3. Vi Cấu Trúc Sàn VN (`Tờ Lệnh Sáng T+1` vs `T+0`)
- **Cơ sở VN (`S1..S10`, `T+2` Long-Only, `0 -> 5/7/10` CP):**
  - Chia **3 Lô `1/3`**, lô `100` CP, trần đuổi **`ATO <= +1.5%`**
    (vượt `+1.5%` đặt `Limit` giá tín hiệu theo **`RAW VND`** trên
    **Tờ Lệnh Sáng `T+1`**).
  - Bồi Lô 2/3 ở đệm lãi `+5% / +10%`; dời BE ở `+18%`, chốt `50%`
    tại `2/3` sóng khi `>= +28%`, `50%` lõi giữ theo `SMA50`
    (đệm Vol cạn `1.2%`), thoát nổ xịt bằng **`Time-Stop T+4`**.
  - Gãy hỗ trợ khi hàng về `T+2` -> **`Cắt cứu hộ`**; hủy niêm yết
    `> 90d` thanh lý cưỡng bức `U1`.
- **Phái sinh `VN30F1M` (`S11`, `T+0` 2 Chiều):**
  - Định cỡ `1%–2% NAV / 1R` (`ký quỹ >= 17%`); chạm **`+1.0R`**
    dời `SL` về **`Breakeven`**; tự hủy `Limit` ở **`>= 1.5R`**.

## 4. Cách Ly `Quarantine`, `Dojo Replay` & `Blind Drill`
- **Quarantine & Dojo:** Lệnh sai quy tắc tách thành `Discipline Leak`;
  bấm 1-Click `Dojo Replay` trước nến `BUY_LO_1` để đấu tập mù.
- **Blind Drill (`SUMI_BLIND_LOCK=1`):** Worker mù độc lập (`0` MCP DB,
  khóa `sumi_pit_bctc_and_armed_orders`), ẩn mã/BCTC dưới `MÃ ẨN`.

## 5. Chuỗi Công Cụ MCP `v3.3` (`<= 6 KB`)
1. `sumi_market_topdown_radar()` -> Trần vốn `9 Quả Bóng` & `BBS`.
2. `sumi_pit_bctc_and_armed_orders(symbol=...)`
   -> `BCTC PIT (U6)`, phân kỳ `U7` & **Tờ Lệnh Sáng `T+1`**.
3. `sumi_symbol_fox_dna(symbol=...)` -> `Beta`, `PIT DT1..3` & Bo cung.
4. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")`.
5. `sumi_strategy_fit_ranker` & `sumi_propose_trade_plan_overlay`.

## 6. Trạng Thái Hành Động (`actionStance`)
```text
AVOID                 : Chặn cứng U6 BCTC PIT (Lỗ TTM / Pha loãng giấy)
STAND_ASIDE_OR_REDUCE : Hard Veto cấu trúc (Node 6/7/8 | Downtrend | U3)
BOTTOM_PROBE_S2_1_3   : Ngoại lệ đáy S2 (Weekly EMA200 + Phân kỳ)
STRONG_TRIGGER        : Đồng thuận QMV + Medio + Nukida + U3 + U6
WAIT_AT_KEYLEVEL      : Đúng xu hướng nhưng kéo giãn SMA50 / No-Man's Land
SHORT_TRIGGER_S11     : Kịch bản Short T+0 trên VN30F1! / Crypto (S11)
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] `guardChangeRedAlert == false`, `9 Bóng != 0/3`, sạch kéo trụ `U7`?
- [ ] Đạt `U6 BCTC PIT` (không lỗ/in giấy) & `U3 RS > VNINDEX`?
- [ ] Sạch `Node 6/7/8`, `ChristmasTreeClimax` & không đuổi `ATO > +1.5%`?
- [ ] `causalRr > 1.0`, khóa `SL` từ Lô 1, `Time-Stop T+4` & `Cắt cứu hộ`?

## 8. Cấu Trúc Bản Tư Vấn 4 Phần Chuẩn Mực
1. **Kết luận `actionStance`** (`advisory_only = true`).
2. **Bằng chứng định lượng** (`QMV + Medio + Nukida + BCTC PIT U6`).
3. **Kế hoạch Tờ Lệnh Sáng `T+1`** (`RAW VND`, Lô `100`, `Limit <= +1.5%`).
4. **Phản biện Cáo (`🦊 Devil's Advocate`)** nêu rõ mốc hủy kịch bản.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
