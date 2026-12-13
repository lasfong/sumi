# HỒ SƠ ĐỊNH HƯỚNG THỰC NGHIỆM & QUẢN TRỊ DANH MỤC (`TRADER_PROFILE.md` — `Sumi v4.0`)

- **Định hướng cốt lõi (`Sumi v4.0`):** Tập trung **100% vào Thị trường Chứng khoán Việt Nam**, vận hành theo **Phễu Tối Giản 2 Bước QMV (`Tầng 1: Sumi Native BB v4.1 Tiền Vào × Tầng 2: Price Action Flip-Zone ≤ 2 chạm × Rolling VP60 × VPA`)** đã vượt trọn vẹn **`7/7` cổng kiểm định `2010 → 2026`** (kể cả tập niêm phong `Holdout 2025–2026`), triệt tiêu hoàn toàn giao dịch cảm tính.
- **Vũ trụ giao dịch chuẩn Việt Nam:**
  1. **Cổ phiếu cơ sở Việt Nam (`HOSE`, `HNX`, `UPCOM`):** Tái cơ cấu **Point-in-Time (`PIT`) đầu mỗi Quý** thành rổ dẫn dắt `DT1` (Top 30 thanh khoản tổ chức, thị giá thực `>= 10.000đ`) và `DT2` (Hạng `31..80` nhạy sóng), lọc cứng cổ phiếu `DT3 / Trà đá < 10.000đ / Bo cung quay tay` (`CausalStockDna`), ưu tiên mã có **`RS_20 / RS_60 > VNINDEX`** và **Điểm Ưu Tiên Vốn `Sumi Native BB v4.1` (`0..100`)** cao nhất.
  2. **Phái sinh Chỉ số Việt Nam `HNX:VN30F1!` (`VN30F1M`, `T+0`):** Đánh 2 chiều `Long & Short` theo cấu trúc đa khung `1H/15m -> 5m` (`Playbook S11`).
- **Đồng Hồ Hộp Số Vốn Thị Trường (`0 / 2 / 4 / 6 Slot × 12.5% NAV`, `0` Đòn bẩy):**
  - `0 Slot` (`VNINDEX < SMA50` hoặc Báo động Đỏ `Đổi gác`): **0 cổ phiếu mở mua mới** (`100%` khóa tay phòng thủ; tuyệt đối cấm bắt dao rơi hay trung bình giá xuống).
  - `2 Slot` (`25.0% NAV`): Pha thăm dò biến động cao (`RV20 > 16.5%` hoặc độ rộng mỏng) — tối đa **2 cổ phiếu** dẫn dắt `DT1`.
  - `4 Slot` (`50.0% NAV`): Thân sóng tiêu chuẩn — tối đa **4 cổ phiếu** (`DT1 + DT2` đạt Bước 1).
  - `6 Slot` (`75.0% NAV`): Đại sóng đồng thuận (`VNINDEX >= SMA20 >= SMA50`, `RV20 <= 12.5%`, độ rộng `>= 62%`) — tối đa **6 cổ phiếu** (`12.5% NAV/slot`, trần tuyệt đối không vượt quá `20% NAV mỗi mã`).
- **Chiến lược Chủ lực & Quy tắc Kỷ luật `Sumi v4.0`:**
  - **Cơ sở VN (`SUMI_V4` / `sumi_v4_pa_vp_vpa` & `S8` đã vá):** Lô chẵn `100 CP`; **Bước 1** bắt buộc `Giá >= SMA50`, `Node 0..3`, `Sumi Native BB v4.1` (`Tiền Khỏe / Tiền Duy Trì`, `EM03 >= -0.05`, không dính `FOMO Veto`); **Bước 2** vào tại *Chân A (Retest Flip-Zone / VP60 chạm lần 1–2 cạn cung `2A-2` đóng xanh)* hoặc *Chân B (Breakout `>= 2/3` thân vào `LVN`)* với `Causal R:R >= 1.2` trước cản `HVN`; cắt lỗ cứng **`-6%`** (dời hòa vốn `+0.6%` ở `+12%`), **`Time-Stop T+5`** nếu chưa đạt `+4%` quay đỏ, chốt **`50%` ở `+24%`**, nuôi **`50% Core` bám `SMA50`** (`S3 Ichimoku` chỉ dùng làm tham chiếu do trễ sóng đi ngang `2025–2026`).
  - **Phái sinh `VN30F1M` (`S11`):** Rủi ro `1.0% NAV / 1R`, tối đa `3` lệnh/ngày, cầu dao dừng giao dịch ở `-2.0R/ngày`.
- **Nguyên tắc trình bày:** Đi thẳng vào **2 Câu Hỏi QMV** (*Câu 1: Có Tiền Vào Không?* + *Câu 2: Bất Thường Giá & Khối Lượng Ở Đâu?*), hộp số `0/2/4/6 Slot`, `R:R` ròng sau phí thuế, luôn kết thúc bằng **Phản biện Cáo (`Fox Devil's Advocate`)**.
