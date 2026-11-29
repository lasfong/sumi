---
name: qmv-safe-bottom-s2
description: Chiến lược S2 — Bắt Đáy An Toàn Đa Khung (`Weekly EMA200` + `Phân Kỳ 3 Đáy MACD / 2 Đáy RSI` + `Kill Nến Đỏ`) và Thiết Quân Luật Cấm Bán Non `RSI > 70`.
triggers: ["S2", "bắt đáy", "phân kỳ 3 đáy", "MACD 3 đáy", "weekly EMA200", "đáy an toàn", "bẫy bắt đáy", "kill nến đỏ"]
---

# Chiến Lược S2: Bắt Đáy An Toàn Đa Khung (`qmv-safe-bottom-s2`)

## 1. Khi Nào Được Phép Kích Hoạt `S2` (Và Khi Nào Bị Cấm Tuyệt Đối)?
- `S2` là **NGOẠI LỆ DUY NHẤT** cho phép thăm dò `1/3` vị thế trên cổ phiếu cơ sở khi xu hướng trung hạn vừa trải qua nhịp rơi sâu (`Node 8` cuối chu kỳ giảm).
- **Cấm tuyệt đối (Zero Tolerance):**
  - Không bao giờ bắt đáy ở **đáy số 1** khi giá vừa rơi gãy `Node 6` hoặc đang đi ngang hồi `Hộp 7`!
  - Không bao giờ bắt đáy khi `VPA` đang báo **`DistOnWayDown`** (nến đỏ thân dài `>= 0.7 * ATR` kèm `Vol >= 1.25 * SMA5` — dấu hiệu tổ chức xả hàng trên đường xuống).
  - Không bao giờ bắt đáy cổ phiếu vi phạm cổng **Không Được Chết** (lỗ kéo dài, thao túng BCTC `Beneish M-Score > -1.78`, cổ phiếu Bo cung).

## 2. Bộ 4 Điều Kiện Cần & Đủ Của `S2` Chuẩn Học Thuyết QMV
1. **Bệ Đỡ Giá Trị Dài Hạn (`Weekly EMA200` & Chiết Khấu Sâu):**
   - Giá đã chiết khấu sâu từ đỉnh 6 tháng (`drawdown >= 15%` đến `>= 18%`) VÀ lùi sát vùng đỡ dài hạn **`Weekly EMA(200)`** (trong vùng `<= 1.12x Weekly EMA200`, hoặc `<= 1.03x Daily EMA200` với cổ phiếu niêm yết dưới 4 năm).
2. **Tín Hiệu Cạn Lực Bán Động Lượng (`Phân Kỳ 3 Đáy MACD` / `2 Đáy RSI` Nhân Quả):**
   - Xuất hiện **`macd_three_bottom_bull_div`** (giá tạo 3 đáy thấp dần nhưng Histogram/đường MACD nâng đáy 3 lần liên tiếp) HOẶC **`regular_bull_div`** trên `RSI(14) / MACD / CCI(14)` đã được **xác nhận nhân quả** (`C[t] > H[lowest_bar]`, tuyệt đối không đoán đỉnh/đáy chưa đóng nến!).
3. **Nến Xác Nhận Cầu Quay Lại (`Kill Nến Đỏ` / `Spring` / Nến Ghép `1/3` Trên):**
   - Không vào bằng lệnh chờ mù quáng! Bắt buộc thấy **`vpa.kill_red == true`** (nến xanh nuốt trọn giá mở cửa cây nến đỏ bán hoảng loạn gần nhất với `Vol >= SMA5`), HOẶC **`vpa.spring == true`**, HOẶC nến ghép 2–3 phiên đóng `1/3` trên cùng kèm `rvol_sma5 >= 0.95`.
4. **Cổng Rủi Ro `R:R > 1.0`:**
   - Điểm dừng lỗ cứng đặt ngay dưới đáy Pivot thấp nhất (`support_stop_lookback = 15`, tối đa `-8.5%` đến `-9.0%`).

## 3. Kế Hoạch Đi Vốn 3 Lô `1/3` & Phác Đồ Cấp Cứu Nếu Bắt Nhầm Đáy Giả
- **Lô 1 (`1/3` vốn mã):** Thăm dò khi đủ 4 điều kiện trên. **Tuyệt đối không All-in 100% ở lệnh bắt đáy đầu tiên!**
- **Lô 2 (`1/3`) & Lô 3 (`1/3`):** Chỉ bồi thêm khi hàng Lô 1 đã về `T+2` có lãi (`>= +2.5%`), giá giữ trên đáy cao hơn (tạo `CHoCH` tăng trên khung `1H/1D`) kèm cầu chủ động `rvol_sma5 >= 1.15`.
- **Phác Đồ Cấp Cứu (`Cut 1/2`):**
  - Nếu lỡ bắt sai ở đáy giả (giá đóng nến thủng đáy hỗ trợ gần nhất hoặc lỗ `> 2.5%` sau khi đã vào 2 lô): **lập tức bán cắt `1/2` vị thế (= toàn bộ lô `1/3` đã về `T+2`)** để đưa tài khoản về thế phòng thủ **`2/3` tiền mặt : `1/3` cổ phiếu**; thoát sạch phần còn lại ngay khi lô 2 về nếu giá không giành lại được hỗ trợ!

## 4. Thiết Quân Luật Thoát Lệnh: **CẤM BÁN NON KHI `RSI >= 70`** (`GAP-B5` / `FIX-03`)
- Một lỗi chí tử ở các thuật toán bắt đáy sơ khai là chốt sạch lệnh ngay khi `RSI(14)` vừa chạm `70.0`. Khi cổ phiếu thực sự đảo chiều từ `Weekly EMA200` bước vào siêu sóng mới (`mode == TrendingUp`, cờ **`suppress_premature_rsi_sell == true`**), `RSI` thường xuyên duy trì `70–85` trong nhiều tháng!
- **Quy tắc thoát lệnh chuẩn `S2 v2`:**
  - **Nếu `VNINDEX` nghịch (`< SMA50`):** Chốt chủ động `1/2` tại kháng cự đỉnh cũ gần nhất hoặc `SMA50` cổ phiếu để khóa lợi nhuận hồi kỹ thuật.
  - **Nếu cổ phiếu vượt lại `SMA50` vào `TrendingUp`:** **TẮT hoàn toàn lệnh bán theo `RSI >= 70`**! Gồng lãi theo cấu trúc: chỉ thoát khi xuất hiện **`ChristmasTreeClimax`**, **`Kill Nến Xanh`** (`rvol_sma5 >= 1.6`), mất lại `SMA50` sau khi đã vượt lên, hoặc phân kỳ âm thực sự trong pha không có xu hướng (`!suppress_premature_rsi_sell && regular_bear_div && close < sma20`).

## 5. Chuỗi Kiểm Chứng MCP Cho `S2`
1. `sumi_symbol_6step_diagnosis(symbol=...)` $\rightarrow$ Kiểm tra `actionStance == "BOTTOM_PROBE_S2_1_3"`, `qmvVpa.vpaState != "dist_on_way_down"`, `qmvVpa.killRed`.
2. `sumi_backtest_run(symbol=..., playbook="S2")` $\rightarrow$ Xác nhận hiệu suất lịch sử `S2` trên mã (trên `HOSE:FPT` 10 năm: `S2 v2` đạt lãi dương mạnh & `PF > 2.0` nhờ bỏ bán non `RSI >= 70`!).
3. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id="S2")` $\rightarrow$ Khóa mức SL dưới đáy Pivot và tỷ trọng lô 1 đúng `1/3`.

## 6. Phân Biệt Rạch Ròi "Đáy Thật `S2`" vs. "Bẫy Bắt Dao Rơi"
| Tiêu Chí So Sánh | **Đáy An Toàn Chuẩn `S2` (Được Phép Thăm Dò `1/3`)** | **Bẫy Bắt Dao Rơi (CẤM TUYỆT ĐỐI)** |
| :--- | :--- | :--- |
| **Vị trí giá dài hạn** | Chiết khấu `>= 15%–18%` về sát `Weekly EMA200` / `Daily EMA200` | Mới rơi `-5%..-8%` ở chân `Node 6` hoặc hồi ngang `Hộp 7` |
| **Cấu trúc phân kỳ** | Đã hình thành **Phân kỳ 3 đáy MACD** hoặc **2 đáy RSI/CCI** xác nhận đóng cửa `C[t] > H[đáy]` | Đáy số 1, MACD vẫn đang cắm thẳng đứng, chưa có nhịp hồi kiểm đáy |
| **Hành vi VPA (`SMA5`)** | Cạn cung kiệt lực bán rồi xuất hiện **`Kill Nến Đỏ`** / **`Spring`** / Ghost `1/3` Trên | Đang trong **`DistOnWayDown`** (nến đỏ dài, Vol bán tăng `>= 1.25x SMA5`) |
| **Chất lượng doanh nghiệp** | Đạt 5/5 **Không Được Chết**, `DT1/DT2`, không Bo cung | Cổ phiếu lỗ liên tiếp, nợ xấu, nguy cơ hủy niêm yết hoặc Trà đá `< 10k` |

## 7. Quản Trị Tâm Lý & Quy Tắc Chuyển Pha Sau Khi Bắt Đáy Thành Công
1. **Giai đoạn 1 (Từ Đáy Lên `SMA20` — `T+0` đến `T+10`):**
   - Chỉ giữ đúng **Lô 1 (`1/3`)**; tuyệt đối không nóng vội tăng margin khi giá vẫn nằm dưới `SMA50`!
   - Đặt `SL` cứng ngay dưới đáy Pivot thấp nhất (`support_stop_lookback = 15`, trần lỗ tối đa `-8.5%` đến `-9.0%`).
2. **Giai đoạn 2 (Kiểm Định `SMA50` & Chuyển Trạng Thái `TrendingUp`):**
   - Nếu `VNINDEX < SMA50` (thị trường chung vẫn xấu): chốt `1/2` tại kháng cự gần nhất hoặc `SMA50` để bảo vệ vốn.
   - Nếu cổ phiếu bứt vượt `SMA50` với `Vol >= 1.2 * SMA5` và `QMV_REGIME_RIBBON_DIV` bật cờ **`suppress_premature_rsi_sell = true`**:
     - **CHUYỂN SANG CHẾ ĐỘ GỒNG SÓNG TREND!** Bồi Lô 2 & Lô 3 theo kỷ luật `S1 / S3 / S8`, **KHÔNG bán sạch chỉ vì `RSI >= 70`**!

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Trước Khi Bóp Cò `S2`
- [ ] Mã cổ phiếu đã vượt qua **Cổng Không Được Chết** & không bị gắn cờ **Bo Cung** chưa?
- [ ] Có chắc đây là **Đáy 2 hoặc Đáy 3 phân kỳ đã xác nhận đóng nến** chứ không phải đoán đáy giữa phiên?
- [ ] Đã kiểm tra cờ `vpaState != "dist_on_way_down"` để tránh bắt đúng nhịp tổ chức xả hàng chưa?
- [ ] Đã giới hạn lệnh mở đầu đúng **`1/3` vốn mã** và sẵn sàng **`Cut 1/2`** nếu thủng đáy Pivot hỗ trợ?
- [ ] Nếu lệnh thắng và giá vượt lại `SMA50` vào `TrendingUp`, đã tắt tâm lý bán non `RSI = 70` để hưởng trọn phần thân sóng chưa?

## 9. Chuẩn Thông Số Động Cơ Backtest Cho `S2` (`BacktestConfig::for_qmv_playbook`)
```text
preset                        : StrategyPresetKind::QmvSafeBottomDiv (S2)
stop_loss_pct                 : Some(9.0) + support_stop_lookback = Some(15)
take_profit_pct               : None  (CẤM chặn trần chốt non 12% / 18%!)
max_holding_bars              : None  (CẤM đóng lệnh cưỡng bức sau 28 phiên khi sóng đang chạy!)
max_pyramiding                : 3     (Chia 3 lô 1/3 -> 2/3 -> 3/3 khi đã có đệm lãi >= +2.5%)
cut_half_rescue_on_support    : true  (Cắt 1/2 phần khả dụng T+2 nếu đáy giả bị thủng)
qmv_wave_trailing_2_3         : true  (Khóa 2/3 sóng khi bước vào nhịp tăng parabolic >= +28%)
premature_rsi_70_exit         : REMOVED (Bỏ hoàn toàn thoát non khi RSI >= 70!)
```

## 10. Kịch Bản Dự Phòng Khi `Weekly EMA200` Chưa Đủ 200 Tuần Dữ Liệu
- Với các cổ phiếu mới niêm yết (`< 200` tuần dữ liệu), động cơ `compute_causal_weekly_ema200` khởi tạo tuần tự nhân quả từ mốc `>= 20` tuần (tuyệt đối không nhìn tương lai thứ Sáu vào ngày thứ Hai!) và kết hợp linh hoạt với `Daily EMA(200)` + mức chiết khấu `drawdown >= 15%` từ đỉnh 120 phiên.
- Luôn ưu tiên cổ phiếu có lịch sử niêm yết dày (`>= 4 năm`, thuộc rổ `DT1/DT2`) khi đánh chiến lược bắt đáy `S2` để đảm bảo độ tin cậy thống kê của đường `Weekly EMA200`.
