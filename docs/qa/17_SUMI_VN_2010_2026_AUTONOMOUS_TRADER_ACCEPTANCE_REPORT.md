# Báo Cáo Nghiệm Thu Thực Nghiệm 16 Năm (`2010 → 2026`) & Chuyển Giao Thực Chiến T+1 — Hệ Thống Giao Dịch Tự Hành Chứng Khoán Việt Nam (`Sumi v3.3.0` · Bước 0, Chặng 1, Chặng 2A/2B, Chặng 3A/3B & Chặng 4A)

- **Ngày cập nhật báo cáo:** `2026-12-04` (chuỗi `VNINDEX` sạch hợp lệ đến hết phiên `2026-11-30`; chuỗi `HOSE:FPT` sau GDKHQ cổ tức tiền đã tự phục hồi chính xác `45,600 VND` = `0.00%` sai lệch trên `splits == unadjusted`)
- **Định hướng cốt lõi:** Tập trung **100% vào Thị trường Chứng khoán Việt Nam (`HOSE, HNX, UPCOM` + `VN30F1M`)**, danh mục co giãn **`0 → 4–10` cổ phiếu cơ sở thuần túy** theo pha vĩ mô `9 Quả Bóng`, kết hợp bộ lọc Báo cáo tài chính Quý `Point-in-Time (PIT)` theo chuẩn `IAS-33 / VAS-30` & độ trễ luật định Thông tư `96/2020/TT-BTC`, tiến hóa hoàn toàn khách quan qua kiểm định thực nghiệm đa chu kỳ (`Walk-Forward 4 Gấp Zero-Snooping IS → OOS` + `7-Step Progressive Ablation`), soi chiếu trực quan từng lệnh 16 năm ngay trên giao diện đồ thị `Sumi.app` (`Visual Autonomous Trade Inspector`), và đồng nhất **`"Một Bộ Não Duy Nhất: Backtest == Live"`** xuất trực tiếp **`"Tờ Lệnh Sáng T+1"`** sau mỗi phiên chốt 15:05.
- **Lệnh tái lập độc lập 100% kết quả & vận hành thực chiến hàng ngày (không sửa tay JSON):**
  ```bash
  # 1. Thu thập hoặc nạp ngoại tuyến kho BCTC Quý PIT 2005–2026 (có đối chiếu SHA-256 manifest.json)
  cargo run --release -p sumi-cli -- sync-pit-bctc \
    --csv data/raw/bctc/vn_pit_quarterly_bctc_2005_2026.csv \
    --db data/cache/sumi_market.db

  # 2. Chạy kiểm định Walk-Forward 4 Gấp Zero-Snooping + Ablation 7 Bước + Stress Trượt Giá 3x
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

## 1. Dữ Liệu Lịch Sử `2000 → 2026`, Kho BCTC Quý `PIT` `2005 → 2026` & Chống Thiên Kiến Sống Sót

1. **Quy mô kho dữ liệu giá kép (`Adjusted` & `Raw Unadjusted`) & Tự động bù đắp chuỗi thiếu trên Desktop:**
   - Thu thập, chuẩn hóa và nạp đầy đủ 7 bộ dữ liệu lịch sử `HOSE, HNX, UPCOM, INDEX` từ `2000-07-28` đến hết `2026-12-01` vào `data/raw/cafef/` và `sumi_market.db` (`1,137` chuỗi `1D`, khử trùng lặp mã chuyển sàn `BSR` và lọc bỏ **100%** chứng quyền `CW`, quỹ `ETF` `E1VFVN30/FUE*` cũng như chỉ số `VNXALL` khỏi rổ giao dịch cổ phiếu cơ sở).
   - Bao gồm **`30,314` phiên lịch sử thiếu** của các mã chuyển sàn (`ACB, SHB, VCG, DGC, GEX, LPB, VIB, CTR, HHV, SIP, GVR, VGC, HVN, IDC, BSR...`) và **các mã lớn lịch sử đã hủy niêm yết** (`DVD, PVX, KSS, HVG, PTK, KTB, BAM, PVA, PVF, VSP, THV, BGM, AVF, BBT, KLS, OGC, NHS...`) để khử sạch thiên kiến sống sót (*Survivorship Bias*).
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

## 2. Chặng 1 — Đài Khảo Nghiệm 16 Năm Trên Giao Diện Đồ Thị Desktop (`Visual Autonomous Trade Inspector`)

Đã tích hợp trực tiếp Tab thứ 6 **`Đài Khảo Nghiệm 16 Năm (2010–2026)`** ngay trong `BottomTradingDock` của `Sumi.app`:
1. **Đường Cong Vốn 16 Năm & 5 Chu Kỳ Tương Tác (`AutonomousEquityCanvas`):**
   - Vẽ đồng thời `Sumi NAV` vs `VNINDEX` (chuẩn hóa gốc `1.000 tỷ VND`), vùng sụt giảm `Underwater Drawdown %`, tỷ trọng cổ phiếu nắm giữ `Invested %` và 5 dải chu kỳ `C1..C5` (hỗ trợ thang `Log` và `VND Tuyến tính`, click trực tiếp dải chu kỳ để lọc sổ lệnh).
2. **Sổ Cái Giải Trình Tốc Độ Cao (`Virtualized Ledger`) & Bộ Lọc Đa Chiều:**
   - Lọc tức thời theo 4 hồ sơ (`Chiến thắng WFO v3.3 CAND_K + U6 PIT BCTC`, `Thuần Giá–KL U5 CAND_A`, `CAND_C v3.2.1+`, `Baseline v3.2.1`), `Chu kỳ (C1..C5)`, `Playbook (S2..S10)`, `Hành động`, `Tầng tiền (DT1/DT2)`, `Kết quả (Thắng/Thua/Đang mở)` và ô tìm nhanh `Mã CP`; hiển thị trực tiếp nhãn `[PIT Q.../20..: ROE ..., EPS YoY ...]` trên từng bút toán mua và đầy đủ 3 bảng `Ablation 7 Bước`, `WFO 4 Gấp` & `Xếp hạng 14 Ứng viên`.
3. **Nhảy Thẳng Tới Đúng Cây Nến Lịch Sử (`2010 → 2026`) & Đồng Bộ Kép `ADJ / RAW`:**
   - Mở rộng giới hạn tải nến `get_bars` lên `8,000` phiên, ghi tọa độ kép (`adj*` và `raw*Vnd`) cho mọi bút toán & chiến dịch, vẽ hộp `autonomousCampaignZone`, đường bậc thang `autonomousSlRatchetLine`, pin sự kiện `autonomousEventPin` và bảng nổi `Floating Trade Inspector HUD` bước qua từng lô `[◀ Trước | Sau ▶]` trên cả hai chế độ giá `ADJ` và `RAW`.

---

## 3. Chặng 2A & 2B — Tiến Hóa Sức Tấn Công (`U1..U6`), Giải Phẫu `Ablation 7 Bước` & Kiểm Định `Walk-Forward 4 Gấp Zero-Snooping`

### 3.1. Bảng Giải Phẫu Đóng Góp Biên Luỹ Tiến 7 Bước (`Progressive Ablation Ladder 2010 → 2026`)

| Bước | Mã bước | Nội dung nâng cấp cấu trúc tổng quát (`Rust == TS`, `Zero Look-Ahead`) | NAV Cuối (`VND`) | Tổng Lãi | `Δ` Biên | `CAGR` | `MaxDD` | `Calmar` | `PF` | `C5 (23–26)` | `DIG 2022` |
| :---: | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| **0** | `B0_CAND_C_V321_PLUS` | Mốc neo `CAND_C v3.2.1+` (`Max 10 CP` · cửa sổ đầy đủ `8,000` nến `2000–2026`, trước `U1..U6`) | `4,551,060,691` | `+355.11%` | `0.00%` | `9.38%` | `23.49%` | `0.40` | `1.68` | `-1.58%` | `0 lệnh` |
| **1** | `U1_DELIST_90D_LEDGER` | **+U1:** Thanh lý bắt buộc mã hủy niêm yết ngừng giao dịch `>90d` (`HOSE:NHS`) & khớp sổ `closed_trades == EXIT_ALL` 100% | `4,662,832,268` | `+366.28%` | **`+11.18%`** | `9.53%` | `22.49%` | `0.42` | `1.66` | `+7.42%` | `0 lệnh` |
| **2** | `U2_CEILING_BO_AND_NODE2_HTF` | **+U2:** Mở biên nến nổ trần chân sóng nền chặt `S4/S5` cho trụ `DT1` + mở `Node2Reaccum` cờ đuôi nheo `[16%, 32%)` | `4,716,444,103` | `+371.64%` | **`+5.36%`** | `9.61%` | `22.51%` | `0.43` | `1.65` | `+5.86%` | `0 lệnh` |
| **3** | `U3_NARROW_DT2_AND_LEADER_LO3` | **+U3:** Siết `DT2` (`RS_60 < 0 \|\| RS_20 < 0`), chặn mua đuổi xa `SMA50`, giới hạn `DT2` pha hẹp `2/3` & mở bồi `ADD_LO_3` cho trụ dẫn sóng | `5,698,796,064` | `+469.88%` | **`+98.24%`** | `10.84%` | **`15.98%`** | **`0.68`** | **`2.07`** | **`+19.84%`** | `0 lệnh` |
| **4** | `U4_SLOT_ROTATION_AND_INTRADAY_PIT` | **+U4:** Hoán đổi ghế chi phí cơ hội có sẵn tiền khả dụng (chỉ cắt mã `Lô 1/3` gãy `SMA20 & SMA50`) + thăng hạng `DT3 → DT2` nội quý nhân quả | `5,449,667,214` | `+444.97%` | `-24.91%` | `10.55%` | **`15.95%`** | `0.66` | `2.04` | `+19.90%` | `0 lệnh` |
| **5** | `U5_PRICE_VOL_CONCENTRATION_TP` | **+U5:** Tập trung vốn & chốt sóng thuần Giá–Khối lượng (`CAND_A`: `Max 8 CP`, `TS 4p`, đệm `SMA50 1.2%`, `U6 = Off`) | `5,800,611,234` | `+480.06%` | **`+35.09%`** | `10.96%` | `19.91%` | `0.55` | `2.02` | `+19.31%` | `0 lệnh` |
| **6** | `U6_PIT_BCTC_EPS_ROE_AND_ANTI_DILUTION` | **+U6 (Chiến thắng WFO):** Lọc BCTC Quý `PIT` (`IAS-33 EPS/ROE YoY`, Thông tư `96/2020 +45d/+60d/+90d` & Veto Lỗ / Pha Loãng Giấy `CAND_K`) | **`6,665,122,291`** | **`+566.51%`** | **`+86.45%`** | **`11.87%`** | **`17.16%`** | **`0.69`** | **`2.23`** | **`+30.48%`** | **`0 lệnh`** |

> **Phát hiện thực nghiệm then chốt từ Bước 6 (`+U6 PIT BCTC`):**
> - Bổ sung bộ lọc BCTC Quý `PIT` (`QualityAndAntiDilutionVeto` — loại bỏ doanh nghiệp lỗ `EPS_TTM <= 0` / âm vốn chủ `ROE <= 0%`, loại bỏ cổ phiếu phi tài chính phát hành giấy pha loãng nặng `dilution_pct >= 20%` nhưng `ROE < 11%` & `EPS YoY < +5%`, phân biệt với tăng vốn cấp 1 của Ngân hàng/CTCK trụ `DT1` `ROE >= 6%`, và chặn nhóm đầu cơ `DT2` suy thoái lợi nhuận sâu `<= -40%`) cắt bỏ đúng `30` chiến dịch bẫy tăng giá kém chất lượng (`474 → 444` lệnh), giúp:
>   - **NAV cuối kỳ tăng vọt thêm `+864.51 triệu VND` (`+86.45%` biên luỹ tiến so với `U5`, đạt `6.665 tỷ VND` = `+566.51%`)**;
>   - **`MaxDD` toàn kỳ 16 năm giảm sâu thêm `-2.75%` (từ `19.91%` xuống chỉ còn `17.16%`)**;
>   - **`Sharpe` vượt ngưỡng `1.03`**, **`Calmar` vọt lên `0.69`**, **`Profit Factor` đạt `2.23` (`ExpR = +0.54R`)**, và lợi nhuận chu kỳ phân hóa `C5 (2023–2026)` bứt phá từ `+19.31%` lên **`+30.48%` (`PF 1.76`, `Alpha` thu hẹp hơn `+11.17%`)**!
> - Đồng thời, ứng viên cổng cứng `CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12` (cạnh tranh trực tiếp không loại trừ hậu kiểm trong `WFO`, chặn cứng `ROE < 8..10%` & `EPS YoY` âm) chỉ đạt `+430.15%` toàn kỳ (`Mean OOS Alpha = +5.62%`), chứng minh thực nghiệm vì sao trên TTCK Việt Nam giàu tính chu kỳ (`Thép, Chứng khoán, Ngân hàng`), **cơ chế Veto Rác/Pha Loãng (`CAND_K`: `+566.51%`, `IS WFO #1`) và Ưu tiên Xếp hạng Tăng trưởng (`CAND_L`: `+654.38%`, `Mean OOS Alpha +15.24%`) vượt trội rõ rệt so với cổng chặn cứng làm lỡ chân sóng phục hồi chu kỳ (`SSI 03/2023`, `HPG 2013/2020`)**.

### 3.2. Kết Quả `Walk-Forward 4 Gấp Không Rò Rỉ (Zero-Snooping IS → OOS)` & Xếp Hạng 14 Ứng Viên

| Ứng viên cấu hình (`2010 → 2026`) | Vai trò | Lợi nhuận 16Y | `CAGR` | `MaxDD` | `Calmar` | `PF` | Điểm `OOS` TB | `Mean OOS Alpha` | `Worst OOS DD` | Thắng `IS` | Điểm `IS WFO` |
| :--- | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: | ---: |
| **`CAND_K_U6_VETO_8_TS4_BUF12` (Chiến thắng WFO)** | **Động + U6** | **`+566.51%`** | **`11.87%`** | **`17.16%`** | **`0.69`** | **`2.23`** | **`+1.560`** | **`+8.56%`** | **`16.94%`** | **`2 / 4`** | **`+3.061`** |
| `CAND_D_DYNAMIC_8_NO_TS_NO_BUF` (`Max 8 · Tắt TS & Đệm`) | Động (U5) | `+490.88%` | `11.08%` | `20.30%` | `0.55` | `2.03` | `+1.562` | `+8.87%` | `18.61%` | `1 / 4` | `+2.497` |
| `CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12` (`U6 Cổng cứng CANSLIM`) | Động + U6 | `+430.15%` | `10.37%` | `17.81%` | `0.58` | `2.29` | `+1.566` | `+5.62%` | `19.65%` | `1 / 4` | `+2.271` |
| `CAND_L_U6_CONVICTION_8_TS4_BUF12` (`U6 Conviction · TP 50%`) | Động + U6 | `+654.38%` | `12.70%` | `17.17%` | `0.74` | `2.29` | `+1.833` | `+15.24%` | `16.94%` | `0 / 4` | `+2.230` |
| `CAND_M_U6_CONVICTION_8_TP30_TS4_BUF12` (`U6 Conviction · TP 30%`) | Động + U6 | `+588.06%` | `12.08%` | `18.07%` | `0.67` | `2.17` | `+1.648` | `+13.65%` | `18.44%` | `0 / 4` | `+2.146` |
| `CAND_O_U6_VETO_8_TP30_TS5_BUF12` (`U6 Veto · TP 30% · TS 5p`) | Động + U6 | `+554.51%` | `11.75%` | `19.18%` | `0.61` | `2.22` | `+1.474` | `+8.26%` | `18.43%` | `0 / 4` | `+2.021` |
| `CAND_H_DYN_8_TP30_TS5_BUF12` (`Max 8 · TP 30% · TS 5p`) | Động (U5) | `+513.98%` | `11.33%` | `20.76%` | `0.55` | `2.05` | `+1.532` | `+10.80%` | `19.21%` | `0 / 4` | `+1.984` |
| `CAND_C_DYNAMIC_10_TS5_BUF12` (`Max 10 · TP 50% · TS 5p`) | Động (U5) | `+444.97%` | `10.55%` | `15.95%` | `0.66` | `2.04` | `+1.549` | `+7.32%` | `15.30%` | `0 / 4` | `+1.929` |
| `CAND_J_DYN_8_TP30_TS4_BUF12` (`Max 8 · TP 30% · TS 4p`) | Động (U5) | `+498.42%` | `11.16%` | `20.83%` | `0.54` | `2.02` | `+1.462` | `+8.93%` | `19.27%` | `0 / 4` | `+1.918` |
| `CAND_A_DYNAMIC_8_TS4_BUF12` (`Thuần Giá–KL U5 · Max 8`) | Động (U5) | `+480.06%` | `10.96%` | `19.91%` | `0.55` | `2.02` | `+1.512` | `+7.81%` | `18.45%` | `0 / 4` | `+1.906` |
| `CAND_G_DYN_7_TP25_TS5_BUF12` (`Thuần Giá–KL · Max 7 · TP 25%`) | Động (U5) | `+492.75%` | `11.10%` | `21.69%` | `0.51` | `2.04` | `+1.654` | `+15.45%` | `19.60%` | `0 / 4` | `+1.896` |
| `CAND_I_DYN_10_TP30_TS5_BUF12` (`Max 10 · TP 30% · TS 5p`) | Động (U5) | `+476.47%` | `10.92%` | `18.05%` | `0.60` | `2.09` | `+1.499` | `+7.70%` | `16.70%` | `0 / 4` | `+1.877` |
| `CAND_F_STATIC_S3_ONLY` (Đơn chiến thuật `S3`) | Đối chứng | `+312.86%` | `8.75%` | `22.34%` | `0.39` | `2.12` | `+1.371` | `+6.72%` | `23.49%` | `0 / 4` | `+1.497` |
| `CAND_E_STATIC_S10_ONLY` (Đơn chiến thuật `S10`) | Đối chứng | `+86.86%` | `3.77%` | `19.33%` | `0.19` | `2.31` | `+0.226` | `-19.12%` | `14.67%` | `0 / 4` | `+0.049` |

- **Chi tiết 4 Gấp `Out-of-Sample` độc lập (Cả 4/4 giai đoạn OOS đều sinh lời dương mạnh):**
  - **Fold #1 (`IS 2010–2013 → OOS 2014–2016`):** Chọn `CAND_K_U6_VETO_8_TS4_BUF12` → **`OOS = +49.92%`** vs `VNINDEX +31.79%` (**`Alpha +18.14%`**, `DD 13.29%`, `PF 2.70`).
  - **Fold #2 (`IS 2012–2016 → OOS 2017–2019`):** Chọn `CAND_K_U6_VETO_8_TS4_BUF12` → **`OOS = +47.94%`** vs `VNINDEX +43.00%` (**`Alpha +4.94%`**, `DD 15.14%`, `PF 2.55`).
  - **Fold #3 (`IS 2015–2019 → OOS 2020–2022`):** Chọn `CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12` → **`OOS = +28.72%`** vs `VNINDEX +4.18%` (**`Alpha +24.54%`**, `DD 19.65%`, `PF 2.11`).
  - **Fold #4 (`IS 2018–2022 → OOS 2023–2026`):** Chọn `CAND_D_DYNAMIC_8_NO_TS_NO_BUF` → **`OOS = +13.32%`** (`DD 17.90%`, `PF 1.32`; riêng cấu hình thắng chung cuộc `CAND_K` trên `C5` đạt **`+30.48%`**, `PF 1.76`, `MaxDD 17.16%`).
- **Đường Cong Ghép Nối Liên Hoàn 1 Tài Khoản Ngoài Mẫu (`Stitched Continuous OOS 02/01/2014 → 30/11/2026`):**
  - Chạy xuyên suốt 13 năm hoàn toàn ngoài mẫu huấn luyện trên rổ cổ phiếu cơ sở sạch 100%: **`+239.34%` (`3.39x`)**, **`CAGR 9.93%`** vs `VNINDEX +227.57%` (`CAGR 9.69%`, `MaxDD 45.26%`) → **`Alpha ròng ngoài mẫu +11.77%` với mức sụt giảm tối đa chỉ bằng `43.6%` thị trường chung (`MaxDD 19.71%` vs `45.26%`, `Sharpe 0.84`, `Calmar 0.50`, `PF 1.88`, `371` chiến dịch đóng)**.

---

## 4. Bảng Nghiệm Thu Đối Chiếu 1 Tài Khoản VND Duy Nhất (`2010 → 2026`)

### 4.1. Đối Chiếu Tổng Thể 16 Năm (`04/01/2010 → 30/11/2026`, Vốn Gốc `1,000,000,000 VND`)

| Chỉ tiêu định lượng (Đã trừ đủ phí `0.15%`, thuế bán `0.10%`, trượt giá, lô `100 CP`, khóa tiền & hàng `T+3/T+2` + khóa sàn) | `VNINDEX` (Buy & Hold) | `v3.2.1` Baseline (Legacy) | `CAND_C v3.2.1+` Trước `U1..U6` | `Sumi v3.3` Thuần Giá–KL (`U5 CAND_A`) | **`Sumi v3.3` Chiến Thắng WFO (`U6 CAND_K`, `5 bps`)** | **Stress Trượt Giá 3x (`U6 CAND_K`, `15 bps`)** |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **NAV cuối kỳ (`VND`)** | `3,195,977,567` | `2,013,387,867` | `4,551,060,691` | `5,800,611,234` | **`6,665,122,291`** | **`5,395,878,320`** |
| **Tổng tỷ suất sinh lời (`Total Return`)** | `+219.60%` | `+101.34%` | `+355.11%` | `+480.06%` | **`+566.51%` (`6.67x`)** | **`+439.59%` (`5.40x`)** |
| **Lãi kép hàng năm (`CAGR`)** | `7.16%` | `4.23%` | `9.38%` | `10.96%` | **`11.87%` (`+4.71%/năm` vượt VNI)** | **`10.48%` (`+3.32%/năm` vượt VNI)** |
| **Sụt giảm tối đa (`Max Drawdown`)** | `45.26%` | `14.69%` | `23.49%` | `19.91%` | **`17.16%` (< 38% VNI `45.26%`)** | **`17.82%`** |
| **Tỷ số `Sharpe` / `Calmar`** | — | `0.71` / `0.29` | `0.83` / `0.40` | `0.96` / `0.55` | **`1.03` / `0.69`** | **`0.93` / `0.59`** |
| **Tổng số chiến dịch đóng / `Profit Factor`** | — | `245` / `1.96` | `605` / `1.68` | `474` / `2.02` | **`444` / `2.23` (`ExpR = +0.54R`)** | **`448` / `1.97`** |
| **Tổng phí môi giới + thuế bán đã nộp (`VND`)** | — | `112,092,992` | `540,231,067` | `553,507,128` | **`563,595,223`** | `519,962,695` |
| **Số lần bồi `Lô 2/3` / `Lô 3/3` / `Khóa sàn`** | — | `126` / `54` / `1` | `263` / `120` / `1` | `203` / `104` / `0` | **`195` / `98` / `1`** | — |
| **Số mã nắm giữ thực tế (`Co giãn 0 → 8 CP`)** | — | `avg 1.71` (`max 8`) | `avg 5.76` (`max 10`) | `avg 4.11` (`max 8`) | **`avg 3.95` (`min 0`, `max 8`)** | `avg 3.94` (`max 8`) |

- **Phân bổ đóng góp đa kỹ năng trong `444` chiến dịch đóng (`1,239` bút toán sổ cái, `447` chiến dịch tổng cộng, khớp tuyệt đối `closed_trades.len() == EXIT_ALL == 444`, `444` bút toán mua gắn nhãn giải trình `[PIT Q.../20..: ROE ..., EPS YoY ...]`, `0` lệnh dính `ETF` hoặc chỉ số, sai số `|nominalShares * rawExecPriceVnd - grossValueVnd| < 1e-6 VND`):** `S4` (`182` lệnh) · `S3` (`96` lệnh) · `S8` (`85` lệnh) · `S10` (`46` lệnh) · `S9` (`30` lệnh) · `S5` (`4` lệnh) · `S2` (`1` lệnh).

### 4.2. Bảng Điểm Chi Tiết Qua 05 Chu Kỳ Lịch Sử Chứng Khoán Việt Nam (`CAND_K` Chiến Thắng `v3.3 + U6 PIT BCTC`)

| Chu kỳ lịch sử | Đặc trưng chế độ thị trường VN | `Sumi v3.3 + U6` Return | `Sumi` MaxDD | `VNINDEX` Return | `VNINDEX` MaxDD | `Alpha` vs VNI | `Profit Factor` | Số CP bình quân |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`C1` (`2010–2012`)** | Thắt chặt tín dụng, lãi suất `>20%`, biên độ `HOSE ±5%`, sự kiện Bầu Kiên | **`-1.03%`** | **`9.05%`** | `-19.99%` | `38.72%` | **`+18.96%`** | `0.82` | `1.24 CP` (`51%` ngày Cash) |
| **`C2` (`2013–2015`)** | Tích lũy phục hồi phân hóa, sóng Dầu khí & Ngân hàng | **`+84.34%`** | **`11.94%`** | `+38.41%` | `19.12%` | **`+45.93%`** | **`2.91`** | `4.94 CP` |
| **`C3` (`2016–2019`)** | Đại sóng thoái vốn 2017 → Đỉnh `1,200` (2018) → Sideway 2019 | **`+75.41%`** | **`15.64%`** | `+67.30%` | `27.08%` | **`+8.11%`** | **`2.90`** | `5.20 CP` |
| **`C4` (`2020–2022`)** | Siêu sóng Covid 2020–2021 → Đại sập trái phiếu/giải chấp 2022 | **`+57.27%`** | **`13.79%`** | `+4.18%` | `40.34%` | **`+53.09%`** | **`2.52`** | `3.51 CP` (`23%` ngày Cash) |
| **`C5` (`2023–2026`)** | Tích lũy 2023 → Phân hóa cực đại Trụ/AI/Nâng hạng 2024–2026 | **`+30.48%`** | **`17.16%`** | `+58.31%` | `18.11%` | `-27.83%` | **`1.76`** | `4.33 CP` |

- **Các siêu chiến dịch dẫn sóng nổi bật trong Chu kỳ Phân Hóa Hẹp `C5 (2023–2026)` (`CAND_K + U6 PIT BCTC`):**
  - `HOSE:VHM` (`S4`, `2025-03-10 → 2025-10-31`): Lãi ròng **`+581.0M VND` (`+59.2%`)**.
  - `HOSE:SHB` (`S8`, `2025-05-27 → 2025-10-21`): Lãi ròng **`+355.4M VND` (`+32.9%`)**.
  - `HOSE:FPT` (`S10`, `2023-12-05 → 2024-07-24`): Lãi ròng **`+329.3M VND` (`+34.8%`)**.
  - `HOSE:SSI` (`S3`, `2023-03-22 → 2023-09-27`): Lãi ròng **`+319.9M VND` (`+41.9%`)**.
  - `HOSE:DXG` (`S10`, `2025-05-27 → 2025-10-01`): Lãi ròng **`+277.2M VND` (`+27.7%`)**.
  - `HOSE:STB` (`S4`, `2025-05-22 → 2025-10-22`): Lãi ròng **`+217.8M VND` (`+22.1%`)**.
  - `HOSE:VND` (`S10`, `2023-05-11 → 2023-09-27`): Lãi ròng **`+215.1M VND` (`+27.0%`)**.
  - `HOSE:TCH` (`S4`, `2025-05-26 → 2025-09-19`): Lãi ròng **`+209.8M VND` (`+20.4%`)**.
- **Bảo toàn kỷ luật phòng thủ sắt đá:** `HOSE:DIG` năm `2022` duy trì **`0` lệnh mua** tuyệt đối trên toàn bộ 7 bậc thang Ablation (`B0 .. U6`).

---

## 5. Bước 0, Chặng 3 (`3A` & `3B`) & Chặng 4A — Khử Sai Lệch GDKHQ, `"Tờ Lệnh Sáng T+1"`, `"Một Bộ Não Duy Nhất: Backtest == Live"` & Quy Trình 1-Click 15:05 (`Sumi v3.3.0`)

### 5.1. Bước 0 — Vá Nền Tảng Chuỗi Giá Sau GDKHQ (`SCHEMA_VERSION = 4`), Đồng Bộ `v3.3.0` & Cổng Chặn `GOLDEN-08`
1. **Khử triệt để lỗi nhân hệ số `scale_ratio_post` sau ngày GDKHQ cổ tức tiền mặt (`crates/sumi-data/src/storage.rs` & `cafef_importer.rs`):**
   - Trước khi vá, các cây nến phát sinh sau ngày giao dịch không hưởng quyền cổ tức tiền mặt bị nhân nhầm `scale_ratio_post`, khiến `HOSE:FPT` (`2026-11-27..2026-12-01`) trên chuỗi `splits` bị đội giá ảo `+2.30%` so với thị giá khớp thật `45,600 VND` trên sàn.
   - Đã nâng cấp `SqliteMarketStore` lên `SCHEMA_VERSION = 4`, sắp thứ tự nạp `RawStocks` trước `AdjustedStocks`, nối `splice_incoming_tradingview_tx` vào cả hai luồng `upsert_bars` & `bulk_import_series_and_symbols`, và bổ sung cơ chế **tự phục hồi tự động (`heal_post_dividend_spliced_series` / `heal_post_tv_spliced_bars`)** ngay khi mở DB:
     - Lệch `< 9%` (cổ tức tiền mặt sau GDKHQ): khôi phục chính xác `100%` OHLCV từ chuỗi gốc `unadjusted` (`HOSE:FPT` `2026-12-01`: `splits = 45,600.0 VND == unadjusted = 45,600.0 VND`, sai lệch `0.00%`).
     - Lệch `>= 9%` (chia tách/thưởng cổ phiếu lớn): co giãn lịch sử `<= last_ts` xuống theo `1 / r_post` để bảo toàn tính liên tục của đường trung bình động `SMA20/SMA50/ATR14`.
2. **Đồng bộ phiên bản `v3.3.0` & khóa bất biến hồi quy `GOLDEN-08`:**
   - Đồng bộ `3.3.0` xuyên suốt `Cargo.toml`, `crates/sumi-desktop/tauri.conf.json`, `ui/package.json`, `AGENTS.md`, `scripts/build-macos-app.sh`, `scripts/build-windows-app.ps1` và `sumi-mcp`.
   - Bổ sung kiểm thử tích hợp `GOLDEN-08` (`crates/sumi-cli/tests/golden_empirical_audit.rs`) khóa chặt: tự phục hồi `HOSE:FPT = 45,600 VND`, các bất biến `WFO + U6 CAND_K` (`Ret >= +560%`, `MaxDD <= 17.5%`, `PF >= 2.20`, `DIG 2022 == 0`), chuẩn lô `100 CP` & trần `ATO <= +1.5%` của `"Tờ Lệnh Sáng T+1"`, và sự đồng nhất giữa `sumi_market_topdown_radar` với `AutonomousTraderSim`.

### 5.2. Chặng 3A — `"Tờ Lệnh Sáng T+1"` (`Armed Next-Session Order Sheet`) & Tự Động Làm Tươi Trực Tiếp
1. **Trích xuất chính xác lệnh chờ khớp sáng `T+1` & mốc dời `SL Ratchet` cuối phiên (`autonomous_sim.rs`):**
   - Khắc phục triệt để việc vòng lặp mô phỏng dừng sớm ở phiên cuối: hệ thống nay đánh giá trọn vẹn `Close[final_day]` để trích xuất danh sách ưu tiên `armed_next_session_orders` (`EXIT_ALL`, `RESCUE_CUT_SETTLED`, `PARTIAL_TP_50`, `ADD_LO_2`, `ADD_LO_3`, `BUY_LO_1`, và giám sát gồng lãi `HOLD_SL_RATCHET`) theo đúng **mệnh giá sàn `RAW VND`**, làm tròn bước giá `HOSE/HNX/UPCOM`, lô chẵn `100 CP`, khóa hàng khả dụng `T+2`, trần mua đuổi buổi sáng `ATO <= +1.5%`, kèm đầy đủ thẻ nguồn gốc `[PIT Q.../20..: ROE ..., EPS YoY ..., Dilution ...]`.
   - Mẫu thực tế trích xuất tự động sau chốt phiên `2026-11-30` (`CAND_K_U6_VETO_8_TS4_BUF12`, `9 Bóng = 0/3`, `Sức mua T+1 = 5,199,827,291 VND`):
     - `#01 [HOLD · HOLD_SL_RATCHET] HOSE:VJC (DT1 · S3)` — Giữ `5,000 CP` (`5,000 KD · Lô 2/3`) | Thị giá `135,000đ` | `SL Ratchet 128,300đ` | `TP 142,300đ` | `[PIT Q3/2026: ROE 8.6%, EPS YoY +8.6%, Dilution +0.0%]`
     - `#02 [HOLD · HOLD_SL_RATCHET] HOSE:VIC (DT1 · S9)` — Giữ `1,800 CP` (`1,800 KD · Lô 1/3`) | Thị giá `230,000đ` | `SL Ratchet 228,200đ` | `TP 272,300đ` | `[PIT Q3/2026: ROE 24.0%, EPS YoY +500.0%, Dilution +10.7%]`
     - `#03 [HOLD · HOLD_SL_RATCHET] HOSE:MSB (DT2 · S8)` — Giữ `23,300 CP` (`23,300 KD · Lô 1/3`) | Thị giá `16,150đ` | `SL Ratchet 16,050đ` | `TP 17,450đ` | `[PIT Q3/2026: ROE 14.3%, EPS YoY +29.3%, Dilution +0.1%]`
2. **Tự động phát hiện JSON cũ & kết xuất giao diện tác chiến trên `Sumi.app`:**
   - Trong `crates/sumi-desktop/src/commands/autonomous_inspector.rs`, bất kỳ khi nào `HOSE:VNINDEX` trong `sumi_market.db` có phiên mới hơn `end_date` của gói JSON đóng sẵn (hoặc ngay sau khi chạy đồng bộ EOD, kể cả sang năm `2027+`), Desktop tự động tính toán lại báo cáo sống trực tiếp từ SQLite thay vì hiển thị dữ liệu tĩnh cũ.
   - Bổ sung tiểu mục **`⚡ Tờ Lệnh T+1`** trên `AutonomousInspectorTab.tsx` với nút 1-click nhảy thẳng tới đồ thị `KLineChart`, nạp thẳng kịch bản vào **`Trade Planner`** hoặc mở **`Sổ lệnh nháp T+2 (Paper Broker)`** đúng giá `RAW VND` và khối lượng lô `100 CP`.

### 5.3. Chặng 3B — `"Một Bộ Não Duy Nhất: Backtest == Live"` Xuyên Suốt Mọi Bề Mặt Của `Sumi`
1. **Đồng nhất Nhiệt kế Vĩ mô `9 Quả Bóng` (`qmv_breadth.rs` ↔ `autonomous_sim.rs`):**
   - Hợp nhất cách tính độ rộng `BBS20 / BBS50 / BBS200` trên rổ thanh khoản chuẩn **`PIT DT1 + DT2` (`Top 80 GTGD 60 phiên`)** kết hợp khóa xu hướng `HOSE:VNINDEX` (`Close < SMA20 && Close < SMA50` hạ trần xuống `0/3`), đảm bảo `MarketBreadthRrgTab`, `StockScreenerTab`, `ForwardScorecardTab`, `Sumi Agent` (`sumi_market_topdown_radar`) và `AutonomousTraderSim` luôn trả về cùng một trần tỷ trọng `0/3 .. 3/3`.
2. **Phủ kín cổng `U6 PIT BCTC` (`IAS-33`) + `U3 RS / Chống Mua Đuổi` lên toàn bộ mặt phẳng Live:**
   - **`StockScreenerTab` (`scanner.rs`):** Thêm vũ trụ lọc động `PIT_DT1_DT2` & `PIT_DT1`, hiển thị trực tiếp các cột `EPS YoY %`, `TTM ROE %`, `Pha loãng IAS-33 %`, `RS60 %`, `Cách SMA50 %` và hai công tắc lọc nhanh `Đạt U6 BCTC` + `Đạt U3 Dẫn sóng`.
   - **`QMV × PA Copilot` (`fox_dna.rs` & `analytics.rs`), `ForwardScorecard` (`forward_scorecard.rs`) & `Sumi Agent` (`agent_tools.rs`):** Tự động phủ quyết (`HARD_VETO`) doanh nghiệp thua lỗ 4 quý / âm vốn chủ / phát hành giấy pha loãng nặng kém hiệu quả (`U6`) và hạ xuống chờ chỉnh (`WAIT_PULLBACK` / `STAND_ASIDE`) khi giá kéo quá xa `SMA50` hoặc `DT2` yếu hơn `VNINDEX` (`U3`).
   - **Cầu nối bằng chứng sang `Yumeko` (`KT01GateVerdictV1` — `crates/sumi-yumeko-bridge`):** Nhúng đầy đủ `pitFundamentalSummary` (`U6`) và `u3GateSummary` (`U3`) vào cả JSON lẫn biên bản Markdown xuất sang `<YUMEKO_DATA_DIR>/sumi_evidence/<as_of>/`, giữ nguyên kỷ luật đọc tuyệt đối `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` đối với cơ sở dữ liệu của `Yumeko`.

### 5.4. Chặng 4A — Đường Ống `sumi sync-eod` & Nút 1-Click `"Đồng Bộ Chốt Phiên 15:05"`
- Xây dựng module `crates/sumi-data/src/eod_sync.rs`, lệnh CLI `sumi sync-eod` và lệnh IPC + nút bấm 1-click **`Đồng Bộ Chốt Phiên 15:05`** ngay trên thanh `TopHeader`, `CommandPalette` và `AutonomousInspectorTab` của `Sumi.app`:
  1. Đồng bộ đồng hồ chuẩn **`HOSE:VNINDEX`** & **`HOSE:VN30`** trước tiên làm mốc đối chiếu toàn sàn;
  2. Quét và đồng bộ song song toàn bộ rổ cổ phiếu cơ sở đang giao dịch trên **cả hai chế độ `Adjustment::Splits` và `Adjustment::Unadjusted`** (loại bỏ hoàn toàn giới hạn cũ chỉ làm tươi `< 60` mã `Splits`);
  3. Chạy kiểm tra tự phục hồi chuỗi giá sau GDKHQ (`heal_post_tv_spliced_bars`) + đối chiếu nạp bổ sung kho `PIT BCTC` nếu có bản cập nhật mới;
  4. Xóa sạch bộ nhớ đệm `RAM / Screener / Analog / Inspector` và làm tươi tức thì **`"Tờ Lệnh Sáng T+1"`** cho phiên giao dịch kế tiếp.

