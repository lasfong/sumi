---
name: unified-qmv-pa-synthesis
description: Hệ Thống Tam Hợp QMV × Medio × Nukida (S9, S10, S11): Phân Vai 3 Trụ Cột, Cổng Chặn Cứng Hộp 6-7-8, Ngón Tay, T+2 vs T+0 & Quarantine.
triggers: ["tam hợp", "hợp nhất", "unified", "S9", "S10", "S11", "max R", "MFE", "vào sai quy tắc", "quarantine", "tổng hợp"]
---

# Tổng Hợp Hệ Thống Tam Hợp `QMV × Medio × Nukida` (`unified-qmv-pa-synthesis`)

> Bảng đầy đủ 7 `actionStance` & kiến trúc ACP: `references/PLAYBOOK_NOTES.md`.

## 1. Phân Vai Rạch Ròi Giữa 3 Trụ Cột
1. **`QMV Top-Down, Blackbox v2 & VPA SMA5`:** Định trần vốn `0/3..3/3`,
  chọn `DT1/DT2`, đọc `Node 0..8`, `Z50_Safe` & nến ghép VPA.
2. **`Medio Keylevel Structure`:** Định vị `impKeylevel` (lọc phá vỡ giả 2 nến),
  tìm `💎 Fibo 0.5–0.618` & `CHoCH`, tránh `No-Man's Land` & `TH4`.
3. **`Nukida 123BO & Empirical MFE`:** Bóp cò `123BO` (`Room >= 2.0R`,
  Ngón Tay `>= 2.5R`), chốt `Optimal Fixed R` & cách ly `Quarantine`.

## 2. Tháp Ưu Tiên Giải Quyết Xung Đột (Zero-Contradiction)
1. **Tầng 1 — Veto Sinh Tồn:** Vi phạm `Không Được Chết`,
  `Bo Cung`, hoặc `guardChangeRedAlert`
  -> chặn mở mới ngay!
2. **Tầng 2 — `Hard Structural Veto` (Hộp 6–7–8 & Medio Downtrend):**
   - **Cơ sở `T+2`:** Ở `Node 6/7/8` HOẶC `paMedio.trend == "downtrend"`
    -> **KHÓA CỨNG NÚT MUA MỚI**,
    trả về **`STAND_ASIDE_OR_REDUCE`** (trừ đáy `S2`).
   - **Tài sản `T+0` (`VN30F1!/Crypto`):** Chuyển canh **`SHORT S11`**;
    chỉ đánh ngược chiều khi có **`🖐 Mô Hình Ngón Tay`** (`Room >= 2.5R`).
3. **Tầng 3 — Đồng Thuận Tam Hợp `S10`:** Tầng 1 & 2 xanh đèn + `QMV >= 3★` + `Medio Uptrend` + `123BO / CHoCH / 2/3 Break` + `Vol SMA5` + `R:R > 1.0`
  -> **`TAM_HOP_LONG_TRIGGER`**.

## 3. Song Hành 2 Vi Cấu Trúc Sàn (`T+2` Cơ Sở vs `T+0` Phái Sinh)
- **Cơ sở VN (`S1..S10`, `T+2` Long-Only):**
  - Chia **3 Lô `1/3`**, lô `100` cổ,
    tắt TP cứng `12%`, khóa `2/3` sóng ở `+28%`.
  - Lô 2 gãy hỗ trợ -> **`Cắt 1/2`** khả dụng `T+2`;
    mất `Keylevel` 2 nến -> thoát hết.
- **Phái sinh `VN30F1M` & Crypto (`S11`, `T+0` 2 Chiều):**
  - Định cỡ `1%–2% NAV / 1R` (`ký quỹ >= 17%`);
    chạm **`+1.0R`** dời `SL` về **`Breakeven`**;
    tự hủy `Limit` ở **`>= 1.5R`**.

## 4. Cách Ly Kỷ Luật `Quarantine` & Phòng Thi `Blind Drill`
- **Quarantine:** Lệnh sai quy tắc tách thành `Discipline Leak`;
  reset tài khoản xóa đồng bộ hồ sơ kiểm toán Nhật ký & Arena.
- **Blind Drill (`SUMI_BLIND_LOCK=1`):** Worker độc lập 0 MCP đọc DB thô,
  ẩn tên mã/ngày/BCTC dưới `MÃ ẨN`, kèm cặp Socratic.

## 5. Chuỗi Công Cụ MCP Toàn Diện
1. `sumi_market_topdown_radar()` -> Trần vốn & `9 Quả Bóng`.
2. `sumi_symbol_fox_dna(symbol=...)`
  -> `Beta`, `DT1..3`, ngành & Bo cung.
3. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")`.
4. `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)`.
5. `sumi_propose_trade_plan_overlay` (chỉ khi vượt qua Hard Veto!).

## 6. Tóm Tắt Trạng Thái Hành Động (`actionStance`)
```text
STAND_ASIDE_OR_REDUCE: Hard Veto cơ sở (Node 6/7/8 | Medio Downtrend)
BOTTOM_PROBE_S2_1_3: Ngoại lệ đáy dài hạn S2 (Weekly EMA200 + Phân kỳ)
TAM_HOP_LONG_TRIGGER: Đồng thuận đủ 3 trụ cột QMV + Medio + Nukida (S10)
SHORT_TRIGGER_S11: Kịch bản Short T+0 trên VN30F1! / Crypto (S11)
WAIT_PULLBACK_OR_123BO: Đúng xu hướng nhưng dính No-Man's Land / R:R<=1
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] `guardChangeRedAlert == false` và `exposureCeiling` cho phép mở lệnh?
- [ ] Cơ sở sạch bóng `Node 6/7/8` và `paMedio.trend != "downtrend"`?
- [ ] `Z50_Safe`, `Blackbox >= 3★`, `VPA SMA5` sạch cờ `ChristmasTreeClimax`?
- [ ] `causalRr > 1.0`, `Room >= 2.0R`, sạch `wickSweepPenalty`?
- [ ] Đã khóa sẵn `SL` ngay từ đầu và phương án `Cut 1/2`?

## 8. Cấu Trúc Bản Tư Vấn 4 Phần Chuẩn Mực
1. **Kết luận `actionStance`** (`advisory_only = true`).
2. **Bằng chứng định lượng 3 trụ cột** (`QMV` + `Medio` + `Nukida`).
3. **Kế hoạch hành động** (hoặc mốc `Keylevel` phòng thủ).
4. **Phản biện Cáo (`🦊 Devil's Advocate`)** chỉ rõ điều kiện hủy kịch bản.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
