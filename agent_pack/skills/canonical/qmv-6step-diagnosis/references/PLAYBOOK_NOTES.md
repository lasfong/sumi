---
name: qmv-6step-diagnosis
description: Quy trình Khám Bệnh Cổ Phiếu 6 Bước QMV × PA (Cổng Không Được Chết, Fox DNA & Beta đối xứng, Chu kỳ Nút 0..8, Cổng Chặn Cứng Hộp 6-7-8, Blackbox v2 & VPA SMA5).
triggers: ["khám 6 bước", "6 bước", "chẩn đoán", "không được chết", "fox dna", "beta", "hộp 2", "hộp 7", "nút chu kỳ", "beneish"]
---

# Quy Trình Khám Bệnh 6 Bước Hợp Nhất (`qmv-6step-diagnosis`)

## 1. Mục Tiêu & Nguyên Tắc Khóa Sai Lầm Hệ Thống
- Mọi đề xuất giao dịch trên một mã cổ phiếu cụ thể **BẮT BUỘC** đi qua tuần tự **6 Bước Nhân Quả** từ vĩ mô/doanh nghiệp xuống cấu trúc giá và điểm bóp cò.
- Không bao giờ được phép nhảy cóc thẳng sang xem chỉ báo ngắn hạn (RSI, điểm Sao 1–2 phiên) để hô mua khi cấu trúc trung hạn đang gãy!

## 2. Checklist 6 Bước Khám Bệnh Chi Tiết

### Bước 1 — Cổng Sinh Tồn "Không Được Chết" & `Beneish M-Score` (Cơ sở VN)
- Kiểm tra báo cáo tài chính từ `Yumeko Bridge` (Read-Only):
  - Loại ngay các mã thua lỗ liên tiếp nguy cơ hủy niêm yết/kiểm soát, dòng tiền kinh doanh âm kéo dài, nợ vay mất cân đối hoặc `Beneish M-Score > -1.78` (cảnh báo thao túng lợi nhuận).
  - Bỏ qua bước cơ bản **chỉ khi** tài sản là Phái sinh `VN30F1M` / Crypto hoặc đang ở chế độ `Blind Drill` chưa lật mở (`SUMI_BLIND_LOCK=1`).
- Chạy `detect_bo_cung_manipulation`: Nếu phát hiện dấu hiệu "Bo cung" (`isBoCung == true`) $\rightarrow$ **CẤM GIAO DỊCH** (`AVOID`).

### Bước 2 — Giải Mã Hồ Sơ Hành Vi (`Fox DNA` & `Upside / Downside Beta`)
- Gọi `sumi_symbol_fox_dna(symbol=...)`:
  - `Beta` được hồi quy theo **ngày dương lịch chuẩn UTC (`timestamp_sec / 86_400`)** đồng bộ khớp ngày với `HOSE:VNINDEX` trên chuỗi lên tới `1.000` phiên (`~4 năm`):
    - Nhóm Chứng khoán/Chu kỳ mạnh (`VCI, SSI`): `upsideBeta ~ 1.3–2.0`, nhạy sóng lớn $\rightarrow$ cắt lỗ dứt khoát, không gồng lỗ.
    - Nhóm Trụ/Phòng thủ (`VCB, GAS, REE, FPT`): `upsideBeta ~ 0.6–1.1`, xu hướng êm $\rightarrow$ ưu tiên `S1 / S3 / S7 / S8` gồng sóng dài.
  - Xác nhận đúng `moneyTierCode` (`DT1 / DT2 / DT3`) và `sectorCode` từ `qmv_universe` + `Yumeko division_current`.
  - Đọc `optimalFixedR` (từ phân phối thực nghiệm MFE) để định chuẩn kỳ vọng chốt lời thực tế của chính mã đó.

### Bước 3 — Định Vị 9 Nút Chu Kỳ Làm Giá (`0..8`) & **Cổng Chặn Cứng (`Hard Structural Veto`)**
- Tách bạch tuyệt đối **`Hộp 2 (Node2Reaccum)`** (tái tích lũy trên `SMA50` dốc lên, chưa qua phân phối đỉnh) với **`Hộp 7 (Node7Redistrib)`** (đi ngang hồi kỹ thuật SAU khi đã gãy nền `Node6Breakdown`!).
- **CỔNG CHẶN CỨNG (`HARD STRUCTURAL VETO` — BẤT KHẢ XÂM PHẠM):**
  - Khi cổ phiếu cơ sở (`T+2` Long-Only) đang ở **`Node 6 (Breakdown)`**, **`Node 7 (Re-distribution)`** hoặc **`Node 8 (Markdown Panic)`** — HOẶC **`paMedio.trend == "downtrend"`** (giá đóng cửa dưới `impKeylevel` Medio):
    - **TUYỆT ĐỐI CẤM** gán `actionStance` là `ACCUMULATE` / `BUY` dù điểm `Blackbox` ngắn hạn có bật tăng!
    - Ngoại lệ duy nhất cho cơ sở: Thỏa mãn trọn bộ **`S2 Bắt Đáy An Toàn`** (`Weekly EMA200` + `Drawdown >= 18%` + `Phân kỳ 3 đáy MACD / 2 đáy RSI` + `Kill Nến Đỏ / Spring`) $\rightarrow$ `BOTTOM_PROBE_S2_1_3`.
    - Mọi trường hợp khác $\rightarrow$ Bắt buộc trả về **`STAND_ASIDE_OR_REDUCE`** (*Đứng ngoài / Canh hồi hạ tỷ trọng tránh bẫy Hộp 7*, `recommendedSetup.side = "STAND_ASIDE"`).
    - Nếu là tài sản `T+0` (`VN30F1M`/Crypto) $\rightarrow$ Tự động chuyển trục sang canh **`SHORT` theo `S11`**.

### Bước 4 — Đọc Dòng Tiền `QMV Blackbox Proxy v2` & `VPA SMA(Vol, 5)`
- Kiểm tra `TMC vs TMA20 vs TMA50`:
  - `Tiền Khỏe` (`TMC > TMA20 > TMA50`) hoặc `Tiền Duy Trì` (`TMC >= TMA20`) với xếp hạng `>= 3★` và `starMomentum != KemHon`.
  - Dùng **`Z50_Safe`** (đã khử bẫy biên độ chết `Dead-Amplitude` và bẫy neo đỉnh `High-Anchor`), không bao giờ dùng `Z-50` thô!
- Kiểm tra VPA chuỗi `T+3` trên `SMA(Vol, 5)`:
  - Tích cực: `TietCung2A2`, `HealthyAbsorption`, `Spring`, `Kill Nến Đỏ`, `Upthrust bị phủ định trong 3 phiên`.
  - Cảnh báo đỏ: `ChristmasTreeClimax` (*Đỉnh Cây Thông Noel*: tăng >= 18% trong 20p + tiết cung rồi nổ Vol đỏ >= 1.7x SMA5), `DistOnWayDown`, `Kill Nến Xanh`.

### Bước 5 — Khớp Cấu Trúc `Medio Keylevel` & Mẫu Hình `Nukida 123BO`
- Đọc `paMedio`: `trend`, `impKeylevel`, `diamondConfluence` (Đỉnh cũ == Fibo 0.5–0.618), `inNoMansLand` (cấm mua vùng lưng chừng), `lateTrendParadox` (TH4 >= 3 nhịp đẩy).
- Đọc `paNukida`: `active123bo`, `roomToOppR` (yêu cầu `>= 2.0R`, đảo chiều Ngón Tay yêu cầu `>= 2.5R`), `isFingerPattern` (cộng điểm xác suất +8%), `wickSweepPenalty` (trừ điểm -8% khi quét râu hỗn loạn qua Đường Chạm).

### Bước 6 — Chốt Chiến Lược (`S1..S11`), Kế Hoạch 3 Lô `1/3` & Cổng `R:R > 1.0`
- Không bao giờ đề xuất điểm vào nếu `causalRr <= 1.0` (chặn cứng `R:R <= 1.0`).
- Luôn xuất kèm phản biện Cáo (*Kịch bản sai & điểm cắt 1/2 / thoát 100%*).

## 3. Chuỗi Gọi Công Cụ MCP Chuẩn
1. `sumi_market_topdown_radar()` $\rightarrow$ Xác nhận trần vốn thị trường.
2. `sumi_symbol_fox_dna(symbol=...)` $\rightarrow$ Xác nhận Beta, Tầng tiền `DT1/2/3`, ngành & kiểm toán Bo cung.
3. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")` $\rightarrow$ Nhận gói chẩn đoán 6 bước đầy đủ + `Hard Structural Veto`.
4. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id=...)` $\rightarrow$ Tạo bản kế hoạch chia 3 lô `1/3` có SL/TP vẽ thẳng lên chart (chỉ khi `side != "STAND_ASIDE"`).

## 4. Case Study Kiểm Toán Thực Nghiệm (Case `HOSE:SSI` & `HOSE:VCI`)
- **Case 1 — Chặn Sai Lầm Mâu Thuẫn Học Thuyết Trên `HOSE:SSI`:**
  - *Bối cảnh thật:* `SSI` đóng cửa `20.000đ` nằm dưới `Medio impKeylevel = 21.600đ` (`paMedio.trend == "downtrend"`) và rơi vào trạng thái tái phân phối sau gãy nền (`Node 7`).
  - *Bẫy AI nông:* Điểm Hộp đen ngắn hạn có thể nhích lên trong vài phiên hồi kỹ thuật $\rightarrow$ hệ thống sơ khai từng báo nhầm `ACCUMULATE_1_3`!
  - *Phán quyết chuẩn `FIX-01`:* **Cổng Chặn Cứng (`Hard Structural Veto`)** kích hoạt tức thì $\rightarrow$ bắt buộc xuất **`actionStance = "STAND_ASIDE_OR_REDUCE"`**, `recommendedSetup = { playbook: "DEFENSE_S8", side: "STAND_ASIDE" }`, tuyệt đối cấm mua cho tới khi giá lấy lại `21.600đ` (2 nến đóng cửa) hoặc thỏa trọn 4 điều kiện đáy dài hạn `S2`!
- **Case 2 — Chuẩn Hóa `Beta` Đối Xứng Trên `HOSE:VCI` vs. `HOSE:VCB / GAS / REE`:**
  - Trước đây, ghép theo chỉ số mảng cuối bị lệch 17 ngày giữa `VCI` và `VNINDEX`, khiến `Beta` bị kẹp sai ở `0.1` và xếp nhầm `VCI` vào `DT3`.
  - Sau khi đồng bộ theo ngày dương lịch chuẩn `UTC (timestamp_sec / 86_400)` trên chuỗi `1.000` phiên + tra cứu `qmv_universe` / `division_current`:
    - `VCI`: `upsideBeta ~ 1.56`, `downsideBeta ~ 1.48`, phân tầng chuẩn **`DT1` · `BROKERAGE`**.
    - `SSI`: `upsideBeta ~ 1.57`, `downsideBeta ~ 1.37`, phân tầng chuẩn **`DT1` · `BROKERAGE`**.
    - `VCB / GAS / REE`: `Beta ~ 0.65 – 0.75`, phân tầng chuẩn **`DT1` · `BANKING / UTILITIES_DEFENSIVE`**.

## 5. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Cho 6 Bước
- [ ] **Xác minh tính đồng bộ ngày (`as_of`):** Dữ liệu cổ phiếu và `VNINDEX` có khớp đúng ngày giao dịch không hay có độ trễ dữ liệu?
- [ ] **Xác minh không có mâu thuẫn nội tại:** Nếu `cycleNode` thuộc `{6, 7, 8}` hoặc `paMedio.trend == "downtrend"` mà chưa có `S2`, bản khuyến nghị đã khóa cứng ở `STAND_ASIDE_OR_REDUCE` chưa?
- [ ] **Xác minh `No-Man's Land` & `R:R`:** Nếu giá đang ở giữa sóng đẩy xa `impKeylevel` và `causalRr <= 1.0`, đã kiên quyết chuyển sang trạng thái chờ (`WAIT_PULLBACK_OR_123BO`) chưa?
- [ ] **Xác minh rủi ro `ATO / Bo Cung`:** Cổ phiếu có thanh khoản thật `>= 10.000` cổ/phiên, không bị đánh cờ `isBoCung` và không phải cây nến kéo ảo `atoPaintTrap`?
- [ ] **Xác minh chế độ `Blind Drill`:** Khi `blind_masked == true`, mọi tên mã thật và dữ liệu BCTC phải bị ẩn hoàn toàn (`MÃ ẨN`), chỉ chẩn đoán thuần cấu trúc nến nhân quả `<= cutoff`!

## 6. Chuẩn Đọc Nhanh Trường Dữ Liệu MCP (`sumi_symbol_6step_diagnosis` & `sumi_symbol_fox_dna`)
```text
actionStance                 : STAND_ASIDE_OR_REDUCE | BOTTOM_PROBE_S2_1_3 | ACCUMULATE_1_3
                             | TAM_HOP_LONG_TRIGGER | SHORT_TRIGGER_S11 | WAIT_PULLBACK_OR_123BO
foxDna.upsideBeta            : Beta ngày VNINDEX tăng (đồng bộ civil day UTC, 1000 phiên)
foxDna.downsideBeta          : Beta ngày VNINDEX giảm (đo độ phòng thủ khi thị trường rơi)
foxDna.moneyTierCode         : DT1 | DT2 | DT3 (ưu tiên qmv_universe + Yumeko division_current)
foxDna.sectorCode            : BANKING | BROKERAGE | STEEL | TECH_GROWTH | UTILITIES_DEFENSIVE...
paMedio.trend / impKeylevel  : uptrend | downtrend | undefined + mức Keylevel quan trọng
paNukida.isFingerPattern     : true => Độc chiêu Mô hình Ngón Tay (+8% winProbEst)
paNukida.wickSweepPenalty    : true => Cảnh báo quét râu xấu qua Đường Chạm (-8% winProbEst)
recommendedSetup             : { playbook, side, entry, stopLoss, tp1, tp2, causalRr }
```

## 7. Cam Kết Cố Vấn (`Advisory Only`) & Tính Nhân Quả Tuyệt Đối
- Mọi phân tích 6 bước đều mang tính **tư vấn định lượng (`advisoryOnly = true`)**, tuyệt đối không tự ý phát lệnh thật.
- Khi có tham số `as_of`, mọi chỉ báo, nến, Beta và hồ sơ `division_current` đều cắt cứng **`<= as_of`** (Zero Lookahead) để kết quả kiểm chứng lịch sử trung thực 100%.
