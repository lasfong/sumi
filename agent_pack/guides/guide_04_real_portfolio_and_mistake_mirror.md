# Cẩm Nang 4: Cách Đọc Danh Mục Thật, Bậc Khóa Lãi `+12% / +24%` & Gương Sai Lầm `2021–2026` (`Sumi v4.3.1`)

Điểm mạnh đột phá của `Sumi v4.3.1` là **bạn không cần viết nhật ký thủ công**: hệ thống tự động đọc lịch sử khớp lệnh thật từ `2021 → nay` (`100%` chỉ đọc, miễn trừ chấm lỗi điểm vào cho lô tồn đầu kỳ và quyền mua PHT) rồi đối chiếu nhân quả từng lệnh trên 2 mặt phẳng giá (`Raw VND` & `Splits`).

## 1. Cách Đọc Thẻ `💼 Danh Mục Thật` & Khiên Bảo Vệ (`RealPortfolioShield`)
- **Tổng tài sản `NAV` thực tế, Tiền mặt & Chuẩn 2 cấp `12.5% / 20.0%`:** Sumi luôn chấm trên `NAV` thực hiện hành (`1 Full Slot = 12.5%`, trần cứng đơn lẻ `20.0%`), tự loại bỏ trần mặc định cũ `25%`.
- **Chặn lỗ cơ học `-6.0%` & `Stop-Loss Keylevel`:** Ngay khi phần hàng khả dụng (`sellableQty`) lùi tới `-6.0%` hoặc gãy `Keylevel Medio`, khiên báo `VI_PHAM_SL_CAT_1_2` (cắt cứu hộ tối thiểu `1/2`; phần kẹt `T+2.5` gợi ý rào chắn `Short VN30F1M`).
- **Hai bậc khóa lãi chống "đi tàu lượn":** Đạt **`+12.0%`** $\rightarrow$ dời chặn lỗ lên Hòa vốn **`BE +0.6%`** (`avgCost * 1.006`, đủ bù phí + thuế); đạt **`+24.0%`** $\rightarrow$ chốt `50%` thu tiền mặt bỏ túi, giữ `50%` Core trượt theo `SMA50` (hoặc định giá `DN01` với rổ `core_fundamental`).

## 2. Ý Nghĩa 10 Nhãn Căn Bệnh Cảm Tính (`M01 → M10`) Trong `🪞 Gương Sai Lầm`
Sumi tính **`True Causal Running-WAC MFE/MAE`** (đỉnh lãi nổi thực tế từng cầm trong tay, không dùng giá vốn tương lai chiếu ngược) và tách bạch **3 lớp PnL** (`Đã chốt` · `Đang cầm` · `Cổ tức`) cho các chiến dịch `open` có chốt lời từng phần:
1. **`M01` — Mua Ngược Hộp Số Vĩ Mô:** Mở vị thế khi `Đồng hồ Hộp số Vốn` khóa `0 Slot` (`Pha 5` / `VNINDEX < SMA50` / `9 Bóng 0/3` / `"Đổi gác"`) hoặc mở vượt tổng số Slot `0/2/4/6` cho phép.
2. **`M02` — Đua Lệnh FOMO / Tường Cung `VP60 HVN`:** Mua khi `MPICP >= 82` (`Retail FOMO Veto`), `Tiền Bão Hòa` kéo rướn xa `SMA20`, kéo nóng 3 phiên `>= 2*ATR14`, hoặc mua sát dưới cản `VP60 nextHVN` khiến `Causal R:R < 1.2`.
3. **`M03` — Cưa Chân Bàn & *"Cắt Hoa Tưới Cỏ Dại"*:** Bình quân giá xuống khi vị thế âm `<= -4%`, hoặc bán chốt mã khỏe đang lãi trên `SMA50` rồi trong `0..3` ngày lấy tiền mua nhồi mã yếu đang lỗ dưới `SMA50`.
4. **`M04` — Gồng Lỗ Quá `-6%`, `Time-Stop T+5` & *"Đi Tàu Lượn"*:** Gồng quá `-6%` sau khóa `T+2.5`, giữ hàng ỳ quá `T+5` phiên không chạy (`MFE < +4%`), hoặc từng đạt lãi nổi `>= +12%` nhưng không khóa `BE +0.6%` để đảo chiều thành lỗ.
5. **`M05` — Chốt Non Cảm Tính:** Bán sạch ăn non `+2%..+7%` khi cấu trúc tăng chưa gãy, bỏ lỡ sóng `>= +20%` sau đó.
6. **`M06` — Bắt Dao Rơi `Nút 6–7` / Dưới `VP60 VAL`:** Vào sớm trong pha tái phân phối sau gãy nền; kể cả lệnh thắng may mắn sai luật cũng bị gắn cờ **`🍀 Ăn may Node 6–7 (Quarantine)`** để cấm nhân bản.
7. **`M07` — Bẫy Nổ Xịt `T+2.5` (`Bull-trap`):** Đua cây nổ khối lượng râu trên dài sát cản hoặc mua Breakout trái kịch bản Kế hoạch Tuần.
8. **`M08` — Hàng `< 10k` / Bo Cung / Pháp Y BCTC `59` Cột:** Dính cờ thao túng thanh khoản hoặc cờ đỏ `Beneish M / Dechow F / Altman Z''` (tôn trọng miễn trừ `exempt_financial` cho Ngân hàng/CK/Bảo hiểm và `"insufficient_data"`).
9. **`M09` — Đi Vốn Quá Tay:** Vượt chuẩn `1 Slot (12.5%)` hoặc trần cứng `20.0%` tài sản ròng trên một mã.
10. **`M10` — Quay Vòng Quá Dày & Trả Thù `< 48h`:** Chỉ gắn nhân quả từ lần khớp thứ `11+` trở đi trong tháng (bảo vệ `10` lệnh chất lượng đầu tháng) hoặc giao dịch gỡ gạc `< 48h` sau lệnh đóng lỗ (kể cả mua mở lại chính mã vừa bán).

## 3. Banner `< 10ms` `Pre-Trade Deja-Vu Guard` & Chưng Cất Bài Học Tự Động
- Ngay khi mở biểu đồ ở cả chế độ **Pro (`Co-Pilot`)** lẫn **Companion**, Sumi tự kiểm tra `< 3ms` trong RAM để bật Banner cảnh báo tiền sử thua lỗ đích danh trên chính mã đó (`matchedSymbolPastLosses`) kèm nút **`🪞 Xem vết xe đổ trên Chart`** (ẩn `100%` khi thi mù Blind Dojo và tự kẹp theo ngày con trỏ Replay mà không ghi đè dữ liệu sống).
