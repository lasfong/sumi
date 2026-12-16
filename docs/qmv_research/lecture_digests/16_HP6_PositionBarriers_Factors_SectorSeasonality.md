# DIGEST 16 — `HP6` RÀO CHẮN VỊ THẾ CỔ PHIẾU (`REBALANCING T+0` & `VN30F1M` HEDGE), NHÂN TỐ GIÁ VIỆT NAM (`MCLEAN-PONTIFF`), LUÂN CHUYỂN `"DỊCH NGỒI 1/3"` & LỊCH MÙA VỤ 13 NGÀNH

**Phạm vi tài liệu & nguồn gốc học thuật:** Tổng hợp thực chiến chuyên sâu học phần `QMV_HP6_Chu_De_Dac_Biet` (Rào chắn vị thế 2 cấp & Thực chứng Nhân tố Giá tại TTCK Việt Nam), thảo luận nhóm `QMV_HP5_Xay_Dung_Danh_Muc` (`"Dịch ngồi 1/3"`), và Lịch mùa vụ KQKD 4 quý / Cờ đỏ BCTC 13 ngành từ `QMV_Mo_Hinh_KD_Nganh` + `QMV_HP0_Gioi_Thieu 2026`.

---

## 1. Hệ Thống Rào Chắn Vị Thế Cổ Phiếu 2 Cấp (`QMV_HP6_Chu_De_Dac_Biet`)

Trên thị trường cơ sở Việt Nam có độ trễ thanh toán **`T+2.5`** (mua ngày `T`, chiều `T+2` hàng mới khả dụng), rủi ro lớn nhất của nhà giao dịch không phải là đoán sai xu hướng dài hạn mà là **bị khóa tay (`T+ Trap`) khi thị trường hoặc cổ phiếu gãy cấu trúc bất ngờ ngay trong `T+0 / T+1`**. `HP6` thiết kế hệ thống **Rào chắn Vị thế 2 Cấp**:

### 1.1 Rào Chắn Cấp 1 (Ưu tiên Mặc định): Tự Tạo `T+0` Trên Hàng Cơ Sở Sẵn Có (`3-Part Inventory Rebalancing`)
- **Cấu trúc kho 3 phần (hoặc `4/6 Core + 2/6 Swing` trong `Sumi S8`):** Không bao giờ mua mới `100%` vị thế trong một phiên khiến toàn bộ danh mục rơi vào trạng thái chưa về tài khoản.
- **Quy tắc Đối xứng Trên Biểu đồ `30 phút (`30m`)`:**
  1. **Tại Hỗ trợ mạnh (`1D` chạm hỗ trợ + `30m` xuất hiện phân kỳ dương / nến rút chân hấp thụ cầu lần chạm thứ 2):** **Mua trước `1/3` bằng sức mua tiền mặt**, khi giá hồi lên kháng cự ngắn hạn trong ngày hoặc `T+1` thì **bán ra `1/3` lượng hàng cũ đang khả dụng sẵn trong kho** -> hạ giá vốn tức thời mà tổng khối lượng cổ phiếu cuối phiên không bị phình quá trần rủi ro.
  2. **Tại Kháng cự mạnh (`1D` chạm kháng cự hộp / biên trên + `30m` chững đà `3` nến không vượt được hoặc nổ Vol râu trên dài):** **Bán trước `1/3` lượng hàng khả dụng trong kho** để khóa lời; nếu giá điều chỉnh test lại hỗ trợ cạn cung thì cover lại `1/3`, nếu giá phóng vượt cản thật với `>= 2/3` thân nến đóng ngoài hộp thì vẫn còn `2/3` kho lõi ăn trọn sóng.

### 1.2 Rào Chắn Cấp 2 (Chuyên biệt Phòng vệ Danh mục): Phái Sinh Chỉ Số `VN30F1M` Khóa Rủi Ro Kẹt `T+2.5`
- **Ranh giới Sống còn (`Hedging != Intraday Speculation`):** Khác hoàn toàn với `Playbook S11` (giao dịch phái sinh `VN30F1M` độc lập theo khung `1H/15m -> 5m 123BO`), nghiệp vụ `HP6` chỉ sử dụng hợp đồng tương lai `VN30F1M` làm **"Chiếc phanh khẩn cấp tạm thời"** khi nhà đầu tư đang nắm danh mục cổ phiếu cơ sở tỷ trọng cao (đặc biệt nhóm `DT1 / VN30` hoặc Midcap `Beta` cao đang kẹt `T+1 / T+2` chưa bán được) mà thị trường chung xuất hiện cú sốc vĩ mô / gãy hỗ trợ chỉ số.
- **Công thức Định cỡ Hợp đồng Phòng vệ (`Beta-Adjusted Notional Hedge`):**
  $$N_{\text{Short HĐTL}} \approx \frac{\text{Giá trị Danh mục Cơ sở đang kẹt } T+ \times \beta_{\text{Danh mục}}}{\text{Điểm số } VN30F1M \times 100.000\text{ đ}}$$
  *(Thực chiến QMV khuyến nghị chỉ mở rào chắn **`30%–50%` quy mô danh mục kẹt `T+`**, đóng ngay lệnh Short phòng vệ ngay chiều `T+2` khi cổ phiếu cơ sở đã về tài khoản để xử lý trực tiếp trên cơ sở — tuyệt đối không giữ cả Long cơ sở lẫn Short phái sinh biến tướng thành gồng lỗ 2 đầu!).*
- **Ma Trận Đọc `Basis` & Khối Lượng Mở Qua Đêm (`Open Interest - OI`) Trên `VN30F1M`:**
  - `Open Interest (OI)` là số lượng hợp đồng giữ qua đêm chưa tất toán — thước đo **dòng tiền tổ chức / Cáo đặt cược xu hướng thật** (khác với `Volume` khớp trong phiên có thể do robot quay tay `T+0`).
  - **`Giá VN30F1M giảm thủng hỗ trợ + OI tăng vọt qua đêm + Basis âm rộng`:** Phe Short tổ chức đang bồi thêm vị thế giữ qua đêm -> xác nhận sóng giảm thật, **duy trì rào chắn Short phòng vệ**.
  - **`Giá VN30F1M giảm cuối sóng + OI sụt giảm mạnh + Basis thu hẹp về dương`:** Phe Short đang chốt lời đóng vị thế (`Short Covering`) -> đáy ngắn hạn cận kề, **đóng ngay lệnh Short phòng vệ tránh bị kéo giật ngược (`Short Squeeze`)**.

---

## 2. Thực Chứng Nhân Tố Giá Tại Việt Nam & Cơ Sở Học Thuật Của Phễu Kiểm Định `Sumi-Lab` (`HP6`)

1. **Suy Giảm Alpha Hậu Công Bố (`McLean & Pontiff 2016` — `-26%` đến `-58%`):**
   - Nghiên cứu trên 97 nhân tố định lượng cho thấy một quy tắc giao dịch sau khi vượt qua nhiễu mẫu thử (`Out-of-Sample` suy giảm `~26%` do overfitting) sẽ tiếp tục **suy giảm hiệu suất tới `~58%` sau khi được công bố rộng rãi** vì đám đông và thuật toán cùng khai thác làm triệt tiêu bất cân xứng.
   - **Hàm ý trực tiếp cho `Sumi-Lab`:** Mọi quy tắc nến/chỉ báo sách giáo khoa phổ thông đều bị suy giảm alpha nặng; chỉ những tổ hợp gắn với **vi cấu trúc dòng tiền tổ chức đặc thù Việt Nam (`T+2.5`, biên độ trần sàn, `Sumi Native BB v4.1`, `Rolling VP60`)** và vượt qua **Phễu 7 Cổng + `Holdout 2025–2026`** mới giữ được lợi thế thực.
2. **Ba Quy Tắc Nhân Tố Đặc Thù TTCK Việt Nam (`HP6 Empirical Factors`):**
   - **Bộ đếm Phiên biến động cực đoan tháng trước (`Prior-Month > 5% Daily Move Counter`):** Cổ phiếu có nhiều phiên biến động `> 5%/ngày` trong tháng liền trước có phân phối lợi nhuận tháng sau lệch âm nặng (**Negative Skew / High Crash Risk**) -> phải phạt điểm xếp hạng hoặc chờ nền siết biên độ `< 3%` cạn Vol trước khi mở mua.
   - **Luật Bất Đối Xứng Quá Mua / Quá Bán Theo Chế Độ Thanh Khoản:**
     - **Môi trường Tiền Nhiều (`BBS50 >= 50%`, lãi suất rẻ):** *"Khinh quá mua, Trọng quá bán"* — tắt toàn bộ lệnh bán non vì `RSI > 70`; coi mọi nhịp rũ nhanh về quá bán ngắn hạn trên khung `30m / 1D` là điểm nhặt hàng thuận xu hướng.
     - **Môi trường Tiền Ít (`BBS50 < 35%`, thanh khoản kiệt):** *"Trọng quá mua, Khinh quá bán"* — chạm quá mua / kháng cự là chốt lời ngay; tuyệt đối không bắt đáy chỉ vì `RSI < 30` (vì quá bán sẽ còn trượt sâu hơn).
   - **Hiệu ứng Lịch Việt Nam:** Tháng sau Tết Nguyên Đán có xác suất thắng dương rõ nét nhờ dòng tiền nhàn rỗi quay lại; tin xấu trọng yếu (bắt bớ, thanh tra, siết chính sách) thường công bố cuối tuần khiến phiên **Thứ Hai** chịu áp lực bán tâm lý đầu phiên mạnh nhất (cấm hoảng loạn bán tháo ATO Thứ Hai khi chưa xem phản ứng cầu hấp thụ `30m` sau `10h30`!).

---

## 3. Kỷ Luật Xoay Ngành `"Dịch Ngồi 1/3"` (`HP5 Thảo Luận`) & Quy Trình Ngược Chống Bẫy Phím Hàng (`HP6`)

1. **Kỹ thuật Xoay Ngành Chồng Gối `"Dịch Ngồi 1/3"` (`HP5 Group Discussion`):**
   - Khi `sumi_market_topdown_radar` báo dòng tiền bắt đầu dịch chuyển từ ô dẫn sóng cũ sang ô ngành mới:
     - Bước 1: Chốt/hạ **`1/3`** ở mã yếu nhất hoặc đang chững đà `3` phiên dưới cản thuộc ngành cũ.
     - Bước 2: Dùng đúng phần tiền đó mở thăm dò **`1/3`** vào cổ phiếu **`DT1` hoặc `DT2` dẫn đầu (`RS` cao nhất)** của ngành mới tại vùng nền/retest.
     - Bước 3: **Cấm tuyệt đối** bán trụ `DT1` ngành cũ để nhảy cóc sang mã **`DT3 / Trà đá`** của ngành mới vì nôn nóng gỡ biên độ!
2. **Quy Trình Ngược Chống Bẫy "Nghe Phím Hàng" (`Reverse Anti-Trap Protocol`):**
   - Khi nhận được một mã cổ phiếu từ hội nhóm / tin đồn BCTC lãi đột biến:
     - **Cửa ải 1 (Bắt buộc nhìn đầu tiên — 10 giây):** Mở đồ thị `1D`, kiểm tra vị trí **`Hộp 0–8`**, khoảng cách tới `SMA50 / Weekly EMA200`, và cụm khối lượng 10 phiên gần nhất. Nếu mã đã kéo dốc `>= 20–30%` nằm ở `Hộp 3 muộn / Hộp 5 / Hộp 6 / Hộp 7` kèm các nến râu trên Vol to (`>= 1.7 × SMA5`) -> **ĐÓNG ĐỒ THỊ NGAY**, cấm đọc tiếp tin cơ bản để khỏi bị thao túng tâm lý (`Confirmation Bias`).

---

## 4. Bảng Tra Nhanh Mùa Vụ KQKD 4 Quý & Cờ Đỏ Trước Kỳ BCTC Cho Swing Trader (`13 Ngành VN`)

Phục vụ kiểm tra nhanh cổng **`U6 BCTC PIT`** trước khi giữ vị thế swing qua mùa công bố BCTC Quý:

| Nhóm ngành | Quý Đỉnh KQKD Tự nhiên | Vùng Gom Đón Sớm Theo Mùa | Cờ Đỏ Pháp Y BCTC Cần Né Trước Ngày Ra Báo Cáo |
|---|---|---|---|
| **Ngân hàng (`VCB, MBB, TCB, BID`)** | **Quý 2** (bán niên) | Cuối Q1 & nhịp chỉnh Q3 | Ngân hàng `LLR < 50%` nhưng `Lãi dự thu` và `Nợ nhóm 2` phình to; lưu ý Q3–Q4 ngân hàng khỏe hay chủ động trích dự phòng dày làm LN đi ngang. |
| **Chứng khoán (`SSI, VCI, MBS`)** | Đồng pha thanh khoản sàn | Đầu sóng nới lỏng / đáy Vol sàn | Đòn bẩy tổng nợ vay `3x–5x VCSH` vượt xa trần `2x Margin` (nghi vấn ôm/repo trái phiếu BĐS); danh mục `FVTPL` toàn cổ phiếu đầu cơ biến động mạnh. |
| **Bất động sản (`VHM, KDH, NLG` vs `NVL, PDR`)** | **Quý 4** (bàn giao căn hộ) | Quý 2 – Quý 3 khi pháp lý thông | **`Hàng tồn kho / Doanh thu năm > 15–20 năm`**, dự án treo `> 5 năm`, vốn hóa lãi vay lớn vào tồn kho làm ảo `P/B < 1`, nuôi đội sales cố định lớn khi đóng băng. |
| **Xây dựng & ĐTC (`CTD, VCG, HHV`)** | **Quý 4** (nghiệm thu quyết toán) | Cuối Quý 3 (soi tồn kho dở dang + trả trước tăng) | Biên ròng mỏng `1%–2%` nhưng *Phải thu theo tiến độ hợp đồng* phình to kèm `CFO` âm liên tiếp nhiều quý. |
| **Thép & VLXD (`HPG, HSG, NKG`)** | **Quý 2 – Quý 4** (tránh Q1 Tết) | Đáy chu kỳ biên gộp & `P/B` vùng `-1σ..-2σ` | **Bẫy `P/E` cực thấp (`4x–6x`) ở đỉnh biên lợi nhuận gộp** đúng lúc giá thép/HRC thế giới quay đầu giảm và tồn kho nguyên liệu giá cao kẹt lại. |
| **Bán lẻ ICT & Chuỗi (`MWG, FRT, PNJ`)** | **Quý 4 & Quý 1** (iPhone, Tết, Thần Tài) | Cuối Quý 2 – Quý 3 (trước mùa tựu trường) | Mở cửa hàng ồ ạt bằng nợ vay ngắn hạn khi doanh thu cửa hàng cũ (`SSSG`) âm và công ty tài chính siết duyệt vay trả góp tiêu dùng. |
| **Ô tô (`HAX, VEA` vs Xe tải)** | **Quý 4** (chạy trước Tết & phí trước bạ) | **Quý 3 (Tháng 7 Âm lịch - Tháng Ngâu)** | Áp nhầm tin giảm `50%` phí trước bạ vào cổ phiếu **xe tải** (vốn phí gốc chỉ `2%`, tồn kho đại lý `100–120%` tháng). |
| **Rượu bia vs Bánh kẹo (`SAB, VNM, QNS`)** | **Bia: Quý 2** nắng nóng; **Bánh kẹo: Quý 4** Tết | Trước mùa đỉnh 1 quý khi nguyên liệu hạ nhiệt | Quên rằng **Bao bì/Vỏ lon nhôm chiếm `~60%` giá vốn Bia** (theo dõi giá Nhôm LME + Malt chốt trước `6–9` tháng). |
| **Công nghệ vs Viễn thông (`FPT` vs `FOX, CTR`)** | **Quý 3 – Quý 4** (nghiệm thu CNTT & tựu trường) | Nhịp chiết khấu thị trường chung | Đánh đồng nhà mạng viễn thông bão hòa nhạy lỗ tỷ giá `USD/EUR` thiết bị 5G với xuất khẩu phần mềm thu ngoại tệ (`FPT`). |
| **Dầu khí & Phân bón (`PVS, PVD, GAS, BSR, DPM`)** | Theo `Brent` & `Crack Spread` | Đầu chu kỳ `CapEx` đại dự án (Lô B) | Kéo thốc Dầu khí cuối sóng thị trường khi giá dầu đứng yên (`Còi báo động thị trường cạn ý tưởng`!). |
| **KCN & Cảng Logistics (`GMD, SZC, KBC, VTP`)** | **Quý 3 – Quý 4** (mùa xuất nhập khẩu lễ hội) | Đầu – Giữa sóng giải ngân FDI | Nhầm lẫn hạch toán KCN 1 lần (đột biến không lặp lại) với phân bổ 50 năm trên dòng *Người mua trả tiền trước dài hạn*. |
| **Điện & Nước (`REE, POW, NT2, BWE`)** | **Nhiệt điện: Q1–Q2**; **Thủy điện: Q3–Q4** | Chuyển pha `El Nino <-> La Nina` | Đại tu tổ máy định kỳ đúng quý cao điểm hoặc *Phải thu EVN* treo kéo dài làm hụt dòng tiền chia cổ tức. |
| **Thiết bị Công nghiệp B2B** | **Quý 4** nghiệm thu `CapEx` | **Pha muộn nhất** sau khi SXKD phục hồi `6–12T` | Mua quá sớm ở đầu chu kỳ khi các nhà máy còn dư công suất thừa, chưa duyệt ngân sách `CapEx` mới. |
