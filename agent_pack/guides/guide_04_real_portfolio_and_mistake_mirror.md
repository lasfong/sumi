# Cẩm Nang 4: Cách Đọc Danh Mục Thật & Gương Sai Lầm `2021–2026` Để Sửa Tật Giao Dịch

Điểm mạnh đột phá của `Sumi v3.4.2` là **bạn không cần viết nhật ký thủ công**: hệ thống tự động đọc lịch sử khớp lệnh thật từ `2021 → nay` (chế độ chỉ đọc an toàn 100%) và đối chiếu từng lệnh với biểu đồ lịch sử đúng ngày hôm đó.

## 1. Cách Đọc Thẻ `💼 Danh Mục Thật` Hàng Ngày
- **Tổng tài sản `NAV`, Tiền mặt thật & Đệm an toàn:** Cho bạn biết ngay sức mua thực tế và liệu tỷ lệ tiền mặt có đang đảm bảo quy tắc phòng thủ hay không.
- **Tỷ trọng từng mã (`% NAV`):** Theo quy tắc chuẩn, mỗi mã cổ phiếu không nên vượt quá **`20% NAV`** (hoặc ngưỡng riêng trong hồ sơ Advisor của bạn). Nếu một mã phình quá lớn, Sumi sẽ tô màu nhắc nhở.
- **Đường `Giá vốn thật` & `Stop-Loss Keylevel` trên biểu đồ:** Khi bạn bấm vào bất kỳ cổ phiếu nào đang nắm giữ, biểu đồ bên phải tự vẽ vạch ngang giá vốn của bạn và mốc chặn lỗ cấu trúc gần nhất để bạn ra quyết định chỉ trong vài giây.

## 2. Ý Nghĩa 10 Nhãn Căn Bệnh Cảm Tính (`M01 → M10`) Trong `🪞 Gương Sai Lầm`
Sumi tự động gom các lệnh Mua/Bán cùng chu kỳ thành từng **Chiến dịch (`Campaign`)**, xử lý chính xác cả các đợt chia cổ tức tiền/cổ phiếu và tách riêng Chứng quyền (`CW`), sau đó gắn nhãn nếu phát hiện vi phạm:
1. **`M01` — Mua Ngược Bão Vĩ Mô:** Giải ngân mua mới khi `9 Quả Bóng` đang khóa `0/3` hoặc báo động Đỏ `"Đổi gác"`.
2. **`M02` — Đua Lệnh FOMO Giá Xanh/Trần:** Mua sát giá Trần `<= 1.5%` hoặc mua đuổi xa nền `SMA20 / Keylevel > +5.5%` ở vùng lưng chừng `R:R` thấp.
3. **`M03` — Cưa Chân Bàn:** Mua nhồi bình quân giá xuống khi vị thế đang lỗ `< -4%` và đã gãy nền hỗ trợ.
4. **`M04` — Gồng Lỗ Không Cắt (`Bag-holding`):** Để cổ phiếu thủng cả `Keylevel` lẫn `SMA50` mà không cắt khi hàng `T+2` đã về, làm khoản lỗ phình quá `-12%`.
5. **`M05` — Chốt Non Cảm Tính:** Vội bán hết cổ phiếu ăn non `+2%..+7%` khi xu hướng tăng chưa hề gãy, bỏ lỡ con sóng tăng `>= +20%` ngay sau đó.
6. **`M06` — Bắt Dao Rơi Sớm:** Mua khi cổ phiếu đang cắm đầu giảm dưới `SMA50` (`Hộp 6–7–8`) chưa có đáy xác nhận.
7. **`M07` — Dính Bẫy Nổ Xịt `T+2.5` (`Bull-trap`):** Đua cây nổ khối lượng râu trên dài ngay dưới cản mạnh, hàng về lỗ ngay.
8. **`M08` — Đánh Hàng Trà Đá `< 10k` / Bo Cung / Rủi Ro BCTC:** Đổ tiền vào mã thị giá nhỏ, làm giá thanh khoản hoặc sức khỏe tài chính yếu.
9. **`M09` — Đi Vốn Quá Tay (`All-in 1 Cục`):** Không chia 3 lô thăm dò hoặc dồn vượt trần `20% NAV` vào một mã ngay từ đầu.
10. **`M10` — Quay Vòng Quá Dày (`Overtrading`):** Mua bán liên miên `> 15` lệnh/tháng hoặc vào lệnh gỡ gạc ngay sau phiên vừa cắt lỗ lớn.

## 3. Con Số `"Học Phí Rò Rỉ Kỷ Luật"` & Còi Cảnh Báo `Pre-Trade Deja-Vu Guard`
- Sumi tách bạch rõ **Lãi/Lỗ của những lệnh bạn đánh đúng phương pháp** so với **Tổng số tiền lỗ từ các lệnh phạm quy (`Quarantine`)** theo từng năm `2021..2026`. Bạn sẽ thấy rõ chỉ cần cắt bỏ Top 2–3 tật xấu quen thuộc, hiệu suất tài khoản đã lột xác hoàn toàn!
- Trước mỗi lệnh định mua mới (trong khung chat `Sumi Agent` hoặc cửa sổ `Lập Kế Hoạch Lệnh`), còi **`Pre-Trade Deja-Vu Guard`** tự động so chiếu mã đó với lịch sử `2021–2026` của bạn trong `< 10ms` để nhắc đích danh số lần thua và số tiền học phí cũ trước khi bạn bấm nút.

> **Mới `v4.3.1`:** Trước khi mua, `59-col 8-Shard PIT BCTC Forensics` (Beneish M + Dechow F + Altman Z'' + ngân hàng `CASA/NPL/LLR/NIM`) cho điểm pháp y; mã đỏ thì chỉ quan sát.
