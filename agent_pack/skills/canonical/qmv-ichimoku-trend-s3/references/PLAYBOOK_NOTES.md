---
name: qmv-ichimoku-trend-s3
description: Chiến lược S3 — Ichimoku QMV V7 (`6-18-36-18`) Thuận Xu Hướng: Setup 3A Vượt Mây, Setup 3B Đặc Sản Bear-Trap Dưới Kijun, Cảnh Báo Mây Mỏng & Khóa Bán Non.
triggers: ["S3", "ichimoku", "6-18-36", "kumo", "kijun", "tenkan", "bear-trap", "mây mỏng", "chikou", "thuận xu hướng"]
---

# Chiến Lược S3: Ichimoku QMV V7 (`6-18-36-18`) Thuận Xu Hướng (`qmv-ichimoku-trend-s3`)

## 1. Tại Sao QMV Dùng Bộ Thông Số `6 – 18 – 36` Thay Vì `9 – 26 – 52`?
- Thị trường chứng khoán Việt Nam giao dịch **5 phiên/tuần** (khác với thị trường Nhật 6 phiên/tuần thời Goichi Hosoda) và chịu tác động thanh toán `T+2/T+3` cùng biên độ giá nhanh hơn.
- Bộ thông số **`Tenkan = 6` (~1 tuần+), `Kijun = 18` (~3.5 tuần), `Senkou Span B = 36` (~7 tuần), `Displacement = 18`** bám cực sát nhịp rung lắc rũ hàng và bứt phá của cổ phiếu dẫn dắt (`DT1/DT2`) tại HOSE/HNX.

## 2. Hai Thiết Lập Vào Lệnh Chủ Lực Của `S3`
### Setup 3A — Bứt Phá Mây Kumo / Giao Cắt `TK` Trên Mây (Khởi Động Sóng)
1. **Xu hướng trung hạn ủng hộ:** Giá đóng cửa trên `SMA(50)` (`close > sma50`).
2. **Kích hoạt cấu trúc:** Giá đóng cửa vượt hẳn bờ trên Mây Kumo (`prev_close <= cloud_top && close > cloud_top`) HOẶC `Tenkan(6)` cắt lên trên `Kijun(18)` khi giá đã đứng vững trên Mây (`close > cloud_top`).
3. **Bộ lọc 3 lớp chống nhiễu:**
   - `Tenkan(6) >= Kijun(18)` (động lượng ngắn thuận trung hạn).
   - **Mây tương lai xanh (`Raw Senkou A >= Raw Senkou B`)** — báo hiệu lực đỡ phía trước.
   - **`Chikou Span` thông thoáng (`close[t] > close[t - 18]`)** — không bị kẹt bởi cụm đỉnh cũ 18 phiên trước.
4. **Xác nhận dòng tiền:** Khối lượng phiên bứt phá đạt **`rvol_sma5 >= 1.15`** (so với `SMA(Vol, 5)`, không dùng MA20 chậm).

### Setup 3B — Đặc Sản "Bẫy Giảm `Ichimoku Bear-Trap`" Trong Uptrend (Tỷ Lệ Thắng Rất Cao)
1. **Bối cảnh Uptrend vững chắc:** Giá nằm trên Mây Kumo (`close > cloud_top`) VÀ `SMA(50)` đang dốc lên (`sma50[t] >= sma50[t-5]`).
2. **Cú rũ bỏ tạo bẫy:** Trong vòng **`1..=4` phiên** trước đó, giá bị đạp xuyên xuống dưới đường cơ sở `Kijun(18)` (khiến nhỏ lẻ nhìn gãy kỹ thuật ngắn hạn phải cắt lỗ).
3. **Cú kéo bật xác nhận:** Phiên `t` đóng nến xanh (`close > open`) vượt ngược lên trên cả **`max(Tenkan(6), Kijun(18))`** kèm `rvol_sma5 >= 0.95` $\rightarrow$ Xác nhận bẫy giảm hoàn tất, giải ngân ngay để ăn đoạn chạy nước rút kế tiếp!

## 3. Cảnh Báo "Mây Mỏng Đảo Chiều" (`Thin Kumo Warning`)
- Khi khoảng cách giữa 2 bờ mây co hẹp **`|SpanA - SpanB| / Close < 0.8%`** (`ichimoku_thin_kumo_warning == true`):
  - Mây mỏng không có vai trò nâng đỡ mạnh; giá rất dễ xuyên thủng mạnh theo hướng gãy nếu dòng tiền chung xấu đi.
  - **Hành động:** Giảm cỡ lô thăm dò hoặc chờ giá thoát hẳn vùng xoắn mây mới bồi Lô 2.

## 4. Thiết Quân Luật Giữ Hàng & Thoát Lệnh Chuẩn `S3`
- **Cấm bán non khi `RSI > 70` hoặc vừa ăn `+10%..+12%`:** Sức mạnh thật của `S3` nằm ở khả năng gồng trọn siêu sóng `+40%..+150%` trên các cổ phiếu đầu tàu (thực nghiệm trên `HOSE:FPT` 10 năm cho lợi nhuận gần `+100%`, `Profit Factor ~ 1.97`!).
- **Cấm đặt Stop intrabar quá chặt ngay sát `Kijun(18)`:** Một cây nến râu quét qua Kijun trong phiên rồi rút chân đóng trên Kijun chính là **Setup 3B Bear-Trap**; nếu dùng lệnh stop intrabar chạm Kijun sẽ bị rũ đúng đáy nhịp chỉnh!
- **3 Điều Kiện Thoát Lệnh Chuẩn (Đóng Nến):**
  1. Đóng nến đỏ xuyên thủng bờ dưới Mây Kumo (`close < cloud_bot && close < open`).
  2. Gãy xu hướng trung hạn: **2 phiên đóng cửa liên tiếp dưới `SMA(50)`** (hoặc rơi sâu `< 0.965 * SMA50`).
  3. Xuất hiện đỉnh phân phối **`ChristmasTreeClimax`** đồng thời đóng cửa mất `Kijun(18)`.
  4. Khi sóng đã chạy parabolic mạnh (`>= +28%` / `6 * ATR`), kích hoạt thêm **`Chặn lãi 2/3 sóng`** (`qmv_wave_trailing_2_3`) để khóa chắc thành quả.

## 5. Chuỗi Gọi MCP & Kiểm Chứng
1. `sumi_market_topdown_radar()` $\rightarrow$ Xác nhận thị trường đang ở pha mở rộng (`exposureCeiling >= 2/3`).
2. `sumi_backtest_run(symbol=..., playbook="S3")` $\rightarrow$ Kiểm tra `Profit Factor`, `MaxDD`, và độ phù hợp của `S3` trên mã.
3. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id="S3")` $\rightarrow$ Lập kế hoạch chia 3 lô `1/3` chuẩn `T+2`.

## 6. Bảng Tra Nhanh Trạng Thái Ichimoku V7 (`6 – 18 – 36 – 18`)
| Thành Phần Ichimoku V7 | Ý Nghĩa Định Lượng Tại TTCK Việt Nam | Tín Hiệu Xanh (Ủng Hộ Long) | Tín Hiệu Đỏ (Cảnh Báo / Thoát) |
| :--- | :--- | :--- | :--- |
| **`Tenkan-sen (6)`** | Cân bằng giá ngắn hạn (~1 tuần) | Dốc lên & nằm trên `Kijun(18)` | Cắt xuống dưới `Kijun` kèm Vol bán lớn |
| **`Kijun-sen (18)`** | Trục cân bằng trung hạn (~3.5 tuần) | Nâng đáy, đỡ giá các nhịp chỉnh nhẹ | Giá đóng cửa thủng sâu + không rút chân |
| **`Mây Kumo (A, B=36)`** | Vùng đệm hỗ trợ/kháng cự động | Giá trên Mây + Mây tương lai Xanh (`SA >= SB`) | Đóng nến đỏ thủng bờ dưới Mây Kumo |
| **`Chikou Span (-18)`** | Bộ lọc động lượng quá khứ 18 phiên | `Close[t] > Close[t-18]` thông thoáng | Vướng cụm đỉnh cũ ngay sát trên đầu |
| **Độ Dày Mây (`|SA-SB|/C`)** | Sức chống chịu của vùng đỡ | Mây dày `>= 1.5%` nâng đỡ tốt | **Mây mỏng `< 0.8%`** (`Thin Kumo Warning`) |

## 7. Kế Hoạch Chia 3 Lô `1/3` Chuẩn Cho `S3`
1. **Lô 1 (`1/3` vốn mã):** Mở vị thế tại **Setup 3A** (vượt bờ trên Mây Kumo / giao cắt `TK` trên Mây kèm `rvol_sma5 >= 1.15`) HOẶC **Setup 3B** (kéo bật đóng cửa vượt `max(Tenkan, Kijun)` sau khi nhúng rũ dưới `Kijun(18)` trong 4 phiên gần nhất).
2. **Lô 2 (`1/3` vốn mã):** Gia tăng khi Lô 1 đã về `T+2` có đệm lãi `>= +2.5%`, giá đóng trên `SMA20`, in nến `1/3` trên cùng kèm `rvol_sma5 >= 1.15` (xác nhận xu hướng tăng tốc).
3. **Lô 3 (`1/3` vốn mã):** Bồi thêm ở cú **Setup 3B Bear-Trap** kế tiếp hoặc nhịp bứt phá hộp nền `Hộp 2` trong khi Mây tương lai vẫn xanh dày.

## 8. Bẫy Thường Gặp Với Ichimoku & Checklist Phản Biện Cáo
- **Bẫy 1 — Dùng Ichimoku Trong Thị Trường Đi Ngang (`SidewaysBox`):**
  - Khi giá đi ngang chui ra chui vào Mây mỏng liên tục, `Tenkan/Kijun` sẽ giao cắt nhiễu liên hồi. Luôn kiểm tra `QMV_REGIME_RIBBON_DIV.mode != SidewaysBox` và `Close > SMA50` trước khi đánh `S3`!
- **Bẫy 2 — Bị Rũ Hàng Bởi Stop Intrabar Quá Chặt:**
  - Trên cổ phiếu tăng trưởng Việt Nam (`HOSE:FPT`), các phiên rung lắc trong phiên thường chọc râu xuống chạm `Kijun(18)` hoặc `SMA50` rồi cuối phiên kéo xanh. Phải căn cứ **giá đóng cửa** (`close < cloud_bot`, hoặc `2` phiên đóng `< SMA50`) thay vì cắt non theo râu trong phiên!
- **Checklist Phản Biện Cáo (`Devil's Advocate`):**
  - [ ] Giá có đứng chắc trên cả **`SMA(50)`** lẫn **bờ trên Mây Kumo** chưa?
  - [ ] Mây tương lai (`Raw Senkou A` vs `Raw Senkou B`) có đang Xanh hay sắp xoắn Đỏ mỏng `< 0.8%`?
  - [ ] `Chikou Span` (`close[t] > close[t-18]`) có thoáng cản trên đầu không?
  - [ ] Khối lượng phiên xác nhận đã đạt chuẩn **`SMA(Vol, 5)`** (`>= 1.15x` cho 3A, `>= 0.95x` cho 3B) chưa?
  - [ ] Đã khóa tuyệt đối hành vi chốt non ở `RSI > 70` và sẵn sàng chặn lãi `2/3` sóng khi lãi vượt `+28%` chưa?

## 9. Chuẩn Thông Số Động Cơ Backtest Cho `S3` (`BacktestConfig::for_qmv_playbook`)
```text
preset                        : StrategyPresetKind::QmvIchimokuV7 (S3)
ichimoku_params               : Tenkan = 6, Kijun = 18, Senkou B = 36, Displacement = 18
volume_baseline               : SMA(Vol, 5) (rvol_sma5 >= 1.15 cho 3A, >= 0.95 cho 3B Bear-Trap)
stop_loss_pct                 : Some(8.5) (chặn rủi ro thiên nga đen)
take_profit_pct               : None  (Để siêu sóng xu hướng chạy tự do)
trailing_ma_period            : None  (Tránh bị quét râu intrabar; thoát đóng nến Kumo/2p SMA50)
max_pyramiding                : 3     (Chia 3 lô 1/3 chuẩn T+2)
cut_half_rescue_on_support    : true  (Cứu tài khoản khi lô 2 gặp cú gãy gần giá vốn)
qmv_wave_trailing_2_3         : true  (Khóa 2/3 sóng khi lãi parabolic >= +28%)
```

## 10. Khi Nào Nên Chuyển Từ `S3` Sang `S7` Hoặc `S8`?
- Nếu cổ phiếu đã chạy rất xa phía trên Mây Kumo (`> +15%` trên `Kijun(18)`): **không mua đuổi theo Setup 3A nữa**; hãy chuyển sang chờ **Setup 3B Bear-Trap** (nhúng dưới Kijun rồi kéo đóng vượt lại) hoặc kết hợp **`S7` (`BB(15,2)` tụt dải dưới lần 2 / Phân kỳ ẩn)** để có điểm vào sát hỗ trợ với `R:R > 2.0`.
- Khi giá tích lũy ngang dài trên Mây tạo hộp `Hộp 2` cạn cung `2A-2`: kết hợp **`S8` (`breakout >= 2/3` thân nến)** để bồi Lô 2 và Lô 3 chuẩn xác.
