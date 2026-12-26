# Cẩm Nang 4: Cách Đọc `💼 Danh Mục`, Bậc Khóa Lãi `+12% / +24%` & Giải Phẫu `141 Chiến Dịch` (`Sumi v4.5.1`)

Điểm mạnh cốt lõi của `Sumi v4.5.1` là **bạn không cần viết nhật ký thủ công**: hệ thống tự động đọc chỉ-đọc (`100% Read-Only`) lịch sử khớp lệnh thật từ `2021 → nay`, miễn trừ chấm lỗi điểm vào cho lô tồn đầu kỳ & quyền mua PHT, rồi đối chiếu nhân quả từng lệnh trên 2 mặt phẳng giá (`Raw VND` & `Splits`).

## 1. Xem Nhanh Hàng Ngày Tại `🧭 Hôm Nay → 💼 Danh Mục`
- **Biến động 2 chiều & Chuẩn 2 cấp `12.5% / 20.0% NAV`:** Mỗi mã đang cầm hiển thị song song **`Trong phiên`** (`Thị giá · ±% phiên · RVol`, an toàn trước ngày GDKHQ chia cổ tức/tách cổ phiếu) và **`Tổng vị thế`** (`±% vốn · ±triệu · Cách SL`), chấm trên `NAV` thực (`1 Full Slot = 12.5%`, trần cứng đơn lẻ `20.0%`).
- **Nhãn nhắc kỷ luật gắn trực tiếp trên dòng mã:** Nếu mã đang âm hoặc từng có tiền sử vi phạm trên chính cổ phiếu đó, Sumi gắn chip nhắc nhở gọn ngay cạnh mã (ví dụ `[Khóa M03 — Cấm bình quân giá xuống]`, `[Tránh M02]`) kèm nút **`🎯 Lập lệnh`** 1 chạm.
- **Chặn lỗ `-6.0%` / `Stop-Loss Keylevel` & Hai bậc khóa lãi chống "đi tàu lượn":**
  - Lùi tới `-6.0%` hoặc gãy `Keylevel Medio` trên phần hàng khả dụng (`sellableQty > 0`) -> báo đỏ `T1 · Gãy SL` (cắt cứu hộ tối thiểu `1/2`; phần hàng chờ `T+2.5` gợi ý phòng vệ `Short VN30F1M`).
  - Lãi đạt **`+12.0%`** -> dời điểm chặn lên Hòa vốn **`BE +0.6%`** (`avgCost * 1.006`, bù đủ phí + thuế).
  - Lãi đạt **`+24.0%`** -> chốt `50%` bỏ túi, giữ `50%` Core trượt theo `SMA50`.

## 2. Mở Bảng Giải Phẫu Đầy Đủ Tại `📈 Phân Tích & Lọc Mã → 🛡️ Danh Mục & 141 Chiến Dịch`
Khi muốn mổ xẻ sâu toàn bộ lịch sử `2021–2026`:
1. Chuyển sang không gian **`📈 Phân Tích & Lọc Mã`**, chọn tab đầu tiên **`🛡️ Danh Mục & 141 Chiến Dịch`** ở thanh Dock dưới đáy.
2. Bấm nút phóng to **`[⤢]`** ở góc phải thanh Dock để mở bảng full **`100%` chiều cao màn hình**, lọc theo từng năm (`2021..2026`) hoặc theo từng mã bệnh `M01..M10`.
3. **Nhấp đúp chuột vào bất kỳ dòng chiến dịch nào** (hoặc bấm nút **`📍 Chart`**) -> Sumi tự động khôi phục đồ thị và ghim chính xác mũi tên điểm Mua/Bán lịch sử của chiến dịch đó để bạn quan sát trực quan!

## 3. Ý Nghĩa 10 Nhãn Căn Bệnh Cảm Tính (`M01 → M10`)
Sumi đo **`True Causal Running-WAC MFE/MAE`** (đỉnh lãi nổi thực tế từng cầm trong tay) và tách **3 lớp PnL** (`Đã chốt · Đang cầm · Cổ tức`):
1. **`M01` — Mua Ngược Hộp Số Vĩ Mô:** Mở mua khi Hộp số vốn khóa `0/6 Slot` (`Pha 5`, `9 Bóng 0/3`, `Đổi gác`) hoặc vượt trần tổng Slot cho phép.
2. **`M02` — Đua Lệnh FOMO / Sát Tường Cung `VP60 HVN`:** Mua kéo rướn xa `SMA20`, `MPICP >= 82`, hoặc sát cản `HVN` khiến `Causal R:R < 1.2`.
3. **`M03` — Cưa Chân Bàn & *"Cắt Hoa Tưới Cỏ Dại"*:** Mua nhồi vào mã đang lỗ `<= -4%`, hoặc bán mã khỏe trên `SMA50` để đắp tiền vào mã yếu dưới `SMA50`.
4. **`M04` — Gồng Lỗ Quá `-6%`, `Time-Stop T+5` & *"Đi Tàu Lượn"*:** Gồng lỗ quá `-6%` khi hàng đã về, giữ mã ỳ quá `T+5`, hoặc để lãi nổi `>= +12%` quay đầu thành lỗ.
5. **`M05` — Chốt Non Cảm Tính:** Bán sạch ở `+2%..+7%` khi xu hướng tăng chưa gãy, bỏ lỡ sóng `>= +20%` sau đó.
6. **`M06` — Bắt Dao Rơi `Nút 6–7` / Dưới `VP60 VAL`:** Vào sớm dưới vùng đè giá (kể cả lệnh thắng may mắn sai luật cũng gắn cờ `🍀 Ăn may Node 6–7` cách ly).
7. **`M07` — Bẫy Nổ Xịt `T+2.5` (`Bull-trap`):** Đua cây nến nổ râu trên dài sát cản hoặc mua Breakout trái kịch bản Tuần.
8. **`M08` — Hàng `< 10k` / Bo Cung / Pháp Y BCTC `59` Cột:** Dính thao túng thanh khoản hoặc cờ đỏ `Beneish M / Dechow F / Altman Z''`.
9. **`M09` — Đi Vốn Quá Tay:** Vượt chuẩn `1 Slot (12.5%)` hoặc trần cứng `20.0% NAV` trên một mã.
10. **`M10` — Quay Vòng Quá Dày & Trả Thù `< 48h`:** Phát sinh từ lệnh thứ `11+/tháng` hoặc mua gỡ gạc trong `< 48h` ngay sau lệnh cắt lỗ.

## 4. Còi Gác Cổng `< 10ms` `Pre-Trade Deja-Vu Guard`
- Ngay trên biểu đồ (`🧭 Hôm Nay` & `Co-Pilot`) và trên đỉnh hộp **`🎯 Lập Lệnh`**, Sumi tự kiểm tra `< 10ms` trong RAM để bật dải cảnh báo tiền sử thua lỗ đích danh trên chính mã đang xem (`matchedSymbolPastLosses`) kèm nút **`🪞 Vết xe`** mở lại đúng cây nến lịch sử.
