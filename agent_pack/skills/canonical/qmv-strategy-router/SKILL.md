---
name: qmv-strategy-router
description: Bộ Định Tuyến Chiến Lược QMV × PA (S1..S11): Khớp pha thị trường + Fox DNA + Backtest 6–10 năm (`sumi_strategy_fit_ranker`) chọn đúng Playbook.
triggers: ["chọn chiến lược", "playbook", "router", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "fit ranker"]
---

# Bộ Định Tuyến 11 Chiến Lược QMV × PA (`qmv-strategy-router`)

> Số liệu kiểm chứng 10 năm & ma trận chi tiết: `references/PLAYBOOK_NOTES.md`.

## 1. Nguyên Tắc "Đúng Mã — Đúng Pha — Đúng Playbook"
- Chạy `sumi_strategy_fit_ranker` trên **`1.500–2.500` phiên (`6–10 năm` `1D`)**
  để chọn Playbook khớp `Fox DNA` từng mã;
    cấm đánh giá trên mẫu `300` phiên!

## 2. Bản Đồ 11 Playbook Chuẩn Hóa (`S1 .. S11`)
- **`S1` · Mua Hỗ Trợ KT01:** Hỗ trợ chạm `#2+`,
  cạn cung `2A-2 / Spring`.
- **`S2` · Bắt Đáy An Toàn:** Sát `Weekly EMA200` + 3 đáy MACD + `Kill Đỏ`.
- **`S3` · Ichimoku V7 (`6-18-36`):** Vượt Mây `3A` & Bear-Trap Kijun `3B`.
- **`S4` · Chu Kỳ Dòng Tiền:** Trên `SMA50`,
  `Z50_Safe` uốn lên + `Vol SMA5`.
- **`S5` · Tắc Nghẽn Bứt Phá:** `BB Squeeze / 2A-2` + vượt hộp `>= 2/3` thân.
- **`S6` · Hội Tụ Đa Cổng:** Đồng thuận 3–4 trụ (`VNINDEX + Trend + BB + VPA`).
- **`S7` · Mua Chỉnh `BB(15,2)`:** Uptrend mạnh,
  nhúng dải dưới `BB(15,2)` lần 2.
- **`S8` · Vượt Cản & Retest `2A-2`:** `Node 0..3`,
  vượt hộp & test đỉnh cạn cung.
- **`S9` · Medio Keylevel `CHoCH`:** Hồi về `💎 Fibo 0.5–0.618` + đóng `CHoCH↑`.
- **`S10` · Tam Hợp Chủ Lực:** `QMV >= 3★` + `Medio Uptrend` + `Nukida 123BO`.
- **`S11` · PA 2 Chiều `T+0`:** `Long & Short` `VN30F/Crypto` (`BE +1R`, hủy `1.5R`).

## 3. Ma Trận Chọn Nhanh Theo `Fox DNA`
- **Tăng trưởng bền `DT1` (`Beta 0.7–1.0`: `FPT, VCB, REE`):**
  Ưu tiên `S1, S3, S8`, bổ trợ `S5, S7, S6` (tắt chốt non `12%`).
- **Chu kỳ biên rộng `DT1` (`Beta 1.3–2.0`: `SSI, VCI, HPG`):**
  Ưu tiên `S1, S4, S10`, tuân thủ tuyệt đối `Hard Veto Node 6/7`.
- **Midcap nền nén `DT2`:** Ưu tiên `S5,
  S8, S10`, tránh nhịp đẩy `>= 3` (`TH4`).
- **Phái sinh `VN30F1M` & Crypto `T+0`:** Ưu tiên **`S11`** và `S10`.

## 4. Quy Trình Định Tuyến Thực Chiến (MCP)
1. Gọi `sumi_symbol_6step_diagnosis(symbol=...)`:
   - Nếu `STAND_ASIDE_OR_REDUCE`
    -> **KHÓA MUA**, sang `DEFENSE_S8` / `S11 Short`.
2. Gọi `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)`:
   - Lọc Top 2–3 có `returnPct > 0` và `profitFactor > 1.3`.
3. Khớp với cấu trúc hiện tại:
   - Nén hộp / retest `Hộp 2` -> `S1 / S5 / S8 / S10`.
   - Sóng tăng chỉnh nhẹ `BB(15,2) / Kijun` -> `S3 / S7 / S9`.
   - Chiết khấu sâu về `Weekly EMA200` -> chỉ xét `S2`.
4. Xác thực độ bền qua `sumi_wfo_and_ablation` (`5` folds).

## 5. Trường Dữ Liệu Chuẩn `sumi_strategy_fit_ranker`
```text
symbol: Mã chuẩn hóa (VD: HOSE:FPT, HOSE:SSI, HNX:VN30F1!)
barsEvaluated: Số phiên đánh giá (chuẩn 2.500 phiên ~ 10 năm)
bestPlaybook: Playbook #1 theo Return - 0.4*MaxDD + PF_Bonus + WR
rankings[]: { playbook, label, returnPct, maxDdPct, winRatePct,
  profitFactor, trades, optimalFixedR }
```

## 6. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Đã đánh giá trên đủ **`1.500–2.500` phiên (`6–10 năm`)**?
- [ ] Playbook chọn đạt `Profit Factor > 1.3` và `MaxDD` kiểm soát tốt?
- [ ] Khớp đúng pha hiện tại (không dùng `S3` dưới Mây, không dùng `S2` ở đỉnh)?
- [ ] Đã giữ `take_profit_pct = None` để nuôi siêu sóng?
- [ ] Đã có kế hoạch **3 lô `1/3`** và van cứu hộ **`Cut 1/2`**?

## 7. Chuẩn Báo Cáo Kết Quả Định Tuyến
- Trình bày đủ 4 chỉ số: `returnPct`,
  `profitFactor`, `maxDdPct`, `trades`.
- Đồng bộ 1 chạm sang tab `Kiểm định Chiến lược` qua `[Kiểm Định Backtest]`.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`
- `3 Lô 1/3 + Cut 1/2`
- `Hard Structural Veto`
