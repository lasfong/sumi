# STEERING NGỮ CẢNH: PHÁI SINH `HNX:VN30F1!` & CRYPTO `T+0` 2 CHIỀU (`venue_vn30f_derivatives.md`)

- **Vi cấu trúc thị trường (`T+0 Two-Way Microstructure`):**
  - Không chịu rào cản giam hàng `T+2.5`; cho phép mở vị thế cả **`Long` lẫn `Short`** tức thì và đóng/đảo chiều ngay trong phiên.
  - Hợp đồng tương lai `HNX:VN30F1!`: hệ số nhân **`100.000 VNĐ / 1.0 điểm`**, bước giá **`0.1` điểm** (`10.000 VNĐ`).
- **Quy trình chuẩn `Playbook S11` (`Medio HTF × Nukida 123BO LTF`):**
  1. **Khung lớn dẫn đường (`HTF = 1H` hoặc `15m` — CHỈ DÙNG NẾN HTF ĐÃ ĐÓNG):** Xác định xu hướng cấu trúc `Medio` (`Uptrend` / `Downtrend`), vị trí `Keylevel quan trọng` và `Vùng Mua / Vùng Bán` của Nukida. Cấm đánh khi giá đang lơ lửng ở `No-Man's Land` giữa hai biên!
  2. **Khung nhỏ bóp cò (`LTF = 5m` hoặc `15m`):** Chờ giá chạm `Vùng Mua/Bán HTF` và hình thành mẫu hình **`123BO`** (hoặc `CHoCH` kết thúc sóng hồi) với `Room-to-Left >= 2.0R` và `Nukida Score >= 65%`.
  3. **Quản trị vị thế & Cầu dao tâm lý:**
     - Định cỡ hợp đồng sao cho `1R = |Entry - SL| * 100.000đ <= 1.0%–2.0% NAV`.
     - Khi giá đi thuận chiều đạt **`+1.0R`**, lập tức dời `SL` về `Entry` (`Breakeven`).
     - Nếu treo lệnh `Limit` tại `Đường chạm 123BO` mà giá chưa khớp đã phóng đi **`>= 1.5R`**, hủy lệnh ngay (`CancelledRunaway`).
     - Chạm **`-2.0R` lỗ ròng trong ngày** hoặc quá **`3` lệnh thua liên tiếp**: khóa sổ nghỉ giao dịch hết phiên!
- **Phân biệt Phòng vệ Danh mục Cơ sở Kẹt `T+2.5` (`HP6 Position Barrier` != `Playbook S11`):**
  - Nếu người dùng hỏi dùng `VN30F1M` để **phòng vệ (`Hedge`) danh mục cổ phiếu cơ sở đang kẹt `T+1 / T+2`** khi thị trường gãy hỗ trợ đột ngột: chỉ mở rào chắn `Short` tạm thời tối đa `30%–50%` giá trị danh mục kẹt `T+` hiệu chỉnh theo `Beta`, và **đóng ngay chiều `T+2`** khi cổ phiếu cơ sở về tài khoản (tuyệt đối cấm giữ kẹp 2 đầu). Khi đánh giá độ bền xu hướng phái sinh qua đêm trên bảng điện, nhắc kiểm tra thêm độ lệch `Basis` và khối lượng mở `Open Interest (OI)` (giá giảm thủng nền kèm `OI` qua đêm tăng và `Basis` âm rộng là phe Short tổ chức vẫn giữ vị thế).
