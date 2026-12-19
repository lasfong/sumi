---
name: qmv-topdown-9ball
description: Quy trình Top-Down QMV v3.2: Đọc BBS20/50/200, trần vốn 0/3→3/3, Ma trận 9 Quả Bóng (3 Nhóm Ngành × DT1/DT2/DT3) & Báo động Đỏ Đổi Gác.
triggers: ["top-down", "9 quả bóng", "9-ball", "BBS20", "BBS50", "BBS200", "độ rộng", "đổi gác", "penny", "DT1", "DT2", "DT3", "trần vốn"]
---

# Quy Trình Top-Down & Ma Trận 9 Quả Bóng (`qmv-topdown-9ball`)

## 1. Triết Lý "Thiên Thời Trước — Cổ Phiếu Sau"
- Tại TTCK VN (`T+2`, biên độ `±7%/±10%/±15%`),
  70% rủi ro đến từ mua ngược pha chung.
- Trước mọi lệnh mua cơ sở,
  đọc `BBS20/50/200` và `9 Quả Bóng` qua `sumi_market_topdown_radar`.

## 2. Thang Độ Rộng `BBS` & Trần Vốn (`Exposure Ceiling`)
- **`0/3` (Tiền mặt 100%):** `BBS200 < 25% & BBS50 < 25%` (hoặc Đổi Gác đỏ);
  cấm mua đuổi, chỉ quan sát đáy dài hạn `S2`.
- **`1/3` (Thăm dò chọn lọc):** `BBS20 < 20%` hoảng loạn ngắn hạn; chỉ mở
  1 lô `1/3` trên `DT1` có `Spring / Kill Nến Đỏ` tại hỗ trợ.
- **`2/3 -> 3/3` (Tấn công chuẩn):** `BBS20 ∈ [30%..65%] & BBS50 >= 45%`;
  ưu tiên nhóm `DT1` dẫn sóng (`S1 / S3 / S4 / S8 / S10`).
- **Hạ trần `2/3 -> 1/3` (Bão hòa):** `BBS20 >= 78% & BBS50 >= 70%`;
  cấm mua breakout muộn, siết chặn lãi `2/3` sóng.

## 3. Ma Trận `9 Quả Bóng` (`3 Nhóm Ngành × 3 Tầng Tiền`)
- **Nguồn chuẩn:** `qmv_universe` + `division_current` (`Yumeko SQLite`
  Read-Only, bao phủ đủ các dòng cơ sở `content_date IS NULL`).
- **3 Nhóm Ngành:**
  1. **`GROUP_1` (Tài chính & Tài sản):** Bank,
    Chứng, BĐS trụ, Thép (`VCB, SSI, HPG`).
  2. **`GROUP_2` (SXKD & Xuất khẩu):** Công nghệ,
    Bán lẻ, Hóa chất, Cảng (`FPT, MWG, DGC`).
  3. **`GROUP_3` (Phòng thủ & Tiện ích):** Điện,
    Nước, Khí, Bảo hiểm (`GAS, REE, BVH`).
- **3 Tầng Tiền + Trà Đá:**
  - **`DT1`:** Đầu tàu thể chế thanh khoản lớn (không chứa mã `< 10.000đ`).
  - **`DT2`:** Midcap tăng trưởng chạy pha lan tỏa.
  - **`DT3` & `PENNY_UNDER_10K`:** Đầu cơ cuối sóng,
    rủi ro `trắng bên mua`.

## 4. Vòng Xoay Dòng Tiền & Báo Động Đỏ Đổi Gác
1. **Khởi động lành mạnh:** Tiền hút vào `GROUP_1_DT1` & `GROUP_2_DT1` (`accel5dPct > 0`).
2. **Lan tỏa trung kỳ:** Xoay sang `DT2` khi `DT1` giữ vững nền `Hộp 2`.
3. **Báo Động Đỏ Đổi Gác (`guardChangeRedAlert == true`):**
   - `GROUP_1_DT1` & `GROUP_2_DT1` suy yếu (`accel5dPct < -15%`) TRONG KHI
     `PENNY_UNDER_10K` nóng (`>= 55%`) hoặc tiền trú ẩn sang `GROUP_3_DT1`.
   - **Lệnh cứng:** Hạ trần vốn về **`0/3..1/3`**,
    chuyển sang phòng thủ `S8`!
4. **Kỷ Luật Xoay Ngành Chồng Gối `"Dịch Ngồi 1/3"` (`HP5`):**
   - Khi `leadingBallId` chuyển sang ô ngành dẫn dắt mới: hạ **`1/3`** ở mã yếu nhất/chạm cản thuộc ngành cũ -> mở thăm dò **`1/3`** vào đúng đầu tàu **`DT1` hoặc `DT2` (`RS` cao nhất)** của ngành mới tại vùng nền/retest.
   - Chờ lô thăm dò về `T+2.5` giữ nền có lãi mới dịch chuyển phần vốn tiếp theo; **cấm tuyệt đối** bán trụ `DT1` ngành cũ để nhảy cóc sang cổ phiếu đầu cơ **`DT3 / PENNY_UNDER_10K`** của ngành mới.

## 5. Chuỗi Gọi MCP Chuẩn
1. `sumi_market_topdown_radar(timeframe="1D")`.
2. Quét mã dẫn đầu ô `leadingBallId` bằng `sumi_screener_scan` (`hide_bo_cung=true`).
3. Khám chi tiết từng ứng viên bằng `qmv-6step-diagnosis`.

## 6. Trường Dữ Liệu Chuẩn `sumi_market_topdown_radar`
```text
exposureCeiling: "3/3" | "2/3" | "1/3" | "0/3"
bbs20Pct / bbs50Pct: % cổ phiếu đóng trên MA20 / MA50
bbs200Pct: % cổ phiếu đóng trên EMA200
leadingBallId: Ô dẫn dắt mạnh nhất (VD: GROUP_1_DT1)
guardChangeRedAlert: true => Báo động đỏ Đổi Gác!
pennyCellInflowPct: % dòng tiền nhóm Trà đá (< 10.000đ)
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Có phân kỳ **"Xanh vỏ đỏ lòng"** (`VNINDEX` xanh nhưng `BBS20` giảm 3 phiên)?
- [ ] Nhịp bật của `DT3` có phải hồi giả `Hộp 7` khi `DT1` dưới `SMA50`?
- [ ] `pennyCellInflowPct` đã vượt ngưỡng nóng `55%` chưa?
- [ ] Đã lọc sạch cổ phiếu `Bo cung` trước khi chọn mã dẫn sóng?

## 8. Bảo Mật Kho Dữ Liệu & Chống Lộ Đề
- Kết nối `Yumeko SQLite` giữ tuyệt đối `SQLITE_OPEN_READ_ONLY` + `query_only = ON`.
- Khóa radar thị trường khi `SUMI_BLIND_LOCK=1` trong chế độ `Blind Drill`.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Bản đồ Chiến thuật 5 Pha: `0/2/4/6 Slot × 12.5% NAV`; Phase 4 (`U7`) khi `RS20 < 0%` -> khóa mua mới.
- `59-col 8-Shard PIT BCTC Forensics`: Beneish M + Dechow F + Altman Z'' + 27-Bank (CASA/NPL/LLR/NIM) + ICB L2–L4.
