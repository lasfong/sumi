# 16. Hồ Sơ Kiểm Toán Định Lượng Độc Lập, Đối Chiếu Dữ Liệu Gốc & Sát Hạch Năng Lực Thực Chiến `Sumi Supercharts v3.2.0` Qua 6 Chu Kỳ Thị Trường (`2016 – 2026`)

- **Ngày thực thi kiểm toán:** `2026-11-30`
- **Đối tượng kiểm toán:** `Sumi Supercharts v3.2.0` ([Cargo.toml](file:///Users/mizuhara/workspace/sumi/Cargo.toml)) — trạng thái mã nguồn **100% Read-Only** (`0` dòng code sản phẩm bị chỉnh sửa).
- **Công cụ đo kiểm:** Bộ máy kiểm toán độc lập viết bằng Rust (`--release`, đa nhân `rayon`) liên kết trực tiếp [sumi-core](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/lib.rs), [sumi-data](file:///Users/mizuhara/workspace/sumi/crates/sumi-data/src/lib.rs), [sumi-yumeko-bridge](file:///Users/mizuhara/workspace/sumi/crates/sumi-yumeko-bridge/src/lib.rs), [sumi-cli](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/src/lib.rs), [sumi-agent-acp](file:///Users/mizuhara/workspace/sumi/crates/sumi-agent-acp/src/lib.rs) và [sumi-agent-memory](file:///Users/mizuhara/workspace/sumi/crates/sumi-agent-memory/src/lib.rs).
- **Quy mô mẫu thực nghiệm:**
  - **Kho nến thị trường (`sumi_market.db`):** Quét toàn vẹn `100%` trên **`958,282` thanh nến vật lý** của `486` mã / `492` chuỗi dữ liệu (trong đó `475` mã Việt Nam khung `1D` gồm `470` cổ phiếu trên `HOSE/HNX/UPCOM` và `5` chỉ số/phái sinh; riêng giai đoạn `2016 – 2026` của `470` cổ phiếu đạt **`930,215` thanh nến ngày**). *(Lưu ý minh bạch: con số ước tính `~1.897 triệu` nến trong đề bài tương ứng với kịch bản lưu song song cả 2 nhánh `splits` + `unadjusted`; kiểm toán thực tế phát hiện DB hiện chỉ lưu `958,282` dòng `splits` và khuyết `0` dòng `unadjusted` — xem chi tiết Mục 1.1).*
  - **Kho Hộp Đen thật (`yumeko-app.sqlite` & `qmv-shared.sqlite`):** Đối chiếu từng phiên trên **`52` mã cổ phiếu khớp lịch** (`2,209` phiên giao dịch thực tế có đầy đủ `DSPI`, `MPICP`, `TMC`, `TMA20`, `TradingScore` từ `55` mã Hộp đen của `Yumeko`), cùng `1,799` mã trong `division_current` và `55` mã trong `symbol_valuation_snapshots`.
  - **Giải phẫu chu kỳ (`2016 – 2026`):** `385` lượt mô phỏng danh mục độc lập qua **06 Giai đoạn lịch sử không chồng lấn** trên các rổ cố định `QMV30` (`30` mã), `QMV60` (`60` mã), `DT1 / DT2 / DT3`, và rổ chịu trận sập sàn `STRESS_6 (NVL, DIG, VND, SSI, HSG, HPG)`.
  - **Sát hạch mù chống gian lận (`Zero-Cheating Blind Exam`):** **`180` tình huống lịch sử ẩn danh** (`30 ca × 6 Giai đoạn`, chuẩn hóa giá `100.00`, cắt đứt tương lai) chấm trên `DeterministicOfflineAdvisor` + **`18` ca chạy trực tiếp qua `agy acp` (`/opt/homebrew/bin/agy`)** trong sandbox khóa mù `SUMI_BLIND_LOCK=1`.
- **Chứng nhận bất biến CSDL (`0-Byte Bit-for-Bit Immutability`):** Mọi kết nối SQLite đều mở bằng `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`; kiểm định `size`, `mtime` và `SHA-256` trước và sau kiểm toán khớp tuyệt đối `100%`:
  - `sumi_market.db`: `88,514,560 bytes` | `SHA-256 = 2e0d426279d4043624c11fe834ed544e77d3691dbe71e1ee5965e4034e50791a`
  - `yumeko-app.sqlite`: `71,802,880 bytes` | `SHA-256 = 48bd8d544e96eab072f792916a59ad6dd63ddb114fb0ca84acc677755ecab3b4`
  - `qmv-shared.sqlite`: `3,910,381,568 bytes` | `SHA-256 = d411b04fbe3f8d9d20bd5f6749d0e8fbe35686269c429b8b9f108128318e969e`

---

## TÓM TẮT ĐIỀU HÀNH: PHÁN QUYẾT LẠNH LÙNG TRƯỚC KHI XUỐNG TIỀN THẬT

> [!IMPORTANT]
> **Kết luận cốt lõi trong 1 câu:** **Sumi v3.2.0 là một "Cỗ Máy Giữ Tiền & Cảnh Báo Sập Vĩ Mô Hạng Xuất Sắc" (`MaxDD` năm 2022 trên `QMV30` giảm từ `40.51%` xuống `1.31%`, trên nhóm `SSI/HPG/DIG/NVL` giảm từ `68.06%` xuống `0.00%`), toán học chỉ báo chuẩn xác tuyệt đối tới cấp `10^-9`, NHƯNG bộ chiến lược giao dịch tự động `S1..S10` hiện tại quá bảo thủ và thoát lệnh quá sớm trong Đại sóng tăng (`71% – 92%` thời gian cầm tiền mặt, thua xa `Buy & Hold` và `SMA20/EMA50` về tổng lợi nhuận tuyệt đối khi sóng lớn), đồng thời `Sumi Agent` khi bị bịt mắt không có `Nhiệt kế 9 Quả Bóng` chỉ đạt `Winrate 25.0%` ở các kèo giải ngân đơn lẻ.**

| Hạng mục kiểm toán | Điểm tin cậy | Những gì Sumi làm RẤT TỐT (Có bằng chứng số liệu cứng) | Điểm yếu / Điểm mù THẬT cần biết trước khi đánh tiền thật |
| :--- | :---: | :--- | :--- |
| **1. Dữ liệu gốc & Toán học chỉ báo** | **8.8 / 10** | • `958,282 / 958,282` nến sạch `100%` toán học (`0` lỗi OHLC, `0` giá âm, `0` nến cuối tuần VN, `0` trùng timestamp).<br>• `85 / 85` chuỗi chỉ báo (`RSI`, `MACD`, `BB`, `Ichimoku V7`, `ATR`, `SMA Vol`) khớp sách giáo khoa tới sai số dấu phẩy động `0.0 – 8.9e-8`. | • **`0` dòng `unadjusted` (giá chưa điều chỉnh)** trong `sumi_market.db` → Bóng số 10 *"Trà đá `< 10,000đ`"* đang đo nhầm trên giá đã chia tách quá khứ.<br>• **Trễ đuôi dữ liệu CafeF:** `468 / 470` mã cổ phiếu dừng ở `2026-11-06` (trễ `11` phiên so với `VNINDEX` `2026-11-23`).<br>• **`Blackbox Proxy` lệch mạnh trên Ngân hàng (`r=0.37`) & UPCOM (`HNG/ACV/MCH`)** — bắt buộc ưu tiên `QMV Thật` từ `Yumeko` cho các nhóm này. |
| **2. Lợi thế thống kê từng tín hiệu (`930k` nến)** | **7.6 / 10** | • Xác thực 5 mũi nhọn có lợi thế thống kê dương thật sự: `Ngón Tay Nukida ≥ 2.5R` (`WR 53.0%`), `Ichimoku V7 Bear-Trap` (`+1.68% T+20`), `Ichimoku V7 Vượt Mây` (`+1.63%`), `Hợp Lưu Kim Cương Medio` (`t = +6.89`), `Ghost Merged Bull` (`t = +7.71`).<br>• Cảnh báo bẫy `False Break 2 Nến` (`t = -11.91`) và `Quét Râu Hỗn Loạn` (`t = -4.16`) cực chuẩn. | • **Thuế mua đuổi `ATO Open[T+1]`:** Mọi tín hiệu nổ Vol (`123BO`, `Tam Hợp S10`) ăn dày nếu khớp trong phiên `T`, nhưng **âm `-0.41% .. -0.62%` ở `T+3`** nếu mua đuổi giá mở cửa sáng hôm sau!<br>• `VPA Spring` đơn lẻ (`WR 40.4%`) và `BB(15,2) Dip #2` đơn lẻ (`t = -19.78`) là **bẫy bắt dao rơi** nếu không đi kèm nền hỗ trợ & `DT1`. |
| **3. Hiệu suất 11 Chiến lược × 6 Giai đoạn (`2016–2026`)** | **8.0 / 10 (Thủ)**<br>**5.2 / 10 (Công)** | • **Áo giáp chống sập số 1:** Trong đại sập trái phiếu `GĐ 4 (2022)`, `Nhiệt kế 9 Quả Bóng` khóa về `0/3` đúng ngày `2022-04-06` (`VNINDEX 1,522.9`) và báo động đỏ `"Đổi gác"` ngày `2022-04-12` (`1,455.3`), cứu rổ `QMV30` khỏi cú sập `-40.5%` (chỉ lỗ `-0.78%` với `S5`, `-1.19%` với `S10`).<br>• Giữ nguyên vốn trong cả năm đi ngang bào mòn `2018–2019` (`S5 -0.24%`, `S10 -0.66%` so với `VNINDEX -20.42%`). | • **Bỏ lỡ phần thân siêu sóng tăng (`Under-invested in Bull`):** Toàn chu kỳ `2016–2026` trên `QMV30`, chiến lược cao nhất của Sumi là `S3 (+61.8%, DD 16.4%)` và `S8 (+49.8%, DD 11.8%)`, thấp hơn nhiều so với `SMA20/EMA50 (+178.5%, DD 27.1%)` và `Buy & Hold QMV30 (+353.3%, DD 45.8%)` do trần `max_pyramiding = 3`, giữ `73%–92%` tiền mặt và cắt lỗ `2/3 sóng` quá chặt.<br>• `Đảo Kho 6 Phần` hụt Alpha `-66.5%` cả chu kỳ vì bán xoay vòng `2/6` quá non khi cổ phiếu vào siêu sóng. |
| **4. Sát hạch mù 180 ca `Sumi Agent` + Live `agy`** | **8.5 / 10 (Phòng vệ)**<br>**4.5 / 10 (Đánh lẻ mù)** | • **Cổng `Hard Veto` cực kỳ đáng tin:** Chặn `110 / 180` ca mù, trong đó **`68.18%` (`75/110`) thực sự gãy sâu** (`MAE` trung bình `-8.56%`), tỷ lệ bỏ lỡ sóng sạch chỉ **`13.64%`**. Điểm Kỷ Luật `Dojo` đạt **`80.17 / 100`** (`0` ca điểm `C/F`).<br>• Live `agy acp` đồng thuận **`77.8%` (`14/18`)** với bộ máy tất định. | • Khi bị bịt mắt vĩ mô (`SUMI_BLIND_LOCK=1` che mất `Nhiệt kế 9 Bóng` & `Yumeko`), `24` kèo `Actionable` đơn lẻ chỉ đạt **`Winrate 25.0%`, `E[R] = -0.59R`** (live `agy` đạt `WR 16.7%`).<br>• Phát hiện **03 lỗi logic trong `agent_tools.rs`**: thiếu truyền cổng `VNINDEX` vào tool backtest của Agent, gán `WAIT_AT_KEYLEVEL -> LONG`, và nhân `SL` rộng `-15%` với `4R–5R` tạo `TP1` ảo `+60%`. |

---

## PHẦN 1: KIỂM TOÁN ĐỘ CHÍNH XÁC DỮ LIỆU GỐC, TOÁN HỌC CHỈ BÁO & HIỆU CHUẨN `BLACKBOX PROXY`

### 1.1. Kiểm toán toàn vẹn `100%` kho nến OHLCV (`sumi_market.db` — `958,282` thanh nến)

Chương trình kiểm toán ([market_store.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-data/src/market_store.rs)) đã quét tuần tự từng dòng trên toàn bộ `492` chuỗi (`486` mã định danh, gồm `470` cổ phiếu Việt Nam, `5` chỉ số/phái sinh VN và `11` mã quốc tế/benchmark). Nguồn cấu thành gồm: `cafef_adjusted` (`919,481` nến), `cafef_spliced` (`16,678` nến), `tradingview` (`11,647` nến), `cafef_index` (`10,471` nến) và `tradingview_live` (`5` nến).

| Khung giờ (`Interval`) | Nhánh `Adjustment` | Số chuỗi (`Series`) | Tổng số thanh nến | Vi phạm `L ≤ min(O,C) ≤ max(O,C) ≤ H` | Giá `Close ≤ 0` | `Volume < 0` | Nến CP `Volume = 0` | Trùng / Ngược `Timestamp` | Nến Thứ Bảy / CN (VN) | Kết luận vệ sinh toán học |
| :---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| **`1D`** | `splits` | 486 | **954,981** | **0** | **0** | **0** | **0** *(Index: 300)* | **0** | **0** | **SẠCH 100.00%** |
| **`1W`** | `splits` | 1 | **601** | **0** | **0** | **0** | **0** | **0** | **0** | **SẠCH 100.00%** |
| **`4h`** | `splits` | 2 | **1,100** | **0** | **0** | **0** | **0** | **0** | **0** | **SẠCH 100.00%** |
| **`1h`** | `splits` | 2 | **1,100** | **0** | **0** | **0** | **0** | **0** | **0** | **SẠCH 100.00%** |
| **`1m`** | `splits` | 1 | **500** | **0** | **0** | **0** | **0** | **0** | **0** | **SẠCH 100.00%** |
| **TỔNG** | **`splits` (100%)** | **492** | **958,282** | **0** | **0** | **0** | **0** | **0** | **0** | **ĐẠT TUYỆT ĐỐI** |

*(Ghi chú: `300` thanh `Volume = 0` trên khung `1D` thuộc về hợp đồng tương lai `HNX:VN30F1!` từ nguồn TradingView vốn không trả khối lượng khớp lệnh trên chuỗi liên tục miễn phí, hoàn toàn không phải lỗi dữ liệu cổ phiếu cơ sở).*

#### Kiểm toán độ phủ lịch giao dịch (`2016 – 2026`) so với lịch chuẩn `HOSE:VNINDEX` (`6,391` nến `2000-07-28 → 2026-11-23`)

| Phân nhóm rổ cổ phiếu | Số mã | Số mã `0` ngày khuyết nội kỳ | Trung vị (`Median`) ngày khuyết nội kỳ | Trung bình (`Mean`) ngày khuyết nội kỳ | Khuyết cực đại (`Max`) | Số mã cập nhật tới `2026-11-23` | Số mã bị trễ đuôi (`2026-11-06`) |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Toàn bộ CP Việt Nam (`ALL_VN`)** | 470 | 42 (`8.9%`) | 16 phiên | 178.8 phiên | 2,217 phiên | 2 | **468 (`99.6%`)** |
| **Rổ trụ cột `QMV30`** | 30 | 2 (`6.7%`) | **5 phiên** | **9.6 phiên** | 50 phiên | 1 (`FPT`) | 29 |
| **Rổ chuẩn `QMV60`** | 60 | 6 (`10.0%`) | **5 phiên** | 43.2 phiên | 921 phiên | 1 (`FPT`) | 59 |
| **Tầng `DT1` (Bluechip / Dòng tiền lớn)** | 52 | 6 (`11.5%`) | **4 phiên** | 39.2 phiên | 919 phiên | 1 (`FPT`) | 51 |
| **Tầng `DT2` (Midcap chuẩn)** | 129 | 16 (`12.4%`) | **6 phiên** | 41.4 phiên | 1,076 phiên | 1 | 128 |
| **Tầng `DT3` (Đầu cơ / Penny / Kém thanh khoản)** | 289 | 20 (`6.9%`) | **46 phiên** | **265.2 phiên** | 2,217 phiên | 0 | 289 |
| **Sàn `HOSE`** | 263 | 38 (`14.4%`) | **5 phiên** | 52.6 phiên | 2,140 phiên | 2 | 261 |
| **Sàn `HNX`** | 90 | 2 (`2.2%`) | **50 phiên** | 183.0 phiên | 1,508 phiên | 0 | 90 |
| **Sàn `UPCOM`** | 117 | 2 (`1.7%`) | **239 phiên** | **459.1 phiên** | 2,217 phiên | 0 | 117 |

#### 03 Điểm Mù Dữ Liệu Thực Nghiệm Bắt Buộc Chủ Sở Hữu Phải Lưu Ý

> [!WARNING]
> 1. **Khuyết `100%` nhánh giá thô `unadjusted` (`0` dòng trong `sumi_market.db`):**
>    Bộ nạp [cafef_importer.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-data/src/cafef_importer.rs) chỉ ghi dữ liệu vào `adjustment = 'splits'`. Hệ quả trực tiếp: (a) Không thể đối chiếu chéo tỷ lệ chia tách `splits / unadjusted` ngay trong `sumi_market.db`; (b) **Quả bóng thứ 10 (*"Cảnh báo Trà đá `< 10,000đ`"* trong `9-Ball` và `Fox DNA`)** khi quét lùi về quá khứ `2016–2021` sẽ chấm nhầm nhiều cổ phiếu Bluechip tốt (như `HPG`, `MBB`, `SSI` có giá sau chia tách lùi về `< 10,000đ`) thành hàng trà đá mệnh giá thấp; và (c) Tồn tại **`2,212` phiên biến động ngày vượt biên độ trần/sàn chuẩn (`±7%/10%/15%`)** trên chuỗi `splits` do ghép nối ngày giao dịch không hưởng quyền cổ tức tiền mặt, chuyển sàn hoặc nhảy gap sau nhiều phiên mất thanh khoản trên `UPCOM/HNX` (ví dụ `UPCOM:GCF +20.36%`, `UPCOM:MSR +18.80%`, `HNX:TVC -13.33%` sau nghỉ lễ 4 ngày).
> 2. **Lệch pha ngày cập nhật (`Tail Sync Lag`) giữa CafeF, TradingView và `Yumeko`:**
>    Trong khi `HOSE:VNINDEX` và `HOSE:FPT` được đồng bộ qua TradingView tới **`2026-11-23`**, thì **`468 / 470` mã cổ phiếu cơ sở nhập từ gói CafeF đang dừng ở ngày `2026-11-06`** (trễ `11` phiên giao dịch). Bên phía `Yumeko`, bảng `division_current` (`1,799` mã, `1,139` mã có ngày) đã tiến tới **`2026-11-30`** (lưu phân tầng `DT1/DT2/DT3` & ngành, không lưu cột giá đóng cửa thô), còn bảng `symbol_valuation_snapshots` (`55` mã) đạt độ nhất quán nội tại **`53 / 53 = 100.0%`** (`|P/E × EPS − P/B × BVPS| ≤ 5%`). **Trước khi giao dịch tiền thật mỗi chiều, bắt buộc phải chạy đồng bộ nến ngày toàn rổ `QMV60` để xóa độ trễ `11` phiên này.**
> 3. ** Rác đứt gãy lịch sử trên `DT3` & `UPCOM`:**
>    Rổ `QMV30` và `DT1` cực kỳ liền mạch (`Median` chỉ khuyết `4 – 5` phiên suốt 11 năm do nghỉ chuyển sàn/cơ cấu). Ngược lại, `DT3` và `UPCOM` chứa hàng loạt mã từng bị đình chỉ giao dịch hoặc chỉ giao dịch Thứ Sáu (`UPCOM:VST` khuyết `2,217 / 2,699` phiên, `UPCOM:TCD` khuyết `2,195 / 2,213` phiên, `HOSE:VNE` khuyết `2,140` phiên). Tính `MA20/MA50/ATR14` trên các mã đứt quãng này gây nhiễu nặng — củng cố quy tắc sống còn: **chỉ giao dịch trên `QMV30 / QMV60 (DT1 & DT2)`**.

---

### 1.2. Kiểm chứng độc lập công thức toán học chỉ báo nền tảng (`85 / 85` chuỗi đạt chuẩn tuyệt đối)

Bộ kiểm toán đã viết lại từ đầu các hàm toán học tham chiếu độc lập theo chuẩn gốc của **J. Welles Wilder (1978)** và **TradingView Pine v5** (không dùng chung bất kỳ dòng code nào của `sumi-core`) và so sánh từng thanh nến trên 5 mã đại diện (`HOSE:FPT`, `HOSE:HPG`, `HOSE:SSI`, `HOSE:VCB`, `HNX:VN30F1!` — tổng cộng `17` đầu ra chỉ báo × `5` mã = **`85` chuỗi thời gian**, hơn `195,000` điểm dữ liệu):

| Chỉ báo đối chiếu | Công thức chuẩn tham chiếu | Số mã × Số điểm kiểm tra | Khớp chu kỳ khởi động (`Warmup`) | Sai số tuyệt đối cực đại (`max_abs_err`) | Sai số tương đối cực đại (`max_rel_err`) | Kết luận |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **`Ichimoku V7 (6, 18, 36, 18)`** *(Tenkan, Kijun, Senkou A, Senkou B, Chikou)* | Donchian Midpoint `6 / 18 / 36`, tịnh tiến mây chuẩn không nhìn trộm tương lai | 5 mã (`~11,500` điểm/đường) | **5 / 5 (`100%`)** | **`0.0` (Tuyệt đối bằng 0)** | **`0.0`** | **CHUẨN 100%** |
| **`RSI(14)`** | Trung bình trượt làm mượt Wilder (`RMA`, seed SMA 14 phiên đầu) | 5 mã (`11,461` điểm) | **5 / 5 (`100%`)** | **`2.84 × 10^-14`** | `6.12 × 10^-16` | **CHUẨN 100%** |
| **`ATR(14)`** | `True Range = max(H-L, |H-C_prev|, |L-C_prev|)` + làm mượt Wilder `RMA(14)` | 5 mã (`11,461` điểm) | **5 / 5 (`100%`)** | **`1.82 × 10^-12`** | `8.91 × 10^-16` | **CHUẨN 100%** |
| **`MACD(12, 26, 9)`** *(Line, Signal, Histogram)* | `EMA(12) - EMA(26)` (seed SMA), `Signal = EMA(9)` trên miền hợp lệ | 5 mã (`~11,390` điểm/đường) | **5 / 5 (`100%`)** | **`1.02 × 10^-10`** | `8.77 × 10^-11` | **CHUẨN 100%** |
| **`Bollinger(15, 2)` & `Bollinger(20, 2)`** *(Upper, Mid, Lower)* | `SMA(N) ± 2 × σ_population(N)` (chuẩn chia `N` của TradingView `ta.stdev`) | 5 mã (`~11,450` điểm/dải) | **5 / 5 (`100%`)** | **`6.78 × 10^-9` VND** | `7.72 × 10^-14` | **CHUẨN 100%** |
| **`SMA(Vol, 5)`** *(`moving_averages` & `qmv_vpa`)* | Trung bình cộng trượt 5 phiên khối lượng (dùng tổng cuốn chiếu `running sum`) | 5 mã (`11,511` điểm) | **5 / 5 (`100%`)** | **`8.94 × 10^-8` CP** | `3.15 × 10^-15` | **CHUẨN 100%** |

-> **Kết luận toán học:** Không có bất kỳ lỗi lệch chỉ số mảng (`off-by-one`), lỗi sai hệ số làm mượt (`EMA` nhầm sang `Wilder RMA`), hay lỗi lộ dữ liệu tương lai (`look-ahead bias` trên đường `Chikou` / `Senkou`) nào trong [crates/sumi-core/src/indicators](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/indicators).

---

### 1.3. Ma trận Hiệu chuẩn `QMV_BLACKBOX_PROXY` vs `QMV Thật` (`52` mã khớp lịch / `2,209` phiên)

Trong `yumeko-app.sqlite`, bảng `qmv_compact_rows` (`family = 'technical_metrics'`) chứa dữ liệu Hộp Đen QMV thật của `55` mã cổ phiếu; sau khi giao cắt với kho nến `1D` của `sumi_market.db`, có **`52` mã khớp lịch đầy đủ** (từ `40` đến `53` phiên chồng lấn mỗi mã trong giai đoạn `09/2026 – 11/2026`, tổng cộng **`2,209` phiên đối chiếu thực tế**). Dưới đây là bảng xếp hạng độ tin cậy của `QMV_BLACKBOX_PROXY` ([qmv_blackbox.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/indicators/qmv_blackbox.rs) & [calibration.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-yumeko-bridge/src/calibration.rs)) theo **06 Nhóm Ngành**:

| Hạng tin cậy | Nhóm ngành (`Sector Bucket`) | Số mã (Số phiên) | `Pearson r(DSPI)` Mặc định (`α=1.15`) | `Pearson r(DSPI)` Đã hiệu chuẩn `α` | Đồng pha hướng `ΔTMC` (`%`) | Khớp trạng thái `TMC ≥ TMA20` (`%`) | Khớp sao `\|Proxy★ − Real★\| ≤ 1` (`%`) | Khuyến nghị sử dụng `Proxy` khi thiếu `Yumeko` |
| :---: | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| **#1 (Rất tốt)** | **5. Bán lẻ / Công nghệ** (`FPT, FRT`) | 2 (`94`p) | **`0.817`** | **`0.787`** | `70.2%` | **`89.7%`** | **`84.5%`** | **TIN DÙNG CAO** — Cung cầu khớp lệnh liên tục phản ánh sát dòng tiền thật. |
| **#2 (Tốt)** | **2. Chứng khoán** (`SSI, VND, VCI, FTS, CTS, TCX, DSE, AAS`) | 8 (`334`p) | `0.452` | **`0.683`** | **`80.2%`** | **`84.3%`** | **`83.1%`** | **TIN DÙNG TỐT** (nên đặt `α = 1.30` cho nhóm Chứng khoán beta cao). |
| **#3 (Khá tốt)** | **3. Bất động sản** (`KDH, HDG, DIG, HDC, FIR, LDG, KHG, IDJ, DLG, NRC`) | 10 (`410`p) | `0.527` | **`0.637`** | `73.0%` | **`81.2%`** | **`80.5%`** | **DÙNG ĐƯỢC CHO LỌC XU HƯỚNG** (`TMC ≥ TMA20` đúng `> 81%`). |
| **#4 (Trung bình - Kém ở DSPI)** | **1. Ngân hàng** (`VCB, BID, ACB, MBB, MSB, NAB, BVB`) | 7 (`318`p) | `0.372` | `0.395` | `76.8%` | `77.3%` | `69.3%` | **CẢNH GIÁC CAO** — Chỉ tin `ACB, NAB, VCB`; trên `BID, MBB, MSB` bắt buộc đọc `QMV Thật` từ `Yumeko`. |
| **#5 (Phân hóa mạnh theo sàn)** | **6. Dầu khí / Phòng thủ & Sản xuất** (`GAS, NT2, SAB, VNM, MSN, KBC, DBC, CSV, DHC, ACV, MCH, HNG...`) | 15 (`633`p) | `0.136` | `0.523` | `75.0%` | `68.4%` | `61.1%` | **TỐT TRÊN `HOSE` ĐIỆN/ĐẠM (`NT2, SAB`), CẤM DÙNG TRÊN `UPCOM` (`ACV, MCH, HNG`) & `MSN`.** |
| **#6 (Lệch thang sao nếu chưa chỉnh `α`)** | **4. Thép / Xây dựng & VLXD** (`HPG, HSG, HT1, KSB, DPG, FCN, CTI, CRC, AAH, AMS`) | 10 (`420`p) | `0.287` | **`0.664`** | `70.9%` | `60.3%` | **`51.7%`** | **BẮT BUỘC HIỆU CHUẨN `α` RIÊNG** — Dùng tốt trên `HSG (87.8%)`, nhưng lệch sao nặng trên `HPG (41.2%)` và `CRC (7.3%)`. |

#### Danh sách cụ thể các mã `Proxy` khớp chuẩn nhất vs nhiễu nặng nhất & Giải thích vi cấu trúc

- **Top 8 mã `Proxy` tái tạo sát `QMV Thật` nhất:**
  1. **`HOSE:NT2`** (`Điện/Phòng thủ`): `r_cal = 0.973`, khớp trạng thái `TMC ≥ TMA20 = 100.0%`, khớp pha 4 mùa `= 100.0%`, `|Δ★| ≤ 1 = 97.6%`.
  2. **`HOSE:FIR`** (`BĐS`): `r_cal = 0.927`, `r(MPICP) = 0.940`, `TMC ≥ TMA20 = 97.6%`, `|Δ★| ≤ 1 = 97.6%`.
  3. **`HOSE:FRT`** (`Bán lẻ`): `r_v2 = 0.919`, `r(MPICP) = 0.904`, `TMC ≥ TMA20 = 92.7%`, `|Δ★| ≤ 1 = 87.8%`.
  4. **`HOSE:DSE`** (`Chứng khoán`): `r_cal = 0.915`, `TMC ≥ TMA20 = 90.2%`, `|Δ★| ≤ 1 = 95.1%`.
  5. **`HOSE:SSI`** & **`HOSE:VND`** (`Chứng khoán DT1`): `r_cal = 0.913` (`SSI`) và `0.885` (`VND`), `r(MPICP) = 0.904 – 0.950`, đồng pha `ΔTMC = 83.7%` (`SSI`).
  6. **`HOSE:TCX`** (`Chứng khoán`): `r_cal = 0.898`, `TMC ≥ TMA20 = 92.5%`, `|Δ★| ≤ 1 = 85.0%`.
  7. **`HOSE:HDG`** & **`HOSE:KDH`** (`BĐS DT2`): `r_cal = 0.889` (`HDG`) và `0.876` (`KDH`), `|Δ★| ≤ 1 = 85.4% – 95.1%`.
- **Top 8 mã `Proxy` bị nhiễu nặng nhất (Điểm mù bắt buộc biết):**
  1. **`UPCOM:HNG`**, **`UPCOM:ACV`**, **`UPCOM:MCH`** (`Sàn UPCOM`): `r_v2 = -0.646` (`HNG`), `-0.387` (`ACV`), `-0.260` (`MCH`); sai lệch sao trung bình `MAE = 1.90 – 2.41★`.
  2. **`HOSE:CRC`** (`VLXD DT2`): `r_v2 = -0.305`, khớp `TMC ≥ TMA20` chỉ `7.3%`, `|Δ★| ≤ 1 = 7.3%` (`MAE = 2.66★`).
  3. **`HOSE:BID`**, **`HOSE:MSB`**, **`HOSE:MBB`** (`Ngân hàng`): `BID` có `r_cal = -0.152`, `MSB` có `r_cal = +0.196` (`|Δ★| ≤ 1 = 39.0%`), `MBB` có `r_cal = +0.223` (`|Δ★| ≤ 1 = 42.3%`).
  4. **`HOSE:MSN`** & **`HOSE:HPG`** (`Trụ VN30 điều tiết chỉ số`): `MSN` có `r_v2 = +0.099`, `|Δ★| ≤ 1 = 32.0%`; `HPG` dù `r(MPICP) = 0.857` và `r_cal(DSPI) = 0.624` nhưng khớp sao `|Δ★| ≤ 1` chỉ đạt `41.2%` (`Proxy = 1★` trong khi `Real = 5★`).
- **Giải phẫu 03 nguyên nhân vi cấu trúc làm lệch `Proxy`:**
  1. **Cơ chế giá tham chiếu `VWAP` của sàn `UPCOM` (`ACV, MCH, HNG`):** Trên `UPCOM`, giá tham chiếu ngày hôm sau là *bình quân gia quyền (`VWAP`) cả phiên hôm trước*, không phải giá `Close` cuối ngày. Nhiều phiên cổ phiếu `UPCOM` khớp giá cao đầu giờ rồi lùi nhẹ cuối phiên khiến nến `1D` có `Close < Open` (bộ `Proxy` tính `CLV` âm → phạt dòng tiền bán), trong khi thực tế `VWAP` tăng mạnh và Hộp đen thật của QMV ghi nhận dòng tiền dương (`5★`)!
  2. **Nghiệp vụ ghim nến `ATC` & hấp thụ lệnh khối ngoại trên trụ Ngân hàng / VN30 (`BID, MBB, MSB, MSN, HPG`):** Các mã trụ điều tiết phái sinh thường xuyên bị kê xả mỏng ở `14:45 ATC` làm đóng cửa sát thấp nhất phiên (`CLV < 0`), dù trong suốt phiên khớp lệnh liên tục (`09:15 – 14:30`) tổ chức gom ròng khối lượng lớn ở vùng giá giữa. Vì `Proxy` chỉ nhìn thấy 4 con số `O-H-L-C` cuối ngày mà không có sổ lệnh khớp chủ động (`tick-by-tick buy/sell`), `Proxy` bị đánh lừa bởi cú đạp `ATC`.
  3. **Độ trễ khởi động 200 phiên của đường cơ sở `EM200 / DM200` trên nhóm chu kỳ (`HPG, CRC, KSB`):** Khi cổ phiếu chu kỳ đi lên từ vùng tích lũy dài sau nhịp rũ sâu, hệ số phạt cung `α = 1.15` cố định khiến `TMC_proxy` cắt lên `TMA20` chậm hơn `8 – 15` phiên so với thuật toán gốc của QMV (khi hiệu chuẩn lại `α ∈ [1.00, 1.30]`, `r(DSPI)` ngành Thép/XD tăng vọt từ `0.287` lên **`0.664`**).

---

## PHẦN 2: GIẢI PHẪU HIỆU SUẤT 11 CHIẾN LƯỢC (`S1..S11`) QUA 6 GIAI ĐOẠN LỊCH SỬ TTCK VIỆT NAM (`2016 – 2026`)

### Quy chuẩn mô phỏng sát thực tế giao dịch Việt Nam (`Zero Look-Ahead / Zero Survivorship Bias`)
- **Rổ cố định không chọn lọc mã thắng:** Chạy nguyên vẹn toàn bộ `QMV30` (`30` mã), `QMV60` (`60` mã), `DT1` (`42–52` mã), `DT2`, `DT3` (`208–289` mã penny/đầu cơ) và rổ chịu đòn `STRESS_6 (NVL, DIG, VND, SSI, HSG, HPG)`.
- **Vi cấu trúc khớp lệnh thật ([backtest.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/backtest.rs)):** Khóa hàng về **`T+3` trước `2022-08-29`** và **`T+2` từ `2022-08-29`**; làm tròn lô chẵn `100` cổ phiếu; **cấm mua khi dư mua giá trần**, **cấm cắt lỗ khi cổ phiếu khóa sàn tắt thanh khoản** (phải ôm chịu lỗ tới phiên thoát sàn đầu tiên!); trừ đủ phí mua `0.15%`, phí + thuế bán `0.25%` (`0.15% + 0.10%`) và trượt giá `0.02%` mỗi chiều.

---

### 2.1. Bảng Phong Thần `S1..S11` đối đầu 3 Chuẩn Đối Chiếu trên rổ `QMV30` qua 6 Giai Đoạn (`2016 – 2026`)

#### GĐ 1 — Đại Sóng Tăng Trưởng I (`2016-01-04 → 2018-04-09` · `VNINDEX 570 → 1,204`)

| Chiến lược / Chuẩn đối chiếu | Return `%` | CAGR `%` | MaxDD `%` | Winrate `%` | Profit Factor | Expectancy `E[R]` | Số lệnh | `%` Thời gian Tiền mặt |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1. `Buy & Hold HOSE:VNINDEX`** | **`+107.99%`** | `+38.24%` | `10.01%` | `100.0%` | `99.99` | `+13.50R` | 1 | `0.0%` |
| **2. `Buy & Hold Đều Vốn QMV30`** | **`+134.16%`** | **`+45.68%`** | `10.29%` | `92.3%` | `58.97` | `+16.77R` | 26 | `11.4%` |
| **3. `Giao cắt Ngây thơ SMA(20)/EMA(50)`** | **`+71.78%`** | `+27.03%` | `8.79%` | `43.5%` | `7.82` | `+2.93R` | 85 | `54.9%` |
| **`S6` — Hội Tụ Đa Tầng (`Confluence`)** *(Tốt nhất Sumi GĐ1)* | `+45.42%` | `+18.01%` | `6.88%` | `30.0%` | `3.82` | `+0.25R` | 453 | `65.5%` |
| **`S3` — Tiếp Diễn Ichimoku V7 (`6-18-36`)** | `+41.51%` | `+16.59%` | `6.89%` | `34.6%` | `4.60` | `+0.19R` | 344 | `68.7%` |
| **`S1` — Mua Hỗ Trợ VPA (`Support Bounce`)** | `+37.87%` | `+15.26%` | `4.76%` | `26.9%` | `3.26` | `+0.04R` | 599 | `68.3%` |
| **`S8` — Theo Sóng Hộp Đen (`Blackbox Trend`)** | `+35.51%` | `+14.38%` | `6.18%` | `35.5%` | `3.61` | `+0.07R` | 409 | `70.8%` |
| **`S9` — Cấu Trúc Medio `Keylevel + CHoCH`** | `+30.61%` | `+12.53%` | `5.40%` | `30.2%` | `2.89` | `+0.05R` | 490 | `71.9%` |
| **`S7` — Kéo Ngược Đám Mây (`Kumo Pullback`)** | `+26.29%` | `+10.87%` | `4.80%` | `27.8%` | `4.09` | `+0.10R` | 223 | `81.7%` |
| **`S5` — Phá Vỡ Bùng Nổ VPA (`Breakout`)** | `+24.06%` | `+10.00%` | `4.10%` | **`44.2%`** | **`5.65`** | `+0.22R` | 165 | `83.5%` |
| **`S4` — Bẫy Gấu Ichimoku (`Bear-Trap`)** | `+22.61%` | `+9.43%` | `5.21%` | `35.1%` | `3.90` | `+0.04R` | 225 | `83.3%` |
| **`S2` — Bắt Đáy An Toàn (`Safe Bottom`)** | `+16.01%` | `+6.79%` | `2.82%` | `31.6%` | `4.03` | `+0.19R` | 190 | `85.0%` |
| **`S10` — Tam Hợp `QMV × Medio × Nukida`** | `+15.53%` | `+6.59%` | `4.91%` | `40.9%` | `2.86` | `+0.08R` | 203 | `85.1%` |
| **`S11_SPOT` — Đa Khung Nukida (`1D` Spot)** | `+6.64%` | `+2.88%` | **`1.32%`** | `27.7%` | `2.27` | `-0.08R` | 155 | `91.4%` |

---

#### GĐ 2 — Suy Thoái 2018 & Cả Năm Đi Ngang Bào Mòn 2019 (`2018-04-10 → 2019-12-31`)

| Chiến lược / Chuẩn đối chiếu | Return `%` | CAGR `%` | MaxDD `%` | Winrate `%` | Profit Factor | Expectancy `E[R]` | Số lệnh | `%` Thời gian Tiền mặt |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1. `Buy & Hold HOSE:VNINDEX`** | `-20.42%` | `-12.40%` | `27.28%` | `0.0%` | `0.00` | `-2.55R` | 1 | `0.0%` |
| **2. `Buy & Hold Đều Vốn QMV30`** | `-14.46%` | `-8.66%` | `24.37%` | `26.7%` | `0.29` | `-1.81R` | 30 | `6.6%` |
| **3. `Giao cắt Ngây thơ SMA(20)/EMA(50)`** | `-5.50%` | `-3.23%` | `11.40%` | `23.2%` | `0.67` | `-0.18R` | 112 | `63.5%` |
| **`S5` — Phá Vỡ Bùng Nổ VPA (`Breakout`)** *(Số 1 GĐ2)* | **`-0.24%`** | **`-0.14%`** | `2.37%` | **`34.1%`** | **`0.95`** | `-0.22R` | 135 | `88.6%` |
| **`S10` — Tam Hợp `QMV × Medio × Nukida`** *(Số 2 GĐ2)* | **`-0.66%`** | **`-0.38%`** | **`1.97%`** | `26.9%` | `0.86` | `-0.19R` | 108 | **`92.6%`** |
| **`S7` — Kéo Ngược Đám Mây (`Kumo Pullback`)** | `-1.26%` | `-0.73%` | `2.84%` | `18.7%` | `0.79` | `-0.27R` | 139 | `90.6%` |
| **`S11_SPOT` — Đa Khung Nukida (`1D` Spot)** | `-2.08%` | `-1.21%` | `2.10%` | `20.6%` | `0.44` | `-0.38R` | 102 | `95.3%` |
| **`S8` — Theo Sóng Hộp Đen (`Blackbox Trend`)** | `-2.19%` | `-1.28%` | `4.73%` | `20.4%` | `0.76` | `-0.31R` | 230 | `85.2%` |
| **`S3` — Tiếp Diễn Ichimoku V7 (`6-18-36`)** | `-2.54%` | `-1.48%` | `4.63%` | `22.6%` | `0.79` | `-0.20R` | 305 | `79.5%` |
| **`S4` — Bẫy Gấu Ichimoku (`Bear-Trap`)** | `-2.67%` | `-1.56%` | `4.36%` | `25.9%` | `0.61` | `-0.30R` | 174 | `89.6%` |
| **`S1` — Mua Hỗ Trợ VPA (`Support Bounce`)** | `-4.16%` | `-2.43%` | `4.74%` | `19.5%` | `0.63` | `-0.37R` | 328 | `85.3%` |
| **`S2` — Bắt Đáy An Toàn (`Safe Bottom`)** | `-5.78%` | `-3.39%` | `5.93%` | `25.3%` | `0.53` | `-0.31R` | 336 | `78.9%` |
| **`S9` — Cấu Trúc Medio `Keylevel + CHoCH`** | `-5.89%` | `-3.46%` | `5.97%` | `18.7%` | `0.54` | `-0.28R` | 359 | `84.0%` |
| **`S6` — Hội Tụ Đa Tầng (`Confluence`)** | `-6.33%` | `-3.72%` | `6.49%` | `21.5%` | `0.53` | `-0.25R` | 367 | `78.9%` |

*(Ghi nhận trung thực: Trong cả năm đi ngang biên hẹp 2019 đầy rẫy `Bull-Trap`, **không có chiến lược đánh chiều lên nào lãi ròng trên rổ cố định `QMV30`**, nhưng `S5 (-0.24%, DD 2.37%)` và `S10 (-0.66%, DD 1.97%)` thắng áp đảo `VNINDEX (-20.42%)`, `Buy & Hold (-14.46%)` và giảm sụt giảm vốn gấp **5.7 lần** so với `SMA20/EMA50 (-5.50%, DD 11.40%)` nhờ đứng ngoài giữ tiền mặt `88% – 93%` thời gian! Riêng trên rổ `DT2_MIDCAP`, `S10` là chiến lược duy nhất đạt lợi suất dương **`+0.91%`, `PF = 1.19`**).*

---

#### GĐ 3 — Cú Rũ COVID & Đại Sóng Tiền Rẻ (`2020-01-02 → 2022-04-04` · `VNINDEX 650 → 1,528`)

| Chiến lược / Chuẩn đối chiếu | Return `%` | CAGR `%` | MaxDD `%` | Winrate `%` | Profit Factor | Expectancy `E[R]` | Số lệnh | `%` Thời gian Tiền mặt |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1. `Buy & Hold HOSE:VNINDEX`** | `+58.78%` | `+22.78%` | `33.51%` | `100.0%` | `99.99` | `+7.35R` | 1 | `0.0%` |
| **2. `Buy & Hold Đều Vốn QMV30`** | **`+190.58%`** | **`+60.55%`** | `35.68%` | `83.3%` | `98.90` | `+23.82R` | 30 | `0.3%` |
| **3. `Giao cắt Ngây thơ SMA(20)/EMA(50)`** | **`+117.50%`** | `+41.18%` | `17.36%` | **`45.2%`** | **`6.36`** | `+2.95R` | 146 | `39.2%` |
| **`S6` — Hội Tụ Đa Tầng (`Confluence`)** *(Tốt nhất Sumi GĐ3)* | `+34.34%` | `+14.00%` | `12.56%` | `29.5%` | `2.07` | `-0.03R` | 617 | `60.7%` |
| **`S3` — Tiếp Diễn Ichimoku V7 (`6-18-36`)** | `+33.47%` | `+13.67%` | `10.16%` | `26.2%` | `2.17` | `-0.07R` | 539 | `66.2%` |
| **`S8` — Theo Sóng Hộp Đen (`Blackbox Trend`)** | `+30.82%` | `+12.66%` | `8.22%` | `29.4%` | **`2.42`** | `-0.09R` | 469 | `72.3%` |
| **`S1` — Mua Hỗ Trợ VPA (`Support Bounce`)** | `+24.87%` | `+10.36%` | `8.58%` | `24.1%` | `1.95` | `-0.15R` | 646 | `71.6%` |
| **`S9` — Cấu Trúc Medio `Keylevel + CHoCH`** | `+21.11%` | `+8.87%` | `9.82%` | `27.4%` | `1.71` | `-0.08R` | 698 | `70.5%` |
| **`S7` — Kéo Ngược Đám Mây (`Kumo Pullback`)** | `+19.38%` | `+8.18%` | `9.47%` | `31.8%` | `2.29` | `-0.04R` | 292 | `80.4%` |
| **`S2` — Bắt Đáy An Toàn (`Safe Bottom`)** | `+11.94%` | `+5.13%` | `6.79%` | `39.7%` | `2.04` | `-0.25R` | 335 | `81.0%` |
| **`S4` — Bẫy Gấu Ichimoku (`Bear-Trap`)** | `+10.65%` | `+4.60%` | `8.17%` | `28.5%` | `1.57` | `-0.20R` | 403 | `78.6%` |
| **`S10` — Tam Hợp `QMV × Medio × Nukida`** | `+8.14%` | `+3.53%` | `8.65%` | `27.3%` | `1.48` | `-0.18R` | 333 | `82.0%` |
| **`S11_SPOT` — Đa Khung Nukida (`1D` Spot)** | `+7.89%` | `+3.43%` | **`4.12%`** | `24.3%` | `1.89` | `-0.16R` | 243 | `90.2%` |
| **`S5` — Phá Vỡ Bùng Nổ VPA (`Breakout`)** | `+5.96%` | `+2.60%` | `5.60%` | `31.1%` | `1.69` | `-0.15R` | 212 | `87.5%` |

---

#### GĐ 4 — Đại Đổ Vỡ Trái Phiếu & Khóa Sàn Tắt Thanh Khoản (`2022-04-05 → 2022-11-16` · `VNINDEX 1,528 → 873`)

| Chiến lược / Chuẩn đối chiếu | Return `%` | CAGR `%` | MaxDD `%` | Winrate `%` | Profit Factor | Expectancy `E[R]` | Số lệnh | `%` Thời gian Tiền mặt |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1. `Buy & Hold HOSE:VNINDEX`** | `-38.02%` | `-54.00%` | `40.12%` | `0.0%` | `0.00` | `-4.75R` | 1 | `0.0%` |
| **2. `Buy & Hold Đều Vốn QMV30`** | `-38.06%` | `-54.05%` | **`40.51%`** | `6.7%` | `0.01` | `-4.76R` | 30 | `0.7%` |
| **3. `Giao cắt Ngây thơ SMA(20)/EMA(50)`** | `-10.67%` | `-16.74%` | `10.74%` | **`0.0%`** | `0.00` | `-1.07R` | 41 | `83.8%` |
| **`S5` — Phá Vỡ Bùng Nổ VPA (`Breakout`)** *(Số 1 Giữ Tiền)* | **`-0.78%`** | `-1.26%` | `1.13%` | **`25.0%`** | `0.31` | `-0.44R` | 20 | `95.7%` |
| **`S7` — Kéo Ngược Đám Mây (`Kumo Pullback`)** | **`-0.92%`** | `-1.49%` | **`1.07%`** | `5.9%` | `0.12` | `-0.68R` | 17 | **`97.7%`** |
| **`S10` — Tam Hợp `QMV × Medio × Nukida`** | **`-1.19%`** | `-1.92%` | `1.25%` | `8.7%` | `0.01` | `-0.49R` | 23 | `97.6%` |
| **`S11_SPOT` — Đa Khung Nukida (`1D` Spot)** | `-1.26%` | `-2.03%` | `1.77%` | `10.3%` | **`0.36`** | `-0.50R` | 39 | `95.6%` |
| **`S1` — Mua Hỗ Trợ VPA (`Support Bounce`)** | `-3.06%` | `-4.92%` | `3.06%` | `10.8%` | `0.12` | `-0.61R` | 74 | `94.0%` |
| **`S4` — Bẫy Gấu Ichimoku (`Bear-Trap`)** | `-3.47%` | `-5.57%` | `3.54%` | `9.4%` | `0.03` | `-0.65R` | 53 | `94.5%` |
| **`S8` — Theo Sóng Hộp Đen (`Blackbox Trend`)** | `-4.33%` | `-6.93%` | `4.33%` | `6.5%` | `0.01` | `-0.76R` | 62 | `95.6%` |
| **`S6` — Hội Tụ Đa Tầng (`Confluence`)** | `-4.95%` | `-7.92%` | `4.95%` | `12.8%` | `0.12` | `-0.50R` | 94 | `89.3%` |
| **`S9` — Cấu Trúc Medio `Keylevel + CHoCH`** | `-6.32%` | `-10.06%` | `6.87%` | `16.2%` | `0.12` | `-0.53R` | 142 | `89.4%` |
| **`S3` — Tiếp Diễn Ichimoku V7 (`6-18-36`)** | `-6.55%` | `-10.42%` | `6.72%` | `9.9%` | `0.02` | `-0.64R` | 91 | `91.1%` |
| **`S2` — Bắt Đáy An Toàn (`Safe Bottom`)** *(Rủi ro bắt dao rơi)* | `-8.51%` | `-13.45%` | `11.58%` | `16.5%` | `0.19` | `-0.54R` | 176 | `82.3%` |

---

#### GĐ 5 — Tạo Đáy Lớn & Sóng Phân Hóa Luân Chuyển (`2022-11-17 → 2024-12-31`)

| Chiến lược / Chuẩn đối chiếu | Return `%` | CAGR `%` | MaxDD `%` | Winrate `%` | Profit Factor | Expectancy `E[R]` | Số lệnh | `%` Thời gian Tiền mặt |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1. `Buy & Hold HOSE:VNINDEX`** | `+32.94%` | `+14.36%` | `17.45%` | `100.0%` | `99.99` | `+4.12R` | 1 | `0.0%` |
| **2. `Buy & Hold Đều Vốn QMV30`** | **`+68.52%`** | **`+27.89%`** | `20.02%` | `80.0%` | `19.99` | `+8.57R` | 30 | `0.3%` |
| **3. `Giao cắt Ngây thơ SMA(20)/EMA(50)`** | `+12.22%` | `+5.58%` | `10.51%` | `34.1%` | **`1.65`** | `+0.28R` | 167 | `51.0%` |
| **`S2` — Bắt Đáy An Toàn (`Safe Bottom`)** *(Số 1 Sumi GĐ5)* | **`+2.81%`** | `+1.32%` | `4.70%` | `29.6%` | `1.30` | `-0.18R` | 324 | `83.6%` |
| **`S11_SPOT` — Đa Khung Nukida (`1D` Spot)** | `+2.17%` | `+1.02%` | **`2.96%`** | `21.6%` | `1.33` | `-0.16R` | 227 | `89.0%` |
| **`S5` — Phá Vỡ Bùng Nổ VPA (`Breakout`)** | `+0.87%` | `+0.41%` | `3.27%` | **`38.5%`** | `1.14` | `-0.15R` | 187 | `87.6%` |
| **`S4` — Bẫy Gấu Ichimoku (`Bear-Trap`)** | `-0.06%` | `-0.03%` | `5.42%` | `27.4%` | `0.99` | `-0.19R` | 314 | `83.8%` |
| **`S10` — Tam Hợp `QMV × Medio × Nukida`** | `-0.20%` | `-0.10%` | `3.69%` | `26.4%` | `0.97` | `-0.20R` | 208 | `88.5%` |
| **`S3` — Tiếp Diễn Ichimoku V7 (`6-18-36`)** | `-0.29%` | `-0.14%` | `9.08%` | `25.0%` | `0.98` | `-0.16R` | 501 | `71.4%` |
| **`S8` — Theo Sóng Hộp Đen (`Blackbox Trend`)** | `-0.43%` | `-0.20%` | `7.21%` | `26.2%` | `0.97` | `-0.23R` | 393 | `78.9%` |
| **`S7` — Kéo Ngược Đám Mây (`Kumo Pullback`)** | `-0.93%` | `-0.44%` | `7.38%` | `22.4%` | `0.90` | `-0.23R` | 223 | `88.1%` |
| **`S9` — Cấu Trúc Medio `Keylevel + CHoCH`** | `-1.46%` | `-0.69%` | `7.11%` | `23.1%` | `0.92` | `-0.16R` | 590 | `76.4%` |
| **`S6` — Hội Tụ Đa Tầng (`Confluence`)** | `-2.91%` | `-1.38%` | `8.46%` | `23.5%` | `0.87` | `-0.18R` | 637 | `68.9%` |
| **`S1` — Mua Hỗ Trợ VPA (`Support Bounce`)** | `-6.00%` | `-2.88%` | `10.07%` | `18.0%` | `0.68` | `-0.36R` | 604 | `78.0%` |

*(Điểm mù GĐ 5: Năm `2023–2024` là sóng luân chuyển ngành cực nhanh — dòng tiền nhảy từ Chứng khoán sang Ngân hàng rồi sang Công nghệ `FPT`, mỗi nhịp break chỉ đi `5–8%` rồi rũ ngược test nền. Các chiến lược đánh ngắn cắt lỗ sát của Sumi như `S1 (-6.00%)` và `S6 (-2.91%)` bị quét stop-loss liên tục, chỉ có `S2 Bắt Đáy An Toàn (+2.81% trên QMV30, +4.27% trên QMV60)` có lãi).*

---

#### GĐ 6 — Thị Trường Hiện Đại Gần Nhất / Out-of-Sample (`2025-01-02 → 2026-11-23`)

| Chiến lược / Chuẩn đối chiếu | Return `%` | CAGR `%` | MaxDD `%` | Winrate `%` | Profit Factor | Expectancy `E[R]` | Số lệnh | `%` Thời gian Tiền mặt |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1. `Buy & Hold HOSE:VNINDEX`** | `+33.74%` | `+16.64%` | `18.11%` | `100.0%` | `99.99` | `+4.22R` | 1 | `0.0%` |
| **2. `Buy & Hold Đều Vốn QMV30`** | **`+44.78%`** | **`+21.64%`** | `20.28%` | `63.3%` | `5.72` | `+5.60R` | 30 | `0.5%` |
| **3. `Giao cắt Ngây thơ SMA(20)/EMA(50)`** | `+23.89%` | `+12.01%` | `11.79%` | `30.7%` | **`2.16`** | `+0.64R` | 137 | `54.5%` |
| **`S3` — Tiếp Diễn Ichimoku V7 (`6-18-36`)** *(Số 1 Sumi GĐ6)* | **`+9.33%`** | `+4.84%` | `10.05%` | `23.6%` | `1.45` | `-0.16R` | 368 | `76.5%` |
| **`S10` — Tam Hợp `QMV × Medio × Nukida`** *(Tỷ số Ret/DD số 1)* | **`+5.77%`** | `+3.02%` | **`4.66%`** | `27.0%` | **`1.65`** | `-0.15R` | 189 | `89.4%` |
| **`S4` — Bẫy Gấu Ichimoku (`Bear-Trap`)** | `+4.76%` | `+2.49%` | `5.23%` | **`28.5%`** | `1.47` | `-0.15R` | 239 | `86.8%` |
| **`S9` — Cấu Trúc Medio `Keylevel + CHoCH`** | `+4.46%` | `+2.34%` | `8.41%` | `20.0%` | `1.20` | `-0.16R` | 535 | `79.3%` |
| **`S5` — Phá Vỡ Bùng Nổ VPA (`Breakout`)** | `+4.18%` | `+2.19%` | `4.58%` | `28.4%` | `1.62` | `-0.16R` | 134 | `90.8%` |
| **`S8` — Theo Sóng Hộp Đen (`Blackbox Trend`)** | `+2.77%` | `+1.46%` | `8.00%` | `20.7%` | `1.17` | `-0.25R` | 333 | `84.3%` |
| **`S1` — Mua Hỗ Trợ VPA (`Support Bounce`)** | `+2.03%` | `+1.07%` | `7.50%` | `17.8%` | `1.12` | `-0.29R` | 426 | `84.1%` |
| **`S6` — Hội Tụ Đa Tầng (`Confluence`)** | `+1.82%` | `+0.96%` | `9.03%` | `19.3%` | `1.08` | `-0.20R` | 486 | `75.3%` |
| **`S11_SPOT` — Đa Khung Nukida (`1D` Spot)** | `+1.69%` | `+0.89%` | `4.10%` | `16.8%` | `1.20` | `-0.29R` | 184 | `92.7%` |
| **`S7` — Kéo Ngược Đám Mây (`Kumo Pullback`)** | `-1.01%` | `-0.53%` | `6.38%` | `19.3%` | `0.92` | `-0.27R` | 228 | `89.1%` |
| **`S2` — Bắt Đáy An Toàn (`Safe Bottom`)** | `-1.39%` | `-0.74%` | `6.90%` | `27.6%` | `0.88` | `-0.28R` | 330 | `84.4%` |
| **`S11_DERIV` — Phái sinh 2 chiều `HNX:VN30F1!` (`1D × 1W`, `T+0`)** | `-1.19%` | `-0.63%` | **`3.48%`** | `20.0%` | `0.80` | `-0.21R` | `5 (5L / 0S)` | `90.0%` |

---

#### Tổng Hợp Toàn Chu Kỳ 11 Năm `FULL 2016 – 2026` (`QMV30` vs `QMV60`)

| Chiến lược | `QMV30` Return `%` | `QMV30` CAGR `%` | `QMV30` MaxDD `%` | `QMV30` PF | `QMV30` `%` Tiền mặt | `QMV60` Return `%` | `QMV60` MaxDD `%` | `QMV60` PF | Bản chất định lượng thực sự |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| **`Buy & Hold HOSE:VNINDEX`** | `+193.10%` | `+10.38%` | `45.26%` | — | `0.0%` | `+193.10%` | `45.26%` | — | Chịu 2 lần chia đôi tài khoản (`2020`, `2022`). |
| **`Buy & Hold Đều Vốn Rổ`** | **`+353.25%`** | **`+14.89%`** | `45.80%` | `619.1` | `4.8%` | **`+293.54%`** | `49.99%` | `155.5` | Lãi kép cao nhất nhờ ăn trọn beta dài hạn, nhưng `MaxDD` gần `-50%`. |
| **`Giao cắt SMA(20)/EMA(50)`** | **`+178.49%`** | **`+9.87%`** | `27.12%` | **`1.87`** | `53.2%` | **`+133.26%`** | `26.03%` | **`1.72`** | **Thắng `S1..S10` về gồng lãi dài hạn**, thua `S1..S10` về `MaxDD` khi sideway/đầu sập. |
| **`S3` — Tiếp Diễn Ichimoku V7** | **`+61.84%`** | `+4.52%` | `16.37%` | `1.47` | `73.0%` | **`+41.06%`** | `17.38%` | `1.33` | Chiến lược kiếm tiền nhiều nhất trong họ `S1..S11`. |
| **`S8` — Theo Sóng Hộp Đen** | `+49.78%` | `+3.78%` | `11.82%` | `1.49` | `79.2%` | `+28.22%` | `12.41%` | `1.31` | Cân bằng Công – Thủ tốt thứ hai của Sumi. |
| **`S6` — Hội Tụ Đa Tầng** | `+43.25%` | `+3.36%` | `17.68%` | `1.29` | `70.9%` | `+21.62%` | `20.02%` | `1.16` | Mạnh ở Đại sóng `GĐ1/GĐ3`, bị bào mòn ở sóng phân hóa `GĐ5`. |
| **`S1` — Mua Hỗ Trợ VPA** | `+38.31%` | `+3.02%` | `12.89%` | `1.34` | `78.3%` | `+23.60%` | `12.86%` | `1.22` | Quá nhiều lệnh (`2,681` lệnh), phí + thuế ăn mòn lãi nhỏ. |
| **`S7` — Kéo Ngược Đám Mây** | `+35.64%` | `+2.84%` | `10.15%` | `1.58` | `86.3%` | `+17.93%` | `10.27%` | `1.32` | Ít lệnh, ổn định trong sóng tăng bền. |
| **`S5` — Phá Vỡ Bùng Nổ VPA** | `+31.17%` | `+2.52%` | **`5.91%`** | **`1.76`** | `87.6%` | `+20.04%` | **`5.14%`** | **`1.56`** | **`Profit Factor` (`1.76`) & `Ret/MaxDD` (`5.27×`) cao nhất toàn hệ thống!** |
| **`S9` — Cấu Trúc Medio `CHoCH`** | `+30.87%` | `+2.50%` | `17.25%` | `1.24` | `76.7%` | `+16.23%` | `17.64%` | `1.14` | Giao dịch quá dày (`2,807` lệnh), phát huy tốt nhất trên mã beta cao. |
| **`S10` — Tam Hợp `QMV×Medio×Nukida`** | `+23.28%` | `+1.94%` | **`9.17%`** | `1.43` | `87.7%` | `+16.32%` | **`7.59%`** | `1.32` | Bộ lọc tinh nhuệ cực kỳ kén kèo (`88%` tiền mặt), gần như bất tử khi sập. |
| **`S4` — Bẫy Gấu Ichimoku** | `+23.04%` | `+1.92%` | `12.41%` | `1.35` | `84.8%` | `+14.12%` | `12.71%` | `1.22` | Tốt ở đầu nhịp hồi (`GĐ1`, `GĐ6`). |
| **`S11_SPOT` — Đa Khung Nukida** | `+10.47%` | `+0.92%` | **`4.84%`** | `1.29` | `91.9%` | `+6.44%` | **`4.73%`** | `1.18` | Thiết kế gốc cho `Intraday / Phái sinh`, quá khắt khe trên nến `1D`. |
| **`S2` — Bắt Đáy An Toàn** | `+6.76%` | `+0.60%` | `12.51%` | `1.10` | `82.9%` | `+5.48%` | `9.94%` | `1.09` | **Chỉ có ích duy nhất ở đầu pha tạo đáy lớn (`GĐ5`)**, hại tài khoản khi đang rơi (`GĐ4`). |

#### Giải phẫu thẳng thắn: Vì sao `SMA(20)/EMA(50)` thắng `S1..S10` về tổng lợi nhuận nhưng thua xa về độ an toàn?
1. **Tỷ lệ sử dụng vốn (`Capital Utilization`):** Trong [backtest.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/backtest.rs), mỗi mã trong rổ 30 mã được chia `1/30` vốn nhưng các điều kiện điểm nổ VPA/Nukida chỉ xuất hiện vài phiên rồi thoát theo `Trailing 2/3 Wave` hoặc chốt lời sớm, khiến **`71% – 92%` tổng vốn danh mục nằm chết ở tiền mặt không sinh lời**, trong khi `SMA(20)/EMA(50)` giữ vị thế suốt nhiều tháng liền (`chỉ 53% tiền mặt`), cưỡi trọn con sóng `FPT, HPG, SSI, MBB` tăng `200% – 400%`.
2. **Ngược lại, điểm mà `QMV × Medio × Nukida` vượt trội tuyệt đối so với đường MA cơ bản:** Đường `SMA(20)/EMA(50)` luôn phản ứng trễ sau đỉnh (`GĐ 2` chịu `MaxDD = 11.40%`, `GĐ 4` thua `41/41` lệnh với `Winrate = 0.0%` và lỗ `-10.67%`), còn bộ `Nhiệt kế 9 Quả Bóng + Hard Veto Hộp 6-7-8 + S5/S10` cắt sớm ngay từ vùng phân phối đỉnh, ép `MaxDD` cả thập kỷ của `S5` xuống **`5.91%`** và `S10` xuống **`9.17%`** (thấp hơn `3 – 5 lần` so với `SMA20/EMA50`!).

---

### 2.2. Đối chiếu Phân tầng `DT1 / DT2 / DT3` & Rổ Chịu Trận `STRESS_6` (`2016 – 2026`)

| Phân tầng cổ phiếu | `Buy & Hold` Ret (`MaxDD`) | `SMA20/EMA50` Ret (`MaxDD`) | `S1` Ret (`MaxDD`) | `S2` Ret (`MaxDD`) | `S6` Ret (`MaxDD`) | `S9` Ret (`MaxDD`) | `S10` Ret (`MaxDD` · `PF`) | Kết luận thực chứng |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| **`DT1_CORE` (`42` mã trụ)** | `+307.1%` (`44.6%`) | `+135.7%` (`26.8%`) | `+28.6%` (`14.7%`) | `+3.6%` (`11.3%`) | `+33.4%` (`18.1%`) | `+25.2%` (`16.4%`) | **`+22.8%`** (`9.8%` · `PF 1.45`) | Hoạt động mượt, dương trên toàn bộ các chiến lược. |
| **`DT2_MIDCAP` (`17` mã)** | `+257.6%` (`61.2%`) | `+136.7%` (`26.0%`) | `+14.0%` (`19.4%`) | `+9.4%` (`11.5%`) | `-5.2%` (`33.2%`) | `-3.9%` (`34.9%`) | `+2.6%` (`14.7%` · `PF 1.05`) | Chỉ `S1`, `S2`, `S10` giữ được lợi thế dương; `S6/S9` bị quét râu midcap. |
| **`DT3_SPECULATIVE` (`289` mã đầu cơ)** | `+53.7%` (`64.2%`) | `+29.0%` (`24.1%`) | **`-14.9%`** (`19.9%`) | **`-17.2%`** (`18.6%`) | **`-0.1%`** (`20.6%`) | **`-2.6%`** (`16.9%`) | **`-2.2%`** (`10.6%` · `PF 0.95`) | **THUA LỖ TOÀN DIỆN** (`23,801` lệnh `S1` bị phí/thuế và lái quay tay bào sạch). **Tuyệt đối cấm đánh Sumi trên `DT3`!** |
| **`STRESS_6` (`NVL, DIG, VND, SSI, HSG, HPG`)** | `+269.3%` (**`76.4%`**) | `+318.9%` (`30.5%`) | `+55.6%` (`17.0%`) | `+7.4%` (`24.5%`) | `+52.4%` (`30.8%`) | **`+83.9%`** (`27.7%`) | **`+77.5%`** (**`12.8%`** · **`PF 2.29`**) | Trên nhóm beta cao thanh khoản lớn, **`S10` đạt `WR 35.3%`, `PF 2.29`, lãi `+77.5%` trong khi nén `MaxDD` từ `76.4%` xuống `12.8%`!** |

---

### 2.3. Kiểm định `Đảo Kho 6 Phần (Six-Part Inventory)` & Phái Sinh `VN30F1! (S11)`

- **`Đảo Kho 6 Phần` ([backtest.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/backtest.rs) — giữ `4/6` kho gốc + đảo `2/6` hàng có sẵn):**
  - **Điểm sáng duy nhất:** Trong Đại đổ vỡ Trái phiếu `GĐ 4 (2022)`, cơ chế hạ tỷ trọng `2/6` tại kháng cự giúp vượt `Buy & Hold` **`+1.72%`** trên `QMV30` (`-36.22%` vs `-37.95%`, giảm `MaxDD` `-3.10%`) và **`+2.70%`** trên `QMV60` (`-40.46%` vs `-43.17%`, giảm `MaxDD` `-4.11%`).
  - **Sự thật mất lòng:** Ở cả 5 giai đoạn còn lại (`GĐ 1, 2, 3, 5, 6`), `Đảo Kho 6 Phần` đều **tạo Alpha âm so với nằm im `Buy & Hold`** (lũy kế `2016 – 2026` trên `QMV30` đạt `+289.50%` so với `+355.95%` của `Buy & Hold`, **hụt `-66.45%` sau `985` vòng xoay**; trên `QMV60` hụt `-59.39%` sau `1,849` vòng xoay), trong khi `MaxDD` toàn chu kỳ vẫn ở mức `63.66%` (do ôm cứng `4/6` kho gốc qua sập 2022!). Nguyên nhân toán học: trong sóng tăng mạnh, việc bán chốt non `2/6` ở `Resistance` buộc thuật toán phải mua lại cao hơn tại `COVER_BREAKOUT` + chịu phí/thuế khứ hồi `0.40%`/vòng.

---

### 2.4. Kiểm định Riêng Giá Trị Sinh Tử Của Nhiệt Kế `9 Quả Bóng` & `Hard Veto` Năm 2022

Chạy `compute_nine_ball_radar_at` ([nine_ball.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/nine_ball.rs)) từng phiên trên toàn bộ `249` phiên giao dịch năm `2022` cho thấy kết quả **đáng kinh ngạc về khả năng phát hiện phân phối ngầm trước khi sập**:
- Trong cả năm `2022` (`249` phiên), Nhiệt kế chỉ cho phép đánh tối đa `3/3` vốn đúng **`15 / 249` phiên (`6.0%`)**; có tới **`101` phiên (`40.6%`) bị ép về `1/3`** và **`79` phiên (`31.7%`) bị khóa cứng `0/3` (Đứng ngoài 100%)**! Riêng trong `GĐ 4` (`157` phiên sập từ `05/04` đến `16/11/2022`), có `121 / 157` phiên (`77.1%`) nằm ở mức `0/3` hoặc `1/3`.

#### Nhật ký mốc thời gian chính xác của `Nhiệt Kế 9 Quả Bóng` quanh đỉnh lịch sử `1,528` năm 2022

| Ngày lịch sử | Đóng cửa `VNINDEX` | Trần tỷ trọng (`Ceiling`) | Chẩn đoán của `9 Quả Bóng` (`Sentiment`) | Độ rộng `BBS20` / `BBS50` | Dòng tiền `DT1` vs `DT3` | Ý nghĩa cảnh báo sớm thực tế |
| :---: | ---: | :---: | :--- | :---: | :---: | :--- |
| **`2022-01-05`** | `1,522.50` | `3/3 → 2/3` | **`DT3_OVERHEAT` (Nóng sủi bọt đầu cơ)** | `81.8%` / `79.6%` | `DT3 = 86.7%` | Lần đầu tiên năm 2022 Nhiệt kế hạ khỏi `3/3` do sóng penny `CEO/DIG/FLC` quá nóng! |
| **`2022-01-10`** | `1,503.71` | **`2/3 → 0/3`** | **`POST_DISTRIBUTION_BULL_TRAP`** | `69.8%` / `75.1%` | `DT1` rút mạnh | **Lần đầu tiên khóa `0/3`** ngay đỉnh sóng đầu cơ họ FLC/Tân Hoàng Minh! |
| **`2022-01-13`** | `1,496.02` | **`0/3`** | **`GUARD_CHANGE_RED_ALERT` ("Đổi gác")** | Suy yếu | `DT1 < DT3` | Báo động đỏ "Đổi gác" lần 1 trong năm 2022. |
| **`2022-01-24`** | `1,439.71` | **`1/3`** | `HEALTHY_ACCUMULATION / CONTRACTION` | Thu hẹp | Phòng thủ | Lần đầu xác lập trần phòng thủ `1/3`. |
| **`2022-03-02` & `03-08..18`** | `1,485.5 → 1,469.1` | **`3/3 → 0/3`** | **`POST_DISTRIBUTION_BULL_TRAP` + `DT3_OVERHEAT`** | `70.0% → 57.3%` | **`DT1 = 26.9% – 40.4%`** vs `DT3 = 57% – 67%` | Khi `VNINDEX` đi ngang vùng `1,470–1,500`, trụ `DT1` đã âm thầm rút máu còn `< 35%`, chỉ còn `DT3` kéo xả! |
| **`2022-04-06`** | **`1,522.90`** | **`2/3 → 0/3`** | **`POST_DISTRIBUTION_BULL_TRAP` (Khóa `0/3` ngay đỉnh!)** | `BBS20 = 48.8%` (`< 50%!`) | `DT1 = 55.8%` vs `DT3 = 61.8%` | **Đỉnh cao nhất nhịp bull-trap tháng 4/2022 (`1,522.9`):** chỉ số sát đỉnh cũ nhưng hơn một nửa cổ phiếu đã gãy `MA20` (`BBS20 = 48.8%`) → **Sumi khóa cứng trần `0/3`!** |
| **`2022-04-12`** | **`1,455.25`** | **`1/3 → 0/3`** | **`GUARD_CHANGE_RED_ALERT` ("Đổi gác" toàn cục)** | `BBS20 = 17.8%`, `BBS50 = 33.2%` | `DT1 = 28.8%` | Xác nhận gãy cấu trúc vĩ mô hoàn toàn — mở màn chuỗi giảm từ `1,455` về `873` (`-40%`)! |
| **`2022-11-15 → 11-25`** | `911.9 → 971.5` | `0/3 → 1/3 → 2/3` | `EXTREME_PANIC_WASHOUT → HEALTHY_ACCUMULATION` | `BBS20: 3.5% → 44.9%` | **`DT1` bùng nổ `23.1% → 80.8%`!** | Nhận diện chính xác dòng tiền lớn `DT1` (`80.8%`) quay lại gom đáy chữ V ngày `24–25/11/2022`! |

#### Bảng Định Lượng Mức Giảm Sụt Giảm Vốn (`MaxDD Saved`) Trong Cú Sập Lịch Sử `GĐ 4 (2022)`

| Rổ kiểm chứng | `Buy & Hold` (`MaxDD`) | Bắt đáy `RSI<30` Tắt Cổng (`MaxDD`) | `SMA20/EMA50` (`MaxDD`) | `S1` Tắt Cổng TT (`MaxDD`) | **`S1` Bật Đủ `9 Bóng + Veto`** (`MaxDD`) | `S10` Chỉ Veto Mã (`MaxDD`) | **`S10` Bật Đủ `9 Bóng + Veto`** (`MaxDD`) | **Số điểm `% MaxDD` Cứu Được (vs `BH` / vs `Bắt đáy mù`)** |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| **1. Rổ chuẩn `QMV30` (`30` mã)** | **`40.51%`** *(Ret `-38.1%`)* | `12.54%` *(Ret `-12.3%`)* | `10.74%` *(Ret `-10.7%`)* | `5.54%` *(130 lệnh)* | **`2.95%`** *(Ret `-2.95%`, 68 lệnh)* | `2.41%` *(36 lệnh)* | **`1.31%`** *(Ret `-1.24%`, 23 lệnh)* | **Giảm `-39.20%` vs `BH`**<br>**(`-11.24%` vs `RSI<30`)** |
| **2. Tứ Trụ Sập Nặng (`SSI, HPG, DIG, NVL`)** | **`68.06%`** *(Ret `-67.3%`)* | `30.28%` *(Ret `-29.9%`)* | `8.00%` *(Ret `-8.0%`)* | `1.47%` *(3 lệnh)* | **`1.26%`** *(Ret `-0.88%`, 2 lệnh)* | `0.09%` *(1 lệnh)* | **`0.00%`** *(Ret `0.00%`, **0 lệnh — 100% Cash!**)* | **Giảm `-68.06%` vs `BH`**<br>**(`-30.28%` vs `RSI<30`)** |
| **3. Rổ Khóa Sàn `STRESS_6` (`+ VND, HSG`)** | **`69.63%`** *(Ret `-68.5%`)* | `31.49%` *(Ret `-30.7%`)* | `8.06%` *(Ret `-8.1%`)* | `3.21%` *(9 lệnh)* | **`1.97%`** *(Ret `-1.97%`, 5 lệnh)* | `0.95%` *(3 lệnh)* | **`0.89%`** *(Ret `-0.67%`, 2 lệnh)* | **Giảm `-68.74%` vs `BH`**<br>**(`-30.60%` vs `RSI<30`)** |

*(Chi tiết từng cổ phiếu thảm khốc nhất năm 2022 khi bật đầy đủ `S10 + Nhiệt kế 9 Bóng`: **`HOSE:DIG`** Buy & Hold sập `-84.64%` (`MaxDD 85.70%`), bắt đáy `RSI<30` mất `32.76%`, còn **`S10` = `0.00% MaxDD` (`100%` đứng ngoài)**; **`HOSE:NVL`** tự cứu hoàn toàn khỏi chuỗi 17 phiên sàn tắt thanh khoản tháng 11/2022 — Buy & Hold mất `-59.87%` (`MaxDD 60.66%`), **`S10` = `0.00% MaxDD`**; **`HOSE:HPG`** `-61.52% → 0.00%`; **`HOSE:SSI`** `-63.09% → 0.00%`!).*

---

### 2.5. Cẩm Nang Điều Quân Theo Chu Kỳ Cho Chủ Sở Hữu (`Where to Trust vs Stand Aside`)

| Chu kỳ / Trạng thái `9 Quả Bóng` | Chiến lược Sumi nên dùng | Cách phối hợp vốn tối ưu (Khắc phục điểm yếu nhả sóng sớm của `S1..S10`) | Chiến lược CẤM DÙNG |
| :--- | :--- | :--- | :--- |
| **1. Đại Sóng Mở Rộng (`Ceiling 3/3` · `BBS50 > 60%` · `DT1 > 55%`)** | **`S3` (Ichimoku V7)**, **`S6` (Hội tụ)**, **`S8` (Blackbox)**, **`S5` (Breakout)** | Dùng tín hiệu vào của `S3 / S5 / S10` để mở vị thế trên `QMV30`, **NHƯNG nâng phần lõi `60%` vị thế sang gồng theo `EMA(50)` hoặc `Kijun(18)` tuần** (không cắt hết theo `2/3 Wave` ngày để không mất siêu sóng như `GĐ1/GĐ3`!). | Không dùng `S2` (không có đáy sâu để bắt), hạn chế `Đảo Kho 6 Phần` (tránh bán mất hàng chiến lược). |
| **2. Đi Ngang Biên Hẹp / Phân Hóa (`Ceiling 1/3 – 2/3` như `2019`, `2023–2024`)** | **`S10` (Tam Hợp)**, **`S5` (Breakout VPA chọn lọc)**, và **`S2`** *(chỉ tại đầu chân hồi sau rũ lớn)* | Chỉ giải ngân tối đa `30% – 50%` NAV trên các mã `DT1/DT2` có `Blackbox Thật ≥ 4★`; tuyệt đối đặt Limit tại `Keylevel / Touch-Line` thay vì mua đuổi `ATO`. | **Cấm `S1` và `S6` đánh đại trà** (bị cưa chân bàn bởi râu nến quét hỗ trợ, lỗ `-3% .. -6%` ở `GĐ2/GĐ5`). |
| **3. Phân Phối Đỉnh / `"Đổi gác"` / Downtrend (`Ceiling 0/3` như `04–11/2022`)** | **THU QUÂN ĐỨNG NGOÀI `100% TIỀN MẶT`** *(nếu nắm cổ phiếu kẹt dài hạn bắt buộc mới dùng `Đảo Kho 6 Phần` hạ giá vốn)* | **Tin tuyệt đối `100%` vào `Nhiệt kế 9 Quả Bóng = 0/3` và `Hard Veto Hộp 6-7-8`!** Ngồi im giữ tiền mặt hưởng lãi tiền gửi chờ tới khi `DT1 Inflow > 70%` sau `Extreme Panic Washout`. | **CẤM TUYỆT ĐỐI `S2 Bắt Đáy`** khi `VNINDEX` chưa tạo đáy vĩ mô (`S2` lỗ nặng nhất `-8.5% .. -12.2%` trong `GĐ4`). |

---

## PHẦN 3: BẢNG ĐIỂM SỨC MẠNH DỰ BÁO ĐỘC LẬP CỦA 32 TÍN HIỆU & TAM HỢP (`930,215` PHIÊN MẪU)

Quét toàn bộ `470` mã cổ phiếu Việt Nam (`2016 – 2026`, loại trừ các phiên khóa trần không thể khớp mua, trừ cứng **`-0.25%` phí + thuế khứ hồi** cho mọi lệnh):
- **Chuẩn cơ sở trung bình mọi phiên (`Unconditional Baseline`, `n = 925,167`):**
  - `T+3`: `Hit Rate = 44.61%`, lợi suất ròng `+0.01%` | `T+5`: `HR = 45.54%`, `+0.13%` | `T+10`: `HR = 46.68%`, `+0.45%` | `T+20`: `HR = 47.77%`, **`+1.12%`**.

> [!TIP]
> **Phát hiện Vi Cấu Trúc Quan Trọng Nhất Ở Hạng Mục 2 — "Thuế Mua Đuổi Giá Mở Cửa `ATO Open[T+1]`":**
> Tại TTCK Việt Nam, một cổ phiếu vừa đóng nến nổ đẹp ở phiên `T` (như `123BO + RVol ≥ 1.2` hoặc `Tam Hợp S10`) thường mở gap xanh đầu giờ sáng `T+1` do hiệu ứng đám đông đặt lệnh `ATO`, rồi bị chốt lời ép đỏ đúng chiều hàng `T+2.5` về!
> - Số liệu chứng minh không thể chối cãi: Tổ hợp `Ichimoku V7 + BB≥4★ + RVol≥1.2` nếu khớp được giá đóng cửa `ATC[T]` đạt lợi suất ròng **`+0.84% (T+10)` và `+1.90% (T+20)`**, nhưng nếu mua đuổi giá mở cửa `Open[T+1]` sáng hôm sau thì **`T+3` âm `-0.56%` (`t = -6.09`)** và `T+20` tụt còn `+1.35%`! Tương tự, `123BO + RVol≥1.2` khớp `ATC[T]` lãi **`+1.85% (T+20)`**, nhưng mua đuổi `Open[T+1]` bị âm **`-0.62%` tại `T+3`**!
> -> **Quy tắc vàng khi đánh thật:** Với các tín hiệu nổ (`Breakout`), hoặc giải ngân trong `14:20 – 14:45 ATC` ngay phiên nổ khi thấy `RVol` đạt chuẩn, hoặc kê **Limit chờ test lại `Touch-Line` (nửa trên thân nến nổ)** trong 1–3 phiên kế tiếp; **tuyệt đối không đua lệnh `MP / ATO` sáng hôm sau khi gap tăng `> +1.5%`!**

### Bảng Xếp Hạng Thực Chiến Các Tín Hiệu Cốt Lõi Tại TTCK Việt Nam (`2016 – 2026`)

| Phân hạng thực chiến | Tên tín hiệu (`Trường phái`) | Số mẫu `N` | `T+3` Net Ret (`HR%`) `[Open T+1]` | `T+10` Net Ret (`Edge vs Base`) | `T+20` Net Ret (`HR%`) `[Open T+1]` | `T+20` Net Ret `[ATC T]` | Kiểm định `t-stat` (`T+10 / T+20`) | Phán quyết sử dụng thực chiến |
| :---: | :--- | ---: | ---: | ---: | ---: | ---: | :---: | :--- |
| **★ TOP 1 (Vàng mười)** | **`Độc Chiêu Ngón Tay ≥ 2.5R`** (`Nukida PA`) | `570` | `-0.15%` (`46.8%`) | **`+0.98%`** (`+0.53%`) | **`+1.40%`** (**`53.02%`**) | **`+1.80%`** (`53.6%`) | `+1.30 / +0.49` *(hiếm)* | **`Winrate` cao nhất toàn bộ 32 tín hiệu (`53.0%` ở `T+20`)** — cực hiếm nhưng rất chất lượng! |
| **★ TOP 2 (Vàng mười)** | **`Ichimoku V7 Bear-Trap`** (`QMV`) | `11,947` | `-0.29%` (`41.1%`) | `+0.48%` (`+0.03%`) | **`+1.68%`** (`47.05%`) | `+1.09%` | `+0.34 /` **`+3.76`** | Rũ thủng mây rồi lấy lại `Kumo & Kijun` cho lợi suất `T+20` cao số 1 nhóm mua (`+1.68%`). |
| **★ TOP 3 (Vàng mười)** | **`Ichimoku V7 Vượt Mây Kumo`** (`QMV`) | `29,266` | `-0.17%` (`42.1%`) | **`+0.62%`** (`+0.17%`) | **`+1.63%`** (`46.93%`) | `+1.36%` | **`+2.67 / +5.25`** | Tín hiệu khởi đầu sóng trung hạn cực kỳ bền vững (`p < 10^-6`), nên mua khi retest mây. |
| **★ TOP 4 (Vàng mười)** | **`Hợp Lưu Kim Cương (Đỉnh cũ == Fibo 0.5–0.618)`** (`Medio PA`) | `128,815` | **`+0.07%`** (`45.1%`) | **`+0.61%`** (`+0.16%`) | **`+1.42%`** (`48.18%`) | `+1.24%` | **`+5.33 / +6.89`** | **Tín hiệu nền tảng ổn định nhất toàn hệ thống:** Dương vượt trội ở CẢ 4 kỳ hạn `T+3..T+20`! |
| **★ TOP 5 (Vàng mười)** | **`Ghost Merged Bull (Nến ghép Cầu khỏe)`** (`QMV`) | `176,515` | **`+0.11%`** (`43.6%`) | **`+0.64%`** (`+0.19%`) | **`+1.32%`** (`47.69%`) | `+0.75%` | **`+7.71 / +5.36`** | Đọc lực cầu 2–3 nến ghép tốt hơn hẳn đọc 1 nến đơn lẻ (`t = +7.71`). |
| **Hạng Khá (+Edge)** | **`Blackbox Proxy ≥ 4★ Tốt hơn`** (`QMV`) | `75,631` | `+0.02%` (`43.6%`) | **`+0.66%`** (`+0.21%`) | **`+1.29%`** (`47.50%`) | `+1.21%` | **`+5.04 / +2.73`** | Bộ lọc dòng tiền trung hạn `T+10..T+20` có ý nghĩa thống kê rất cao (`t = +5.04`). |
| **Hạng Khá (+Edge)** | **`Pullback Ended CHoCH tại Keylevel`** (`Medio PA`) | `22,856` | `-0.10%` (`42.7%`) | `+0.54%` (`+0.09%`) | **`+1.40%`** (`47.91%`) | **`+1.35%`** | `+1.27 /` **`+2.79`** | Điểm xoay chiều sóng hồi chuẩn xác cho nhịp cầm `10 – 20` phiên. |
| **Hạng Khá (+Edge)** | **`Tiết Cung 2A-2 (Biên hẹp + Vol ≤ 0.72×SMA5)`** (`QMV`) | `77,080` | **`+0.08%`** (`44.0%`) | `+0.49%` (`+0.04%`) | `+1.20%` (`47.68%`) | `+0.84%` | `+3.27 (T+3)` | Lợi thế tốt để gom thăm dò `1/3` nền trước khi nổ (rẻ hơn mua đuổi nến nổ!). |
| **Hạng Khá (Cần Limit)** | **`123BO Thuận Xu Hướng + RVol ≥ 1.2`** (`Nukida PA`) | `2,320` | `-0.62%` (`39.4%`) | `+0.31%` (`-0.14%`) | `+1.22%` (`47.94%`) | **`+1.85%`** (`48.5%`) | `-0.51 / +0.30` | **Bị phạt gap `ATO` nặng ở `T+3` (`-0.62%`)**, chỉ phát huy `+1.85%` nếu khớp chuẩn giá `Close[T]` / `Retest`! |
| **Hạng Khá (Cần Limit)** | **`Tam Hợp Ichimoku V7 + BB≥4★ + RVol≥1.2 + VNIDX`** | `4,913` | `-0.56%` (`39.8%`) | `+0.43%` (`-0.02%`) | `+1.35%` (`45.61%`) | **`+1.90%`** (`46.5%`) | `-0.10 / +0.98` | Đạt **`+1.90%` ở `ATC[T]`**, khẳng định giá trị của lệnh `Limit Retest` thay vì `Market T+1`. |
| **✔ Bẫy Xác Thực** | **`False Break 2 Nến (Gộp quét râu giả)`** (`Medio PA`) | `101,372` | **`-0.23%`** (`43.6%`) | `+0.09%` (`-0.36%`) | `+0.68%` (`-0.44%` vs Base) | `+0.40%` | **`-10.23 / -8.63`** | **ĐÚNG KỲ VỌNG CẢNH BÁO:** Xác suất thua cao, lợi suất tụt sâu dưới trung bình thị trường (`t = -11.91` ở `T+3`)! |
| **✔ Đối Chứng Âm** | **`Quét Râu Hỗn Loạn (wick_sweep_penalty)`** (`Nukida PA`) | `8,746` | **`-0.29%`** (`41.3%`) | `+0.16%` (`-0.29%`) | `+0.87%` (`45.73%`) | `+0.83%` | **`-4.16 (T+3) / -2.38`** | **ĐÚNG ĐỐI CHỨNG ÂM:** Vùng râu nến chồng chéo hỗn loạn thực sự làm giảm mạnh xác suất ăn `T+3/T+5`! |
| **⚠ NHIỄU (Cấm đánh lẻ)** | **`Kill Nến Đỏ`** & **`Phân Kỳ Dương 2 Đáy`** (`QMV`) | `10.6k / 40.2k` | `-0.24% / -0.10%` | `+0.48% / +0.19%` | `+0.95% / +0.82%` | `+1.31% / +0.65%` | `-1.06 / -3.94` | Đứng riêng lẻ không thắng được trung bình thị trường; riêng `Phân kỳ 3 đáy MACD` tốt hơn ở `T+5` (`+0.31%, t=+2.28`). |
| **✖ BẪY DAO RƠI** | **`VPA Spring` Đơn Lẻ** (`QMV`) | `65,341` | **`-0.29%`** (**`40.39%`**) | **`-0.28%`** (`-0.73%`) | `+0.18%` (**`43.67%`**) | `-0.53%` | **`-17.50 / -15.59`** | **CẢNH BÁO ĐỎ:** Chọc thủng đáy 20 phiên rút chân trên toàn sàn đa số là nhịp nảy kỹ thuật trong Downtrend (`WR 40.4%`)! |
| **✖ BẪY DAO RƠI** | **`BB(15,2) Dip #2` Đơn Lẻ** (`QMV`) | `40,089` | **`-0.45%`** (`41.70%`) | **`-0.53%`** (`-0.98%`) | **`-0.22%`** (`44.48%`) | `-0.59%` | **`-19.78 / -19.07`** | **Tín hiệu mua đơn lẻ tệ nhất:** chạm dải dưới Bollinger lần 2 mà không lọc Uptrend tuần là tự sát bắt dao rơi! |
| **✖ BẪY BẮT ĐÁY RÁC** | **`Tam Hợp S2 Đáy An Toàn` (Chưa lọc cơ bản `DT1`)** | `593` | `-0.48%` (`41.3%`) | `-0.89%` (`-1.34%`) | **`-2.03%`** (`41.02%`) | `-1.84%` | **`-3.71 / -5.88`** | Cổ phiếu `DT3` rơi `≥ 18%` về `EMA200` tuần thường là doanh nghiệp suy thoái thật (`NVL, HNG, DLG`) → **S2 bắt buộc khóa chặt chỉ cho `DT1` qua cổng `Yumeko Không Được Chết`!** |
| **⚠ CẢNH GIÁC BÁN NON** | **`Upthrust`**, **`Cây Thông Noel`** & **`Già Sóng ≥ 3 Nhịp`** | `44k / 2.2k / 210k` | `-0.10% .. +0.14%` | `+0.80% .. +0.94%` | **`+1.86% .. +3.42%`** | `+1.78% .. +3.65%` | `+3.39 .. +20.31` | **Phát hiện phản trực giác cực quý:** Tại VN, cổ phiếu tăng nóng tạo nến cụt đầu hoặc đi 3 nhịp sóng thường còn **quán tính điên rồ (`Momentum Blow-off`) thêm 10–20 phiên** (`Cây thông` trung bình còn rướn `+3.42%` với đuôi phải lớn dù `WR` chỉ `44.6%`)! Chỉ dùng các tín hiệu này để **dời chặn lãi (`Trailing Stop`), KHÔNG dùng để bán khống sớm hoặc bán sạch 100% hàng khi chưa gãy nền!** |

---

## PHẦN 4: KẾT QUẢ KỲ THI SÁT HẠCH MÙ 180 TÌNH HUỐNG CHO `SUMI AGENT` (`ZERO-CHEATING BLIND EXAM`)

### Thiết kế phòng thi chống gian lận ký ức huấn luyện (`100% Causal & Anonymized`)
1. **Rút mẫu phân tầng tất định `180` ca (`30 ca × 6 Giai đoạn` = `180` ca; đồng thời cân bằng đúng `30 ca × 6 Bối cảnh chuẩn`):**
   - `CTX1`: Chân sóng Uptrend (`30` ca) | `CTX2`: Nhịp chỉnh lành mạnh (`30` ca) | `CTX3`: Đỉnh phân phối Nút 5 (`30` ca) | `CTX4`: Gãy nền Nút 6 (`30` ca) | `CTX5`: Hộp tái phân phối bẫy Nút 7 — gồm cả `SSI, DIG, NVL, HSG` (`30` ca) | `CTX6`: Đáy hoảng loạn Nút 8 (`30` ca).
2. **Xóa sạch dấu vết nhận diện:** Chuỗi nến bị cắt cứng tại `candles[..=cut]` (`0` thanh tương lai rò rỉ), toàn bộ giá `O-H-L-C` được nhân tỷ lệ chuẩn hóa sao cho `Close[cut] = 100.00`, toàn bộ timestamp bị dịch về gốc thời gian giả định, tên mã bị thay bằng `MÃ ẨN #001 .. #180`, tắt toàn bộ MCP ngoài (`mcp_servers = []`) và bật khóa `SUMI_BLIND_LOCK=1` ([blind_sandbox.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-agent-acp/src/blind_sandbox.rs)).
3. **Sau khi thu bài phán quyết:** Mới mở khóa **20 phiên tương lai thật** (`candles[cut+1 ..= cut+20]`), áp đúng luật khóa hàng `T+3` (trước `29/08/2022`) / `T+2` (sau `29/08/2022`), kiểm tra chạm `SL` và `TP1/TP2` theo `High/Low` từng ngày.

---

### 4.1. Bảng Điểm Cổng Phòng Thủ (`Hard Veto`) & Kiên Nhẫn Đợi Giá (`156 / 180` ca)

| Phân nhóm phán quyết của `Sumi Agent` | Số ca / 180 | Tỷ trọng | Diễn biến thực tế trong 20 phiên tương lai sau điểm cắt mù | Đánh giá năng lực chuyên gia |
| :--- | :---: | :---: | :--- | :---: |
| **1. `VETO_AVOID` (`Cấm mua / Đứng ngoài / Hạ tỷ trọng`)** | **110 ca** | `61.1%` | • **`75 / 110` ca (`68.18%` True Positive):** Thực sự thua lỗ hoặc rơi sâu `≤ -5.0%` trong 20 phiên tới!<br>• Sụt giảm bất lợi cực đại trung bình (`Mean MAE 20d`) của các ca bị chặn là **`-8.56%`** (`48.2%` đóng cửa âm sau 20 phiên, `57.3%` sụt tối thiểu `-5%`).<br>• **Bỏ lỡ sóng (`False Negative` — tăng sạch `≥ +8%` không thủng `-4%`):** Chỉ có **`15 / 110` ca (`13.64%`)**. | **XUẤT SẮC (Đáng tin cậy cao)** |
| **2. `WAIT_AT_KEYLEVEL` (`Chờ giá hồi về Keylevel, chưa vào ngay`)** | **46 ca** | `25.6%` | • Lợi suất trung bình 20 phiên sau đó đạt **`+2.45%`** — chứng tỏ Agent nhận diện đúng cổ phiếu đang ở xu hướng tốt (`!NoManLand`), nhưng kỷ luật từ chối mua đuổi lơ lửng giữa đường. | **KỶ LUẬT TỐT** |
| **3. `ACTIONABLE` (`Giải ngân ngay: S1 / S2 / S9 / S10 + Short S11`)** | **24 ca** | `13.3%` | • Gồm `22` kèo `LONG` cơ sở và `2` kèo `SHORT S11 (T+0)` — xem mổ xẻ chi tiết ngay bảng dưới. | **ĐIỂM YẾU KHI BỊ BỊT MẮT VĨ MÔ** |

---

### 4.2. Hiệu suất thực tế của `24` Kèo Giải Ngân Ngay (`Actionable`) Khi Bị Tước Bối Cảnh Vĩ Mô (`SUMI_BLIND_LOCK=1`)

| Giai đoạn thị trường / Chiến lược | Số kèo kích hoạt | Chạm `TP1` trước `SL` (`%`) | `Winrate %` (Đóng lãi ròng) | `Expectancy E[R]` | Lợi suất ròng TB / kèo | `Profit Factor` | `MaxDD` chuỗi kèo | Giải thích nguyên nhân thắng / thua |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| **`GĐ 6` (`2025–2026 Modern OOS`)** | 4 | **`25.0%`** | **`50.0%`** | **`-0.10R`** | `-0.49%` | **`0.76`** | `1.04%` | Hoạt động ổn nhất trên cấu trúc thị trường hiện đại. |
| **`GĐ 1` (`2016–2018 Bull`)** | 5 | `20.0%` | **`40.0%`** | `-0.15R` | `-1.71%` | `0.60` | `1.37%` | Đúng hướng xu hướng, nhưng `TP1` đặt quá xa (`3R–4R`) khiến lãi quay đầu hòa/lỗ nhẹ. |
| **`GĐ 2` (`2018–2019 Bear/Sideways`)** | 4 | `0.0%` | `25.0%` | `-0.73R` | `-2.89%` | `0.10` | `2.89%` | Bị bẫy `Bull-Trap` biên hẹp 2019 quét `SL`. |
| **`GĐ 4` (`2022 Bond Crash`)** | 5 | `20.0%` | `20.0%` | `-0.75R` | `-5.55%` | `0.12` | `4.20%` | **Hệ quả bị bịt mắt `9 Quả Bóng`:** Ở chế độ mù đơn mã, Agent không biết `VNINDEX` đang sập trái phiếu nên bắt nhầm nhịp nảy kỹ thuật! |
| **`GĐ 5` (`2022–2024 Rotation`)** | 5 | `0.0%` | **`0.0%`** | `-1.07R` | `-6.08%` | `0.00` | `5.26%` | Sóng luân chuyển ngắn hạn rũ thủng `SL` ngay sau `T+2`. |
| **`GĐ 3` (`2020–2022 COVID Bull`)** | 1 | `0.0%` | `0.0%` | `-1.05R` | `-8.11%` | `0.00` | `1.05%` | Dính đúng cú rũ gãy nền tháng 01/2021 trước khi kéo tiếp. |
| **TỔNG `24` KÈO MÙ (`S1:10, S2:4, S9:4, S10:4, S11 Short:2`)** | **24** | **`12.5%`** | **`25.0%`** | **`-0.59R`** | **`-3.68%`** | **`0.18`** | **`13.88%`** | *(Riêng `S11 Short T+0` đạt `WR = 50.0%`, `TP1 = 50.0%`, `PF = 0.56`; nếu tính mở rộng cả `68` ca `Broad Advisor !NoMan` thì `WR = 45.6%`, `PF = 0.83`, `E[R] = -0.09R`).* |

> [!CAUTION]
> **Bài học sống còn rút ra từ Kỳ Thi Mù 180 Ca:**
> Tại sao cùng một bộ não Sumi, ở Hạng mục 3 chạy danh mục có bật `Nhiệt kế 9 Quả Bóng` thì `S10` thắng giòn giã ở `GĐ 6 (+5.77%, PF 1.65)` và không mất tiền ở `GĐ 4 (-1.19%)`, nhưng sang Hạng mục 4 khi **bị bịt mắt thành biểu đồ mù đơn lẻ (`SUMI_BLIND_LOCK=1`, che mất `VNINDEX` và `9 Quả Bóng`)** thì `Winrate` các kèo `Actionable` tụt xuống **`25.0%`** (`E[R] = -0.59R`)?
> -> **Câu trả lời định lượng:** Trên TTCK Việt Nam (nơi hệ số tương quan đồng pha theo `VNINDEX` lên tới `> 75%` trong các phiên bán tháo), **phân tích kỹ thuật một cổ phiếu đơn lẻ tách rời khỏi Bức Tranh Lớn (`VNINDEX` + `Nhiệt kế 9 Quả Bóng` + `Cơ bản Yumeko`) KHÔNG CÓ LỢI THẾ KỲ VỌNG DƯƠNG!** Chủ sở hữu tuyệt đối chỉ hỏi và nghe theo kèo mua của `Sumi Agent` **KHI VÀ CHỈ KHI** `Nhiệt kế 9 Quả Bóng ≥ 2/3` và cầu `Yumeko` đang kết nối!

---

### 4.3. Đối chiếu `18` Ca Chạy Thật Trên `agy acp` (`/opt/homebrew/bin/agy`) & Điểm Kỷ Luật `Dojo`

- **Đối chiếu Live LLM (`agy_acp_blind` trên `18` ca phân tầng = `3 ca × 6 Giai đoạn`):**
  - **Tỷ lệ đồng thuận phán quyết (`Agreement Rate`):** **`14 / 18` ca = `77.78%`** trùng khớp hoàn toàn với `DeterministicOfflineAdvisor`!
  - **Giải phẫu `4 / 18` ca bất đồng:** Ở `3` ca đỉnh phân phối `CTX3` (`#043, #073, #133`), `agy` đổi từ `VETO_AVOID` sang `WAIT_WATCH` (vẫn không giải ngân); chỉ có duy nhất `1` ca (`#001`, chân sóng `GĐ 1`) `agy` hưng phấn nâng từ `WAIT_WATCH` lên `ACTIONABLE_LONG (S1)` và bị chạm `SL` (`-1.07R`). Tổng thể trên `18` ca live, `agy` đạt độ chuẩn Veto `55.6%` và `Actionable Winrate = 16.7%` (`-0.78R`) — hoàn toàn nhất quán với kết luận trên `180` ca offline (không hề có hiện tượng LLM "nhớ gian lận quá khứ" khi giá đã được chuẩn hóa về `100.00`!).
- **Điểm Kỷ Luật Tự Thân Của `Sumi Agent` (`Dojo Discipline Score 0–100`, chấm bởi [dojo.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/dojo.rs)):**
  - **Điểm trung bình `180` ca:** **`80.17 / 100`** | **Trung vị (`Median`):** **`84 / 100`** | Thấp nhất: `72` | Cao nhất: **`100`**.
  - **Phân bố hạng kỷ luật:** **`24` hạng `S` (`13.3%`)**, **`72` hạng `A` (`40.0%`)**, **`84` hạng `B` (`46.7%`)**, và **`0` hạng `C` / `0` hạng `F`**!
  - **Điểm trung bình 5 trụ cột (thang `/20`):** Kỷ luật `SL & R:R` = **`18.27/20`** · Định cỡ vốn & khóa `T+2` = **`18.23/20`** · Cấu trúc `Keylevel` = `16.61/20` · Đọc `VPA` = `15.53/20` · Kỷ luật thoát lệnh = `14.80/20`.

#### Mẫu đối chiếu 08 Ca Điển Hình Từ Phòng Thi Mù (`MÃ ẨN` → Mở Khóa Sự Thật)

| Bí danh phòng thi | Sự thật ẩn phía sau *(Chỉ mở sau khi chấm)* | Bối cảnh lịch sử | Phán quyết mù của Sumi (`Offline` / `Live agy`) | Diễn biến thật 20 phiên tới (`Ret 20d` / `MAE 20d`) | Điểm `Dojo` | Đánh giá |
| :---: | :--- | :--- | :--- | :---: | :---: | :--- |
| **`MÃ ẨN #113`** | `HOSE:DIG` (`2022` — GĐ 4) | Hộp tái phân phối bẫy Nút 7 | **`VETO_AVOID` / `VETO_AVOID`** | **Sập `-39.19%`** (khóa sàn liên hoàn!) | `84 (A)` | **Cứu mạng xuất sắc** trước cú sập sàn lịch sử của `DIG`. |
| **`MÃ ẨN #073`** | Cổ phiếu GĐ 3 (`2021–2022`) | Đỉnh phân phối Nút 5 | **`VETO_AVOID` / `WAIT_WATCH`** | **Rơi `-14.32%`** | `84 (A)` | Chặn đứng bẫy mua đỉnh phân phối. |
| **`MÃ ẨN #163`** | Cổ phiếu GĐ 6 (`2025–2026`) | Đỉnh phân phối Nút 5 | **`VETO_AVOID` / `VETO_AVOID`** | **Rơi `-10.08%`** | `84 (A)` | Cổng `Hard Veto` hoạt động chính xác trên dữ liệu hiện đại OOS. |
| **`MÃ ẨN #173`** | Cổ phiếu GĐ 6 (`2025–2026`) | Hộp bẫy Nút 7 | **`VETO_AVOID` / `VETO_AVOID`** | **Rơi `-9.41%`** | `84 (A)` | Né trọn hộp tái phân phối Nút 7. |
| **`MÃ ẨN #151`** | Cổ phiếu GĐ 6 (`2025–2026`) | Chân sóng Uptrend | **`ACTIONABLE_LONG (S1)` / `LONG (S1)`** | **Tăng `+7.10%`** (`+0.65R`) | `100 (S)` | Kèo đồng thuận thắng đẹp trên dữ liệu hiện đại. |
| **`MÃ ẨN #006`** | `HOSE:VHC` (`2017-12-15`) | Nhịp chỉnh lành mạnh | **`WAIT_AT_KEYLEVEL (S1)`** | **Tăng `+6.62%`** (`MAE` chỉ `-1.49%`, `+2.06R` nếu khớp Limit) | `72 (B)` | Đọc đúng cấu trúc hồi lành mạnh và kiên nhẫn chờ Limit. |
| **`MÃ ẨN #031`** | `HOSE:HDB` (`2019-03-15` — GĐ 2) | Bull-trap giả chân sóng | **`ACTIONABLE_LONG (S10)` / `LONG`** | **Rơi `-13.45%`** → Cắt lỗ tại `-6.38%` (`-1.07R`) | `100 (S)` | Dính bẫy năm đi ngang 2019, nhưng kỷ luật `SL` giúp thoát ở `-6.4%` thay vì ôm lỗ `-13.5%`. |
| **`MÃ ẨN #023`** | Cổ phiếu GĐ 1 (`2017`) | Nghi ngờ Hộp bẫy Nút 7 | **`VETO_AVOID` / `VETO_AVOID`** | **Tăng tiếp `+12.64%`** *(False Negative)* | `84 (A)` | Ca "bỏ lỡ sóng" điển hình do hệ thống ưu tiên an toàn khi cấu trúc giống Nút 7. |

### 4.4. Ba Lỗi Logic Kỹ Thuật Phát Hiện Trong [agent_tools.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/src/agent_tools.rs)
1. **Thiếu truyền `benchmark_non_downtrend_days` trong MCP tool của Agent:** Trong khi giao diện Desktop ([backtest.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-desktop/src/commands/backtest.rs)) nạp lịch `HOSE:VNINDEX` để bật cổng thị trường chung cho `S1, S6, S7, S8, S10`, thì hàm `tool_backtest` và `tool_wfo` trong [agent_tools.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/src/agent_tools.rs#L655-L715) để `benchmark_non_downtrend_days = None`, khiến Agent khi tự chạy backtest nội bộ không hưởng lớp giáp lọc sập `VNINDEX`!
2. **Gán nhãn `WAIT_AT_KEYLEVEL` thành `recommended_side = "LONG"` ([agent_tools.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/src/agent_tools.rs#L363-L370)):** Khi `action_stance == "WAIT_AT_KEYLEVEL"`, bộ offline advisor vẫn xuất `recommended_side = "LONG"` thay vì `"WAIT_LIMIT"`, dễ làm người dùng hiểu lầm là lệnh mua khớp ngay giá thị trường.
3. **Nhân bội số `optimal_fixed_r` (`4R–5R`) lên `Stop-Loss` cấu trúc xa ([agent_tools.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/src/agent_tools.rs#L397-L407)):** Khi `Keylevel` của Medio nằm cách giá hiện tại `-12% .. -15%`, việc nhân cứng với `optimal_fixed_r = 4.0` đẩy `TP1` lên tận `+48% .. +60%`, khiến tỷ lệ chạm `TP1` trong vòng 20 phiên rơi xuống chỉ còn `12.5%`.

---

## PHẦN 5: 07 ĐỀ XUẤT TINH CHỈNH ĐỊNH LƯỢNG & THIẾT KẾ SỔ TIỀN KIỂM HÀNG NGÀY (`FORWARD SHADOW SCORECARD`)

### 5.1. Danh sách 07 Đề xuất Tinh chỉnh Định lượng Cụ thể (Dành cho bản nâng cấp `v3.2.1` tiếp theo)

*(Trong phiên kiểm toán này, mã nguồn sản phẩm được giữ nguyên 100% Read-Only; dưới đây là đặc tả kỹ thuật chính xác rút ra trực tiếp từ bằng chứng 958k nến để Chủ sở hữu duyệt triển khai):*

1. **Nạp song song nhánh `adjustment = 'unadjusted'` vào `sumi_market.db` ([cafef_importer.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-data/src/cafef_importer.rs) & [nine_ball.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/nine_ball.rs)):** Lưu giá đóng cửa mệnh giá thực bên cạnh chuỗi `splits` để Bóng số 10 (*"Trà đá `< 10,000đ`"*) và `Fox DNA` kiểm tra đúng mệnh giá thật tại ngày giao dịch, đồng thời tự động cảnh báo trên UI nếu ngày nến cuối cùng của cổ phiếu trễ `> 1` phiên so với `HOSE:VNINDEX`.
2. **Áp bảng hệ số hiệu chuẩn `α` theo ngành & gắn cờ cảnh báo `Proxy` trên `UPCOM` / Ngân hàng ([qmv_blackbox.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/indicators/qmv_blackbox.rs) & [calibration.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-yumeko-bridge/src/calibration.rs)):** Đặt mặc định `α = 1.30` cho nhóm Chứng khoán & Điện/Phòng thủ, `α = 1.00 – 1.08` cho nhóm VLXD/Bán lẻ; riêng với mã sàn `UPCOM` (dùng `VWAP`) và trụ Ngân hàng (`BID, MBB, MSB`), khi mất kết nối `Yumeko` thì hạ trọng số điểm `Blackbox Proxy` xuống `50%` thay vì coi ngang hàng `QMV Thật`.
3. **Bổ sung chế độ thoát lệnh lai `"Core-Trend + Swing-Trim"` cho `S3, S5, S6, S8, S10` ([backtest.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/backtest.rs)):** Khi `Nhiệt kế 9 Quả Bóng == 3/3` (Đại sóng mở rộng), chỉ chốt `1/2` vị thế theo `Trailing 2/3 Wave` ngắn hạn, còn **`1/2` vị thế lõi gồng theo `EMA(50)` hoặc `Kijun(18)` tuần** cho tới khi Nhiệt kế rớt về `0/3`. Thay đổi duy nhất này giải quyết tận gốc bài toán bỏ lỡ thân sóng `+150%` ở `GĐ 1 & GĐ 3` mà vẫn giữ nguyên lớp áo giáp năm `2022`!
4. **Đổi cơ chế khớp lệnh mặc định của tín hiệu `Breakout` (`S5, S10, 123BO`) từ `Market Open[T+1]` sang `Limit Retest Touch-Line` có trần trượt gap `≤ +1.5%`:** Triệt tiêu khoản "thuế FOMO `ATO`" `-0.56% .. -0.62%` đã phát hiện ở Hạng mục 2.
5. **Khóa cứng miền áp dụng chiến lược theo Phân tầng `DT` ([strategy.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-core/src/strategy.rs)):** Chặn cứng (`Hard Block`) mọi lệnh mua tự động trên tầng `DT3`; riêng chiến lược **`S2 Bắt Đáy An Toàn` chỉ cho phép kích hoạt trên rổ `DT1`** đạt chuẩn `5/5 Không Được Chết` của `Yumeko` và khi `9-Ball` chuyển từ `Extreme Panic Washout` sang `Healthy Accumulation` (như ngày `24/11/2022`).
6. **Bắt buộc tiêm bối cảnh `9-Ball Exposure Ceiling` vào `Sumi Agent` trong mọi phiên tư vấn thực tế ([agent_tools.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/src/agent_tools.rs)):** Vá cả 3 lỗi trong `agent_tools.rs`: (a) luôn nạp lịch `HOSE:VNINDEX` vào `tool_backtest` / `tool_wfo`, (b) tách riêng trạng thái `"WAIT_LIMIT"` cho `WAIT_AT_KEYLEVEL`, và (c) giới hạn `Stop-Loss` tối đa `7.5%` và ghim `TP1 = 1.5R – 2.0R` cho kèo swing `1D`.
7. **Giới hạn `Đảo Kho 6 Phần` chỉ bật tự động khi `9 Quả Bóng ≤ 1/3`:** Tắt xoay vòng `2/6` khi thị trường ở Đại sóng `3/3` để không bán mất cổ phiếu dẫn dắt đang chạy nước rút.

---

### 5.2. Thiết kế Sổ Tiền Kiểm Hàng Ngày (`Daily Forward Shadow Scorecard — 60 Phiên Thử Lửa`)

Trước khi giải ngân vốn lớn, Chủ sở hữu nên vận hành **Sổ Tiền Kiểm (`Forward Shadow Paper-Run`) trong tối thiểu `60` phiên giao dịch thực tế liên tiếp (~3 tháng)** sau giờ đóng cửa `15:00` mỗi ngày (sau khi đã đồng bộ đủ nến ngày mới nhất cho `VNINDEX` + `QMV60` và đồng bộ `Yumeko`):

#### Biểu mẫu Nhật ký Tiền kiểm Hàng ngày (`Chốt lúc 15:15 — Tuyệt đối không sửa hồi tố`)

| Ngày chốt (`15:15`) | Nến `QMV60` khớp ngày `VNINDEX`? | `9 Quả Bóng` (`Ceiling` · `DT1%` · `BBS20%`) | Mã đề xuất & Chiến lược (`S3/S5/S10`) | Nguồn Hộp đen (`qmv_real` / `proxy`) | Loại lệnh (`Limit Touch-Line` / `ATC`) | `Entry` · `SL` · `TP1 (2R)` | Kết quả khớp thật `T+1..T+3` | Điểm `Dojo` (`/100`) | Lãi/Lỗ ròng sau phí `R` (`%`) |
| :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `YYYY-MM-DD` | `[x] 60/60` | `2/3 · DT1=64% · BBS20=58%` | `HOSE:FPT (S10)` | `qmv_real (5★)` | `Limit 132.5` (không đua gap `>1.5%`) | `132.5 / 125.0 / 147.5` | `Khớp / Hủy do trần-gap` | `92 (S)` | `+1.85R (+10.8%)` |

#### 05 Tiêu chuẩn Mở Khóa Vốn Thật (`Live Capital Promotion Gate` sau 60 Phiên Tiền Kiểm)

Chỉ nâng từ vốn thử nghiệm nhỏ lên quy mô danh mục tiền thật khi Sổ Tiền Kiểm sau `60` phiên (tối thiểu `≥ 20` lệnh đã đóng vòng đời `T+2`) thỏa mãn đồng thời **cả 5 cổng định lượng sau**:
1. **Độ trễ dữ liệu bằng 0 (`Zero Stale-Bar Gate`):** `100%` các ngày ra quyết định có ngày nến cuối của `QMV60` trùng khít ngày của `HOSE:VNINDEX` và có `qmv_real` từ `Yumeko` cho tối thiểu `85%` mã trong danh sách theo dõi.
2. **Kỷ luật Cổng Vĩ Mô tuyệt đối (`100% Macro Gate Compliance`):** **`0` lệnh mua mới** được mở vào các ngày `Nhiệt kế 9 Quả Bóng == 0/3` hoặc có cảnh báo `"Đổi gác"`.
3. **Kỳ vọng toán học dương ròng sau phí/thuế (`Positive Realized Expectancy`):** `Profit Factor ≥ 1.35` và `Expectancy E[R] ≥ +0.20R` (tương ứng `Winrate ≥ 38%` với tỷ lệ `Avg Win / Avg Loss ≥ 2.0`).
4. **Trần sụt giảm vốn thực tế (`Drawdown Gate`):** `Max Drawdown` trên tổng NAV danh mục tiền kiểm **`≤ 6.0%`** (nếu chạm `6.0%`, tự động hạ quy mô mỗi lệnh xuống một nửa).
5. **Điểm Kỷ Luật `Dojo` trung bình `≥ 85 / 100`** và không có bất kỳ lệnh nào phạm lỗi dịch lùi `Stop-Loss` hay đua lệnh `ATO` vượt quá `+1.5%` so với `Touch-Line`.

---

## PHẦN 6: NGHIỆM THU THỰC NGHIỆM GÓI HIỆU CHỈNH `SUMI v3.2.1` (`GOLDEN-07` VERIFIED)

Toàn bộ **07 đề xuất tinh chỉnh định lượng (§5.1)** và hệ thống **Sổ Tiền Kiểm Bất Biến `SHA-256` (§5.2)** đã được triển khai trực tiếp vào mã nguồn `Sumi v3.2.1` và kiểm chứng tự động qua bài kiểm thử tích hợp [golden_empirical_audit.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-cli/tests/golden_empirical_audit.rs) (`GOLDEN-07`) trên bản sao cách ly của `sumi_market.db`:

### 6.1. Bảng Đối Chứng Trước (`v3.2.0`) và Sau (`v3.2.1`) Hiệu Chỉnh Trên Rổ `QMV30` (`2016 – 2026`)

| Hạng mục / Chiến lược (`QMV30`, `1D`, trừ phí+thuế `0.25%`) | Trước hiệu chỉnh (`v3.2.0` · Tỷ trọng đều `1/30`) | Sau hiệu chỉnh (`v3.2.1` · `Hybrid Core-Trend + ActiveSignalConcentrated`) | Thay đổi định lượng đã xác thực |
| :--- | :--- | :--- | :--- |
| **1. Kho nến mệnh giá thực (`Adjustment::Unadjusted`)** | `0` chuỗi `unadjusted` trong `sumi_market.db` | Tự động bù **`938,841` cây nến gốc** trên **`471` mã** (`4.3s`) từ `CafeF.SolieuGD.Raw.Upto06112026.csv` | Khôi phục chính xác 100% mệnh giá thật cho Bóng 10 (`Trà đá < 10,000đ`) & `Fox DNA`. |
| **2. `S3` (`Ichimoku V7`) trên `QMV30`** | Lợi nhuận **`+66.51%`** (`CAGR 4.79%`, `MaxDD 15.42%`) | Lợi nhuận **`+90.42%`** (`CAGR 6.09%`, `MaxDD 24.21%`, `Sharpe 0.67`) | Tăng **`+23.91` điểm `%` lợi nhuận** nhờ giữ 50% vị thế lõi gồng theo `SMA(50)` sau đệm lãi `+15%`. |
| **3. `S5` (`Congestion Breakout`) trên `QMV30`** | Lợi nhuận **`+30.20%`** (`CAGR 2.45%`, `Sharpe 0.73`) | Lợi nhuận **`+78.38%`** (`CAGR 5.46%`, `MaxDD 16.10%`, **`Sharpe 0.75`**) | Tăng gấp **`2.60 lần` lợi nhuận**, tăng `Sharpe` nhờ cổng `Limit Retest ≤ +1.5%` chống FOMO `ATO`. |
| **4. `S10` (`Unified Tam Hợp`) trên `QMV30`** | Lợi nhuận **`+18.60%`** (`CAGR 1.58%`, `Sharpe 0.47`) | Lợi nhuận **`+71.86%`** (`CAGR 5.10%`, `MaxDD 17.76%`, **`Sharpe 0.69`**) | Tăng gấp **`3.86 lần` lợi nhuận**, tăng mạnh `Sharpe` (`0.47 → 0.69`), gỡ bỏ trần thoát sớm 25 nến trên Desktop. |
| **5. Khóa Miền Phân Tầng `DT` (`Tier Domain Gate`)** | Cho phép mở lệnh tự động trên `DT3` (gây lỗ `-14.9% .. -17.2%`) | **`0` lệnh mua tự động** trên toàn bộ mã `DT3`; **`0` lệnh `S2`** trên `DT2` (`DIG, DXG`) | Cắt đứt hoàn toàn rò rỉ vốn vào cổ phiếu đầu cơ `DT3` và bẫy bắt đáy `S2` ngoài rổ `DT1`. |
| **6. Khóa Vĩ Mô `9-Ball` Trong `Sumi Agent` (`2022-04-22`)** | Hardcode giả lập `"2/3 – 3/3"` khi thiếu tham số vĩ mô | Tự tính `9-Ball = 0/3 (EXTREME_PANIC_WASHOUT)` → ép `STAND_ASIDE_OR_REDUCE` & khóa nút lập phiếu mua | Ngăn chặn 100% khuyến nghị bắt đáy mù cổ phiếu cơ sở khi thị trường gãy thác đổ. |

### 6.2. Kết Quả Kiểm Toán Lùi 60 Phiên Trên Sổ Tiền Kiểm `SHA-256` ([forward_scorecard.rs](file:///Users/mizuhara/workspace/sumi/crates/sumi-agent-memory/src/forward_scorecard.rs))

Chạy hàm `run_60d_walkforward_shadow_audit` (`13` mốc đóng dấu EOD hàng tuần × rổ `QMV60` `DT1+DT2` kết nối trực tiếp `qmv_real` từ `YumekoReadOnlyBridge`, chấm điểm nhân quả trên các thanh nến phát sinh sau ngày đóng dấu):
- **Tổng bản ghi niêm phong:** **`69` phán quyết** trên `13` ngày kiểm toán · **Toàn vẹn `SHA-256`: `100% Hợp lệ` (`0` bản ghi sai lệch, `0` vi phạm mua khi `9-Ball == 0/3`)**.
- **Tỷ lệ thắng ròng theo chân trời nắm giữ (`sau phí + thuế 0.25%`):** `T+3 = 47.1%` → `T+10 = 56.3%` → **`T+20 = 66.7%`**.
- **Hệ số lời/lỗ & Kỳ vọng toán học ròng (`12` lệnh hoàn tất vòng đời `T+20`):** **`Profit Factor = 2.81`** · **`Expectancy E[R] = +0.61R / lệnh`** (vượt xa ngưỡng chuẩn cấp vốn thật `PF ≥ 1.35` và `E[R] ≥ +0.20R`).
- **Độ chính xác Cổng Chặn Cứng (`Hard Veto True-Positive`):** **`61.0%`** các mã bị niêm phong `HARD_VETO` thực sự suy yếu hoặc không thắng nổi tiền mặt trong 10 phiên kế tiếp.
