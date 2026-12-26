---
name: qmv-ichimoku-trend-s3
description: Chiến lược S3 — Ichimoku QMV V7 (`6-18-36-18`) Thuận Xu Hướng: Setup 3A Vượt Mây, Setup 3B Bear-Trap Dưới Kijun, Cảnh Báo Mây Mỏng & Khóa Bán Non.
triggers: ["S3", "ichimoku", "6-18-36", "kumo", "kijun", "tenkan", "bear-trap", "mây mỏng", "chikou", "thuận xu hướng"]
---

# Chiến Lược S3: Ichimoku QMV V7 (`6-18-36-18`) (`qmv-ichimoku-trend-s3`)

## 1. Tại Sao Chuẩn Hóa Bộ Số `6 – 18 – 36 – 18` Cho TTCK VN?
- Việt Nam giao dịch **5 phiên/tuần** kèm thanh toán `T+2`.
- **`Tenkan=6`, `Kijun=18`,
  `SenkouB=36`, `Disp=18`** khớp sát nhịp rũ `DT1/DT2`.

## 2. Hai Thiết Lập Vào Lệnh Chủ Lực Của `S3`
### Setup 3A — Bứt Phá Mây Kumo / Giao Cắt `TK` Trên Mây
1. Xu hướng nền: `Close > SMA(50)`.
2. Kích hoạt: Đóng vượt bờ trên Mây Kumo HOẶC `Tenkan(6)` cắt lên `Kijun(18)` trên Mây.
3. Ba bộ lọc xác nhận:
   - `Tenkan(6) >= Kijun(18)`.
   - Mây tương lai Xanh (`Raw Senkou A >= Raw Senkou B`).
   - `Chikou Span` thoáng cản (`close[t] > close[t - 18]`).
4. Khối lượng: **`rvol_sma5 >= 1.15`** trên chuẩn `SMA(Vol, 5)`.

### Setup 3B — Đặc Sản "Bẫy Giảm `Ichimoku Bear-Trap`"
1. Bối cảnh: Giá trên Mây Kumo và `SMA(50)` đang dốc lên.
2. Nhịp rũ: Trong `1..=4` phiên trước, giá nhúng dưới `Kijun(18)`.
3. Kéo bật: Đóng xanh vượt trên cả **`max(Tenkan(6), Kijun(18))`**
   kèm `rvol_sma5 >= 0.95` -> vào lệnh đón nhịp chạy nước rút!

## 3. Cảnh Báo "Mây Mỏng" (`Thin Kumo`) & Vùng Đi Ngang
- Khi **`|SpanA - SpanB| / Close < 0.8%`**: mây đỡ yếu, hạ cỡ lô.
- Tránh `S3` khi `mode == SidewaysBox` (giá xoắn ngang qua mây).

## 4. Đi Vốn 3 Lô `1/3` & Thiết Quân Luật Giữ Sóng Lớn
- **Lô 1 (`1/3`):** Mở tại **Setup 3A** hoặc **Setup 3B**.
- **Lô 2 (`1/3`):** Bồi khi Lô 1 đã về `T+2` lãi `>= +2.5%` + nổ `Vol SMA5`.
- **Lô 3 (`1/3`):** Bồi ở nhịp **3B Bear-Trap** kế tiếp trên Mây xanh.
- **Cấm bán non `RSI > 70` & Cấm stop intrabar sát `Kijun`:**
  1. Thoát khi đóng đỏ thủng bờ dưới Mây Kumo (`close < cloud_bot`).
  2. Thoát khi đóng **2 phiên liên tiếp dưới `SMA(50)`**.
  3. Thoát khi xuất hiện **`ChristmasTreeClimax`** mất `Kijun(18)`.
  4. Bật **`Chặn lãi 2/3 sóng`** khi lãi parabolic `>= +24%`.

## 5. Chuỗi Gọi MCP Chuẩn
1. `sumi_market_topdown_radar()` -> Trần vốn `>= 2/3`.
2. `sumi_backtest_run(symbol=..., playbook="S3")`.
3. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id="S3")`.

## 6. Thông Số Chuẩn Trong `sumi-core`
```text
preset: StrategyPresetKind::QmvIchimokuV7 (S3)
ichimoku_params: Tenkan=6, Kijun=18, SenkouB=36, Disp=18
volume_baseline: SMA(Vol, 5) (3A >= 1.15x, 3B >= 0.95x)
stop_loss_pct: Some(8.5), take_profit_pct: None
max_pyramiding: 3 (chia 3 lô 1/3 + Cut 1/2 cứu hộ T+2)
qmv_wave_trailing_2_3: true (khóa 2/3 sóng ở +24%)
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Giá đứng vững trên cả **`SMA(50)`** lẫn **bờ trên Mây Kumo**?
- [ ] Mây tương lai Xanh dày (`>= 0.8%`), không xoắn mỏng đảo chiều?
- [ ] `Chikou Span` (`close[t] > close[t-18]`) thoáng đỉnh cũ?
- [ ] Khối lượng đạt chuẩn `SMA(Vol, 5)`?
- [ ] Cách `Kijun > +15%` đã chuyển chờ **3B / S7** thay vì FOMO?

## 8. Phối Hợp Chuyển Pha Với `S7` & `S8`
- Dãn xa Mây `> +15%`: dùng `S7` (`BB(15,2)`) hoặc chờ `Setup 3B`.
- Nén hộp trên Mây cạn cung `2A-2`: kết hợp `S8` vượt hộp `>= 2/3` thân.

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
- `SHA-256 Rollback`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- `S3` chỉ là tham chiếu (trễ sóng đi ngang `2025–2026`); giải ngân theo `M2/M3`.
- Kiểm định: `Plateau >= 65%` + `sumi-lab 7-Gate Sealed Holdout` trước khi tin một playbook.
