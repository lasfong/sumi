# 15. Prompt `/goal` Kiểm Toán Định Lượng, Đối Chiếu Dữ Liệu Gốc & Sát Hạch Năng Lực `Sumi v3.2.0` Qua 6 Chu Kỳ Thị Trường (`2016 – 2026`)

> **Hướng dẫn cho Chủ sở hữu (`Owner`):**  
> Mở **01 Session mới duy nhất** tại `/Users/mizuhara/workspace/sumi`, dán nguyên văn khối Prompt dưới đây (đã có sẵn `/goal` ở đầu).  
> Session này đóng vai **Kiểm Toán Viên Định Lượng Độc Lập (`Read-Only Quantitative Auditor`)**: không sửa bất kỳ dòng code nào của Sumi, chỉ viết bộ máy đo đạc định lượng chạy trực tiếp trên **1,89 triệu cây nến thật (`2016 – 2026`)** và CSDL `Yumeko` để xuất bản **Hồ Sơ Năng Lực Thực Chứng & Độ Tin Cậy Của Sumi** tại `docs/qa/16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md`.

---

## NỘI DUNG PROMPT (COPY TỪ DÒNG DƯỚI ĐÂY)

```markdown
/goal Thực thi đợt **Kiểm Toán Định Lượng Độc Lập, Đối Chiếu Dữ Liệu Gốc (`Ground-Truth`), Giải Phẫu Hiệu Suất Qua 6 Giai Đoạn Thị Trường Việt Nam (`2016 – 2026`) & Sát Hạch Mù Chống Gian Lận (`180-Case Blind Exam`)** cho **Sumi Supercharts `v3.2.0`** tại `/Users/mizuhara/workspace/sumi`.

Chủ sở hữu muốn đánh giá **trung thực, lạnh lùng và khách quan 100%** xem dữ liệu tính toán, các chỉ báo (`QMV × Medio × Nukida`), các chiến lược (`S1..S11`, `9 Quả Bóng`, `Đào Kho 6 Phần`) và `Sumi Agent` thực sự đúng và hiệu quả đến đâu qua từng chu kỳ thị trường trước khi đặt niềm tin giao dịch tiền thật.

---

### I. NGUYÊN TẮC KHOA HỌC & RÀO CHẮN BẮT BUỘC (`NON-NEGOTIABLE`)

1. **ĐỘC LẬP TUYỆT ĐỐI (`100% READ-ONLY ĐỐI VỚI CODE SẢN PHẨM`):**
   - Nghiêm cấm sửa bất kỳ file nào trong `crates/`, `ui/`, `agent_pack/`, `scripts/` hay `Cargo.toml`.
   - Toàn bộ chương trình đo kiểm định lượng (viết bằng Rust liên kết trực tiếp `sumi-core`, `sumi-data`, `sumi-yumeko-bridge`, `sumi-cli`, `sumi-agent-acp`, `sumi-agent-memory` với `CARGO_TARGET_DIR="/Users/mizuhara/.cache/cargo-target"` ở chế độ `--release`) **BẮT BUỘC** đặt trong `<Artifact Directory Path>/scratch/quant_trust_audit/`.
   - Trong repo `/Users/mizuhara/workspace/sumi`, bạn **chỉ tạo duy nhất 01 báo cáo tổng hợp chuyên sâu**:
     `/Users/mizuhara/workspace/sumi/docs/qa/16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md`.
2. **TRUNG THỰC KHOA HỌC TUYỆT ĐỐI (`ZERO CHERRY-PICKING / ZERO SUGARCOATING`):**
   - **Cấm chọn lọc toàn mã thắng** (như chỉ lấy `FPT`, `HPG`): mọi bài đo danh mục phải chạy trên **cố định toàn bộ rổ `QMV30` (30 mã), `QMV60` (60 mã) và phân tầng `DT1 / DT2 / DT3`**, bắt buộc bao gồm cả các mã từng sập gãy/khóa sàn nặng như `NVL`, `DIG`, `VND`, `SSI`, `HSG`!
   - **Cấm làm đẹp số liệu:** Nếu một chỉ báo có xác suất thắng `< 45%`, một chiến lược thua `VNINDEX` trong năm đi ngang `2019`, hoặc `Proxy` lệch với `QMV Thật` trên một nhóm ngành nào đó — **hãy in thẳng con số thật và chỉ rõ điểm yếu!** Một phát hiện chỉ ra điểm mù thật có giá trị gấp 10 lần một lời khen xã giao.
3. **BẢO MẬT & AN TOÀN DỮ LIỆU (`AGENTS.md`):**
   - Không truy cập mạng ngoài, VPS, R2, `.env`, `secrets/`, `~/.config/sumi/*`, `~/.config/yumeko/*` (luôn gán `SUMI_CONFIG_DIR` & `YUMEKO_CONFIG_DIR` vào `TempDir`).
   - Mở `~/.local/share/sumi/sumi_market.db`, `~/.local/share/yumeko/yumeko-app.sqlite` và `/Users/mizuhara/workspace/yumeko/data/qmv-shared.sqlite` ở chế độ **100% Read-Only** (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`, kiểm chứng `mtime`/`SHA-256` bất biến sau khi chạy).

---

### II. NĂM HẠNG MỤC KIỂM TOÁN THỰC NGHIỆM BẮT BUỘC

Hãy viết một chương trình kiểm toán định lượng bằng Rust (`--release`, tận dụng `rayon` đa nhân) để đo đạc chính xác **toàn bộ kho dữ liệu lịch sử thật (`1,897,123` thanh nến, `2016 – 2026`)** theo đúng 5 hạng mục sau:

#### Hạng mục 1: Kiểm Toán Độ Chính Xác Dữ Liệu Gốc & Toán Học Chỉ Báo (`Ground-Truth Data & Formula Audit`)
1. **Kiểm toán toàn vẹn OHLCV trên ~487 mã trong `sumi_market.db`:**
   - Quét 100% thanh nến `1D`, `1W`, `1H`: kiểm tra bất đẳng thức giá (`Low <= min(Open, Close) <= max(Open, Close) <= High`), `Close > 0`, `Volume >= 0`, trùng lặp/ngược thứ tự timestamp, nến rơi vào Thứ Bảy/Chủ Nhật, ngày giao dịch bị khuyết so với lịch chuẩn của `HOSE:VNINDEX`.
   - Đối chiếu chuỗi `Splits` (đã điều chỉnh) vs `Unadjusted` (giá thô): xác minh tỷ lệ điều chỉnh hợp lý và kiểm tra khớp giá đóng cửa ngày gần nhất với `division_current` / `symbol_valuation_snapshots` bên `Yumeko`.
2. **Kiểm chứng độc lập công thức toán học các chỉ báo nền tảng:**
   - Viết bộ tính tham chiếu độc lập (từ công thức sách giáo khoa TradingView/Wilder) cho `RSI(14)`, `MACD(12,26,9)`, `Bollinger(15,2) & (20,2)`, `Ichimoku(6,18,36,18)`, `ATR(14)`, `SMA(Vol,5)` trên 5 mã (`FPT, HPG, SSI, VCB, VN30F1!`) và đo sai số tuyệt đối cực đại (`max_abs_err`) so với `sumi-core`.
3. **Ma trận Hiệu chuẩn Toàn diện `QMV_BLACKBOX_PROXY` vs `QMV Thật` trên TẤT CẢ ~55 mã có dữ liệu thật trong `Yumeko`:**
   - Chạy đối chiếu từng phiên trên toàn bộ các mã có dữ liệu Hộp đen thật trong `yumeko-app.sqlite`.
   - Thống kê chi tiết theo **từng Nhóm Ngành** (`Ngân hàng`, `Chứng khoán`, `BĐS`, `Thép/XD`, `Bán lẻ/Công nghệ`, `Dầu khí/Phòng thủ`): hệ số tương quan `Pearson r(DSPI)`, tỷ lệ đồng pha hướng dòng tiền `TMC (%)`, tỷ lệ khớp xếp hạng sao `|Proxy★ - Real★| <= 1`, và danh sách cụ thể những mã Proxy khớp tốt nhất vs những mã Proxy bị nhiễu nhất (kèm giải thích lý do vi cấu trúc!).

#### Hạng mục 2: Thống Kê Sức Mạnh Dự Báo Độc Lập Của Từng Tín Hiệu & Chỉ Báo (`Signal Edge / Information Coefficient Audit`)
Quét qua **toàn bộ lịch sử `2016 – 2026` của toàn bộ ~470 mã cổ phiếu VN** (hàng trăm nghìn phiên mẫu!), đo xác suất thắng thực tế (`Hit Rate %`) và lợi nhuận kỳ vọng ròng sau khóa hàng về `T+3 / T+5 / T+10 / T+20` (đã trừ phí/thuế `0.25%` khứ hồi) của **từng tín hiệu cốt lõi đứng riêng lẻ vs khi kết hợp Tam Hợp**, so với lợi suất cơ sở trung bình mọi phiên (`Unconditional Baseline`):
- Nhóm QMV: `TietCung2A2`, `Spring`, `KillRed`, `Upthrust` (tín hiệu cảnh báo giảm!), `ChristmasTreeClimax` (cảnh báo đỉnh!), `GhostMergedBull`, `Ichimoku V7 Kumo Break`, `Ichimoku V7 Bear-Trap`, `BB(15,2) Dip #2`, `3-Bottom MACD Bull Div`, `Blackbox >= 4★ Tốt hơn`.
- Nhóm Medio PA: `Pullback Ended CHoCH tại Keylevel`, `Hợp Lưu Kim Cương (Đỉnh cũ == Fibo 0.5–0.618)`, `False Break 2 Nến` (cảnh báo bẫy!), `Nghịch lý Già Sóng >= 3 nhịp`.
- Nhóm Nukida PA: `123BO Thuận Xu Hướng`, `123BO + RVol(SMA5) >= 1.2`, `Độc chiêu Ngón Tay (Room >= 2.5R)`, và đối chứng âm `Quét Râu Hỗn Loạn (wick_sweep_penalty)`.
-> Lập **Bảng Xếp Hạng Tín Hiệu Thực Chiến Tại Việt Nam**: Tín hiệu nào thực sự có lợi thế thống kê dương mạnh mẽ (`Positive Edge`), tín hiệu nào đứng một mình bị nhiễu bắt buộc phải đi kèm bộ lọc khác!

#### Hạng mục 3: Giải Phẫu Hiệu Suất Hệ Thống Qua 6 Giai Đoạn Lịch Sử Cụ Thể Của TTCK Việt Nam (`Regime Attribution Matrix 2016 – 2026`)
Chia cứng trục thời gian `2016 – 2026` thành **06 Giai đoạn (Regimes) không chồng lấn**:
1. **GĐ 1 — Đại Sóng Tăng Trưởng I (`2016-01-04` → `2018-04-09`):** `VNINDEX 570 → 1,204` (Bull Market).
2. **GĐ 2 — Suy Thoái 2018 & Cả Năm Đi Ngang 2019 (`2018-04-10` → `2019-12-31`):** Sập đỉnh 2018 + Sideways biên hẹp 2019 (bài test khắc nghiệt chống bào mòn `Bull-Trap`!).
3. **GĐ 3 — Cú Rũ COVID & Đại Sóng Tiền Rẻ (`2020-01-02` → `2022-04-04`):** Sập tháng 3/2020 + Siêu sóng `650 → 1,528`.
4. **GĐ 4 — Đại Đổ Vỡ Trái Phiếu & Khóa Sàn Tắt Thanh Khoản (`2022-04-05` → `2022-11-16`):** `VNINDEX 1,528 → 873` (bài test sinh tử số 1 về giữ tiền, khóa sàn không bán được, `Hard Veto` & `Nhiệt kế 0/3`!).
5. **GĐ 5 — Tạo Đáy Lớn & Sóng Phân Hóa Luân Chuyển (`2022-11-17` → `2024-12-31`):** Hồi phục chữ V từ đáy hoảng loạn + thị trường phân hóa 2023–2024.
6. **GĐ 6 — Thị Trường Hiện Đại Gần Nhất (`2025-01-02` → `2026-11-23`):** Kiểm chứng `Out-of-Sample` hiện đại (gồm cả Phái sinh 2 chiều `HNX:VN30F1! S11`).

Trong **MỖI giai đoạn trên**, đo đạc đầy đủ `Return %`, `CAGR`, `Max Drawdown %`, `Winrate %`, `Profit Factor`, `Expectancy E[R]`, `Số lệnh`, và `% Thời gian giữ tiền mặt`:
- So sánh **cả 11 Chiến lược `S1..S11`** (chạy chuẩn danh mục `QMV30` & `QMV60`, áp đúng luật `T+3` trước `29/08/2022` và `T+2` sau `29/08/2022`, lô 100, khóa trần/sàn thực tế, phí `0.15%` + thuế bán `0.10%` + trượt giá `0.02%`) ĐỐI ĐẦU TRỰC TIẾP với **3 Chuẩn Đối Chiếu (Baselines)**:
  1. `Buy & Hold HOSE:VNINDEX`
  2. `Buy & Hold Đều Vốn Rổ QMV30`
  3. `Chiến lược Ngây thơ Giao cắt SMA(20) / EMA(50)` (để chứng minh phương pháp `QMV × Medio × Nukida` vượt hơn đường MA cơ bản ở điểm nào!).
- **Kiểm định Riêng Giá Trị Của Nhiệt Kế `9 Quả Bóng` & `Cổng Chặn Cứng` Năm 2022:** Ghi lại chính xác ngày/tháng nào trong năm 2022 Nhiệt kế `Trần Tỷ Trọng` hạ về `1/3` và `0/3`, và khi bật cổng thị trường chung + `Hard Veto`, hệ thống giảm được bao nhiêu phần trăm sụt giảm vốn (`MaxDD`) trên `QMV30` và trên nhóm `SSI, HPG, DIG, NVL`!

#### Hạng mục 4: Kỳ Thi Sát Hạch Mù 180 Tình Huống Cho `Sumi Agent` (`Zero-Cheating 180-Case Blind Qualification Exam`)
Để triệt tiêu 100% gian lận ký ức huấn luyện (`Pretraining Memory Contamination`), rút mẫu phân tầng tất định **180 tình huống lịch sử (`30 tình huống × 6 Giai đoạn`)** trải đều các bối cảnh: *Chân sóng Uptrend, Nhịp chỉnh lành mạnh, Đỉnh phân phối Nút 5, Gãy nền Nút 6, Hộp tái phân phối bẫy Nút 7 (`SSI/DIG/NVL`), và Đáy hoảng loạn Nút 8*.
- Cắt chuỗi nến nhân quả `candles[..=cut]`, chuẩn hóa giá về `100.00`, gán bí danh `MÃ ẨN` (xóa sạch mã thật và năm thật).
- Cho bộ não chẩn đoán 6 bước & `Sumi Agent` (`DeterministicOfflineAdvisor` trên toàn bộ 180 ca; đồng thời nếu máy chủ có `agy` CLI hoạt động thì chạy đối chiếu thêm một tập con mù `18` ca qua `agy_acp_blind` với `SUMI_BLIND_LOCK=1`) ra phán quyết độc lập.
- Sau đó mở tiếp **20 phiên tương lai thật** (áp đúng `T+2/T+3`, khớp `SL` và `TP1/TP2` nhân quả theo giá High/Low từng ngày) để chấm **Bảng Điểm Sát Hạch Chuyên Gia Sumi**:
  1. **Độ chuẩn Cổng Phòng Thủ (`Hard Veto Accuracy`):** Trong số các ca Sumi phán `CẤM MUA / ĐỨNG NGOÀI`, có bao nhiêu % thực sự giảm giá hoặc dính bẫy thua lỗ trong 10–20 phiên tiếp theo? Có bao nhiêu % là "bỏ lỡ sóng" (`False Negative`)?
  2. **Hiệu suất Kèo Giải Ngân (`Actionable Trade Performance`):** Trong số các ca Sumi phán `MUA (S1/S2/S9/S10)` (và `SHORT S11` trên dữ liệu T+0), tỷ lệ chạm `TP1` trước `SL`, `Winrate %`, `Expectancy E[R]`, `Profit Factor` và `Max Drawdown` thực tế là bao nhiêu ở từng giai đoạn trong 6 giai đoạn?
  3. **Điểm Kỷ Luật Trung Bình (`Dojo Discipline Score 0–100`)** của chính `Sumi Agent` khi tự cầm quân giao dịch mù!

#### Hạng mục 5: Kết Luận Thẳng Thắn, Chỉ Rõ Điểm Mạnh / Điểm Mù & Khuyến Nghị Sử Dụng Cho Chủ Sở Hữu
Tổng hợp toàn bộ kết quả định lượng vào `/Users/mizuhara/workspace/sumi/docs/qa/16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md` với cấu trúc mạch lạc, dễ đọc cho nhà đầu tư:
1. **Bảng Tổng Kết Sức Khỏe Dữ Liệu & Độ Tin Cậy Chỉ Báo** (Data sạch bao nhiêu %, công thức chuẩn bao nhiêu %, bảng xếp hạng độ tin cậy `Proxy` theo từng ngành).
2. **Bảng Phong Thần 11 Chiến Lược (`S1..S11`) × 6 Giai Đoạn Thị Trường (`2016 – 2026`)**: Nói rõ cho Chủ sở hữu biết **ở giai đoạn thị trường nào nên tin dùng chiến lược nào của Sumi, và ở giai đoạn nào nên thu quân đứng ngoài!**
3. **Bảng Điểm Tín Hiệu Đơn Lẻ & Tổ Hợp Tam Hợp**: Top 5 tín hiệu "vàng mười" xác suất ăn cao nhất tại TTCK Việt Nam vs các tín hiệu dễ nhiễu cần cảnh giác.
4. **Kết Quả Sát Hạch Mù 180 Ca Của `Sumi Agent`**: Lý do định lượng để tin (hoặc giới hạn cần lưu ý) khi hội ý cùng Agent.
5. **Danh sách Đề xuất Tinh chỉnh Định lượng (nếu số liệu phát hiện tham số nào chưa tối ưu) & Thiết kế Sổ Tiền Kiểm Hàng Ngày (`Forward Shadow Scorecard`)**.

Cuối cùng, xóa sạch thư mục biên dịch tạm trong `<Artifact Directory Path>/scratch/`, xác nhận `git status --short` chỉ có thêm duy nhất tệp báo cáo `docs/qa/16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md` và CSDL của Yumeko bất biến `0 byte`.
```
