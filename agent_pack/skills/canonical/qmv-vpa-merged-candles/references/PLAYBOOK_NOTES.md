---
name: qmv-vpa-merged-candles
description: Học thuyết Nến Độc Lập Màu 1/3 QMV, Nến Ghép Động 2–3 Phiên (`Ghost Merged Candle`) tại vùng đặc biệt, chuẩn khối lượng `SMA(Vol, 5)` và Máy Trạng Thái VPA T+3.
triggers: ["VPA", "nến ghép", "ghost candle", "1/3", "SMA5", "spring", "upthrust", "kill nến đỏ", "kill nến xanh", "tiết cung", "2A-2", "cây thông noel"]
---

# Nến Ghép Động 2–3 Phiên & VPA Chuỗi T+3 QMV (`qmv-vpa-merged-candles`)

## 1. Quy Tắc Nến Việt Nam Chuẩn QMV (Độc Lập Màu Sắc & Khử Nhiễu ATO)
- **Luật Chia Ba (`1/3` Rule — Độc Lập Màu Nến):**
  - **`OneThirdTopBull` (Cầu áp đảo):** Toàn bộ thân nến (`min(O, C)`) nằm gọn ở **`1/3` trên cùng** (`bodyBottomPos >= 0.6667`). Kể cả nến màu **ĐỎ** nhưng rút chân đóng trong `1/3` trên vẫn là tín hiệu Cầu mạnh!
  - **`OneThirdBottomBear` (Cung áp đảo):** Toàn bộ thân nến (`max(O, C)`) nằm gọn ở **`1/3` dưới cùng** (`bodyTopPos <= 0.3333`). Kể cả nến màu **XANH** nhưng bị đạp râu trên dài đóng ở `1/3` dưới vẫn là tín hiệu Xả hàng!
- **Khử Nến Kịch Trần / Kịch Sàn Việt Nam:**
  - Nến `O == H == L == C` đóng kịch trần (`+7% HOSE / +10% HNX / +15% UPCOM`) là **`SolidBullCeiling` (`+100đ`)**, tuyệt đối không hiểu nhầm là Doji trung tính `0đ`! Ngược lại kịch sàn là **`SolidBearFloor` (`-100đ`)**.
- **Bộ Lọc Bẫy Vẽ Nến `ATO` (`atoPaintTrap`):**
  - Khi giá mở cửa lệch `>= 65%` biên độ trần/sàn so với tham chiếu nhưng đóng cửa quay về sát tham chiếu (`<= 25%` biên độ) với khối lượng thấp (`<= 0.65 * SMA(Vol, 5)`), gắn cờ nhiễu ATO và giảm trọng số mẫu hình đảo chiều giả.

## 2. Kỹ Thuật "Nến Ghép Động 2–3 Phiên" (`Ghost Merged Candle`)
- **Điều kiện kích hoạt (`atSpecialZone == true`):** **CHỈ** ghép nến khi giá đang chạm vùng đặc biệt — cách đỉnh 20 phiên (`prior_hi20`) hoặc đáy 20 phiên (`prior_lo20`) trong bán kính **`<= 1.25 * ATR(14)`**. Không ghép bừa bãi ở vùng lưng chừng!
- **Công thức ghép nhân quả:**
  - Thử cụm **2 phiên** `[t-1 .. t]` trước; nếu nến ghép 2 phiên trung tính, tiếp tục thử cụm **3 phiên** `[t-2 .. t]`:
    - `ghost.open = candles[start].open`, `ghost.close = candles[t].close`
    - `ghost.high = max(high)`, `ghost.low = min(low)`, `ghost.avgVol = mean(volume)`
  - Nếu nến ghép đạt `OneThirdTopBull / MarubozuBull` tại Hỗ trợ $\rightarrow$ vẽ hộp nét đứt + bóng mờ **`G2↑` / `G3↑`** trên biểu đồ (`QMV_GHOST_MERGED_CANDLE`). Nếu đạt `OneThirdBottomBear / MarubozuBear` tại Kháng cự $\rightarrow$ vẽ **`G2↓` / `G3↓`**.

## 3. Chuẩn Khối Lượng `SMA(Vol, 5)` & Các Mẫu Hình VPA Chủ Lực
- Mọi so sánh khối lượng trong QMV dùng **`SMA(Vol, 5)`** (`rvol_sma5 = Vol / SMA5`) để bám sát nhịp xoay vòng `T+2/T+3` của dòng tiền Việt Nam thay vì `MA20` quá chậm.
- **4 Tín Hiệu Xác Nhận Điểm Xoay Quan Trọng:**
  1. **`Spring` (`SPR`):** Giá (đơn hoặc nến ghép 2–3 phiên) nhúng chạm/thủng nhẹ `prior_lo20 * 1.005` nhưng đóng cửa rút lên `>= prior_lo20` thuộc nhóm `OneThirdTopBull / MarubozuBull / SolidBullCeiling`.
  2. **`Upthrust` (`UT`) & Phủ Định Upthrust (`upthrustNegated3Bar`):** Rướn vượt `prior_hi20` rồi đóng bị đạp về `1/3` dưới. **Ngoại lệ cực mạnh:** Nếu trong vòng **`1..=3` phiên** sau đó xuất hiện nến đóng cửa vượt hẳn lên trên đỉnh `UT` $\rightarrow$ **`Phủ định Upthrust (UT✗)`** (bẫy rũ thành công, mở khóa sóng đẩy mạnh!).
  3. **`Kill Nến Đỏ` (`killRed`):** Trong vòng `<= 5` phiên sau một cây nến đỏ thân lớn (`>= 0.60 * ATR`, `rvol_sma5 >= 1.15`), xuất hiện nến xanh đóng cửa nuốt lên trên giá mở cửa cây nến đỏ đó kèm `rvol_sma5 >= 1.0` $\rightarrow$ Cầu đã hấp thụ toàn bộ lượng bán hoảng loạn!
  4. **`Kill Nến Xanh` (`killGreen`):** Trong vòng `<= 5` phiên sau cây nến xanh breakout lớn, xuất hiện nến đỏ đóng thủng giá mở cửa cây xanh đó kèm `rvol_sma5 >= 1.0` $\rightarrow$ Xác nhận Bull-Trap gãy cầu, phải hạ tỷ trọng ngay!

## 4. Máy Trạng Thái VPA Chuỗi `T+3` (7 Trạng Thái + Trung Tính)
| Trạng thái VPA | Điều kiện định lượng (`sumi-core`) | Hàm ý hành động |
| :--- | :--- | :--- |
| **`ChristmasTreeClimax`** (🎄 Cây Thông Noel) | Tăng `>= 18%` trong 20p + `1–2` phiên trước tiết cung (`<= 0.78 * SMA5`) + phiên nay nổ Vol `>= 1.70x` đóng đỏ hoặc râu trên `>= 45%` | **BÁO ĐỘNG ĐỈNH CỰC CAO:** Cấm mua mới, chốt lãi mạnh hoặc thoát lệnh ngay! |
| **`TietCung2A2`** (Tiết Cung 2A-2) | `rvol_sma5 <= 0.72` + biên nến hẹp `<= 0.85 * ATR` + không rơi sâu (`runup20 >= -4%`) | Nền nén chặt cạn cung lành mạnh $\rightarrow$ Chờ nến nổ Vol `>= 1.15x` kích hoạt `S1 / S5 / S8`. |
| **`HealthyAbsorption`** (Hấp Thụ Khỏe) | `rvol_sma5 >= 1.25`, đóng xanh ở `1/3` trên (`closeLoc >= 0.66`) | Cầu chủ động kiểm soát $\rightarrow$ Phù hợp giải ngân Lô 2/Lô 3. |
| **`ShakeoutStageD`** (Rũ Bỏ Pha D) | Rũ `4.5%..11.5%` từ đỉnh 20p kèm cạn cung (`<= 0.75x`) hoặc `Spring` | Nhịp rũ sạch nhỏ lẻ trước sóng chính. |
| **`StallingHighVol`** (Đạp Ga Không Chạy) | `rvol_sma5 >= 1.50` nhưng thân hẹp `<= 0.32 * ATR` hoặc râu trên `>= 55%` | Cung treo dày ở cản $\rightarrow$ Dừng mua đuổi, siết chặn lãi. |
| **`DistOnWayDown`** (Phân Phối Đường Xuống) | Giá `< close[t-10]`, nến đỏ thân `>= 0.70 * ATR`, `rvol_sma5 >= 1.25` | **BẪY BẮT ĐÁY:** Cấm tuyệt đối mở lệnh `S2` khi cờ này đang sáng! |

## 5. Chuỗi Kiểm Chứng Trên Sumi (Chart + MCP)
1. Bật bộ lớp phủ `QMV_GHOST_MERGED_CANDLE` (trên khung giá) + `QMV_MERGED_VPA` (khung khối lượng `SMA5`) để soi đồng bộ nến ghép 2–3 phiên và nhãn VPA.
2. Gọi `sumi_symbol_6step_diagnosis` kiểm tra trường `qmvVpa.vpaState`, `qmvVpa.ghostMerged`, `qmvVpa.killRed`, `qmvVpa.upthrustNegated3Bar` trước khi duyệt lệnh.

## 6. Bảng Đối Chiếu Tín Hiệu VPA Trên Biểu Đồ `KLineChart` & Động Cơ `sumi-core`
- Nhờ đồng bộ 1:1 giữa `crates/sumi-core/src/indicators/qmv_vpa.rs` và `ui/src/chart/indicators/qmvPaUnifiedIndicators.ts`:
  - **Trên khung giá (`candle_pane` — `QMV_GHOST_MERGED_CANDLE`):**
    - Hộp viền nét đứt màu Xanh/Đỏ bao trọn cụm `2` hoặc `3` cây nến thành phần tại vùng Hỗ trợ/Kháng cự đặc biệt (`<= 1.25 * ATR` quanh `prior_hi20 / prior_lo20`).
    - Bóng mờ cây nến ghép (râu + thân mờ) vẽ ngay mép phải cụm giúp mắt nhìn thấy ngay lực nén ẩn bên dưới 2–3 phiên rời rạc.
    - Nhãn gọn: `G2↑`, `G3↑`, `G2↑+SPR` (Bullish Ghost + Spring), `G2↓`, `G3↓`, `G2↓+UT` (Bearish Ghost + Upthrust).
  - **Trên khung khối lượng (`pane_qmv_vpa` — `QMV_MERGED_VPA`):**
    - Cột khối lượng tô theo chiều đóng cửa + đường **`SMA(Vol, 5)`** màu vàng.
    - Nhãn trạng thái theo thứ tự ưu tiên: `🎄NOEL` $\rightarrow$ `UT✗` (Phủ định Upthrust) $\rightarrow$ `SPR` $\rightarrow$ `UT` $\rightarrow$ `KILL🔴` $\rightarrow$ `KILL🟢` $\rightarrow$ `2A-2`.

## 7. Những Bẫy Đọc VPA Phổ Biến & Cách Khắc Phục
1. **Nhầm Nến Đỏ Rút Chân Là Nến Xấu:**
   - Phiên giảm điểm mở cửa cao rồi bị bán xuống đầu phiên, cuối phiên kéo đóng ở `1/3` trên cùng (`bodyBottomPos >= 0.6667`): dù thân nến màu ĐỎ vẫn là **`OneThirdTopBull`** — lực cầu hấp thụ mạnh ở đáy!
2. **Sợ Hãi Quá Sớm Trước Một Cây `Upthrust` Bị Phủ Định:**
   - Tạo lập thường tạo 1 phiên `Upthrust` ngay đỉnh hộp để rũ hàng nhỏ lẻ rồi kéo đóng vượt đỉnh `UT` trong vòng `1..3` phiên sau (`upthrustNegated3Bar == true`). Nếu thấy `UT✗` kèm `Vol >= 1.2 * SMA5`, đó là tín hiệu **tăng tốc**, không phải đỉnh phân phối!
3. **Tin Tưởng Mù Quáng Vào Cú Nổ Vol Ở Đỉnh Sau Chuỗi Tiết Cung:**
   - Trong nền tích lũy (`Hộp 2`), `Tiết cung 2A-2 -> Nổ Vol` là điểm mua vàng (`S5 / S8`).
   - Nhưng sau khi đã tăng nóng `>= 18%` trong 20 phiên (`Node 4`), `Tiết cung -> Nổ Vol đỏ / râu trên dài >= 1.7x SMA5` lại là **`ChristmasTreeClimax` (Đỉnh Cây Thông Noel)** — tín hiệu thoát hàng khẩn cấp!
4. **Dùng `MA20` Khối Lượng Quá Chậm Trong Sóng Ngắn Việt Nam:**
   - Sau 1 tuần biến động thanh khoản lớn, `MA20` bị kéo cao quá mức làm che mờ các phiên cạn cung và nổ cầu mới; luôn giữ **`SMA(Vol, 5)`** làm thước đo chuẩn cho dòng tiền `T+3`.

## 8. Checklist Phản Biện Cáo Khi Đọc VPA
- [ ] Giá có đang đứng trong **Vùng Đặc Biệt** (`atSpecialZone == true`) hay đang ở vùng nhiễu giữa chừng?
- [ ] Đã kiểm tra cả nến đơn lẫn **Nến Ghép Động 2–3 phiên (`Ghost Merged Candle`)** chưa?
- [ ] Phiên nổ Vol lớn (`rvol_sma5 >= 1.5`) có đi kèm kết quả tăng giá tương xứng hay là **`StallingHighVol` (Đạp ga không chạy)**?
- [ ] Có dấu hiệu **`atoPaintTrap`** (kéo/đạp 100 cổ đầu phiên ATO) làm méo hình dáng nến không?
- [ ] Nếu là điểm mua bắt đáy `S2`, đã chắc chắn `vpaState != DistOnWayDown` và có `Kill Nến Đỏ / Spring` chưa?

## 9. Chuẩn Đồng Bộ Toán Học `Rust == TypeScript` Cho Nến Ghép & VPA
```text
Rust Engine : crates/sumi-core/src/indicators/qmv_vpa.rs      -> compute_qmv_merged_vpa()
Chart UI    : ui/src/chart/indicators/qmvPaUnifiedIndicators.ts -> computeQmvMergedVpaTs()
Price Layer : QMV_GHOST_MERGED_CANDLE (vẽ khung nét đứt + thân nến ghép mờ trên candle_pane)
Vol Layer   : QMV_MERGED_VPA (vẽ cột Volume + SMA(Vol, 5) + nhãn SPR/UT/UT✗/KILL/NOEL/2A-2)
```
- **Bất biến kiểm toán (`GOLDEN-05`):** Trên cùng một chuỗi OHLCV lịch sử thật (`HOSE:FPT`), hai bộ tính toán Rust và TypeScript phải cho kết quả trùng khớp 100% từng phiên về:
  - `volSma5` & `rvolSma5` (sai số `< 1e-9`)
  - `atSpecialZone` (`<= 1.25 * ATR(14)` quanh `prior_hi20 / prior_lo20`)
  - `ghostMerged` (`spanBars ∈ {2, 3}`, `open/high/low/close`, `mergedClass`)
  - `vpaState`, `spring`, `upthrust`, `upthrustNegated3Bar`, `killRed`, `killGreen`
- Nhờ tính bất biến này, mọi lời khuyên của Sumi Agent đọc từ `sumi-core` luôn khớp tuyệt đối 100% với những gì mắt người dùng đang nhìn thấy trên biểu đồ `KLineChart`!
