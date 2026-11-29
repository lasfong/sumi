---
name: qmv-topdown-9ball
description: Quy trình Top-Down QMV v3.2: Đọc độ rộng BBS20/50/200, định mức trần vốn 0/3→3/3, Ma trận 9 Quả Bóng (3 Nhóm Ngành × DT1/DT2/DT3) & Báo động Đỏ Đổi Gác.
triggers: ["top-down", "9 quả bóng", "9-ball", "BBS20", "BBS50", "BBS200", "độ rộng", "đổi gác", "penny", "DT1", "DT2", "DT3", "trần vốn"]
---

# Quy Trình Top-Down & Ma Trận 9 Quả Bóng QMV (`qmv-topdown-9ball`)

## 1. Triết Lý Bất Biến: "Thiên Thời Trước — Cổ Phiếu Sau"
- Tại thị trường chứng khoán Việt Nam (độ tương quan hệ thống cao, thanh toán `T+2`, biên độ trần/sàn `HOSE ±7%`), **70% rủi ro thua lỗ đến từ việc mua đúng mẫu hình nhưng sai pha thị trường chung**.
- Trước mọi quyết định giải ngân cổ phiếu cơ sở, **BẮT BUỘC** đọc độ rộng toàn thị trường (`BBS20 / BBS50 / BBS200`) và vòng xoay dòng tiền `9 Quả Bóng` qua MCP `sumi_market_topdown_radar`.

## 2. Thang Đo Độ Rộng `BBS20 / BBS50 / BBS200` & Trần Giải Ngân (`Exposure Ceiling`)
| Mức độ rộng `BBS` | Trạng thái Tâm lý | Trần vốn tối đa (`Exposure Ceiling`) | Hành động kỷ luật bắt buộc |
| :--- | :--- | :--- | :--- |
| **`BBS200 < 25%` & `BBS50 < 25%`** | Đóng băng / Gấu sâu | **`0/3` (Tiền mặt 100%)** | Cấm tuyệt đối mua đuổi; chỉ quan sát đáy dài hạn `S2` (`Weekly EMA200 + 3 đáy MACD`). |
| **`BBS20 < 20%` (hoặc `<= 15%`)** | Hoảng loạn ngắn hạn | **`1/3` thăm dò có điều kiện** | Chỉ giải ngân lô `1/3` trên `DT1` có tín hiệu `Spring` / `Kill Nến Đỏ` tại hỗ trợ cứng. |
| **`BBS20 ∈ [30%..65%]`, `BBS50 >= 45%`** | Đồng thuận lành mạnh | **`2/3` đến `3/3` Vốn thịt** | Vùng vàng đánh mạnh `S1 / S3 / S4 / S8 / S10` tập trung nhóm `DT1` dẫn sóng. |
| **`BBS20 >= 78%` & `BBS50 >= 70%`** | Hưng phấn bão hòa | **Hạ trần về `2/3` → `1/3`** | Cấm mở mới breakout muộn; siết `Trailing Stop` `2/3` sóng và chủ động chốt dần ở đỉnh hưng phấn. |

## 3. Phân Tầng Chuẩn `DT1 / DT2 / DT3` & `3 Nhóm Ngành` (9 Quả Bóng)
- **Nguồn phân loại chuẩn (Ưu tiên tuyệt đối):** Tra cứu danh mục chuẩn `qmv_universe` kết hợp dữ liệu `division_current` (`Yumeko Bridge`, Read-Only) trước mọi heuristic thanh khoản.
- **3 Nhóm Ngành Chu Kỳ:**
  1. **Nhóm 1 — Tài chính & Chu kỳ Tài sản (`GROUP_1`):** Ngân hàng (`VCB, BID, CTG, TCB, MBB, ACB, STB, HDB, SHB, VIB, LPB...`), Chứng khoán (`SSI, VCI, HCM, VND, VIX`), Bất động sản trụ (`VIC, VHM, KBC, NLG, KDH`), Thép (`HPG, HSG, NKG`).
  2. **Nhóm 2 — Chu kỳ Kinh doanh & Xuất khẩu (`GROUP_2`):** Công nghệ (`FPT`), Bán lẻ (`MWG, FRT, PNJ, DGW`), Hóa chất/Phân bón (`DGC, DCM, DPM`), KCN (`IDC, KBC, GVR, SZC`), Cảng/Vận tải (`GMD, HAH, VJC`), Thủy sản/Dệt may.
  3. **Nhóm 3 — Phòng thủ & Tiện ích (`GROUP_3`):** Điện/Nước/Khí (`GAS, REE, NT2, POW, BWE, TDM`), Bảo hiểm (`BVH`), Dược (`DHG`), Thực phẩm thiết yếu (`VNM, SAB`).
- **3 Tầng Dòng Tiền (`Money Tier`):**
  - **`DT1` (Đầu tàu Thể chế):** Cổ phiếu vốn hóa lớn, thanh khoản sâu, tạo lập/tổ chức kiểm soát; không bao giờ chứa cổ phiếu thị giá `< 10.000đ` (Trà đá) hay midcap đầu cơ (`TCH`, `HHV` thuộc `DT2`, tuyệt đối không lẫn vào `GROUP_1_DT1`).
  - **`DT2` (Tầm trung Lan tỏa):** Cổ phiếu tăng trưởng vừa, chạy pha 2 sau khi `DT1` đã tạo nền vững.
  - **`DT3` & Ô `PENNY_UNDER_10K` (Đầu cơ / Trà đá `< 10k`):** Tầng chạy cuối chu kỳ; rủi ro mất thanh khoản `trắng bên mua` cao.

## 4. Quy Luật Xoay Vòng "Quả Bóng" & Báo Động Đỏ Đổi Gác (`Guard Change Red Alert`)
1. **Pha Khởi Động Lành Mạnh:** Dòng tiền hút vào **`GROUP_1_DT1`** (Ngân hàng/Chứng khoán/Trụ) và **`GROUP_2_DT1`** với gia tốc `accel5dPct > 0`. Đây là tín hiệu sóng thật, ưu tiên giải ngân `DT1`.
2. **Pha Lan Tỏa Trung Kỳ:** Tiền xoay từ `DT1` sang `DT2` trong khi `DT1` giữ nền `Hộp 2` không gãy.
3. **Báo Động Đỏ Đổi Gác (`guardChangeRedAlert == true`):**
   - Xảy ra khi **`GROUP_1_DT1` & `GROUP_2_DT1` suy yếu (`inflowPct` tụt nhanh, `accel5dPct < -15%`)** TRONG KHI **`DT3` / `PENNY_UNDER_10K` tăng nóng (`pennyCellInflowPct >= 55%` hoặc `dt3OverheatWarning == true`)** hoặc tiền tháo chạy sang **`GROUP_3_DT1` (Phòng thủ Điện/Nước/Bảo hiểm)**.
   - **Lệnh Cứng:** Ngay khi `guardChangeRedAlert == true`, hạ trần giải ngân về **`0/3` hoặc tối đa `1/3`**, cấm mua đuổi nhóm Penny chạy nước rút, chuyển sang chế độ phòng thủ `qmv-active-exit-rebalance-s8`.

## 5. Bẫy Thường Gặp & Ngoại Lệ Thị Trường Việt Nam
- **Bẫy "Xanh Vỏ Đỏ Lòng":** `VNINDEX` tăng điểm nhờ `1–2` trụ kéo nhưng `BBS20 < 40%` và giảm dần 3 phiên liên tiếp $\rightarrow$ KHÔNG tăng tỷ trọng, ưu tiên bảo vệ lãi.
- **Bẫy "Lạc Hộp 7":** Khi thị trường hồi kỹ thuật sau nhịp sập (`Node 6`), dòng tiền `DT3` bật trần 1–2 phiên tạo cảm giác FOMO; nếu `GROUP_1_DT1` chưa lấy lại `SMA50` thì đó chỉ là hồi `Hộp 7` để phân phối tiếp.
- **Khóa Chống "Bo Cung" (`hide_bo_cung = true`):** Luôn loại bỏ các mã khối lượng đều tăm tắp, râu nến dị biệt bị kiểm soát thanh khoản nhân tạo trước khi chấm leader từng quả bóng.

## 6. Chuỗi Gọi Công Cụ MCP Khuyến Nghị
1. Gọi `sumi_market_topdown_radar(timeframe="1D")` $\rightarrow$ Đọc `exposureCeiling`, `bbs20Pct`, `bbs50Pct`, `bbs200Pct`, `guardChangeRedAlert`, `leadingBallId`, và bảng `cells`.
2. Nếu `guardChangeRedAlert == true` $\rightarrow$ Dừng mở mới, chuyển sang rà soát danh mục hiện có bằng `qmv-active-exit-rebalance-s8`.
3. Nếu trần vốn `>= 2/3` $\rightarrow$ Lọc ứng viên từ ô `leadingBallId` bằng `sumi_screener_scan(ball_filter="DT1", limit=10)`.
4. Với từng ứng viên vượt vòng quét $\rightarrow$ Chuyển sang quy trình khám bệnh 6 bước trong `qmv-6step-diagnosis`.

## 7. Case Study Thực Nghiệm Trên Dữ Liệu Sàn HOSE (`sumi_market.db`)
- **Trường hợp 1 — `GROUP_1_DT1` Dẫn Sóng Sạch vs. Nhiễu Midcap:**
  - Trong bản kiểm toán chuẩn, ô `GROUP_1_DT1` chỉ chứa các đầu tàu thể chế thực sự như `VCB, BID, CTG, TCB, MBB, ACB, HDB, SHB, VIC, HPG, SSI, VCI`.
  - Các mã tầm trung hoặc thị giá `< 10.000đ` (`TCH, HHV`) thuộc `GROUP_1_DT2 / DT3`, không bao giờ được đếm làm đại diện dẫn sóng tổ chức cho `GROUP_1_DT1`.
- **Trường hợp 2 — Cảnh Báo Đổi Gác Sớm Trước Nhịp Chỉnh Lớn:**
  - Khi `GROUP_1_DT1` có `accel5dPct <= -15%` liên tiếp trong khi `GROUP_3_DT1` (Điện/Nước/Bảo hiểm như `REE, NT2, BWE, BVH`) bật lên dẫn đầu `inflowPct > 60%` và `PENNY_UNDER_10K` tăng nóng:
  - Dòng tiền thông minh đang rút khỏi nhóm tấn công để trú ẩn $\rightarrow$ kích hoạt giảm tỷ trọng ngay trước khi chỉ số gãy `SMA50`!

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Trước Khi Phê Duyệt Trần Vốn
- [ ] **Kiểm tra phân kỳ độ rộng:** `VNINDEX` có đang tăng điểm nhờ 1–2 trụ đơn lẻ (`VIC/VCB`) trong khi `BBS20` đi xuống 3 phiên liên tiếp không?
- [ ] **Kiểm tra độ sâu thanh khoản `DT1`:** Giá trị giao dịch nhóm `GROUP_1_DT1` có giữ trên trung bình 20 phiên hay đang cạn kiệt trên vùng cao?
- [ ] **Kiểm tra tỷ trọng `Trà đá < 10k`:** Tỷ lệ mã `< 10.000đ` có dòng tiền dương (`pennyCellInflowPct`) đã vượt ngưỡng cảnh báo `55%` chưa?
- [ ] **Kiểm tra khóa trần/sàn diện rộng:** Số lượng mã bị khóa sàn `trắng bên mua` có đột biến ở phiên trước không? Nếu có $\rightarrow$ khóa `0/3` chờ cân bằng cung.
- [ ] **Kiểm tra đồng bộ đa khung `1W` & `1D`:** Xu hướng tuần của `VNINDEX` còn giữ trên `Weekly SMA20 / SMA50` hay đã xác nhận phá vỡ cấu trúc?

## 9. Quy Tắc Ứng Xử Cho Từng Mức Trần Vốn (`0/3 -> 3/3`)
- **`0/3` (Phòng Thủ Tuyệt Đối):**
  - Không mở vị thế mua mới trên cơ sở (`T+2`).
  - Duy trì `100%` tiền mặt hoặc phòng hộ bằng vị thế `Short S11` trên `VN30F1M` khi có tín hiệu `Medio Downtrend + Nukida 123BO Short`.
- **`1/3` (Thăm Dò Có Chọn Lọc):**
  - Chỉ giải ngân tối đa `1` lô `1/3` cho tối đa `2` mã dẫn đầu `DT1`.
  - Bắt buộc đặt `SL` cứng ngay dưới đáy hỗ trợ và sẵn sàng kích hoạt `Time-Stop T+4` nếu giá không chạy.
- **`2/3` (Tấn Công Tiêu Chuẩn):**
  - Mở rộng sang `3–4` mã mạnh nhất thuộc `2` quả bóng có `accel5dPct` dẫn đầu (`GROUP_1_DT1`, `GROUP_2_DT1`).
  - Cho phép gia tăng lên Lô 2 khi Lô 1 đã về `T+2` và có đệm lãi `>= +2.5%`.
- **`3/3` (Toàn Lực Sóng Lớn):**
  - Chỉ kích hoạt khi `BBS50 >= 50%`, `BBS20` trong vùng lành mạnh `35%–70%`, không có `guardChangeRedAlert`.
  - Tắt mọi lệnh bán non theo `RSI > 70`, ưu tiên gồng sóng bằng `S1 / S3 / S6 / S8` và chỉ chốt theo cấu trúc hoặc `Chặn lãi 2/3 sóng`.

## 10. Chuẩn Đọc Nhanh Trường Dữ Liệu MCP (`sumi_market_topdown_radar`)
```text
exposureCeiling      : "3/3" | "2/3" | "1/3" | "0/3"
bbs20Pct / bbs50Pct  : % cổ phiếu toàn sàn đóng trên MA20 / MA50
bbs200Pct            : % cổ phiếu toàn sàn đóng trên EMA200 (sức khỏe dài hạn)
leadingBallId        : Ô dẫn dắt mạnh nhất trong 9 Quả Bóng (VD: GROUP_1_DT1)
guardChangeRedAlert  : true => Báo động đỏ Đổi Gác, hạ trần vốn lập tức!
dt3OverheatWarning   : true => Đầu cơ DT3 quá nóng, cấm FOMO mua đuổi
pennyCellInflowPct   : % dòng tiền vào nhóm Trà đá (< 10.000đ)
cells[0..8]          : { cellId, inflowPct, accel5dPct, topLeaders[0..3] }
```

## 11. Nguyên Tắc Bảo Mật & An Toàn Dữ Liệu Khi Vận Hành Top-Down
- Luôn đọc dữ liệu `division_current` từ `Yumeko SQLite` ở chế độ **`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`**.
- Không bao giờ ghi ngược sang kho dữ liệu Yumeko; mọi báo cáo tổng kết chỉ xuất dưới dạng tài liệu bất biến hoặc trả lời có gắn `advisoryOnly = true`.
- Trong chế độ **Luyện Tập Mù (`Blind Drill`)**, khóa tuyệt đối `sumi_market_topdown_radar` khi `SUMI_BLIND_LOCK=1` để không làm lộ bối cảnh vĩ mô ngày thật.
