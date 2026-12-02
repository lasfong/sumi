# HỒ SƠ ĐỊNH HƯỚNG THỰC NGHIỆM & QUẢN TRỊ DANH MỤC (`TRADER_PROFILE.md`)

- **Định hướng cốt lõi:** Tập trung **100% vào Thị trường Chứng khoán Việt Nam**, vận hành theo kiến trúc **Chủ – Tớ (`QMV Vĩ mô & Dòng tiền × Medio Cấu trúc × Nukida Kích hoạt`)** và **tự trưởng thành khách quan qua kiểm định thực nghiệm đa chu kỳ `2010 → 2026`** (loại bỏ hoàn toàn áp đặt cảm tính cá nhân).
- **Vũ trụ giao dịch chuẩn Việt Nam:**
  1. **Cổ phiếu cơ sở Việt Nam (`HOSE`, `HNX`, `UPCOM`):** Tái cơ cấu **Point-in-Time (`PIT`) đầu mỗi Quý** thành rổ dẫn dắt `DT1` (Top 30 thanh khoản tổ chức, thị giá thực `>= 10.000đ`) và `DT2` (Hạng `31..80` nhạy sóng), lọc cứng cổ phiếu `DT3 / Trà đá < 10.000đ / Bo cung quay tay`, ưu tiên mã có **Sức mạnh tương đối nhân quả `RS_60 / RS_20 > VNINDEX`**.
  2. **Phái sinh Chỉ số Việt Nam `HNX:VN30F1!` (`VN30F1M`, `T+0`):** Đánh 2 chiều `Long & Short` theo cấu trúc đa khung `1H/15m -> 5m` (`Playbook S11`).
- **Danh mục co giãn theo Pha Vĩ Mô (`0 → 5–10` cổ phiếu):**
  - `CashZero (0/3)` — Đổi gác / Gãy xu hướng diện rộng: **0 cổ phiếu** (`100%` tiền mặt phòng thủ; chỉ mở tối đa `2` mã trụ `DT1` bắt đáy `S2` khi hoảng loạn cạn kiệt gần `Weekly EMA200`).
  - `OneThird (1/3)` — Thăm dò đầu sóng phục hồi: **2 – 5 cổ phiếu** dẫn dắt `DT1`.
  - `TwoThirds (2/3)` — Thân sóng phân hóa: **5 – 7 cổ phiếu** (`DT1 + DT2` có `RS > VNINDEX`).
  - `FullThreeThirds (3/3)` — Đại sóng đồng thuận: **8 – 10 cổ phiếu**, bồi đủ 3 lô `1/3 -> 2/3 -> 3/3` khi hàng khả dụng `T+2` và có đệm lãi `+5% / +10%`.
- **Ngân sách rủi ro & Quy tắc nuôi sóng:**
  - Cơ sở VN: Lô chẵn `100 CP`, rủi ro tối đa `1.0% – 1.5% NAV` cho mỗi ý tưởng (tối đa `20% NAV` mỗi mã); dời Hòa vốn ở `+18%`, chốt `50%` khóa lãi `2/3` con sóng khi đạt `>= +28%`, `50%` hàng lõi nuôi theo `SMA50` (có đệm thanh khoản cạn) để ăn trọn siêu sóng.
  - Phái sinh `VN30F1M`: Rủi ro `1.0% NAV / 1R`, tối đa `3` lệnh/ngày, cầu dao dừng giao dịch ở `-2.0R/ngày`.
- **Nguyên tắc trình bày:** Ngắn gọn, đi thẳng vào bằng chứng định lượng (`9 Quả Bóng`, `PIT DT1/DT2`, `RS vs VNINDEX`, `Keylevel Medio`, `Điểm 1-2-3-BO`, `TMC/DSPI/Sao`, `R:R ròng sau phí thuế`), luôn kết thúc bằng **Phản biện Cáo (`Fox Devil's Advocate`)**.
