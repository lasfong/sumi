# Cẩm Nang 1: Quy Trình 15 Phút Mỗi Ngày Cùng Sumi v4.3.1 (`Sáng – Trong Phiên – Chiều – Cuối Tuần`)

Bạn không cần ngồi dán mắt vào bảng điện suốt 5 tiếng mỗi ngày hay tự chỉnh thông số hàng chục chỉ báo phức tạp. Trong hệ sinh thái đôi của bạn, **`Yumeko`** lo việc chọn doanh nghiệp & quản trị gia sản theo Tuần/Tháng, còn **`Sumi v4.3.1`** là **Huấn Luyện Viên Thực Chiến & Người Gác Cổng Kỷ Luật** vận hành theo **Phễu 2 Bước QMV** mỗi ngày chỉ tốn **10 – 15 phút**.

## 1. Buổi Sáng `08:40` (Trước Phiên ATO — `3 phút`)
Mở `Sumi.app` ở chế độ **`🧭 Đồng Hành Hàng Ngày`** (hoặc tab `Screener` / `Danh Mục Thật`), kiểm tra nhanh 3 bước:
1. **Xem Đồng Hồ Hộp Số Vốn Thị Trường (`0 / 2 / 4 / 6 Slot × 12.5% NAV`) & `9 Quả Bóng` (`30 giây`):**
   - Nếu `VNINDEX < SMA50` (**`0 Slot`**) hoặc Báo động Đỏ **`"Đổi gác"`**: Khóa tay tuyệt đối không mở mua mới, không bắt dao rơi, không bình quân giá xuống.
   - Nếu Hộp số mở **`2`, `4`, hoặc `6 Slot`**: Bạn chỉ được nắm giữ tối đa đúng bấy nhiêu mã dẫn dắt `DT1/DT2` (`12.5% NAV/slot`, không đòn bẩy).
2. **Soi Khiên Bảo Vệ Danh Mục Thật (`2 phút`):**
   - Mở **`💼 Danh Mục Thật`** xem có mã nào thủng mốc **Cắt lỗ cứng `-6%`**, quá hạn **`Time-Stop T+5`**, gãy **`SMA50`** (với `50%` hàng lõi đang nuôi sóng), hay chạm mốc chốt lời một nửa (**`>= +24%`**) không.
3. **Cam Kết Tránh Tật Xấu Số 1 (`30 giây`):**
   - Đọc dòng nhắc *Top 1 căn bệnh lịch sử* của riêng bạn (ví dụ: không mua khi Hộp số `0 Slot`, không cưa chân bàn dưới `SMA50`) và bấm tích **`✓ Cam kết kỷ luật hôm nay`**.

## 2. Trong Giờ Giao Dịch `09:00 – 14:45` (`Chế Độ Tĩnh Tâm — 0 phút`)
- Sumi giữ **Chế Độ Tĩnh Tâm Chống Nhiễu Bảng Điện** để bạn tập trung làm công việc chính.
- Bạn **chỉ mở Sumi trong phiên** khi:
  1. Mã đang cầm chạm mốc bảo vệ vốn (`SL -6% / SMA50`) hoặc thị trường gãy sang `0 Slot / Đổi gác`.
  2. Bạn định đặt lệnh mua mã mới -> Bấm vào mã xem **`Co-Pilot 2 Câu Hỏi` (`3 giây`)** + bật **`Lớp Phủ Sumi v4`** (hoặc hỏi `Sumi Agent` để **`Pre-Trade Deja-Vu Guard`** gác cổng chống mua sai quy tắc).

## 3. Sau Giờ Đóng Cửa `15:10` (Sau Phiên ATC — `5 đến 7 phút`)
1. **Lọc Phễu 2 Bước `Sumi v4` cho ngày mai (`2 phút`):**
   - Vào **`Screener`** bấm preset **`Phễu 2 Bước Sumi v4`**, sắp xếp theo **`Điểm Ưu Tiên Vốn (BB v4.1 0–100)`** để chọn ứng viên đạt *Bước 1 (Tiền Khỏe/Duy Trì, trên `SMA50`, không `FOMO Veto`)* và *Bước 2 (Retest `Flip-Zone / Rolling VP60` chạm `<= 2` cạn cung `2A-2` hoặc Breakout `LVN`, `R:R >= 1.2`)*.
2. **Phản tư 1 Chạm (`5 giây`) & Luyện 1 Ván `Dojo Replay` (`5 phút`):**
   - Tích phản tư 1 chạm nếu hôm nay có khớp lệnh, rồi bấm **`🥋 Đánh Lại Lệnh Cũ Trong Dojo`** (che tên mã) để nối dài **`Chuỗi Ngày Kỷ Luật 🔥` (`Discipline Streak`)**.

## 4. Tối Chủ Nhật `20:00` (Tổng Kết Tuần — `10 phút`)
- Xem lại các lệnh trong tuần trên `Danh Mục Thật & Gương Sai Lầm`, chạy `Strategy Tester` (`sumi_v4_pa_vp_vpa`) trên `3 – 5` mã đầu bảng `BB v4.1` để chuẩn bị kịch bản cho tuần mới.

> **Mới `v4.3.1`:** Bật mẫu `T0 · Chuẩn Sumi v4` (`SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE`) 1 chạm; `Action Ruler` hiện thước `R:R >= 1.2` khi có điểm mua `M2/M3`.
