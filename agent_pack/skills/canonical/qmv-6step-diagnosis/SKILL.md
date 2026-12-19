---
name: qmv-6step-diagnosis
description: Quy trình Khám Bệnh Cổ Phiếu 6 Bước QMV × PA (Không Được Chết, Fox DNA & Beta, Chu kỳ Nút 0..8, Cổng Chặn Cứng Hộp 6-7-8, Blackbox v2 & VPA SMA5).
triggers: ["khám 6 bước", "6 bước", "chẩn đoán", "không được chết", "fox dna", "beta", "hộp 2", "hộp 7", "nút chu kỳ", "beneish"]
---

# Quy Trình Khám Bệnh 6 Bước Hợp Nhất (`qmv-6step-diagnosis`)

## 1. Nguyên Tắc Khám Tuần Tự Nhân Quả
- Đi tuần tự **6 Bước** từ sinh tồn doanh nghiệp xuống điểm bóp cò.
- Cấm nhìn chỉ báo ngắn hạn hô mua khi cấu trúc trung hạn đang gãy!

## 2. Sáu Bước Khám Bệnh Định Lượng
### Bước 1 — Cổng "Không Được Chết", `Beneish` & Bo Cung
- Đọc Read-Only từ `Yumeko Bridge` (khóa PIT ngày công bố luật định):
  - Loại mã lỗ liên tiếp,
    CFO âm kéo dài, `Beneish M-Score > -1.78`.
  - Bỏ qua BCTC chỉ với `VN30F1M / Crypto` hoặc `Blind Drill`.
- Nếu `isBoCung == true` -> **CẤM GIAO DỊCH** (`AVOID`).

### Bước 2 — Giải Mã `Fox DNA` & `Upside / Downside Beta`
- Gọi `sumi_symbol_fox_dna` (khớp ngày UTC với `VNINDEX`,
  `1.000` phiên):
  - Chu kỳ nhạy (`SSI, VCI`): `Beta ~ 1.3–2.0` -> cắt lỗ dứt khoát.
  - Đầu tàu êm (`FPT, VCB, REE`): `Beta ~ 0.6–1.1`
    -> gồng `S1/S3/S8`.
- Xác nhận `moneyTierCode` (`DT1/2/3`), ngành & `optimalFixedR`.

### Bước 3 — 9 Nút Chu Kỳ (`0..8`) & **Hard Structural Veto**
- Tách bạch **`Hộp 2 (Node2Reaccum)`** (trên `SMA50` dốc lên) với
  **`Hộp 7 (Node7Redistrib)`** (hồi ngang sau khi gãy `Node 6`).
- **CỔNG CHẶN CỨNG (`HARD STRUCTURAL VETO`):**
  - Cơ sở `T+2` ở **`Node 6/7/8`** HOẶC **`paMedio.trend == "downtrend"`**:
    - **KHÓA CỨNG NÚT MUA MỚI** (`⛔ Hard Veto`)!
    - Ngoại lệ duy nhất: Đủ 4 điều kiện đáy dài hạn **`S2`**.
    - Còn lại trả về **`STAND_ASIDE_OR_REDUCE`** (`DEFENSE_S8`).
    - Tài sản `T+0` (`VN30F1M`)
    -> chuyển trục canh **`SHORT S11`**.

### Bước 4 — Dòng Tiền `QMV Blackbox v2` & `VPA SMA(Vol, 5)`
- Kiểm tra `TMC >= TMA20 >= TMA50`, `>= 3★`, dùng **`Z50_Safe`**.
- VPA `SMA(Vol, 5)`: ưu tiên `TietCung2A2 / Spring / Kill Nến Đỏ`;
  tránh `ChristmasTreeClimax / DistOnWayDown / Kill Nến Xanh`.
- **Lưu ý Lọc nhiễu Chỉ báo Dao động trong Nền đi ngang hẹp (`HP4 05_UngDung2024`):**
  - Khi biên độ 20 phiên co hẹp (`(High_20 - Low_20) / Close < 6%`), mẫu số công thức `Stochastic / Williams %R / RSI` tiến về 0 gây hiện tượng giật quá mua (`80+`) – quá bán (`20-`) giả tạo liên tục; ở trạng thái này phải bỏ qua cực trị dao động ngắn hạn và đọc thuần theo **`Sumi Native BB v4.1` + `Rolling VP60` + `VPA`**.

### Bước 5 — Cấu Trúc `Medio Keylevel` & Cò `Nukida 123BO`
- `paMedio`: `impKeylevel`,
  `diamondConfluence`, tránh `inNoMansLand`.
- `paNukida`: `active123bo`,
  `roomToOppR >= 2.0R`, sạch `wickSweepPenalty`.

### Bước 6 — Chốt Playbook (`S1..S11`), 3 Lô `1/3` & `R:R > 1.0`
- Chặn cứng thiết lập `causalRr <= 1.0`; đính kèm phản biện Cáo.

## 3. Chuỗi Gọi Công Cụ MCP Chuẩn
1. `sumi_market_topdown_radar()` -> Trần vốn `0/3..3/3`.
2. `sumi_symbol_fox_dna(symbol=...)` -> `Beta`, `DT1..3`, Bo cung.
3. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")`.
4. `sumi_propose_trade_plan_overlay` (chỉ khi `side != "STAND_ASIDE"`).

## 4. Trường Dữ Liệu Chuẩn MCP
```text
actionStance: STAND_ASIDE_OR_REDUCE | DEFENSIVE_TRIM
  | ACCUMULATE_1_3 | TAM_HOP_LONG_TRIGGER | SHORT_TRIGGER_S11
foxDna.upsideBeta: Beta ngày VNINDEX tăng (civil day UTC)
foxDna.moneyTierCode: DT1 | DT2 | DT3 (qmv_universe + division)
paMedio.trend / impKeylevel: uptrend | downtrend + Keylevel QT
recommendedSetup: { playbook, side, entry, stopLoss, tp1, causalRr }
```

## 5. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Mã và `VNINDEX` đồng bộ đúng ngày `as_of` (0% lookahead)?
- [ ] `Node 6/7/8` hoặc `Medio Downtrend` đã khóa `STAND_ASIDE_OR_REDUCE`?
- [ ] `No-Man's Land` hoặc `causalRr <= 1.0` đã chuyển sang `WAIT`?
- [ ] Sạch cờ `isBoCung` và `atoPaintTrap`?
- [ ] Ở `Blind Drill`, tên mã & BCTC đã che dưới `MÃ ẨN`?

## 6. Cam Kết Nhân Quả (`advisoryOnly = true`)
- Toàn bộ kết quả là cố vấn định lượng nhân quả (`<= as_of`).

- `advisoryOnly = true`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Điểm mua: `M1` Quan sát nền (↔ Signal 1–2) · `M2` Vượt Cản LVN (↔ Signal 4) · `M3` Retest Flip-Zone Tiết Cung (↔ Signal 3); tiền thật chỉ tại `M2/M3` = `1 Full Slot 12.5% NAV`.
- Bản đồ Chiến thuật 5 Pha: `0/2/4/6 Slot × 12.5% NAV`; Phase 4 (`U7`) khi `RS20 < 0%` -> khóa mua mới.
- `59-col 8-Shard PIT BCTC Forensics`: Beneish M + Dechow F + Altman Z'' + 27-Bank (CASA/NPL/LLR/NIM) + ICB L2–L4.
