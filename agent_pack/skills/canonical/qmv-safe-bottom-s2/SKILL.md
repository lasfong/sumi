---
name: qmv-safe-bottom-s2
description: [DEPRECATED FOR LIVE CAPITAL] Chiến lược S2 — Bắt Đáy An Toàn Đa Khung (`Weekly EMA200` + `Phân Kỳ 3 Đáy MACD / 2 Đáy RSI` + `Kill Nến Đỏ`) & Cấm Bán Non `RSI > 70`.
triggers: ["S2", "bắt đáy", "phân kỳ 3 đáy", "MACD 3 đáy", "weekly EMA200", "đáy an toàn", "bẫy bắt đáy", "kill nến đỏ"]
---

# Chiến Lược S2: Bắt Đáy An Toàn Đa Khung (`qmv-safe-bottom-s2`)

> **DEPRECATED FOR LIVE CAPITAL (`Sumi v4.3.1`):** `S2` chỉ còn để nghiên cứu/Dojo. Giải ngân thực chiến vào `1 Full Slot 12.5% NAV` tại `M2/M3` của `SUMI_V4`; cấm bắt đáy `S2` trong thực chiến.

## 1. Khi Nào Được Phép Dùng `S2` (Và Khi Nào Cấm Tuyệt Đối)?
- `S2` là **NGOẠI LỆ DUY NHẤT** thăm dò `1/3` vị thế cơ sở cuối nhịp giảm sâu (`Node 8`).
- **Cấm tuyệt đối:**
  - Cấm bắt ở **đáy số 1** vừa gãy `Node 6` hoặc nhịp hồi `Hộp 7`.
  - Cấm bắt khi `VPA` báo **`DistOnWayDown`** (tổ chức xả đường xuống).
  - Cấm bắt mã vi phạm **Không Được Chết**,
    `Beneish > -1.78`, hoặc Bo cung.

## 2. Bốn Điều Kiện Cần & Đủ Của `S2`
1. **Bệ Đỡ Dài Hạn (`Weekly EMA200`):**
   - Chiết khấu `>= 15%–18%` từ đỉnh 6 tháng,
    lùi sát **`Weekly EMA(200)`**
     (`<= 1.12x Weekly EMA200`, hoặc `<= 1.03x Daily EMA200`).
2. **Cạn Động Lượng Bán (`Phân Kỳ 3 Đáy MACD / 2 Đáy RSI`):**
   - `macd_three_bottom_bull_div` hoặc `regular_bull_div` đóng nến
     xác nhận nhân quả (`C[t] > H[lowest_bar]`).
3. **Nến Xác Nhận Cầu Vào (`Kill Nến Đỏ / Spring / Ghost 1/3 Trên`):**
   - Thấy `vpa.kill_red`,
    `vpa.spring`, hoặc nến ghép 2–3p đóng `1/3` trên (`rvol>=0.95`).
4. **Cổng Rủi Ro `R:R > 1.0`:**
   - Đặt `SL` cứng dưới đáy Pivot (`support_stop_lookback = 15`, `~9%`).

## 3. Đi Vốn 3 Lô `1/3` & Phác Đồ Cấp Cứu `Cut 1/2`
- **Lô 1 (`1/3`):** Thăm dò khi đủ 4 điều kiện (cấm All-in lệnh đầu!).
- **Lô 2 & Lô 3:** Chỉ bồi khi Lô 1 đã về `T+2` lãi `>= +2.5%` và nâng đáy.
- **Cấp cứu `Cut 1/2`:** Thủng đáy Pivot sau khi vào 2 lô -> bán ngay `1/2`
  (= toàn bộ Lô 1 khả dụng `T+2`) đưa tài khoản về `2/3 tiền : 1/3 cổ`.

## 4. Thiết Quân Luật: **CẤM BÁN NON KHI `RSI >= 70`**
- Khi vượt lại `SMA50` vào `TrendingUp` (`suppress_premature_rsi_sell`),
  `RSI(14)` thường neo `70–85` suốt nhiều tháng!
- **Quy tắc thoát chuẩn `S2 v2`:**
  - Nếu `VNINDEX < SMA50`: chốt chủ động `1/2` tại kháng cự / `SMA50`.
  - Nếu vượt `SMA50` vào `TrendingUp`: **tắt hoàn toàn bán `RSI >= 70`**;
    thoát khi gặp `ChristmasTreeClimax`,
    `Kill Nến Xanh`, mất `SMA50`,
    hoặc `Chặn lãi 2/3 sóng` (`>= +24%`).

## 5. Chuỗi Kiểm Chứng MCP
1. `sumi_symbol_6step_diagnosis(symbol=...)`
  -> `actionStance` (nhãn đáy S2 chỉ để tham chiếu, không giải ngân thực chiến).
2. `sumi_backtest_run(symbol=..., playbook="S2")`.
3. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id="S2")`.

## 6. Thông Số Chuẩn Trong `sumi-core`
```text
preset: StrategyPresetKind::QmvSafeBottomDiv (S2)
stop_loss_pct: Some(9.0) + support_stop_lookback = Some(15)
take_profit_pct: None (CẤM chặn trần chốt non 12%!)
max_holding_bars: None (để sóng phục hồi chạy trọn chu kỳ)
max_pyramiding: 3 (chia 3 lô 1/3 + Cut 1/2 cứu hộ T+2)
premature_rsi_70_exit: REMOVED (khóa bán non TrendingUp)
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Mã đạt chuẩn **Không Được Chết** và sạch cờ **Bo cung**?
- [ ] Đã đóng nến xác nhận **Đáy 2 / Đáy 3 phân kỳ** nhân quả?
- [ ] Sạch bóng `vpaState != "dist_on_way_down"`?
- [ ] Lệnh đầu đúng **`1/3`** vốn mã và gắn sẵn `SL` đáy Pivot?
- [ ] Đã khóa tâm lý bán non `RSI = 70` khi giá lấy lại `SMA50`?

## 8. Lưu Ý Chuỗi Tuần Ngắn (`< 200` Tuần)
- `compute_causal_weekly_ema200` khởi tạo nhân quả từ `>= 20` tuần.
- Ưu tiên mã `DT1/DT2` niêm yết `>= 4` năm để `Weekly EMA200` vững chắc.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`
- `3 Lô 1/3 + Cut 1/2`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Thay thế `S2`: `M3 · Retest Flip-Zone Tiết Cung` (↔ Signal 3) + `Action Ruler` khóa `R:R >= 1.2`.
- Kiểm định: `Plateau >= 65%` + `sumi-lab 7-Gate Sealed Holdout` trước khi tin một playbook.
