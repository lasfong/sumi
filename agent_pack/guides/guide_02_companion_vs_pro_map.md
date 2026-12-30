# Cẩm Nang 2: Bản Đồ 3 Không Gian Làm Việc & Khung Hội Thoại `Sumi AI` 3 Nấc (`Sumi v4.6`)

Toàn bộ **`Sumi v4.6`** được quy hoạch thành **3 Không Gian Độc Lập** trên thanh tiêu đề cùng **Trợ Lý `Sumi AI` Đa Phiên 3 Nấc** dùng chung xuyên suốt, tuân thủ nguyên tắc *1 hành động = 1 nút chuẩn duy nhất*, không có nút thừa gây rối mắt:

## 1. Không Gian 1: `🧭 Hôm Nay` (Mặc định — Bàn điều hành thực chiến 15 phút/ngày)
- **Cột Trái (`100%` chiều cao tác chiến):**
  - **`Market Pulse Strip` ghim trên đỉnh:** Chỉ số `VNINDEX ±điểm (±%) · RVol` và Hộp số đi vốn `0 / 2 / 4 / 6 Slot × 12.5% NAV`.
  - **3 Thẻ Tác Chiến Gọn Sạch:**
    1. **`📋 Kế Hoạch` (Mở mặc định):** Kịch bản Tuần `WeeklyScenarioPlanV1` niêm phong `SHA-256` (hoặc *Tờ Việc Cần Làm Hôm Nay*), ô viết **`📌 Ghi chú kế hoạch theo mã`** đồng bộ đa máy, nút **`🎯 Lập Kế Hoạch Lệnh & Kiểm Tra Gác Cổng`**, và hộp thu gọn *Checklist 3 bước + Phản tư 5s + Hẹn giờ*.
    2. **`💼 Danh Mục`:** Hiển thị `Δ Hôm nay` của toàn danh mục cùng 2 cột **`Trong phiên`** vs **`Tổng vị thế`**, nhãn nhắc lỗi cá nhân `[Khóa M03] / [Tránh M0x]` và nút **`🎯 Lập lệnh`** trên từng mã.
    3. **`🔭 Theo Dõi & Cơ Hội`:** Gồm 3 mục 1 chạm **`🔔 Cần Chú Ý`** (cảnh báo nổ + mã sát SL `< 2%` + mã kế hoạch trong `±1.5%` mốc kích hoạt) · **`⭐ Watchlist`** · **`🎯 Cơ Hội QMV` (`< 5ms`)**.
  - **Thanh Hỏi Nhanh `Sumi AI` (`40px`) dưới đáy cột trái:** Gõ câu hỏi `Enter` hoặc bấm mở khung chat ngay lập tức.
- **Cột Phải (Biểu đồ nến sạch chuẩn TradingView Desktop):** Thanh `ChartQuickStrip` trên đỉnh ghim gọn **`📌 Kế hoạch @MÃ`** (không bao giờ đè lên chú giải chỉ báo `<canvas>`), trên đồ thị hiển thị nhãn gọn **`GV` (Giá vốn), `SL`, `KH`, `TP`** tự tách làn không chồng lấp (`>= 20px`), cụm nút nhanh **`[Trần/Sàn] · [Vị thế/KH]`** ngay cạnh `[D/S/E] [ADJ]` (mặc định tắt đường Trần/Sàn trên `1D/1W/1M` cho thoáng nến), cùng bộ điều khiển khung chỉ báo phụ **`[⌄]` thu gọn `22px` · `[⤢]` phóng `100%` · `[↑/↓]` đổi thứ tự**. Bấm **`[⤢]` (`Alt+Z`)** trên thanh đầu để mở `Zen Chart` 100% biểu đồ.

## 2. Không Gian 2: `📈 Phân Tích & Lọc Mã` (Supercharts & Phân tích toàn khung)
- **Thanh trên cùng, Biểu đồ & Dải Icon Dọc Bên Phải (`42px`):** Đa biểu đồ (`1–4` ô), nút **`[Mẫu v4 ▾]`** chọn 1 chạm `05` mẫu chuẩn (`★ T0 · Chuẩn Sumi v4` .. `T4 · Intraday & Phái Sinh VN30F1!`), `41` chỉ báo, `43` công cụ vẽ, dải ngữ cảnh `Top-Down Yumeko (KT01)`, nút **`🎯 Lập Lệnh`**, hộp **`🗄️ Dữ Liệu & Sao Lưu`**, cùng **dải icon dọc bên phải `42px`** (`Theo dõi · Cảnh báo · Nét vẽ · Co-Pilot · Yumeko`) đóng/mở gọn gàng không lấn bề ngang đồ thị.
- **Khung Phân Tích Dưới Đáy (`BottomTradingDock` — 3 tab phân tích chính + 1 nút phóng to chuẩn `[⤢]`):**
  1. **`🛡️ Danh Mục & 141 Chiến Dịch`:** Bảng hiệu suất từng năm `2021..2026`, giải phẫu `M01..M10` và toàn bộ `141` chiến dịch lịch sử.
  2. **`🔍 Bộ Lọc QMV` (`< 100ms`):** Mặc định thông minh `★ Mặc định QMV` (`PIT DT1+DT2 · KL20 >= 50k · Ẩn Bo cung · Không được chết · Tầng 1 Native BB`), tự nhớ bộ lọc cuối và có nút 1 chạm `[🌐 Toàn sàn 1,500 mã]`.
  3. **`🧭 Bản Đồ Ngành RRG` (`< 50ms`):** **`Bản đồ 11 Ngành QMV` & `RRG 4 Góc Phần Tư`** (`Dẫn dắt · Suy yếu · Tụt hậu · Cải thiện`) có lọc theo ngành, mặc định trên rổ chất lượng `★ PIT DT1+DT2`.
  - **Mẹo phóng to `100%` chiều cao:** Bấm nút icon **`[⤢]`** góc phải thanh Dock để ẩn tạm đồ thị, dành trọn `100%` màn hình đọc bảng lọc hoặc bản đồ RRG; nhấp đúp dòng mã bất kỳ (hoặc bấm **`📍 Chart`** / **`[⤡]`**) để mở lại đồ thị ngay!

## 3. Không Gian 3: `🧪 Luyện Tập & Lab` (6 Công cụ rèn phản xạ & Kiểm định định lượng)
- **Nhóm A — Dojo & Tập Lệnh:** `🥋 Dojo & Giả Lập T+2` (`0%` lộ mã gốc/lịch sử chat chính, lật mở qua nút **`Lật Mở Đề`**) · `⚔️ So Găng Người vs Máy`.
- **Nhóm B — Quant & AI Lab:** `🔬 Kiểm Định WFO/MC` · `🏛️ Khảo Nghiệm 16 Năm` · `📜 Sổ Tiền Kiểm SHA-256` · `🧬 Phòng Lab AI`.

## 4. Không Gian Hội Thoại `Sumi AI` 3 Nấc & Đa Phiên (`Multi-Session`)
Chỉ có **1 nút `[🤖 Sumi AI]` duy nhất** ở góc phải thanh trên cùng, hỗ trợ 3 nấc mượt mà:
1. **Thanh hỏi nhanh `40px`** gắn xuyên suốt cả 3 không gian (`🧭 Hôm Nay`, `📈 Phân Tích & Lọc Mã`, `🧪 Luyện Tập & Lab`).
2. **Ngăn kéo cạnh (`⌘J` / `Ctrl+J`):** Rộng `300..760px`, tự co dãn bố cục song song với khung biểu đồ nên **không bao giờ che khuất trục giá Y bên phải**; trên thanh đầu có **`[🕘 Lịch sử ▾]`** chuyển nhanh phiên cũ, **`[+ Mới]`** tạo phiên sạch mà không mất phiên cũ, và **`[📖 Hướng dẫn]`** mở 4 thẻ hướng dẫn thực hành 1 chạm.
3. **Không gian Chat AI Toàn Màn Hình `100%` (`⌘⇧J` / `Alt+C` / nút `[⤢]`):** Che toàn bộ đồ thị phía sau, mở **Cột trái `248px`** quản lý **`[+ Cuộc trò chuyện mới]`**, tìm kiếm không dấu, đổi tên/xóa riêng từng **`🕘 Lịch sử Session`** và **`📖 Cẩm Nang Sumi`**, cùng **Cột đọc trung tâm `768px`** thoáng rộng.

## 5. Bảng Phím Tắt Tốc Độ Cao
- **`F1`**: Mở sách Cẩm nang 5 tập · **`⌘K`** (`Ctrl+K`): Bảng lệnh & tìm mã nhanh.
- **`⌘J`** (`Ctrl+J`): Mở/đóng ngăn `Sumi AI` · **`⌘⇧J`** / **`Alt+C`**: Bật/tắt **`Sumi AI` Toàn màn hình `100%`** · **`Alt+Z`**: Bật/tắt `Zen Chart`.
