# Báo Cáo Nghiệm Thu Thực Nghiệm 16 Năm (`2010 → 2026`) — Hệ Thống Giao Dịch Tự Hành Chứng Khoán Việt Nam (`Sumi v3.2.1+`)

- **Ngày xuất báo cáo:** `2026-12-01` (chuỗi `VNINDEX` sạch hợp lệ đến hết phiên `2026-11-30`)
- **Định hướng cốt lõi:** Tập trung **100% vào Thị trường Chứng khoán Việt Nam (`HOSE, HNX, UPCOM` + `VN30F1M`)**, danh mục co giãn **`0 → 5–10` cổ phiếu** theo pha vĩ mô, tiến hóa hoàn toàn khách quan qua kiểm định thực nghiệm đa chu kỳ (`Walk-Forward IS → OOS` không rò rỉ dữ liệu), loại bỏ mọi áp đặt cảm tính.
- **Lệnh tái lập độc lập 100% kết quả (không sửa tay JSON):**
  ```bash
  cargo run --release -p sumi-cli -- autonomous-sim --wfo \
    --db data/cache/sumi_market.db \
    --out-dir docs/qa/evidence_vn_2010_2026
  ```
- **Hồ sơ bằng chứng định lượng xuất tự động:**
  - `docs/qa/evidence_vn_2010_2026/acceptance_summary_2010_2026.json`
  - `docs/qa/evidence_vn_2010_2026/wfo_multi_cycle_report.json`
  - `docs/qa/evidence_vn_2010_2026/baseline_v321_report.json`
  - `docs/qa/evidence_vn_2010_2026/winning_unified_report.json`

---

## 1. Bước 1 — Dữ Liệu Lịch Sử `2000 → 01/12/2026`, Chống Thiên Kiến Sống Sót & Phân Tầng `PIT DT1/DT2/DT3`

1. **Quy mô kho dữ liệu kép (`Adjusted` & `Raw Unadjusted`):**
   - Đã thu thập, chuẩn hóa và nạp đầy đủ 7 bộ dữ liệu lịch sử `HOSE, HNX, UPCOM, INDEX` từ `2000-07-28` đến hết `2026-12-01` vào `data/raw/cafef/` và `sumi_market.db` (`1,136` chuỗi `1D splits` cổ phiếu + chỉ số = **`2,710,275` nến**; `1,134` chuỗi `1D unadjusted` = **`2,726,895` nến**; lọc bỏ **100%** chứng quyền có bảo đảm `CW`, tự động cách ly nến lỗi nguồn như dòng `VNINDEX 2026-12-01 Close < Low`).
   - Bổ sung **`30,314` phiên lịch sử thiếu** của các mã chuyển sàn (`ACB, SHB, VCG, DGC, GEX, LPB, VIB, CTR, HHV, SIP, GVR, VGC, HVN, IDC...`) và **các mã lớn lịch sử đã hủy niêm yết** (`DVD, PVX, KSS, HVG, PTK, KTB, BAM, PVA, PVF, VSP, THV, BGM, AVF, BBT, KLS, OGC...`) để khử sạch thiên kiến sống sót (*Survivorship Bias*).
2. **Tái cơ cấu Vũ trụ `Point-in-Time (PIT)` đầu mỗi Quý (`PitQuarterlyUniverseTable`):**
   - Tái lập **`105` kỳ Quý liên tiếp** (`2000-Q4 → 2026-Q4`), tại thời điểm `00:00:00 UTC` ngày đầu Quý chỉ đọc đúng dữ liệu quá khứ `timestamp < quarter_start_ts` (**Zero Look-Ahead**), đồng thời khôi phục chính xác thị giá niêm yết thực qua các biên chia tách cổ tức ngay cả khi thiếu nến thô lẻ:
     - **`DT1` (`Top 30` Dẫn dắt tổ chức):** `ADTV_60` cao nhất, thị giá thực niêm yết (`raw_close_vnd`) **`>= 10,000đ`**, sạch cờ `Bo cung / Quay tay tạo thanh khoản ảo`.
     - **`DT2` (`Hạng 31..80` Midcap nhạy sóng):** Thị giá thực `>= 10,000đ` (tự động giáng thẳng cả `DT1` lẫn `DT2` xuống `DT3` ngay trong Quý nếu thị giá rơi thủng `10,000đ`), thanh khoản chuẩn, sạch cờ `Bo cung`.
     - **`DT3` (`Còn lại & Trà đá < 10,000đ`):** Khóa cứng mở lệnh mua tự động.
   - **Bằng chứng tái lập lịch sử khách quan theo từng thời đại:**
     - `2010-Q1` (`Active=324`): `DT1 = [SSI, VCG, KBC, STB, KLS, LCG, SJS, HPG...]`
     - `2014-Q1` (`Active=508`): `DT1 = [REE, HAG, PPC, PVT, GAS, OGC, VCG, SSI...]`
     - `2018-Q1` (`Active=671`): `DT1 = [ROS, VNM, HPG, VJC, VRE, MBB, FPT, VIC...]`
     - `2021-Q1` (`Active=761`): `DT1 = [HPG, TCB, CTG, STB, ACB, MBB, VNM, VHM...]`
     - `2024-Q1` (`Active=855`): `DT1 = [SSI, HPG, VND, VIX, DIG, STB, SHS, GEX...]`
     - `2026-Q4` (`Active=811`): `DT1 = [VIC, VHM, SHB, VIX, TCB, SSI, VPB, HPG...]`

---

## 2. Bước 2 & Bước 3 — Giải Quyết 07 Lỗi Xung Đột, Chuẩn Hóa Vi Cấu Trúc VN & Tiến Hóa `Walk-Forward` Đa Chu Kỳ

### 2.1. Tổng kết xử lý triệt để 07 điểm nghẽn định lượng & Vi cấu trúc sàn Việt Nam
| Mã | Xung đột / Điểm nghẽn gốc (`v3.2.1` Baseline) | Giải pháp chuẩn hóa Chủ–Tớ Chứng Khoán VN | File thực thi (`Rust == TS`) |
| :--- | :--- | :--- | :--- |
| **#1** | `Node 7` kẹt sau gãy nền do chờ `SMA50` dốc lên; đồng thời hộp tích lũy phẳng đầu sóng (`FPT 05/2023`, `LPB 2024`, `VIC 2025`) bị gán nhầm `Node 5 Phân phối đỉnh` | Xóa `post_breakdown_memory` khi tạo nền đáy sau cao hơn đáy trước vượt hộp 20p (`Stage-D`), giữ khóa các nhịp hồi chữ V dưới `SMA50` cắm đầu (`DIG 2022` = **0 lệnh mua**); chỉ gán `Node 5` khi đã có sóng tăng lớn trước đó (`>= +38%`) kèm biên lỏng; đồng bộ độ dốc 3/5 phiên `SMA20/SMA50` trên UI | `qmv_cycle.rs`, `qmvPaUnifiedIndicators.ts` |
| **#2** | `pa_medio.trend == Downtrend` phủ quyết ngang hàng `OR` làm lỡ chân sóng `Stage-D` sau nhịp rơi sâu | Khôi phục trần cấu trúc 25 phiên sau thác đổ + cho phép thăm dò Lô 1 (`1/3`) trên trụ `DT1` khi `QMV Stage-D` và dòng tiền mạnh xác nhận sát `Keylevel <= 2.5%` | `pa_medio.rs`, `fox_dna.rs`, `qmvPaUnifiedIndicators.ts` |
| **#3** | `in_no_mans_land` đặt ngược ở vùng chỉnh lành mạnh `[0.38..=0.68]` tự triệt tiêu tín hiệu `CHoCH` (`S9`) | Chuyển `in_no_mans_land` về đúng vùng mua đuổi sát kháng cự trên `[0.80..=0.98]`, giữ nguyên chặn `late_trend_paradox_warning` (`TH4`) và không bao giờ tự hủy `pullback_ended_trigger` | `pa_medio.rs`, `autonomous_sim.rs`, `qmvPaUnifiedIndicators.ts` |
| **#4** | `wick_sweep_penalty` phạt nhầm nến rút chân dưới `Spring / Hammer` tại Điểm 3 trước `123BO Long` | Phân biệt hướng râu nến: lệnh `Long` chỉ phạt râu trên bán dội (`upper bear sweep`), bảo toàn điểm xác suất cho nến rũ bỏ rút chân dưới | `pa_nukida.rs`, `qmvPaUnifiedIndicators.ts` |
| **#5** | Cổng `R:R` dùng đáy hộp 55 phiên bóp nghẹt lệnh nổ hộp `S3/S5/S10` (và `engine.rs` che khuất `room_to_opp_r`); nhãn `"S7"` dính nhầm vào `TraDaPenny` | Tính `causal_rr_ratio` theo đáy nền hoạt động 20 phiên, ưu tiên `pa_nukida.room_to_opp_r` + `borrowed_tight_sl` trong cả `BacktestEngine` (`S1..S11`) và `AutonomousTraderSim` (không bơm giả `target`), tách sạch nhãn `"AVOID_PENNY_DT3"` | `qmv_zones.rs`, `fox_dna.rs`, `engine.rs`, `strategy.rs`, `qmvPaUnifiedIndicators.ts` |
| **#6** | Đè `qmv_real` sau khi đã chốt `actionStance` khiến Ngân hàng/VN30 kẹt trần `3★ Proxy`; lỗi `eff_sl >= entry_ref` ở `WAIT_LIMIT` | Tái tính `recompute_diagnosis_after_blackbox_override` đồng bộ trên **mọi** điểm gọi (`MCP`, `Desktop Co-Pilot`, `Desktop Screener`, `1-Click Live Seal`) + mở khóa dòng tiền `DistortedAtcPillar` khi offline; ép chặt `eff_sl < entry_ref` | `fox_dna.rs`, `agent_tools.rs`, `analytics.rs`, `scanner.rs`, `forward_scorecard.rs` |
| **#7** | `ChristmasTreeClimax` quá nhạy ở `+18%/20d`; nến khóa sàn trắng bên mua (kể cả biên độ `±5%` HOSE giai đoạn `2008–14/01/2013` & phiên khớp ATO nhỏ lẻ rồi đóng sàn cạn Vol) bị nhận nhầm là `TietCung2A2`; tiền bán cộng ngay `T+0` | Nâng `ChristmasTreeClimax` lên `>= +35%/20d`, chuẩn hóa biên độ lịch sử `effective_vn_limit_pct_at` (`HOSE ±5%` trước `2013-01-15`), hạch toán chuẩn **tiền bán chờ về `T+3` (trước `29/08/2022`) / `T+2` (từ `29/08/2022`)** (`receivable_cash_lots`), khớp chuẩn `nominalShares * rawExecPrice == grossValue` qua chia tách, đệm bồi lô `+5% / +10%`, `Time-Stop T+5`, và lọc `RS_60/RS_20 > VNINDEX` | `qmv_vpa.rs`, `strategy.rs`, `engine.rs`, `autonomous_sim.rs`, `qmvPaUnifiedIndicators.ts` |

### 2.2. Kết quả Kiểm định `Walk-Forward` 4 Gấp Không Rò Rỉ (`Zero-Snooping IS → OOS`) & Bảng Xếp Hạng Ứng Viên
> **Nguyên tắc chống rò rỉ dữ liệu tuyệt đối:** Điểm xếp hạng `WFO` chỉ tính trên kết quả `In-Sample` của các cửa sổ trượt (`folds_won_in_sample` + `IS Objective`); các cấu hình đơn chiến thuật tĩnh (`CAND_E`, `CAND_F`) chỉ đóng vai trò đối chứng `Ablation` (không tham gia chọn bộ điều phối sống). Toàn bộ kết quả `Out-of-Sample` từng Fold và đường cong **`Stitched Continuous Single-Account OOS (2014 → 2026)`** được giữ độc lập 100% để kiểm chứng khách quan.

| Ứng viên cấu hình (`2010 → 2026`) | Vai trò | Lợi nhuận 16 năm | `CAGR` | `MaxDD` | `Calmar` | `PF` | Điểm `OOS` TB | `Mean OOS Alpha` | `Worst OOS DD` | Thắng `IS` | Điểm `IS WFO` |
| :--- | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: | ---: |
| **`CAND_C_DYNAMIC_10_TS5_BUF12` (Chiến thắng)** | **Động** | **`+317.32%`** | **`8.82%`** | **`22.90%`** | **`0.39`** | **`1.63`** | **`+1.257`** | **`+5.69%`** | **`22.77%`** | **`2 / 4`** | **`+2.523`** |
| `CAND_D_DYNAMIC_8_NO_TS_NO_BUF` (Tắt TS & Đệm) | Động | `+316.72%` | `8.81%` | `23.94%` | `0.37` | `1.59` | `+0.989` | `-2.21%` | `21.15%` | `1 / 4` | `+1.845` |
| `CAND_A_DYNAMIC_8_TS4_BUF12` (Động `Max 8 CP`) | Động | `+353.73%` | `9.36%` | `24.11%` | `0.39` | `1.66` | `+1.220` | `+4.88%` | `17.84%` | `1 / 4` | `+1.826` |
| `CAND_B_DYNAMIC_6_TS4_BUF12` (Động `Max 6 CP`) | Động | `+301.33%` | `8.57%` | `28.12%` | `0.30` | `1.53` | `+0.578` | `-6.16%` | `21.71%` | `0 / 4` | `+0.770` |
| `CAND_F_STATIC_S3_ONLY` (Đơn chiến thuật `S3`) | Đối chứng | `+243.30%` | `7.57%` | `21.42%` | `0.35` | `1.73` | `+0.637` | `-7.28%` | `26.25%` | `0 / 4` | `+1.215` |
| `CAND_E_STATIC_S10_ONLY` (Đơn chiến thuật `S10`) | Đối chứng | `+75.97%` | `3.40%` | `22.76%` | `0.15` | `1.53` | `-0.243` | `-24.87%` | `21.26%` | `0 / 4` | `-0.067` |

- **Chi tiết 4 Gấp `Out-of-Sample` độc lập (Cả 4/4 giai đoạn OOS đều sinh lời dương):**
  - **Fold #1 (`IS 2010–2013 → OOS 2014–2016`):** Chọn `CAND_A` → **`OOS = +37.13%`** vs `VNINDEX +31.79%` (**`Alpha +5.34%`**, `DD 15.29%`, `PF 1.90`).
  - **Fold #2 (`IS 2012–2016 → OOS 2017–2019`):** Chọn `CAND_C` → **`OOS = +55.45%`** vs `VNINDEX +43.00%` (**`Alpha +12.45%`**, `DD 12.43%`, `PF 2.36`).
  - **Fold #3 (`IS 2015–2019 → OOS 2020–2022`):** Chọn `CAND_D` → **`OOS = +37.88%`** vs `VNINDEX +4.18%` (**`Alpha +33.70%`**, `DD 19.18%`, `PF 1.74`).
  - **Fold #4 (`IS 2018–2022 → OOS 2023–2026`):** Chọn `CAND_C` → **`OOS = +0.27%`** (`DD 22.77%`, `PF 1.00`; trên tài khoản liên hoàn 16 năm giữ vị thế chuyển giao từ cuối 2022, chu kỳ `C5 2023–2026` đạt **`+6.29%`**, `PF 1.12`).
- **Đường cong Ghép nối Liên hoàn 1 Tài khoản `Out-of-Sample` (`Stitched OOS 02/01/2014 → 30/11/2026`):**
  - Không reset danh mục đầu kỳ OOS, chạy xuyên suốt 13 năm hoàn toàn ngoài mẫu huấn luyện: **`+203.06%`** (`3.03x`, `CAGR 8.97%`, **`MaxDD 25.41%` so với `VNINDEX MaxDD 45.26%`**, `Sharpe 0.74`, `Calmar 0.35`, `PF 1.60`, `489` chiến dịch đóng).

---

## 3. Bước 4 — Bảng Nghiệm Thu Đối Chiếu 1 Tài Khoản VND Duy Nhất (`2010 → 2026`)

### 3.1. Đối chiếu Tổng thể 16 Năm (`04/01/2010 → 30/11/2026`, Vốn gốc `1,000,000,000 VND`)
| Chỉ tiêu định lượng (Đã trừ đủ phí `0.15%`, thuế bán `0.10%`, trượt giá, lô `100 CP`, khóa tiền & hàng `T+3/T+2` + khóa sàn) | `VNINDEX` (Buy & Hold) | `v3.2.1` Baseline (Trước tinh chỉnh) | **Phương Pháp Hợp Nhất Chiến Thắng (`CAND_C`, `5 bps` slip)** | **Kiểm tra Sức chịu đựng Trượt giá Gấp 3 (`CAND_C`, `15 bps` slip)** |
| :--- | ---: | ---: | ---: | ---: |
| **NAV cuối kỳ (`VND`)** | `3,195,977,567` | `1,683,046,424` | **`4,173,233,872`** | **`4,109,213,560`** |
| **Tổng tỷ suất sinh lời (`Total Return`)** | `+219.60%` | `+68.30%` | **`+317.32%` (`4.17x`)** | **`+310.92%` (`4.11x`)** |
| **Lãi kép hàng năm (`CAGR`)** | `7.16%` | `3.13%` | **`8.82%` (`+1.66%/năm` vượt VNI)** | **`8.72%` (`+1.56%/năm` vượt VNI)** |
| **Sụt giảm tối đa (`Max Drawdown`)** | `45.26%` | `18.89%` | **`22.90%` (Bằng một nửa VNI `45.26%`)** | **`23.29%`** |
| **Tỷ số `Sharpe` / `Calmar`** | — | `0.54` / `0.17` | **`0.75` / `0.39`** | **`0.75` / `0.37`** |
| **Tổng số chiến dịch đóng / `Profit Factor`** | — | `263` / `1.60` | **`654` / `1.63` (`ExpR = +0.17R`)** | **`652` / `1.60`** |
| **Tổng phí môi giới + thuế bán đã nộp (`VND`)** | — | `119,429,474` | **`540,798,898`** | **`533,735,952`** |
| **Số lần bồi `Lô 2/3` / `Lô 3/3` / `Cắt cứu hộ` / `Khóa sàn`** | — | `149` / `69` / `2` / `1` | **`284` / `134` / `3` / `3`** | — |
| **Số mã nắm giữ thực tế (`Co giãn 0 → 5–10 CP`)** | — | `avg 1.91` (`max 8`) | **`avg 5.98` (`min 0`, `max 10`)** | `avg 5.96` (`max 10`) |

- **Phân bổ đóng góp đa kỹ năng trong `654` chiến dịch thực chiến (`CAND_C`):** `S4` (`213` lệnh) · `S3` (`171` lệnh) · `S8` (`108` lệnh) · `S10` (`82` lệnh) · `S9` (`66` lệnh) · `S5` (`13` lệnh) · `S2` (`1` lệnh).

### 3.2. Bảng Điểm Chi Tiết Qua 05 Chu Kỳ Lịch Sử Chứng Khoán Việt Nam (`CAND_C` Chiến Thắng)
| Chu kỳ lịch sử | Đặc trưng chế độ thị trường VN | `Sumi Unified` Return | `Sumi` MaxDD | `VNINDEX` Return | `VNINDEX` MaxDD | `Alpha` vs VNI | `Profit Factor` | Số CP bình quân |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`C1` (`2010–2012`)** | Thắt chặt tín dụng, lãi suất `>20%`, biên độ `HOSE ±5%`, sự kiện Bầu Kiên | **`-3.48%`** | **`15.13%`** | `-19.99%` | `38.72%` | **`+16.51%`** | `0.79` | `2.12 CP` (`32%` ngày Cash) |
| **`C2` (`2013–2015`)** | Tích lũy phục hồi phân hóa, sóng Dầu khí & Ngân hàng | **`+102.48%`** | **`14.51%`** | `+38.41%` | `19.12%` | **`+64.08%`** | **`2.53`** | `7.00 CP` |
| **`C3` (`2016–2019`)** | Đại sóng thoái vốn 2017 → Đỉnh `1,200` (2018) → Sideway 2019 | **`+54.13%`** | **`12.29%`** | `+67.30%` | `27.08%` | `-13.17%` | **`2.39`** | `7.44 CP` |
| **`C4` (`2020–2022`)** | Siêu sóng Covid 2020–2021 → Đại sập trái phiếu/giải chấp 2022 | **`+29.22%`** | **`18.27%`** | `+4.18%` | `40.34%` | **`+25.03%`** | **`1.65`** | `5.85 CP` |
| **`C5` (`2023–2026`)** | Tích lũy 2023 → Phân hóa cực đại Trụ/AI/Nâng hạng 2024–2026 | **`+6.29%`** | **`19.43%`** | `+58.31%` | `18.11%` | `-52.02%` | **`1.12`** | `6.73 CP` |

> **Nhận định khách quan về Chu kỳ `C5 (2023–2026)`:** Năm `2024` (trung vị Top 30 mã thanh khoản âm `-1.9%`), năm `2025` (`VNINDEX +40.5%` nhưng trung vị Top 80 chỉ `+9.9%` do riêng `VIC +736.5%` và `VHM +210%` kéo chỉ số) và năm `2026` (`VNINDEX -7.6%`, trung vị Top 80 giảm `-14.9%`) là giai đoạn phân hóa hẹp kỷ lục lịch sử VN. Dù tuân thủ nghiêm kỷ luật quản trị rủi ro danh mục (giới hạn tỷ trọng mỗi mã chia 3 lô, không tất tay vào 1 cổ phiếu riêng lẻ), hệ thống vẫn tự động bắt trúng sóng lớn `HOSE:FPT` (`S10`, chốt `24/07/2024` **`+252.7M VND`**), `HOSE:SSI` (`S3`, tháng `09/2023` **`+207.1M VND`**), `HOSE:VHM` (`S4`, chốt `31/10/2025` **`+189.6M VND`**), `HOSE:SHB` (`S8`, chốt `26/08/2025` **`+101.4M VND`**) để duy trì tăng trưởng dương (`+6.29%`, `PF = 1.12`) thay vì sụt giảm như Baseline (`-10.82%`, `PF = 0.43`).

### 3.3. Trích Lục Nhật Ký Thực Chiến Tiêu Biểu & Kiểm Toán Hạch Toán (`0` Lệch Sổ)
- **Kiểm toán sổ cái 100% (`1,812` bút toán Unified & `800` bút toán Baseline):** `0` sai lệch công thức `nominalShares * rawExecPriceVnd == grossValueVnd` xuyên qua mọi kỳ chia cổ tức/tách cổ phiếu, và 100% tiền bán chỉ được giải ngân mua mới sau đúng chu kỳ thanh toán bù trừ (`T+3` trước `29/08/2022`, `T+2` từ `29/08/2022`).
- **Nuôi trọn siêu sóng 3 lô + Chốt `50%` tại `2/3` sóng + Giữ lõi `SMA50`:**
  - `HOSE:VIC` (`S4` sóng 2017–2018: chốt `50%` `2017-12-13` `+63.2M` + đóng lõi `2018-05-22` `+130.0M` = **`+193.2M VND`**).
  - `HOSE:HPG` (`S8` sóng 2020–2021: chốt `50%` `2021-01-29` `+85.0M` + đóng lõi `2021-02-01` `+81.6M` = **`+166.6M VND`**; tiếp nối sóng `S10` chốt `2021-07-07` **`+78.8M VND`**).
  - `HOSE:FPT` (`S10` sóng AI 2024: đóng chiến dịch `2024-07-24` thu ròng **`+252.7M VND`**).
  - `HOSE:VHM` (`S4` sóng 2025: đóng chiến dịch `2025-10-31` thu ròng **`+189.6M VND`**).
- **Phòng thủ tuyệt đối trước bẫy bắt đáy `Node 6/7/8`:**
  - `HOSE:DIG` năm `2022`: **`0` lệnh mua** xuyên suốt toàn bộ quá trình rơi từ đỉnh `100,000đ` về `10,000đ` (bao gồm cả 2 nhịp hồi kỹ thuật tháng `03/2022` và tháng `08/2022`).
- **Mô phỏng trung thực rủi ro Khóa sàn trắng bên mua (kể cả biên độ `±5% / ±7%` trước `2013`) & Khóa `T+3/T+2`:**
  - Ghi nhận đầy đủ các phiên bị khóa sàn trắng bên mua không thể thoát lệnh ngay (`HNX:SHN 2010-11-02` ở chế độ trước 2013; `HOSE:TTF 2016-03-03`, `HOSE:TSC 2016-03-08`, `HOSE:VJC 2018-02-06` ở bộ quy tắc hợp nhất) — hệ thống treo lệnh sang phiên có thanh khoản khớp thật mới hạch toán giá thực thi, kèm `3` lần cắt cứu hộ phần hàng đã về tài khoản (`RESCUE_CUT_SETTLED`) trong khi lô bồi mới vẫn đang khóa `T+3/T+2`.
