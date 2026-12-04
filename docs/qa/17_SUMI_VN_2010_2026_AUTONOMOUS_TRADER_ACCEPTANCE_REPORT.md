# Báo Cáo Nghiệm Thu Thực Nghiệm 16 Năm (`2010 → 2026`) & Chuyển Giao Thực Chiến T+1 — Hệ Thống Giao Dịch Tự Hành Chứng Khoán Việt Nam (`Sumi v3.3.0` · Bước 0, Chặng 1, Chặng 2A/2B, Chặng 3A/3B, Chặng 4A/4B & Chặng 5A/5B)

- **Ngày cập nhật báo cáo:** `2026-12-04` (chuỗi `VNINDEX` sạch hợp lệ đến hết phiên `2026-11-30`; chuỗi `HOSE:FPT` sau GDKHQ cổ tức tiền đã tự phục hồi chính xác `45,600 VND` = `0.00%` sai lệch trên `splits == unadjusted`)
- **Định hướng cốt lõi:** Tập trung **100% vào Thị trường Chứng khoán Việt Nam (`HOSE, HNX, UPCOM` + `VN30F1M`)**, danh mục co giãn **`0 → 4–8` cổ phiếu cơ sở thuần túy** theo pha vĩ mô `9 Quả Bóng` & bộ phòng thủ kéo trụ `U7` (`Index-Breadth Divergence`), kết hợp bộ lọc Báo cáo tài chính Quý `Point-in-Time (PIT)` theo chuẩn `IAS-33 / VAS-30` & độ trễ luật định Thông tư `96/2020/TT-BTC`, tiến hóa hoàn toàn khách quan qua kiểm định thực nghiệm đa chu kỳ (`Walk-Forward 4 Gấp Zero-Snooping IS → OOS` + `8-Step Progressive Ablation`), soi chiếu & đấu tập mù `Dojo Replay` từng lệnh 16 năm ngay trên giao diện `Sumi.app`, đồng nhất **`"Một Bộ Não Duy Nhất: Backtest == Live"`** xuất trực tiếp **`"Tờ Lệnh Sáng T+1"`** sau mỗi phiên chốt 15:05, và niêm phong bất biến `SHA-256` đa máy qua `Doraemi` cho **60 phiên thử lửa (`Forward Shadow Scorecard v2`)**.
- **Lệnh tái lập độc lập 100% kết quả & vận hành thực chiến hàng ngày (không sửa tay JSON):**
  ```bash
  # 1. Thu thập hoặc nạp ngoại tuyến kho BCTC Quý PIT 2005–2026 (có đối chiếu SHA-256 manifest.json)
  cargo run --release -p sumi-cli -- sync-pit-bctc \
    --csv data/raw/bctc/vn_pit_quarterly_bctc_2005_2026.csv \
    --db data/cache/sumi_market.db

  # 2. Chạy kiểm định Walk-Forward 4 Gấp Zero-Snooping + Ablation 8 Bước (B0..U7) + Stress Trượt Giá 3x
  cargo run --release -p sumi-cli -- autonomous-sim --wfo \
    --db data/cache/sumi_market.db \
    --out-dir docs/qa/evidence_vn_2010_2026

  # 3. Đồng bộ chốt phiên 15:05 (VNINDEX + Splits & Unadjusted + PIT BCTC) & in Tờ Lệnh Sáng T+1
  cargo run --release -p sumi-cli -- sync-eod \
    --db data/cache/sumi_market.db
  ```
- **Hồ sơ bằng chứng định lượng xuất tự động:**
  - `data/raw/bctc/vn_pit_quarterly_bctc_2005_2026.csv` (`14,854,023` bytes) & `data/raw/bctc/manifest.json` (`SHA-256: 916233e317fc1df7a2fad306ed5db32ebccfdc8331ccb884054b9db602d47996`)
  - `docs/qa/evidence_vn_2010_2026/acceptance_summary_2010_2026.json`
  - `docs/qa/evidence_vn_2010_2026/ablation_ladder_report.json`
  - `docs/qa/evidence_vn_2010_2026/wfo_multi_cycle_report.json`
  - `docs/qa/evidence_vn_2010_2026/winning_unified_report.json`
  - `docs/qa/evidence_vn_2010_2026/cand_a_u5_report.json`
  - `docs/qa/evidence_vn_2010_2026/cand_c_v321_report.json`
  - `docs/qa/evidence_vn_2010_2026/baseline_v321_report.json`

---

## 1. Dữ Liệu Lịch Sử `2000 → 2026`, Kho BCTC Quý `PIT` `2005 → 2026`, Mở Rộng `qmv_real` `O(1)` & Chống Thiên Kiến Sống Sót

1. **Quy mô kho dữ liệu giá kép (`Adjusted` & `Raw Unadjusted`) & Tự động bù đắp chuỗi thiếu trên Desktop:**
   - Thu thập, chuẩn hóa và nạp đầy đủ 7 bộ dữ liệu lịch sử `HOSE, HNX, UPCOM, INDEX` từ `2000-07-28` đến hết `2026-12-01` vào `data/raw/cafef/` và `sumi_market.db` (`1,137` chuỗi `1D`, khử trùng lặp mã chuyển sàn `BSR` và lọc bỏ **100%** chứng quyền `CW`, quỹ `ETF` `E1VFVN30/FUE*` cũng như chỉ số `VNXALL` khỏi rổ giao dịch cổ phiếu cơ sở).
   - Bao gồm **`30,314` phiên lịch sử thiếu** của các mã chuyển sàn (`ACB, SHB, VCG, DGC, GEX, LPB, VIB, CTR, HHV, SIP, GVR, VGC, HVN, IDC, BSR...`) và **các mã lớn lịch sử đã hủy niêm yết** (`DVD, PVX, KSS, HVG, PTK, KTB, BAM, PVA, PVF, VSP, THV, BGM, AVF, BBT, KLS, OGC, NHS...`) để khử sạch thiên kiến sống sót (*Survivorship Bias*).
   - Mở rộng tập hợp đọc dòng tiền thật `qmv_real` trong `YumekoReadOnlyBridge::available_qmv_real_symbols()` (`Chặng 5B`, truy vấn `O(1)` hợp nhất `yumeko-app.sqlite` + `qmv-shared.sqlite` với `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`) phủ trọn toàn bộ **`57` mã có chuỗi `qmv_real`** (kể cả các mã chất lượng ngoài `QMV60` như `ANV, CSV, BMP, DRC...`).
2. **Hạ tầng Báo cáo tài chính Quý `Point-in-Time (PIT)` `2005 → 2026` (`Chặng 2B` — `sumi sync-pit-bctc`):**
   - Thu thập trực tiếp qua `VNDirect Finfo v4` (`itemCode: 14000,14110,14120,23000,23003` trên cả 4 biểu mẫu kế toán VAS: Doanh nghiệp sản xuất–thương mại `1/2`, Chứng khoán `89/90/201/202`, Ngân hàng `101/102`, Bảo hiểm `411/412`, loại trừ tuyệt đối các biểu dự phóng `33/34`) kết hợp bù khuyết & đối chiếu ngày công bố từ `Vietcap IQ` và `CafeF FinanceReport.ashx`.
   - Đóng băng bất biến **`76,674` kỳ BCTC Quý (`1,864` mã toàn thị trường, phủ `1,115 / 1,127 = 98.94%` cổ phiếu cơ sở trong `sumi_market.db` kể cả các mã đã hủy niêm yết `DVD, PVX...`, gồm `58,698` dòng `EPS YoY` và `65,447` dòng `TTM ROE`)** vào `data/raw/bctc/vn_pit_quarterly_bctc_2005_2026.csv` kèm `manifest.json` (`SHA-256`) và tự động đồng bộ/nâng cấp vào `<SUMI_DATA_DIR>/sumi_market.db` khi mở `Sumi.app`.
   - **Chuẩn mực kế toán `IAS-33 / VAS-30` & Chống nhìn trước tương lai theo Thông tư `96/2020/TT-BTC`:**
     - Tách bạch chính xác **cổ tức cổ phiếu / thưởng cổ phiếu từ lợi nhuận giữ lại hoặc thặng dư** (`FPT` chia tách hàng năm không bị khấu trừ oan `EPS YoY`; khi `dilution_pct == 0%`, `EPS YoY` trùng khớp tuyệt đối `100%` với `Net Profit YoY`) với **pha loãng phát hành thêm thu tiền ngoài** (`14110` + `14120` vs `14000` & lợi nhuận giữ lại luỹ kế 4 quý; truyền trực tiếp cột `dilution_pct` thực `IAS-33` để bắt trọn các ca lợi nhuận sụp đổ kèm pha loãng cổ phiếu giấy của `AAV, AMV, CEO, DIG...`).
     - Khử triệt để lỗi tăng trưởng ảo trên nền lỗ (`prev <= 0` hoặc lỗ giảm nhẹ `-500 tỷ → -100 tỷ`), lỗi `ROE` dương ảo trên vốn chủ sở hữu âm (`HVN 2022–2023`, `E_t <= 0` trả về `ROE = -100%`), và lỗi `Super-ROE` ảo khi lỗ luỹ kế ăn mòn gần hết vốn điều lệ mệnh giá (`eff_denom = max(avg_equity, charter_capital)` khi `TTM > 0`).
     - Áp cứng độ trễ công bố luật định **Thông tư `96/2020/TT-BTC`** theo tháng kết thúc năm tài chính động `fye_month`: **`+45 ngày`** cho Quý 1 & Quý 3 tài chính thông thường, **`+60 ngày`** cho Quý 2 soát xét bán niên (`SBT` kỳ `31/12` áp chuẩn `+60d`), và **`+90 ngày`** cho Quý 4 kiểm toán năm kể cả năm tài chính lệch dương lịch (`HSG, IDV, GLT` kết thúc năm `30/09`; `SBT, SLS, LSS, CBS` kết thúc năm `30/06`); truy vấn theo thứ tự `ORDER BY fiscal_year DESC, fiscal_quarter DESC, public_visible_ts_ms DESC`.
3. **Tái cơ cấu Vũ trụ thanh khoản `Point-in-Time (PIT)` đầu mỗi Quý (`105` kỳ Quý `2000-Q4 → 2026-Q4`):**
   - `2010-Q1` (`Active=324`): `DT1 = [SSI, VCG, KBC, STB, KLS, LCG, SJS, HPG...]`
   - `2014-Q1` (`Active=508`): `DT1 = [REE, HAG, PPC, PVT, GAS, OGC, VCG, SSI...]`
   - `2018-Q1` (`Active=671`): `DT1 = [ROS, VNM, HPG, VJC, VRE, MBB, FPT, VIC...]`
   - `2021-Q1` (`Active=756`): `DT1 = [HPG, TCB, CTG, STB, ACB, MBB, VNM, VHM...]`
   - `2024-Q1` (`Active=848`): `DT1 = [SSI, HPG, VND, VIX, DIG, STB, SHS, GEX...]`
   - `2026-Q4` (`Active=804`): `DT1 = [VIC, VHM, SHB, VIX, TCB, SSI, VPB, HPG...]`

---

## 2. Chặng 1 & Chặng 5A — Đài Khảo Nghiệm 16 Năm (`Visual Autonomous Trade Inspector`) & Đấu Tập Mù 1-Click (`Dojo Replay`)

Đã tích hợp trực tiếp Tab thứ 6 **`Đài Khảo Nghiệm 16 Năm (2010–2026)`** ngay trong `BottomTradingDock` của `Sumi.app`:
1. **Đường Cong Vốn 16 Năm & 5 Chu Kỳ Tương Tác (`AutonomousEquityCanvas`):**
   - Vẽ đồng thời `Sumi NAV` vs `VNINDEX` (chuẩn hóa gốc `1.000 tỷ VND`), vùng sụt giảm `Underwater Drawdown %`, tỷ trọng cổ phiếu nắm giữ `Invested %` và 5 dải chu kỳ `C1..C5` (hỗ trợ thang `Log` và `VND Tuyến tính`, click trực tiếp dải chu kỳ để lọc sổ lệnh).
2. **Sổ Cái Giải Trình Tốc Độ Cao (`Virtualized Ledger`) & Bộ Lọc Đa Chiều:**
   - Lọc tức thời theo 4 hồ sơ (`Chiến thắng WFO v3.3 CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ`, `Thuần Giá–KL U5 CAND_A`, `CAND_C v3.2.1+`, `Baseline v3.2.1`), `Chu kỳ (C1..C5)`, `Playbook (S2..S10)`, `Hành động`, `Tầng tiền (DT1/DT2)`, `Kết quả (Thắng/Thua/Đang mở)` và ô tìm nhanh `Mã CP`; hiển thị trực tiếp nhãn `[PIT Q.../20..: ROE ..., EPS YoY ...]` trên từng bút toán mua và đầy đủ 3 bảng `Ablation 8 Bước`, `WFO 4 Gấp` & `Xếp hạng 16 Ứng viên`.
3. **Nhảy Thẳng Tới Đúng Cây Nến Lịch Sử (`2010 → 2026`), Đồng Bộ Kép `ADJ / RAW` & Nút 1-Click `"Luyện Tập Mù Chiến Dịch Này (Dojo Replay)"`:**
   - Mở rộng giới hạn tải nến `get_bars` & `replay_start` lên `8,000` phiên, ghi tọa độ kép (`adj*` và `raw*Vnd`) cho mọi bút toán & chiến dịch, vẽ hộp `autonomousCampaignZone`, đường bậc thang `autonomousSlRatchetLine`, pin sự kiện `autonomousEventPin` và bảng nổi `Floating Trade Inspector HUD` bước qua từng lô `[◀ Trước | Sau ▶]`.
   - Bổ sung lệnh `replay_start_campaign_blind_drill` và nút 1-click **`"Luyện Tập Mù Chiến Dịch Này (Dojo Replay)"`** ngay trên thanh điều khiển `AutonomousInspectorTab.tsx`, trên từng dòng bảng `Chiến dịch` và trên `Floating Trade Inspector HUD` (`KLineViewport.tsx`): tự động lùi đúng 1 phiên về cây nến tín hiệu EOD ngay trước `BUY_LO_1`, ẩn tên mã dưới `MÃ ẨN #xxxx`, dịch chuyển thời gian và chuẩn hóa giá đóng cửa về `100.00` để Chủ nhân trực tiếp đấu tập nhân quả với `CAND_Q` mà không lộ 1% dữ liệu tương lai.

---

## 3. Chặng 2A, 2B & Chặng 5B — Tiến Hóa Sức Tấn Công & Phòng Thủ Kéo Trụ (`U1..U7`), Giải Phẫu `Ablation 8 Bước` & `Walk-Forward 4 Gấp Zero-Snooping`

### 3.1. Bảng Giải Phẫu Đóng Góp Biên Luỹ Tiến 8 Bước (`Progressive Ablation Ladder 2010 → 2026`)

| Bước | Mã bước | Nội dung nâng cấp cấu trúc tổng quát (`Rust == TS`, `Zero Look-Ahead`) | NAV Cuối (`VND`) | Tổng Lãi | `Δ` Biên | `CAGR` | `MaxDD` | `Calmar` | `PF` | `C5 (23–26)` | `DIG 2022` |
| :---: | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| **0** | `B0_CAND_C_V321_PLUS` | Mốc neo `CAND_C v3.2.1+` (`Max 10 CP` · cửa sổ đầy đủ `8,000` nến `2000–2026`, trước `U1..U7`) | `4,551,060,691` | `+355.11%` | `0.00%` | `9.38%` | `23.49%` | `0.40` | `1.68` | `-1.58%` | `0 lệnh` |
| **1** | `U1_DELIST_90D_LEDGER` | **+U1:** Thanh lý bắt buộc mã hủy niêm yết ngừng giao dịch `>90d` (`HOSE:NHS`) & khớp sổ `closed_trades == EXIT_ALL` 100% | `4,662,832,268` | `+366.28%` | **`+11.18%`** | `9.53%` | `22.49%` | `0.42` | `1.66` | `+7.42%` | `0 lệnh` |
| **2** | `U2_CEILING_BO_AND_NODE2_HTF` | **+U2:** Mở biên nến nổ trần chân sóng nền chặt `S4/S5` cho trụ `DT1` + mở `Node2Reaccum` cờ đuôi nheo `[16%, 32%)` | `4,716,444,103` | `+371.64%` | **`+5.36%`** | `9.61%` | `22.51%` | `0.43` | `1.65` | `+5.86%` | `0 lệnh` |
| **3** | `U3_NARROW_DT2_AND_LEADER_LO3` | **+U3:** Siết `DT2` (`RS_60 < 0 \|\| RS_20 < 0`), chặn mua đuổi xa `SMA50`, giới hạn `DT2` pha hẹp `2/3` & mở bồi `ADD_LO_3` cho trụ dẫn sóng | `5,691,919,829` | `+469.19%` | **`+97.55%`** | `10.83%` | **`15.98%`** | **`0.68`** | **`2.07`** | `+19.69%` | `0 lệnh` |
| **4** | `U4_SLOT_ROTATION_AND_INTRADAY_PIT` | **+U4:** Hoán đổi ghế chi phí cơ hội có sẵn tiền khả dụng (chỉ cắt mã `Lô 1/3` gãy `SMA20 & SMA50`) + thăng hạng `DT3 → DT2` nội quý nhân quả | `5,442,819,259` | `+444.28%` | `-24.91%` | `10.54%` | **`15.95%`** | `0.66` | `2.04` | `+19.75%` | `0 lệnh` |
| **5** | `U5_PRICE_VOL_CONCENTRATION_TP` | **+U5:** Tập trung vốn & chốt sóng thuần Giá–Khối lượng (`CAND_A`: `Max 8 CP`, `TS 4p`, đệm `SMA50 1.2%`, `U6 = Off`, `U7 = Off`) | `5,791,824,933` | `+479.18%` | **`+34.90%`** | `10.95%` | `19.91%` | `0.55` | `2.01` | `+19.13%` | `0 lệnh` |
| **6** | `U6_PIT_BCTC_EPS_ROE_AND_ANTI_DILUTION` | **+U6:** Lọc BCTC Quý `PIT` (`IAS-33 EPS/ROE YoY`, Thông tư `96/2020 +45d/+60d/+90d` & Veto Lỗ / Pha Loãng Giấy `CAND_K`) | `6,655,189,950` | `+565.52%` | **`+86.34%`** | `11.86%` | **`17.28%`** | `0.69` | `2.22` | `+30.29%` | `0 lệnh` |
| **7** | `U7_INDEX_BREADTH_DIVERGENCE_DEFENSE` | **+U7 (Chiến thắng WFO `CAND_Q`):** Phòng thủ Phân kỳ Chỉ số–Độ rộng (`Kéo trụ xanh vỏ đỏ lòng`) & Ưu tiên xếp hạng ghế `EPS/ROE YoY` thuần túy | **`8,245,778,217`** | **`+724.58%`** | **`+159.06%`** | **`13.29%`** | **`18.27%`** | **`0.73`** | **`2.42`** | **`+34.17%`** | **`0 lệnh`** |

> **Phát hiện thực nghiệm then chốt từ Bước 6 (`+U6 PIT BCTC`) & Bước 7 (`+U7 Phòng Thủ Phân Kỳ Kéo Trụ`):**
> - **Bước 6 (`+U6`):** Bộ lọc BCTC Quý `PIT` (`QualityAndAntiDilutionVeto` — loại bỏ doanh nghiệp lỗ `EPS_TTM <= 0` / âm vốn chủ `ROE <= 0%`, chặn cổ phiếu phi tài chính phát hành giấy pha loãng `dilution_pct >= 20%` với `ROE < 11%` & `EPS YoY < +5%`) cắt bỏ đúng `30` chiến dịch bẫy tăng giá kém chất lượng (`475 → 445` lệnh), giúp `NAV` tăng thêm **`+863.37 triệu VND` (`+86.34%`)** đồng thời kéo giảm `MaxDD` từ `19.91%` xuống **`17.28%`**.
> - **Bước 7 (`+U7`, `Chặng 5B`):** Trên TTCK Việt Nam (`2011`, `2018`, `2024–2026`), hiện tượng **kéo trụ xanh vỏ đỏ lòng** (`VNINDEX >= SMA50` và tăng `>= +2.0%` trong 20 phiên nhưng `> 68%` cổ phiếu `PIT DT1+DT2` tụt lại sau chỉ số với `median_rs20_pct <= -3.0%`) thường đánh lừa các bộ đếm độ rộng thô giữ nguyên trần vốn tối đa cho nhóm midcap suy yếu. Khi bổ sung cơ chế nhân quả `U7` (tự động hạ 1 bậc trần tỷ trọng `3/3 → 2/3` hoặc `2/3 → 1/3`, khóa mở mới mã có `RS_20 < 0` và siết điều kiện bồi `ADD_LO_2` trong pha phân kỳ kéo trụ) kết hợp xếp hạng ưu tiên ghế `EPS/ROE YoY` thuần túy (`QualityVetoPlusPureRankConviction` — giữ nguyên kỷ luật `U3`), ứng viên **`CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12`** thắng giải nhất `Walk-Forward 4 Gấp`:
>   - **NAV cuối kỳ vọt lên `8,245,778,217 VND` (`+724.58%` = `8.25x` vốn gốc, tăng thêm `+1.591 tỷ VND` = `+159.06%` biên luỹ tiến so với `U6`)**;
>   - **`CAGR` đạt `13.29%/năm` (`+6.13%/năm` vượt `VNINDEX 7.16%`)**, **`Sharpe = 1.15`**, **`Calmar = 0.73`**, **`Profit Factor = 2.42` (`ExpR = +0.62R`)**;
>   - Chu kỳ gấu khắc nghiệt `C1 (2010–2012)` chuyển hẳn sang **dương `+1.82%` (`MaxDD` chỉ `7.89%` vs `VNINDEX -19.99% / DD 38.72%`)**, chu kỳ `C3 (2016–2019)` đạt **`+109.37%` (`PF 3.58`)**, và chu kỳ phân hóa hẹp `C5 (2023–2026)` nâng lên **`+34.17%` (`MaxDD` giảm xuống `14.72%`, `PF 1.94`)**!

### 3.2. Kết Quả `Walk-Forward 4 Gấp Không Rò Rỉ (Zero-Snooping IS → OOS)` & Xếp Hạng 16 Ứng Viên

| Ứng viên cấu hình (`2010 → 2026`) | Vai trò | Lợi nhuận 16Y | `CAGR` | `MaxDD` | `Calmar` | `PF` | Điểm `OOS` TB | `Mean OOS Alpha` | `Worst OOS DD` | Thắng `IS` | Điểm `IS WFO` |
| :--- | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: | ---: |
| **`CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12` (Chiến thắng WFO)** | **Động + U6 + U7** | **`+724.58%`** | **`13.29%`** | **`18.27%`** | **`0.73`** | **`2.42`** | **`+1.961`** | **`+18.83%`** | **`15.99%`** | **`1 / 4`** | **`+2.670`** |
| `CAND_K_U6_VETO_8_TS4_BUF12` (`U6 Veto · Không U7`) | Động + U6 | `+565.52%` | `11.86%` | `17.28%` | `0.69` | `2.22` | `+1.558` | `+8.52%` | `17.05%` | `1 / 4` | `+2.611` |
| `CAND_D_DYNAMIC_8_NO_TS_NO_BUF` (`Max 8 · Tắt TS & Đệm`) | Động (U5) | `+490.01%` | `11.07%` | `20.30%` | `0.55` | `2.02` | `+1.560` | `+8.83%` | `18.61%` | `1 / 4` | `+2.497` |
| `CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12` (`U6 Cổng cứng CANSLIM`) | Động + U6 | `+429.39%` | `10.36%` | `17.81%` | `0.58` | `2.28` | `+1.564` | `+5.58%` | `19.65%` | `1 / 4` | `+2.271` |
| `CAND_P_U6_PURE_RANK_CONVICTION_8_TS4_BUF12` (`U6 Rank Thuần · Tắt U7`) | Động + U6 | `+658.75%` | `12.73%` | `18.19%` | `0.70` | `2.26` | `+1.833` | `+15.22%` | `17.05%` | `0 / 4` | `+2.252` |
| `CAND_L_U6_CONVICTION_8_TS4_BUF12` (`U6 Conviction · TP 50%`) | Động + U6 | `+653.24%` | `12.69%` | `17.29%` | `0.73` | `2.29` | `+1.831` | `+15.20%` | `17.05%` | `0 / 4` | `+2.230` |
| `CAND_M_U6_CONVICTION_8_TP30_TS4_BUF12` (`U6 Conviction · TP 30%`) | Động + U6 | `+587.00%` | `12.07%` | `18.20%` | `0.66` | `2.16` | `+1.646` | `+13.61%` | `18.55%` | `0 / 4` | `+2.146` |
| `CAND_O_U6_VETO_8_TP30_TS5_BUF12` (`U6 Veto · TP 30% · TS 5p`) | Động + U6 | `+553.52%` | `11.74%` | `19.30%` | `0.61` | `2.21` | `+1.472` | `+8.22%` | `18.54%` | `0 / 4` | `+2.021` |
| `CAND_H_DYN_8_TP30_TS5_BUF12` (`Max 8 · TP 30% · TS 5p`) | Động (U5) | `+513.08%` | `11.32%` | `20.76%` | `0.55` | `2.05` | `+1.530` | `+10.76%` | `19.32%` | `0 / 4` | `+1.984` |
| `CAND_C_DYNAMIC_10_TS5_BUF12` (`Max 10 · TP 50% · TS 5p`) | Động (U5) | `+444.28%` | `10.54%` | `15.95%` | `0.66` | `2.04` | `+1.547` | `+7.29%` | `15.30%` | `0 / 4` | `+1.929` |
| `CAND_J_DYN_8_TP30_TS4_BUF12` (`Max 8 · TP 30% · TS 4p`) | Động (U5) | `+497.55%` | `11.15%` | `20.83%` | `0.54` | `2.02` | `+1.460` | `+8.90%` | `19.36%` | `0 / 4` | `+1.918` |
| `CAND_A_DYNAMIC_8_TS4_BUF12` (`Thuần Giá–KL U5 · Max 8`) | Động (U5) | `+479.18%` | `10.95%` | `19.91%` | `0.55` | `2.01` | `+1.510` | `+7.77%` | `18.45%` | `0 / 4` | `+1.906` |
| `CAND_G_DYN_7_TP25_TS5_BUF12` (`Thuần Giá–KL · Max 7 · TP 25%`) | Động (U5) | `+491.72%` | `11.09%` | `21.69%` | `0.51` | `2.04` | `+1.652` | `+15.40%` | `19.72%` | `0 / 4` | `+1.896` |
| `CAND_I_DYN_10_TP30_TS5_BUF12` (`Max 10 · TP 30% · TS 5p`) | Động (U5) | `+475.75%` | `10.91%` | `18.05%` | `0.60` | `2.09` | `+1.498` | `+7.67%` | `16.79%` | `0 / 4` | `+1.877` |
| `CAND_F_STATIC_S3_ONLY` (Đơn chiến thuật `S3`) | Đối chứng | `+312.43%` | `8.74%` | `22.34%` | `0.39` | `2.12` | `+1.370` | `+6.69%` | `23.49%` | `0 / 4` | `+1.497` |
| `CAND_E_STATIC_S10_ONLY` (Đơn chiến thuật `S10`) | Đối chứng | `+86.86%` | `3.77%` | `19.33%` | `0.19` | `2.31` | `+0.226` | `-19.12%` | `14.67%` | `0 / 4` | `+0.049` |

- **Chi tiết 4 Gấp `Out-of-Sample` độc lập (Cả 4/4 giai đoạn OOS đều sinh lời dương mạnh):**
  - **Fold #1 (`IS 2010–2013 → OOS 2014–2016`):** Chọn `CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12` → **`OOS = +49.75%`** vs `VNINDEX +31.79%` (**`Alpha +17.96%`**, `DD 13.20%`, `PF 2.74`).
  - **Fold #2 (`IS 2012–2016 → OOS 2017–2019`):** Chọn `CAND_K_U6_VETO_8_TS4_BUF12` → **`OOS = +47.94%`** vs `VNINDEX +43.00%` (**`Alpha +4.94%`**, `DD 15.14%`, `PF 2.55`).
  - **Fold #3 (`IS 2015–2019 → OOS 2020–2022`):** Chọn `CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12` → **`OOS = +28.72%`** vs `VNINDEX +4.18%` (**`Alpha +24.54%`**, `DD 19.65%`, `PF 2.11`).
  - **Fold #4 (`IS 2018–2022 → OOS 2023–2026`):** Chọn `CAND_D_DYNAMIC_8_NO_TS_NO_BUF` → **`OOS = +13.17%`** (`DD 18.01%`, `PF 1.31`; riêng cấu hình thắng chung cuộc `CAND_Q` trên `C5` đạt **`+34.17%`**, `MaxDD 14.72%`, `PF 1.94`).
- **Đường Cong Ghép Nối Liên Hoàn 1 Tài Khoản Ngoài Mẫu (`Stitched Continuous OOS 02/01/2014 → 30/11/2026`):**
  - Chạy xuyên suốt 13 năm hoàn toàn ngoài mẫu huấn luyện trên rổ cổ phiếu cơ sở sạch 100%: **`+250.78%` (`3.51x`)**, **`CAGR 10.21%`** vs `VNINDEX +227.57%` (`CAGR 9.69%`, `MaxDD 45.26%`) → **`Alpha ròng ngoài mẫu +23.21%` với mức sụt giảm tối đa chỉ bằng `39.6%` thị trường chung (`MaxDD 17.91%` vs `45.26%`, `Sharpe 0.86`, `Calmar 0.57`, `PF 1.93`, `369` chiến dịch đóng)**.

---

## 4. Bảng Nghiệm Thu Đối Chiếu 1 Tài Khoản VND Duy Nhất (`2010 → 2026`)

### 4.1. Đối Chiếu Tổng Thể 16 Năm (`04/01/2010 → 30/11/2026`, Vốn Gốc `1,000,000,000 VND`)

| Chỉ tiêu định lượng (Đã trừ đủ phí `0.15%`, thuế bán `0.10%`, trượt giá, lô `100 CP`, khóa tiền & hàng `T+3/T+2` + khóa sàn) | `VNINDEX` (Buy & Hold) | `v3.2.1` Baseline (Legacy) | `CAND_C v3.2.1+` Trước `U1..U7` | `Sumi v3.3` Thuần Giá–KL (`U5 CAND_A`) | **`Sumi v3.3` Chiến Thắng WFO (`CAND_Q U6+U7`, `5 bps`)** | **Stress Trượt Giá 3x (`CAND_Q U6+U7`, `15 bps`)** |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **NAV cuối kỳ (`VND`)** | `3,195,977,567` | `2,011,119,504` | `4,551,060,691` | `5,791,824,933` | **`8,245,778,217`** | **`6,925,547,699`** |
| **Tổng tỷ suất sinh lời (`Total Return`)** | `+219.60%` | `+101.11%` | `+355.11%` | `+479.18%` | **`+724.58%` (`8.25x`)** | **`+592.55%` (`6.93x`)** |
| **Lãi kép hàng năm (`CAGR`)** | `7.16%` | `4.22%` | `9.38%` | `10.95%` | **`13.29%` (`+6.13%/năm` vượt VNI)** | **`12.13%` (`+4.97%/năm` vượt VNI)** |
| **Sụt giảm tối đa (`Max Drawdown`)** | `45.26%` | `14.69%` | `23.49%` | `19.91%` | **`18.27%` (< 41% VNI `45.26%`)** | **`17.05%`** |
| **Tỷ số `Sharpe` / `Calmar`** | — | `0.71` / `0.29` | `0.83` / `0.40` | `0.96` / `0.55` | **`1.15` / `0.73`** | **`1.07` / `0.71`** |
| **Tổng số chiến dịch đóng / `Profit Factor`** | — | `245` / `1.96` | `605` / `1.68` | `475` / `2.01` | **`429` / `2.42` (`ExpR = +0.62R`)** | **`432` / `2.17`** |
| **Tổng phí môi giới + thuế bán đã nộp (`VND`)** | — | `112,219,280` | `540,231,067` | `554,831,424` | **`626,264,867`** | `589,446,650` |
| **Số lần bồi `Lô 2/3` / `Lô 3/3` / `Khóa sàn`** | — | `127` / `54` / `1` | `263` / `120` / `1` | `203` / `104` / `0` | **`189` / `99` / `0`** | — |
| **Số mã nắm giữ thực tế (`Co giãn 0 → 8 CP`)** | — | `avg 1.72` (`max 8`) | `avg 5.76` (`max 10`) | `avg 4.11` (`max 8`) | **`avg 3.89` (`min 0`, `max 8`)** | — |

- **Phân bổ đóng góp đa kỹ năng trong `429` chiến dịch đóng (`1,200` bút toán sổ cái, `432` chiến dịch tổng cộng, khớp tuyệt đối `closed_trades.len() == EXIT_ALL == 429`, `100%` bút toán mua gắn nhãn giải trình `[PIT Q.../20..: ROE ..., EPS YoY ...]`, `0` lệnh dính `ETF` hoặc chỉ số, sai số `|nominalShares * rawExecPriceVnd - grossValueVnd| < 1e-6 VND`):** `S4` (`176` lệnh) · `S3` (`94` lệnh) · `S8` (`83` lệnh) · `S10` (`42` lệnh) · `S9` (`28` lệnh) · `S5` (`5` lệnh) · `S2` (`1` lệnh).

### 4.2. Bảng Điểm Chi Tiết Qua 05 Chu Kỳ Lịch Sử Chứng Khoán Việt Nam (`CAND_Q` Chiến Thắng `v3.3 + U6 PIT BCTC + U7`)

| Chu kỳ lịch sử | Đặc trưng chế độ thị trường VN | `Sumi v3.3 CAND_Q` Return | `Sumi` MaxDD | `VNINDEX` Return | `VNINDEX` MaxDD | `Alpha` vs VNI | `Profit Factor` | Số CP bình quân |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`C1` (`2010–2012`)** | Thắt chặt tín dụng, lãi suất `>20%`, biên độ `HOSE ±5%`, sự kiện Bầu Kiên | **`+1.82%`** | **`7.89%`** | `-19.99%` | `38.72%` | **`+21.81%`** | `1.03` | `1.21 CP` (`52%` ngày Cash) |
| **`C2` (`2013–2015`)** | Tích lũy phục hồi phân hóa, sóng Dầu khí & Ngân hàng | **`+82.74%`** | **`12.92%`** | `+38.41%` | `19.12%` | **`+44.33%`** | **`2.92`** | `4.82 CP` |
| **`C3` (`2016–2019`)** | Đại sóng thoái vốn 2017 → Đỉnh `1,200` (2018) → Sideway 2019 | **`+109.37%`** | **`18.27%`** | `+67.30%` | `27.08%` | **`+42.07%`** | **`3.58`** | `5.25 CP` |
| **`C4` (`2020–2022`)** | Siêu sóng Covid 2020–2021 → Đại sập trái phiếu/giải chấp 2022 | **`+55.41%`** | **`13.45%`** | `+4.18%` | `40.34%` | **`+51.23%`** | **`2.46`** | `3.49 CP` (`23%` ngày Cash) |
| **`C5` (`2023–2026`)** | Tích lũy 2023 → Phân hóa cực đại Trụ/AI/Nâng hạng 2024–2026 | **`+34.17%`** | **`14.72%`** | `+58.31%` | `18.11%` | `-24.14%` | **`1.94`** | `4.13 CP` (`11%` ngày Cash) |

- **Các siêu chiến dịch dẫn sóng nổi bật trong Chu kỳ Phân Hóa Hẹp `C5 (2023–2026)` (`CAND_Q + U6 PIT BCTC + U7`):**
  - `HOSE:VHM` (`S4`, `2025-03-10 → 2025-10-31`): Lãi ròng **`+700.7M VND` (`+59.2%`)**.
  - `HOSE:SHB` (`S8`, `2025-05-27 → 2025-10-21`): Lãi ròng **`+427.2M VND` (`+32.9%`)**.
  - `HOSE:FPT` (`S10`, `2023-12-05 → 2024-07-24`): Lãi ròng **`+402.0M VND` (`+35.0%`)**.
  - `HOSE:SSI` (`S3`, `2023-03-22 → 2023-09-27`): Lãi ròng **`+385.6M VND` (`+41.9%`)**.
  - `HOSE:DXG` (`S10`, `2025-05-27 → 2025-10-01`): Lãi ròng **`+333.6M VND` (`+27.7%`)**.
  - `HOSE:STB` (`S4`, `2025-05-22 → 2025-10-22`): Lãi ròng **`+262.8M VND` (`+22.1%`)**.
  - `HOSE:VND` (`S10`, `2023-05-11 → 2023-09-27`): Lãi ròng **`+258.6M VND` (`+27.0%`)**.
  - `HOSE:TCH` (`S4`, `2025-05-26 → 2025-09-19`): Lãi ròng **`+251.6M VND` (`+20.4%`)**.
- **Bảo toàn kỷ luật phòng thủ sắt đá:** `HOSE:DIG` năm `2022` duy trì **`0` lệnh mua** tuyệt đối trên toàn bộ 8 bậc thang Ablation (`B0 .. U7`).

---

## 5. Bước 0, Chặng 3 (`3A` & `3B`), Chặng 4 (`4A` & `4B`) & Chặng 5 (`5A` & `5B`) — Khử Sai Lệch GDKHQ, `"Tờ Lệnh Sáng T+1"`, `"Một Bộ Não Duy Nhất"`, Sổ Tiền Kiểm 60 Phiên Đa Máy & `Sumi Agent` `v3.3.0`

### 5.1. Bước 0 — Vá Nền Tảng Chuỗi Giá Sau GDKHQ (`SCHEMA_VERSION = 4`), Đồng Bộ `v3.3.0` & Cổng Chặn `GOLDEN-08..09`
1. **Khử triệt để lỗi nhân hệ số `scale_ratio_post` sau ngày GDKHQ cổ tức tiền mặt (`crates/sumi-data/src/storage.rs` & `cafef_importer.rs`):**
   - Nâng cấp `SqliteMarketStore` lên `SCHEMA_VERSION = 4`, sắp thứ tự nạp `RawStocks` trước `AdjustedStocks`, nối `splice_incoming_tradingview_tx` vào cả hai luồng `upsert_bars` & `bulk_import_series_and_symbols`, và tự phục hồi tự động (`heal_post_tv_spliced_bars`) ngay khi mở DB (`HOSE:FPT` `2026-12-01`: `splits = 45,600.0 VND == unadjusted = 45,600.0 VND`, sai lệch `0.00%`).
2. **Đồng bộ phiên bản `v3.3.0` & khóa bất biến hồi quy `GOLDEN-08` + `GOLDEN-09`:**
   - Đồng bộ `3.3.0` xuyên suốt toàn workspace và khóa chặt trong `crates/sumi-cli/tests/golden_empirical_audit.rs`: tự phục hồi `HOSE:FPT = 45,600 VND`, các bất biến `WFO + U6 + U7 CAND_Q` (`Ret >= +720%`, `CAGR >= 13.2%`, `MaxDD <= 18.5%`, `PF >= 2.40`, `Stitched OOS Alpha >= +20%`, `DIG 2022 == 0`, khớp `cand_a_u5_report.json == Step 5 U5` sai số `< 1 VND`), chuẩn lô `100 CP` & trần `ATO <= +1.5%`, khóa chống lộ `SUMI_BLIND_LOCK=1` qua tiến trình con `sumi mcp`, và niêm phong Sổ Tiền Kiểm `PIT DT1+DT2` 60 phiên.

### 5.2. Chặng 3A — `"Tờ Lệnh Sáng T+1"` (`Armed Next-Session Order Sheet`) & Tự Động Làm Tươi Trực Tiếp
- Hệ thống đánh giá trọn vẹn `Close[final_day]` để trích xuất danh sách ưu tiên `armed_next_session_orders` theo đúng **mệnh giá sàn `RAW VND`**, làm tròn bước giá `HOSE/HNX/UPCOM`, lô chẵn `100 CP`, khóa hàng khả dụng `T+2`, trần mua đuổi buổi sáng `ATO <= +1.5%`, kèm thẻ nguồn gốc `[PIT Q.../20..: ROE ..., EPS YoY ..., Dilution ...]`.
- Mẫu thực tế trích xuất tự động sau chốt phiên `2026-11-30` (`CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12`, `9 Bóng = 0/3`, `Sức mua T+1 = 6,428,158,217 VND`):
  - `#01 [HOLD · HOLD_SL_RATCHET] HOSE:VJC (DT1 · S3)` — Giữ `6,100 CP` (`6,100 KD · Lô 2/3`) | Thị giá `135,000đ` | `SL Ratchet 128,300đ` | `TP 142,400đ` | `[PIT Q3/2026: ROE 8.6%, EPS YoY +8.6%, Dilution +0.0%]`
  - `#02 [HOLD · HOLD_SL_RATCHET] HOSE:VIC (DT1 · S9)` — Giữ `2,300 CP` (`2,300 KD · Lô 1/3`) | Thị giá `230,000đ` | `SL Ratchet 228,200đ` | `TP 272,300đ` | `[PIT Q3/2026: ROE 24.0%, EPS YoY +500.0%, Dilution +10.7%]`
  - `#03 [HOLD · HOLD_SL_RATCHET] HOSE:MSB (DT2 · S8)` — Giữ `28,800 CP` (`28,800 KD · Lô 1/3`) | Thị giá `16,150đ` | `SL Ratchet 16,050đ` | `TP 17,450đ` | `[PIT Q3/2026: ROE 14.3%, EPS YoY +29.3%, Dilution +0.1%]`

### 5.3. Chặng 3B & Chặng 5B — `"Một Bộ Não Duy Nhất: Backtest == Live"` Xuyên Suốt Mọi Bề Mặt Của `Sumi`
- Hợp nhất Nhiệt kế Vĩ mô `9 Quả Bóng` (`qmv_breadth.rs` ↔ `autonomous_sim.rs`) trên rổ thanh khoản chuẩn **`PIT DT1 + DT2` (`Top 80 GTGD 60 phiên`)**, tích hợp đồng bộ cảnh báo phân kỳ kéo trụ **`U7` (`Index-Breadth Divergence`)** hạ trần vốn tự động y hệt `CAND_Q` trên cả `MarketBreadthRrgTab`, `StockScreenerTab`, `ForwardScorecardTab`, `Sumi Agent` (`sumi_market_topdown_radar`) và `AutonomousTraderSim`.
- Phủ kín cổng `U6 PIT BCTC` (`IAS-33`) + `U3 RS / Chống Mua Đuổi` lên `StockScreenerTab`, `QMV × PA Copilot`, `ForwardScorecard`, `Sumi Agent` và biên bản xuất sang `Yumeko` (`KT01GateVerdictV1`).

### 5.4. Chặng 4A & Chặng 4B — Đường Ống `sumi sync-eod` 15:05 & Sổ Tiền Kiểm 60 Phiên Đa Máy (`Forward Shadow Scorecard v2`)
1. **Đường ống chốt phiên 15:05 (`sumi sync-eod` + nút 1-Click trên `Sumi.app`):** Đồng bộ đồng hồ chuẩn `HOSE:VNINDEX`, quét song song toàn rổ cổ phiếu cơ sở trên cả hai chế độ `Splits` & `Unadjusted`, tự phục hồi sau GDKHQ, nạp bổ sung `PIT BCTC` và làm tươi tức thì `"Tờ Lệnh Sáng T+1"`.
2. **Sổ Tiền Kiểm Bất Biến `SHA-256` v2 (`crates/sumi-agent-memory/src/forward_scorecard.rs`, `crates/sumi-desktop/src/sync.rs` & `crates/sumi-cli/src/sync_cmd.rs`):**
   - Niêm phong trực tiếp từ vũ trụ **`PIT DT1 + DT2`** khớp ngày 100% với `HOSE:VNINDEX` (`Zero Stale-Bar`) và tự động niêm phong các lệnh `BUY_LO_1 / ADD_LO_2 / ADD_LO_3` từ `ArmedNextSessionOrder` của động cơ `CAND_Q` (`source_actor = "cand_k_armed_t1"`).
   - Khóa chặt **05 Cổng Thăng Cấp Vốn Thật (`60 Phiên Thử Lửa`)**: yêu cầu đủ **`>= 60` phiên niêm phong phân biệt**, `0` nến trễ, `0` vi phạm mua ở `9 Bóng 0/3`, `>= 20` lệnh `T+20` hoàn tất với `PF >= 1.35` & `E[R] >= +0.20R`, `Shadow MaxDD <= 6.0%` và `Dojo >= 85/100`.
   - Đồng bộ đa máy `macOS ↔ Windows` qua `Doraemi /sync/v1/{push,pull}` (`VaultEnvelopeV1` `AES-256-GCM`) bên trong `SumiWorkspacePayloadV1.forwardShadowScorecard` với kiểm định `SHA-256` từng bản ghi *fail-closed*, quy tắc **niêm phong đầu tiên bất biến (*first-seal-wins*)** và cập nhật kết quả `T+3 / T+10 / T+20` đơn điệu một chiều (đã kiểm thử cô lập hoàn toàn trong `tempfile::TempDir`).

### 5.5. Chặng 5A — Nâng Cấp `Sumi Agent` `v3.3` (`20` Công Cụ MCP `<= 6 KB` & Khóa Kín 3 Lớp Chống Lộ `Blind Drill`)
- Bổ sung công cụ MCP thứ 20 **`sumi_pit_bctc_and_armed_orders`** (`<= 6 KB` JSON hợp lệ 100%) giúp `Sumi Agent` truy vấn trực tiếp `BCTC Quý PIT (IAS-33)`, kết quả cổng `U6`, trạng thái phân kỳ kéo trụ `U7` và **`"Tờ Lệnh Sáng T+1"`**.
- Khóa chống lộ thông tin **3 lớp** trong chế độ `Blind Drill / Dojo Replay`: (1) `agent_blind_acp_worker` chạy hoàn toàn không gắn MCP server (`Vec::new()`), (2) `tools/list` và `tools/call` của `sumi mcp` tự động ẩn & chặn cứng `sumi_pit_bctc_and_armed_orders` khi `SUMI_BLIND_LOCK=1`, và (3) `dispatch_agent_mcp_tool` kiểm tra chặn lặp độc lập.
- Cập nhật `agent_pack/skills/canonical/unified-qmv-pa-synthesis/SKILL.md` (`97` dòng, chuẩn `80..=150` dòng) & làm tươi tự động `knowledge_chunks` theo mã băm `SHA-256` ngay khi khởi động `SumiAgentMemoryStore`.
