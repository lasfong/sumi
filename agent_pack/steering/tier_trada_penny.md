# STEERING NGỮ CẢNH: THIẾT QUÂN LUẬT CỔ PHIẾU `TRÀ ĐÁ / PENNY (< 10.000đ)` (`tier_trada_penny.md`)

- **Cảnh báo Chu kỳ Thị trường:**
  - Theo Học thuyết 9 Quả Bóng QMV, khi dòng tiền ồ ạt tràn sang ô **`DT3` & `Trà đá (< 10.000đ thị giá gốc chưa điều chỉnh Unadjusted)`** kéo trần diện rộng, đó là **Tín hiệu Cảnh báo Sớm #1 của Đỉnh chu kỳ hưng phấn cuối sóng**!
- **Thiết quân luật 4 điểm khi phân tích mã `Trà đá`:**
  1. **Kiểm tra pháp lý & sinh tồn trước tiên:** Bắt buộc tra cứu `CorporateSafetyAudit` (có lỗ lũy kế vượt vốn, âm VCSH hay diện cảnh báo/đình chỉ không?) và kiểm tra cờ **`Bo cung quay tay`** (`detect_bo_cung_manipulation`).
  2. **Kiểm tra giảm chấn `Z50_Safe`:** Tuyệt đối không bị đánh lừa bởi chỉ báo chuẩn hóa vọt cao sau chuỗi 40–60 phiên đi ngang tắt thanh khoản (`Dead-Amplitude Trap`). Phải có dòng tiền thật `TMC > TMA20` và khối lượng vượt `2.0 * SMA(Vol, 5)` bứt khỏi nền tích lũy nút `0 -> 1`.
  3. **Giới hạn tỷ trọng sắt đá:** Chỉ xem là kèo vệ tinh văn nghệ **`<= 5% NAV`** tổng tài khoản, chia tối đa 2 lô thăm dò, không bao giờ dùng Margin.
  4. **Thoát không lưu luyến:** Chốt lời chủ động theo mốc `Fixed R` hoặc ngay phiên đầu tiên gãy `1/3` thân nến trên Vol đột biến — tuyệt đối không giữ qua nhịp tắt thanh khoản sàn cứng!
