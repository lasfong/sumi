---
name: pa-medio-keylevel-structure
description: Học thuyết Price Action 48 Bài Medio: Bản Đồ Keylevel Quan Trọng, 8 Bộ Lọc Nhiễu (Phá Vỡ Giả 2 Nến & Lấp GAP), Hợp Lưu Kim Cương (`Đỉnh Cũ == Fibo 0.5–0.618`), CHoCH Sóng Hồi, Vùng No-Man's Land & Nghịch Lý TH4.
triggers: ["Medio", "keylevel", "CHoCH", "hợp lưu kim cương", "fibo", "no-man's land", "lưng chừng", "phá vỡ giả", "trường hợp 4", "TH4", "S9", "cấu trúc"]
---

# Cấu Trúc Thị Trường & Keylevel Quan Trọng Medio (`pa-medio-keylevel-structure`)

## 1. Bản Chất Của Phương Pháp Medio (48 Bài Giảng Gốc)
- **Mục đích duy nhất của Medio trong hệ thống Tam Hợp:** Trả lời câu hỏi ***"Ta đang đứng ở đâu trên bản đồ cấu trúc, đâu là chốt chặn sinh tử (`Important Keylevel`), và xu hướng hiện tại còn lành mạnh hay đã bước sang đoạn cuối?"***
- Medio không chạy theo từng cây nến đơn lẻ mà bám vào **đáy dẫn tới đỉnh cao mới (trong Uptrend)** và **đỉnh dẫn tới đáy thấp mới (trong Downtrend)**.

## 2. Định Nghĩa `Important Keylevel` & Quy Tắc Đổi Xu Hướng (`Trend Flip`)
- **Trong `Uptrend`:** `impKeylevel` là **đáy gần nhất đã tạo ra cú phá vỡ đỉnh cao hơn (`BOS` tăng)**. Chừng nào `impKeylevel` chưa bị phá vỡ xác nhận, mọi nhịp giảm về phía trên nó chỉ là **sóng hồi (`Pullback`)**!
- **Trong `Downtrend`:** `impKeylevel` là **đỉnh gần nhất đã tạo ra cú phá vỡ đáy thấp hơn (`BOS` giảm)**. Chừng nào giá còn nằm dưới `impKeylevel`, mọi nhịp bật tăng chỉ là **sóng hồi trong Downtrend** — kích hoạt **Cổng Chặn Cứng (`Hard Structural Veto`)** cấm mua cơ sở (`STAND_ASIDE_OR_REDUCE`)!
- **Luật Phá Vỡ Giả 2 Nến (`2-Bar False Break Filter`):**
  - Một cây nến đơn lẻ quét râu hoặc đóng chớm vượt/thủng `Keylevel` rồi ngay phiên kế tiếp đóng ngược lại bên trong $\rightarrow$ gắn nhãn **`FB` (False Break Trap)**, **KHÔNG đổi xu hướng**, **KHÔNG dời Keylevel**!
  - Chỉ xác nhận phá vỡ cấu trúc / đảo chiều `Uptrend <-> Downtrend` khi có **2 phiên đóng cửa liên tiếp xác nhận vượt hẳn `Keylevel`**! (Vì vậy trong Backtest `S9/S10` không dùng stop intrabar quét râu ngay tại Keylevel mà thoát theo xác nhận đóng nến `Downtrend` để tránh bị rũ đúng đáy False Break!).
- **Bộ Lọc Lấp `GAP` Ngay Trong Phiên (`Filled GAP Filter`):**
  - Nếu phiên mở cửa nhảy `GAP > 0.35 * ATR` rồi đóng cửa lấp ngược về tham chiếu cũ (`<= 0.05 * ATR`), đánh dấu nhiễu `GAP` và bỏ qua không cho bóp méo cấu trúc sóng.

## 3. Điểm Vào Vàng Của `S9`: Hợp Lưu Kim Cương & `CHoCH` Kết Thúc Sóng Hồi
1. **Hợp Lưu Kim Cương (`diamondConfluence == true`):**
   - Trong `Uptrend`, kéo thoái lui Fibonacci từ `impKeylevel` lên đỉnh sóng đẩy gần nhất (`activePeak`).
   - Vùng giá vàng nằm trong túi **`Fibo 0.50 – 0.618`**.
   - Nếu **vùng Đỉnh Cũ bị phá vỡ trước đó (`flipZone`: Kháng cự chuyển thành Hỗ trợ)** trùng khớp ngay trong túi `Fibo 0.50 – 0.618` (sai số `<= 0.45 * ATR`) $\rightarrow$ xuất hiện biểu tượng **`💎 Hợp Lưu Kim Cương`** (điểm đặt lệnh có xác suất đảo sóng hồi cao nhất của Medio!).
2. **Tín Hiệu Kết Thúc Sóng Hồi (`CHoCH↑` — `pullbackEndedTrigger`):**
   - Khi sóng hồi đã đi đủ `>= 3` phiên tạo thành `Keylevel Sóng Hồi` (`pbKeylevel` — đường nét đứt vàng trên `PA_MEDIO_KEYLEVEL`), phiên giá đóng cửa vượt lên trên `pbKeylevel` xác nhận **`CHoCH↑`**: sóng hồi chính thức chấm dứt, sóng đẩy chính quay trở lại!

## 4. Hai Vùng Cấm Địa Bắt Buộc Tránh Của Medio
1. **Vùng Lưng Chừng (`No-Man's Land` — `inNoMansLand == true`):**
   - Khi giá đang lơ lửng giữa chừng (`38%..68%` biên độ sóng đẩy) mà **KHÔNG** chạm túi `Fibo 0.5–0.618` và không sát `impKeylevel`: mua tại đây khiến khoảng cách tới `SL` quá xa (`R:R <= 1.0`) và rất dễ bị rũ về kiểm tra Keylevel trước khi chạy thật.
   - **Lệnh Cứng:** Chờ kiên nhẫn! Hoặc đợi giá về sát `Keylevel / Hợp lưu Kim cương`, hoặc đợi `CHoCH` + `123BO` nén chặt.
2. **Nghịch Lý Trường Hợp 4 (`Late Trend Paradox` — `lateTrendParadox == true`):**
   - Khi xu hướng tăng đã chạy từ **`>= 3` nhịp đẩy liên tiếp (`legCount >= 3`)**: biểu đồ trông "đẹp nhất, rõ xu hướng nhất" trong mắt đám đông, nhưng thực chất động lượng đã vào pha cuối dễ bị xả phân phối (`Node 4/5`)!
   - **Hành động:** Không tăng đòn bẩy/margin, hạ cỡ lô mở mới, chỉ vào khi có `Nukida 123BO` nén cực chặt và chủ động chốt lời sớm hơn khi gặp cản.

## 5. Phối Hợp Trong Sumi (Chart + MCP)
1. Bật chỉ báo `PA_MEDIO_KEYLEVEL` trên khung giá: đọc đường liền Xanh/Đỏ (`Keylevel QT`), đường nét đứt Vàng (`KL Sóng Hồi`), dải mờ `Fibo 0.5–0.618`, và biểu tượng `💎` / `CHoCH↑` / `FB`.
2. Gọi `sumi_symbol_6step_diagnosis` kiểm tra `paMedio.trend`, `paMedio.impKeylevel`, `paMedio.diamondConfluence`, `paMedio.inNoMansLand`, `paMedio.lateTrendParadox`.
3. Khi `paMedio.trend == "uptrend"` và giá hồi về `Keylevel` / `💎` $\rightarrow$ Chuyển sang `pa-nukida-123bo-execution` để tìm điểm bóp cò `123BO` chính xác!

## 6. Bảng Đối Chiếu Nhanh 4 Trạng Thái Cấu Trúc Medio Trong Thực Chiến
| Trạng Thái `paMedio` | Vị Trí Giá So Với `impKeylevel` | Được Phép Long Cơ Sở? | Hành Động Chuẩn `S9 / S10 / S11` |
| :--- | :--- | :--- | :--- |
| **`Uptrend` + `💎 Diamond` / `CHoCH↑`** | Trên `impKeylevel`, chạm túi `Fibo 0.5–0.618` trùng đỉnh cũ | **CÓ (Ưu tiên cao nhất)** | Kích hoạt `S9 / S10`, chia 3 lô `1/3`, SL cấu trúc dưới `impKeylevel` (xác nhận 2 nến). |
| **`Uptrend` + `inNoMansLand == true`** | Lơ lửng giữa `38%..68%` sóng đẩy, cách xa `Keylevel` | **CHỜ (KHÔNG FOMO)** | Không mua lưng chừng; chờ hồi về `Fibo 0.5–0.618` hoặc tạo nén `123BO` chặt. |
| **`Uptrend` + `lateTrendParadox == true`** | Đã chạy `>= 3` nhịp đẩy (`legCount >= 3` — TH4) | **THẬN TRỌNG (Hạ cỡ lô)** | Không mở margin; chỉ chốt dần hoặc vào nhỏ khi có `123BO` đẹp + Vol khỏe. |
| **`Downtrend`** (`2 nến < impKeylevel`) | Dưới `impKeylevel` (VD: `SSI = 20.000 < KL = 21.600`) | **CẤM (`Hard Veto`)** | Cơ sở trả về **`STAND_ASIDE_OR_REDUCE`** (trừ `S2`); `T+0` chuyển canh **`SHORT S11`**! |

## 7. Chi Tiết 8 Bộ Lọc Nhiễu Sóng Của Medio (Giúp Đọc Biểu Đồ Sạch Không Bị Lừa)
1. **Lọc Phá Vỡ Giả 2 Nến (`2-Bar False Break`):** 1 nến đóng chớm thủng/vượt Keylevel rồi nến sau đóng ngược lại $\rightarrow$ gắn nhãn `FB`, giữ nguyên cấu trúc cũ.
2. **Lọc Lấp `GAP` Trong Phiên (`Filled GAP`):** Mở cửa nhảy `GAP > 0.35 * ATR` rồi đóng lấp về tham chiếu (`<= 0.05 * ATR`) $\rightarrow$ gắn nhãn `GAP`, không cho tạo đỉnh/đáy cấu trúc giả.
3. **Lọc Sóng Hồi Ngắn (`< 3` Phiên):** Sóng hồi chưa đủ `>= 3` phiên không được phép tạo `Keylevel Sóng Hồi` (`pbKeylevel`) để tránh `CHoCH` nhiễu 1–2 nến.
4. **Lọc Biên Độ Sóng Hồi Tối Thiểu (`0.5 * ATR`):** Phải có lực điều chỉnh thực sự `< activePeak - 0.5 * ATR` mới bắt đầu đếm sóng hồi.
5. **Lọc Đáy Trong Râu Hoảng Loạn:** Kết hợp gọt râu ATR để không đặt Keylevel ở râu quét thanh khoản bất thường.
6. **Lọc Vùng Lưng Chừng (`No-Man's Land`):** Loại bỏ mọi tín hiệu mua lửng lơ thiếu điểm tựa Keylevel & Fibo.
7. **Lọc Nghịch Lý `TH4` (`>= 3` Nhịp Đẩy):** Tự động hạ kỳ vọng khi xu hướng đã kéo quá dài.
8. **Lọc Đồng Thuận `SMA50` Cho `S9`:** Tại TTCK Việt Nam (`T+2`), ưu tiên `S9 Long` khi giá giữ vững `>= 0.985 * SMA50` để lọc sạch các cú hồi giả trong Bear Market.

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Cho Medio
- [ ] `impKeylevel` hiện tại là đáy dẫn tới **đỉnh cao mới thật** (`2 nến đóng xác nhận`), hay chỉ là một đỉnh/đáy phụ trong sóng hồi?
- [ ] Phiên phá vỡ vừa qua đã đóng cửa xác nhận đủ **2 nến** chưa hay đang là **bẫy `FB` (False Break)**?
- [ ] Điểm định mua có đang rơi vào **`No-Man's Land`** khiến `R:R <= 1.0` không?
- [ ] Xu hướng đã chạy mấy nhịp đẩy? Nếu `>= 3` nhịp (`TH4`), mình có đang FOMO đúng pha phân phối cuối không?
- [ ] Nếu `paMedio.trend == "downtrend"`, mình đã tuân thủ tuyệt đối **Cổng Chặn Cứng** không bắt dao rơi cơ sở chưa?

## 9. Chuẩn Đọc Nhanh Trường Dữ Liệu `paMedio` Từ `sumi-core` & Biểu Đồ
```text
paMedio.trend                : "uptrend" | "downtrend" | "undefined"
paMedio.impKeylevel          : Mức giá Keylevel Quan Trọng (chốt chặn bảo vệ xu hướng hiện hành)
paMedio.pullbackKeylevel     : Mức Keylevel Sóng Hồi (nét đứt vàng — vượt qua sẽ phát CHoCH!)
paMedio.pullbackEndedTrigger : true => Đã đóng nến CHoCH kết thúc sóng hồi
paMedio.diamondConfluence    : true => 💎 Đỉnh cũ đổi vai trùng túi Fibo 0.50–0.618
paMedio.falseBreakTrap       : true => FB — Phá vỡ giả 2 nến (giữ nguyên xu hướng cũ!)
paMedio.inNoMansLand         : true => ⚠ Vùng lưng chừng 38%..68% ngoài túi Fibo (cấm FOMO!)
paMedio.lateTrendParadox     : true => ⚠ TH4 — Đã chạy >= 3 nhịp đẩy liên tiếp
```

## 10. Nguyên Tắc Kết Hợp `Medio` Với `QMV` & `Nukida`
- `Medio` là **Bản Đồ Địa Hình**: không bao giờ tự ý mở lệnh khi `Medio` báo `Downtrend` (trên cổ phiếu cơ sở) hoặc báo `No-Man's Land`!
- Khi `Medio` báo `Uptrend` và giá vừa quay về sát `impKeylevel` hoặc `💎 Hợp lưu Kim cương`:
  1. Kiểm tra `QMV VPA SMA5` xem lực bán đã cạn (`TietCung2A2 / Spring / Ghost G2↑`) chưa.
  2. Chờ `CHoCH↑` của `Medio` (cho `S9`) hoặc cụm `123BO` của `Nukida` (cho `S10 / S11`) để bóp cò với `SL` chặt và `R:R >= 2.0`!
- Nhờ luật **Phá vỡ giả 2 nến**, khi đang gồng sóng `S9 / S10` trên khung ngày `1D`, tuyệt đối không bị hoảng loạn bán tháo chỉ vì 1 cây râu quét qua `impKeylevel` trong phiên!
