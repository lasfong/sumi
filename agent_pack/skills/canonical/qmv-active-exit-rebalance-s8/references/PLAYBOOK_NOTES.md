---
name: qmv-active-exit-rebalance-s8
description: Giao thức Phòng Thủ, Chốt Lời Chủ Động, Cắt 1/2 Cứu Tài Khoản T+2, Khoá Hộp 7 Tái Phân Phối, Đỉnh Cây Thông Noel và Chiến Thuật Kho 6 Phần (`4/6 Cốt Lõi + 2/6 Xoay Vòng`).
triggers: ["chốt lời", "cắt lỗ", "phòng thủ", "cắt 1/2", "hộp 7", "phân phối", "tái phân phối", "cây thông noel", "kho 6 phần", "đứng ngoài", "hạ tỷ trọng"]
---

# Giao Thức Phòng Thủ, Chốt Lời Chủ Động & Tái Cân Bằng (`qmv-active-exit-rebalance-s8`)

## 1. Triết Lý Bảo Toàn Vốn QMV: "Kiếm Tiền Nhờ Sóng Lớn — Giữ Tiền Nhờ Cổng Chặn Cứng"
- Trong đầu tư thực chiến tại Việt Nam, **một lần dính bẫy `Hộp 7 Tái Phân Phối` hoặc ôm hàng qua đỉnh `Cây Thông Noel` có thể xóa sạch thành quả cả năm**.
- Kỹ năng này kích hoạt ưu tiên cao nhất mỗi khi `sumi_symbol_6step_diagnosis` trả về **`actionStance == "STAND_ASIDE_OR_REDUCE"`** HOẶC `sumi_market_topdown_radar` bật **`guardChangeRedAlert == true`**.

## 2. 5 Tín Hiệu Báo Động Đỏ Bắt Buộc Hạ Tỷ Trọng / Thoát Hàng Ngay
1. **Cổng Chặn Cứng Cấu Trúc (`Hard Structural Veto`):**
   - Cổ phiếu cơ sở rơi vào **`Node 6 (Breakdown)`**, **`Node 7 (Re-distribution)`**, **`Node 8 (Markdown Panic)`**, HOẶC **`paMedio.trend == "downtrend"`** (2 nến đóng cửa xác nhận dưới `impKeylevel`).
   - **Hành động:** CẤM mua bình quân giá xuống! Mọi nhịp hồi kỹ thuật tiệm cận `impKeylevel` hoặc `SMA20/SMA50` chỉ dùng để **hạ tỷ trọng đưa về tiền mặt**, trừ ngoại lệ duy nhất đã đạt đủ 4 điều kiện đáy dài hạn `S2` (`qmv-safe-bottom-s2`).
2. **Đỉnh "Cây Thông Noel" (`ChristmasTreeClimax`):**
   - Giá đã tăng nóng `>= 18%` trong 20 phiên, xuất hiện 1–2 phiên tiết cung đột ngột (`<= 0.78 * SMA5`) rồi bất ngờ **nổ Vol cực đại `>= 1.70 * SMA5`** kèm nến đỏ hoặc bị đạp râu trên dài `>= 45%` biên độ.
   - **Hành động:** Chốt lời chủ động `1/2` đến `100%` ngay khi hàng khả dụng `T+2`; tuyệt đối không chờ hồi lại đỉnh mới bán!
3. **`Kill Nến Xanh` (`killGreen`) & `Upthrust` Không Bị Phủ Định:**
   - Trong `<= 5` phiên sau cây nến breakout tăng mạnh, nến đỏ bán mạnh đóng cửa xuyên thủng giá mở cửa cây nến xanh đó (`rvol_sma5 >= 1.0`) $\rightarrow$ Cắt dứt khoát Bull-Trap.
4. **Phá Vỡ Đường Trend Trung Hạn (`2 Phiên < SMA50`) & Đổi Gác Thị Trường (`guardChangeRedAlert`):**
   - Khi `GROUP_1_DT1` sập dòng tiền (`accel5dPct < -15%`) trong khi `PENNY_UNDER_10K` nóng bỏng $\rightarrow$ Hạ trần toàn danh mục về `0/3`–`1/3`.
5. **Chặn Lãi `2/3` Sóng Parabolic (`qmv_wave_trailing_2_3`):**
   - Khi cổ phiếu đã tăng bứt tốc mạnh (`>= +28%` hoặc `>= 6 * ATR` từ giá vốn), tự động nâng mức bảo vệ lãi lên **`Entry + 2/3 * (Peak - Entry)`** để khóa tối thiểu 66.7% con sóng lớn, không bao giờ để lệnh thắng lớn biến thành lệnh lỗ!

## 3. Quy Tắc Cứu Tài Khoản Sinh Tử `T+2`: `"Cầm 2/3 Hàng Gãy Hỗ Trợ -> Cắt Ngay 1/2"`
- **Bối cảnh:** Bạn đã giải ngân Lô 1 (`1/3`, đã về tài khoản khả dụng `T+2`) và Lô 2 (`1/3`, đang kẹt `T+0/T+1`). Bất ngờ giá đóng nến đỏ gãy hỗ trợ (`< SMA20` gần giá vốn hoặc lỗ `>= 2.5%` so với giá vốn bình quân).
- **Lệnh Cấp Cứu (`PartialSupportRescue`):**
  - Ngay phiên kế tiếp, **BÁN NGAY `1/2` tổng vị thế (= bán đúng toàn bộ Lô 1 `1/3` đã về khả dụng `T+2`!)**.
  - Kết quả tâm lý & toán học: Danh mục lập tức xoay ngược từ thế nguy hiểm (`2/3 cổ phiếu : 1/3 tiền`) về thế phòng thủ chủ động (**`2/3 Tiền mặt : 1/3 Cổ phiếu`**)!
  - Nếu 1–2 phiên sau hàng Lô 2 về mà giá lấy lại nền hỗ trợ $\rightarrow$ bình tĩnh cover lại; nếu tiếp tục gãy $\rightarrow$ thoát nốt `1/3` cuối với tổng thiệt hại cực nhỏ (`< 1.5% NAV`).

## 4. Chiến Thuật "Kho 6 Phần" (`4/6 Cốt Lõi + 2/6 Xoay Vòng`) Cho Cổ Phiếu Đầu Tàu
- Dành cho nhà đầu tư nắm giữ dài hạn cổ phiếu tăng trưởng hạng `DT1` (như `FPT, VCB, HPG, MBB`) trong pha đi ngang hoặc rung lắc rộng:
  - Giữ cố định **`4/6` cổ phiếu cốt lõi** ăn trọn siêu chu kỳ (không bị rụng hàng non).
  - Dùng **`2/6` hàng có sẵn trong kho** để đảo hàng `T+0` nội bộ: bán `2/6` khi giá chạm kháng cự trên quá mua / `Upthrust` và mua lại đúng `2/6` khi giá nhúng hỗ trợ / `Spring` $\rightarrow$ hạ giá vốn thực tế và tạo alpha so với Buy & Hold mà **0% rủi ro kẹt `T+2`**!
- Mô phỏng kiểm chứng bằng `sumi_backtest_run(symbol=..., six_part_inventory=true)`.

## 5. Chuỗi Kiểm Chứng MCP Khi Cảnh Báo Đỏ Sáng
1. `sumi_market_topdown_radar()` $\rightarrow$ Đọc `guardChangeRedAlert`, `exposureCeiling`, `pennyCellInflowPct`.
2. `sumi_symbol_6step_diagnosis(symbol=...)` $\rightarrow$ Đọc `actionStance`, `qmvCycle.node`, `qmvVpa.vpaState`, `paMedio.trend` & `paMedio.impKeylevel`.
3. Xuất khuyến nghị phòng thủ rõ ràng: mức giá hạ tỷ trọng, tỷ lệ `Cut 1/2` khả dụng `T+2`, và điều kiện cấu trúc bắt buộc phải đạt lại mới được phép xem xét mua lại.

## 6. Kịch Bản Xử Lý Cụ Thể Theo Từng Trạng Thái Nguy Hiểm
### Tình Huống A — Cổ Phiếu Gãy `Node 6` Rồi Hồi Ngang `Hộp 7` (Case `HOSE:SSI`)
1. Xác nhận `qmvCycle.node == Node7Redistrib` hoặc `paMedio.trend == "downtrend"` (`Close < impKeylevel`).
2. **Nếu đang đứng ngoài (`0%` cổ phiếu):** Kiên quyết giữ **`STAND_ASIDE_OR_REDUCE`**, bỏ qua mọi tiếng ồn từ chỉ báo ngắn hạn; chỉ mở khóa lại khi giá đóng 2 phiên lấy lại `impKeylevel` hoặc xuất hiện đủ bộ `S2` đáy dài hạn.
3. **Nếu đang kẹt hàng cũ:** Canh các phiên hồi xanh tiệm cận cạnh trên `Hộp 7` hoặc `impKeylevel` / `SMA20` để **hạ dần từng phần `1/3 -> 1/2 -> 100%`**, tuyệt đối không mua trung bình giá xuống!

### Tình Huống B — Đang Có Lãi Lớn `+30%..+100%` Và Chạm Đỉnh Hưng Phấn
1. Không bán non khi sóng mới chạy `+10%..+15%` và chưa gãy cấu trúc.
2. Khi lãi đã đạt `>= +28%` (`>= 6 * ATR`): kích hoạt tự động đường **`Chặn lãi 2/3 sóng`** (`Entry + 2/3 * (Peak - Entry)`).
3. Nếu đồng thời xuất hiện **`ChristmasTreeClimax`** (🎄 Cây Thông Noel) HOẶC **`guardChangeRedAlert == true`** (Đổi Gác thị trường sang Penny `< 10k`): chốt chủ động ngay `1/2` ở giá xanh, nâng `SL` phần còn lại lên đáy cây nến cao trào hoặc `SMA20`.

### Tình Huống C — Kẹt Hàng Trong Phiên Sàn Trắng Bên Mua (`Locked Floor`)
- Không hoảng loạn đặt lệnh bán ATO mù quáng bằng mọi giá nếu cổ phiếu thuộc `DT1` cơ bản tốt và `BBS20` toàn thị trường đã rơi về vùng cực hoảng loạn `< 12%`.
- Chờ phiên giải cứu thanh khoản có lực cầu hấp thụ đầu tiên để xử lý theo đúng quy tắc **`Cut 1/2`** khi giá hồi kiểm tra vùng cản gần nhất.

## 7. Checklist Phản Biện Cáo (`Devil's Advocate`) Khi Phòng Thủ
- [ ] Mình có đang viện cớ "cơ bản tốt / cổ tức cao" để trì hoãn cắt lỗ khi cổ phiếu đã đóng 2 phiên dưới `impKeylevel` & `SMA50` không?
- [ ] Lô `1/3` đã về khả dụng `T+2` đã được dùng làm van xả **`Cut 1/2`** khi Lô 2 bị kẹt lỗ `> 2.5%` chưa?
- [ ] Nếu thị trường bật **`guardChangeRedAlert`**, tổng tỷ trọng danh mục đã hạ xuống dưới mức `Exposure Ceiling` cho phép chưa?
- [ ] Với cổ phiếu `DT1` giữ dài hạn bằng **Kho 6 Phần (`4/6 + 2/6`)**, phần `2/6` xoay vòng có đang tuân thủ đúng quy luật bán ở cản `Upthrust` — mua lại ở hỗ trợ `Spring` mà không đánh mất `4/6` hàng gốc?

## 8. Chuẩn Tham Số Quản Trị Rủi Ro & Cứu Tài Khoản Trong `sumi-core`
```text
Hard Structural Veto          : Node6Breakdown | Node7Redistrib | Node8MarkdownPanic | Medio Downtrend
                                => CẤM BUY/ACCUMULATE trên cơ sở (trừ S2), trả về STAND_ASIDE_OR_REDUCE
PartialSupportRescue (Cut1/2) : Khi cầm >= 2 lô và đóng đỏ thủng SMA20 gần giá vốn (<= +3%) hoặc lỗ >= 2.5%
                                => Bán ngay 50% tổng vị thế bị chặn trần theo lượng khả dụng T+2 (FIFO)
qmv_wave_trailing_2_3         : Kích hoạt khi profit_span >= max(6.0 * ATR, 28% entry)
                                => Nâng trailing stop lên Entry + 2/3 * (Peak - Entry)
SixPartInventory (4/6 + 2/6)  : 4/6 cốt lõi giữ xuyên chu kỳ + 2/6 xoay vòng bán cản / mua lại hỗ trợ
```

## 9. Quy Tắc Giao Tiếp Phòng Thủ Của Sumi Agent
- Khi phát hiện bất kỳ tín hiệu báo động đỏ nào (`STAND_ASIDE_OR_REDUCE`, `guardChangeRedAlert`, `ChristmasTreeClimax`, `Kill Nến Xanh`):
  1. Đặt **tiêu đề cảnh báo phòng thủ lên dòng đầu tiên** — không bao giờ che giấu rủi ro xuống cuối đoạn!
  2. Nêu rõ con số định lượng làm căn cứ (VD: *Giá đóng cửa `20.000đ < Medio impKeylevel 21.600đ`*, *Nút chu kỳ `Node 7 Tái phân phối`*, *`BBS20` sụt giảm*).
  3. Đưa ra **2 mốc điều kiện rõ ràng** để theo dõi: (a) Mốc giá cần hạ tỷ trọng nếu đang kẹt hàng, và (b) Mốc giá/điều kiện cấu trúc bắt buộc phải vượt lại mới mở lại kịch bản mua!
