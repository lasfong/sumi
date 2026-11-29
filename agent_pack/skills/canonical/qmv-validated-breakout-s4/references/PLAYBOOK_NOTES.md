---
name: qmv-validated-breakout-s4
description: Chiến lược Breakout & Chu Kỳ Dòng Tiền Chuẩn QMV (S4 Z50_Safe, S5 Tắc Nghẽn Bứt Phá >=2/3 Thân Nến, S8 Vượt Cản & Retest 2A-2, Luật Hộp 3 Độ Dốc & Quá Tam Ba Bận).
triggers: ["S4", "S5", "breakout", "vượt cản", "2/3 thân nến", "Z50_Safe", "retest 2A-2", "tắc nghẽn", "quá tam ba bận", "hộp dốc"]
---

# Vượt Cản Xác Thực, Retest `2A-2` & Chu Kỳ Dòng Tiền (`qmv-validated-breakout-s4`)

## 1. Tại Sao Phần Lớn Điểm Mua Breakout Tại Việt Nam Bị Bẫy Bull-Trap?
- Trên sàn HOSE/HNX (`T+2`), tạo lập thường kéo rướn qua đỉnh cũ trong phiên sáng rồi xả hàng vào phiên chiều, để lại cây nến râu trên dài (Upthrust) khiến nhà đầu tư mua đuổi kẹt hàng suốt 2 phiên chưa bán được.
- Học thuyết QMV giải quyết tận gốc bằng **4 Bộ Lọc Toán Học Bắt Buộc** trước khi xác nhận một cú Breakout thật:

## 2. Bộ 4 Luật Thép Xác Thực Breakout Chuẩn QMV (`S4 / S5 / S8`)
1. **Luật Nến Vượt Cản `>= 2/3` Thân Thực (`breakout_body_2_3`):**
   - Không đủ nếu chỉ đóng cửa nhỉnh hơn đỉnh hộp 1–2 tick!
   - Bắt buộc cây nến tăng phải có **tối thiểu `2/3` (`>= 66.67%`) chiều dài thân thực nằm hẳn phía trên trần hộp kháng cự (`(Close - BoxHi) / (Close - Open) >= 2/3`)** VÀ đóng cửa trong **`1/3` trên cùng** (`closeLocation >= 0.6667`).
2. **Luật Cạn Cung Trước Khi Nổ Vol (`SMA(Vol, 5)`):**
   - Trước phiên bứt phá `1..3` phiên phải có nền nén chặt (**`BB Squeeze <= 12%`** hoặc **`TietCung2A2`**: biên hẹp `<= 0.85 * ATR`, `Vol <= 0.72 * SMA5`).
   - Phiên bứt phá phải có **`rvol_sma5 >= 1.15` đến `1.25`** (bùng nổ thuyết phục so với trung bình 5 phiên gần nhất).
3. **Luật 3 Độ Dốc Hộp & "Quá Tam Ba Bận" (`QMV_ZONE_3TOUCH`):**
   - **Gọt Râu Hoảng Loạn (`clip_panic_wicks`):** Cắt bỏ các râu nến cực đoan `> 1.65 * ATR(14)` khi vẽ biên trên/dưới hộp để một phiên hoảng loạn không làm méo vùng cản thực.
   - **Hộp Dốc Xuống Nhẹ Trong Uptrend (`SlopeDownBullish`):** Bull Flag rũ lành mạnh $\rightarrow$ Ưu tiên bứt phá.
   - **Hộp Dốc Lên (`SlopeUpBearish`):** Rising Wedge suy yếu cầu $\rightarrow$ Cảnh giác cao độ, dễ gãy ngược!
   - **Quá Tam Ba Bận (`FlatRev3`, Chạm `#3+`):** Biên ngang càng chạm nhiều lần (`>= 3` lần) càng suy yếu lực cản/đỡ và dễ bùng nổ phá vỡ dứt khoát theo chiều dòng tiền chủ đạo.
4. **Dòng Tiền Đã Khử Bẫy `Z50_Safe` (`QMV_BLACKBOX_PROXY v2` — `S4`):**
   - Dùng **`z50_safe_t05` & `z50_safe_t20`** (đã áp dụng `effective_span = max(raw_span, 14)` và trọng số biên độ giá `price_rel_range / 3.5%`) để **khử 100% bẫy Biên Độ Chết** (cổ phiếu đi ngang vài chục đồng nhưng Z-50 thô nhảy vọt 100!) và **bẫy Neo Đỉnh Cũ**.
   - Chỉ mua `S4` khi `TMC >= TMA50` (`Tiền Duy Trì / Tiền Khỏe`), `Close >= SMA50`, và `Z50_Safe` thực sự uốn lên từ vùng `<= 35` kèm `rvol_sma5 >= 0.90`.

## 3. Kỹ Thuật Giải Ngân 3 Lô `1/3` Cho `Breakout & Retest 2A-2` (`S8`)
| Lô Vốn | Thời Điểm Kích Hoạt Chuẩn QMV | Điều Kiện Khối Lượng (`SMA5`) |
| :--- | :--- | :--- |
| **Lô 1 (`1/3`)** | Trong nền nén `Hộp 2` tại hỗ trợ chạm `#2+` khi xuất hiện `TietCung2A2` hoặc `Spring` | `Vol <= 0.72 * SMA5` khi test đáy, nhích lên `>= 1.0x` khi bật xanh |
| **Lô 2 (`1/3`)** | Phiên **Breakout `>= 2/3` thân nến** vượt trần hộp (hoặc khi Lô 1 đã lãi `>= +2.5%` và xác nhận bùng nổ) | **`rvol_sma5 >= 1.20`**, đóng cửa `1/3` trên |
| **Lô 3 (`1/3`)** | Phiên **Retest đỉnh cũ cạn cung `2A-2`** (giá quay lại chạm vùng trần hộp cũ nay đổi vai hỗ trợ, biên hẹp cạn Vol rồi bật lại) | Test cung `<= 0.75 * SMA5`, bật lại `>= 1.10 * SMA5` |

## 4. Điểm Dừng Lỗ, `Time-Stop T+4` & Cổng `R:R` Cho Breakout
- **Lỗi kinh điển cần tránh trong `R:R` Breakout:** Khi giá đã phá vượt đỉnh 55 phiên (`Blue-Sky Breakout`), không được lấy đỉnh cũ vừa phá làm trần kháng cự để tính `Reward = 0`! Thay vào đó đo khoảng trống (`Room-to-Left R`) lên vùng cản lịch sử cao hơn hoặc `>= 3.5R` vùng trời mở.
- **Cắt lỗ & Cứu tài khoản:**
  - Nếu mua Breakout xong mà `T+3 / T+4` giá vẫn lình xình không chạy (`<= +0.2%`) $\rightarrow$ kích hoạt **`SetupExpiredTimeStop`** thu hồi vốn tránh kẹt sóng giả.
  - Nếu xuất hiện **`Kill Nến Xanh`** (nến đỏ đóng thủng giá mở cửa cây nến breakout trong vòng `<= 5` phiên) hoặc đóng thủng đáy hộp / 2 phiên `< SMA50` $\rightarrow$ thoát dứt khoát!

## 5. Quy Trình Kiểm Chứng MCP
1. `sumi_symbol_6step_diagnosis(symbol=...)` $\rightarrow$ Xác nhận `qmvCycle.node` thuộc `Node 0/1/2/3` (tuyệt đối KHÔNG ở `Node 6/7/8`), `qmvZones.breakoutBody23`, `qmvBlackbox.z50SafeT05`.
2. `sumi_backtest_run(symbol=..., playbook="S5")` hoặc `"S8"` / `"S4"` $\rightarrow$ Kiểm tra `Profit Factor` & `WinRate` lịch sử dài hạn.
3. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id="S8")` $\rightarrow$ Tạo lệnh chia 3 lô `1/3` và điểm SL dưới nền hộp.

## 6. Bảng Phân Biệt Breakout Thật (`S5/S8`) vs. Bẫy Bull-Trap Kinh Điển
| Tiêu Chí Kiểm Toán | **Breakout Thật Được Duyệt Giải Ngân** | **Bẫy Bull-Trap (Bỏ Qua Ngay)** |
| :--- | :--- | :--- |
| **Vị trí thân nến vượt hộp** | **`>= 2/3` (`>= 66.67%`) thân thực** nằm hẳn trên trần hộp (`breakout_body_2_3 == true`) | Chỉ nhú râu trên hoặc đóng sát trần hộp, râu trên dài `>= 45%` |
| **Vị trí đóng cửa** | Đóng gọn trong **`1/3` trên cùng** (`closeLocation >= 0.6667`) | Đóng ở giữa thân hoặc tụt về `1/3` dưới (`Upthrust`) |
| **Bối cảnh trước khi nổ** | Có `BB Squeeze <= 12%` hoặc **`TietCung2A2`** (`Vol <= 0.72 * SMA5`) `1..3` phiên trước | Thanh khoản lỏng lẻo dao động biên rộng liên tục |
| **Dòng tiền `Z50_Safe`** | `TMC >= TMA50`, `Z50_Safe` uốn lên từ vùng lành mạnh (`<= 35..65`), không biên độ chết | `Z50_Safe` bão hòa cực đỉnh `> 85` kèm phân kỳ âm dòng tiền |
| **Nút chu kỳ (`0..8`)** | `Node 0 / 1 / 2 / 3` (trên `SMA50` dốc lên, chưa phân phối) | **`Node 6 / 7`** (hộp hồi kỹ thuật sau gãy nền — CẤM MUA!) |

## 7. Xử Lý Tình Huống Khi Giá Đã Chạy Qua Điểm Breakout
- **Không bao giờ FOMO mua đuổi khi giá đã cách trần hộp `> 4%–5%`!**
  - Chờ nhịp **Retest `2A-2`** (Lô 3 của `S8`): giá lùi về sát trần hộp cũ (nay trở thành hỗ trợ) với `Vol <= 0.75 * SMA5` (cạn cung không ai bán), sau đó in nến bật xanh `rvol_sma5 >= 1.10` $\rightarrow$ lúc đó mới là điểm vào có `R:R >= 2.0`!
- **Nếu mua Breakout tại trần hộp mà 1–3 phiên sau xuất hiện `Kill Nến Xanh`:**
  - Chấp nhận cắt ngay không tranh cãi với thị trường; nếu đang giữ `>= 2` lô và lô 1 đã về `T+2` $\rightarrow$ kích hoạt **`Cut 1/2`** lập tức.

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Cho `S4 / S5 / S8`
- [ ] Đã kiểm tra **`breakout_body_2_3 == true`** và đóng cửa trong **`1/3` trên cùng** chưa?
- [ ] Khối lượng bứt phá đã vượt **`>= 1.15x–1.25x SMA(Vol, 5)`** (không phải MA20) chưa?
- [ ] Hộp tích lũy là **Hộp ngang (`FlatRev3`) / Hộp cờ dốc xuống (`SlopeDownBullish`)** hay đang là **Hộp dốc lên suy yếu (`SlopeUpBearish`)**?
- [ ] Đã xác minh dùng **`Z50_Safe`** (không bị đánh lừa bởi bẫy biên độ chết `Dead-Amplitude`) chưa?
- [ ] Cổ phiếu có thực sự đang ở **`Hộp 2` (`Node 2`)** chứ KHÔNG phải **`Hộp 7` (`Node 7`)** sau khi đã gãy nền `Node 6`?
- [ ] Đã đặt sẵn điều kiện `Time-Stop T+4` phòng trường hợp breakout xịt đi ngang chôn vốn chưa?

## 9. Chuẩn Thông Số Động Cơ Cho Nhóm Breakout & Dòng Tiền (`S4 / S5 / S8`)
```text
S4 (QmvDualCycleFlow)     : Z50_Safe (damped) + TMC >= TMA50 + Close >= SMA50 + rvol_sma5 >= 0.90
S5 (QmvCongestionBreakout): BB Squeeze <= 12% / TietCung2A2 + Body >= 2/3 trên BoxHi + Close top 1/3
S8 (QmvBreakoutRetest2A2) : Node 0/1/2/3 + Breakout >= 2/3 thân HOẶC Retest 2A-2 cạn cung bật lên
SL / Trailing             : SL ~ 8.0% / dưới đáy hộp, take_profit_pct = None, 3 lô 1/3, Cut 1/2
Exit bảo vệ               : 2 phiên < SMA50, gãy đáy hộp, Node 6/7, Kill Nến Xanh, hoặc Noel Climax
```

## 10. Tín Hiệu Phối Hợp Giữa `QMV_ZONE_3TOUCH` Và `QMV_BLACKBOX_PROXY v2`
- Trên biểu đồ `KLineChart`, bật đồng thời **`QMV_ZONE_3TOUCH`** (khung giá) + **`QMV_BLACKBOX_PROXY`** (khung phụ):
  - Quan sát bộ đếm chạm `Chạm #1 / #2 / #3` và nhãn `R:R` ngay trên biên hỗ trợ/kháng cự.
  - Khi giá chạm biên trên lần thứ `#3` (`Quá tam ba bận`) đồng thời `TMC > TMA20 > TMA50` (`Tiền Khỏe`, `>= 4★`) và `Z50_Safe` đang nằm trong vùng sức mạnh `45–75` chưa bão hòa: xác suất cú **Breakout `>= 2/3` thân nến** thành công tăng vượt trội!
  - Ngược lại, nếu chạm `#3` mà `TMC < TMA20` (`Tiền Bão Hòa / Tiền Yếu`) kèm `StallingHighVol`: cảnh báo đảo chiều phân phối, đứng ngoài hoặc chốt lời!
