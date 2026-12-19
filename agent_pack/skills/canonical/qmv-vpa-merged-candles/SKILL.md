---
name: qmv-vpa-merged-candles
description: Học thuyết Nến Độc Lập Màu 1/3 QMV, Nến Ghép Động 2–3 Phiên (`Ghost Merged Candle`) tại vùng đặc biệt, `SMA(Vol, 5)` & Máy Trạng Thái VPA T+3.
triggers: ["VPA", "nến ghép", "ghost candle", "1/3", "SMA5", "spring", "upthrust", "kill nến đỏ", "kill nến xanh", "tiết cung", "2A-2", "cây thông noel"]
---

# Nến Ghép Động 2–3 Phiên & VPA `SMA(Vol, 5)` (`qmv-vpa-merged-candles`)

## 1. Luật Nến `1/3` Độc Lập Màu Sắc & Khử Nhiễu Sàn VN
- **`OneThirdTopBull` (Cầu mạnh):** Toàn bộ thân nằm ở **`1/3` trên cùng** (`>= 0.6667`), kể cả nến ĐỎ!
- **`OneThirdBottomBear` (Cung xả):** Toàn bộ thân nằm ở **`1/3` dưới cùng** (`<= 0.3333`),
  kể cả nến XANH!
- **Kịch Trần / Sàn `O==H==L==C`:** Trần là **`SolidBullCeiling (+100đ)`** (không phải Doji!),
  sàn là **`SolidBearFloor (-100đ)`**.
- **Lọc Vẽ Nến `ATO` (`atoPaintTrap`):** Mở lệch `>= 65%` biên độ rồi đóng sát tham chiếu (`<= 25%`) kèm `Vol <= 0.65*SMA5` -> nhiễu ATO.

## 2. Nến Ghép Động 2–3 Phiên (`Ghost Merged Candle`)
- **Chỉ ghép tại Vùng Đặc Biệt (`atSpecialZone`):** Bán kính **`<= 1.25*ATR(14)`** quanh `prior_hi20 / prior_lo20`.
- **Công thức nhân quả:** Thử cụm **2 phiên** `[t-1..t]`;
  nếu trung tính mới xét **3 phiên** `[t-2..t]` (`O=O[start], C=C[t]`).
- Vẽ hộp nét đứt + bóng mờ **`G2↑ / G3↑`** (tại Hỗ trợ) hoặc **`G2↓ / G3↓`** (tại Kháng cự) trên `QMV_GHOST_MERGED_CANDLE`.

## 3. Thước Đo `SMA(Vol, 5)` & Bốn Mẫu Hình Xoay Trục
- Dùng **`SMA(Vol, 5)`** (`rvol_sma5 = Vol / SMA5`) khớp vòng quay `T+2/T+3`.
1. **`Spring` (`SPR`):** Nhúng `prior_lo20 * 1.005` rồi rút đóng `>= prior_lo20` ở `1/3` trên.
2. **`Upthrust` (`UT`) & Phủ Định (`UT✗` — `upthrustNegated3Bar`):** Rướn vượt `prior_hi20` bị đạp về `1/3` dưới;
  nếu trong **`1..=3` phiên** đóng vượt đỉnh `UT`
    -> bẫy rũ hoàn tất, mở sóng đẩy!
3. **`Kill Nến Đỏ` (`killRed`):** Trong `<= 5`p sau nến đỏ lớn (`>= 0.6*ATR`),
  nến xanh nuốt giá mở cửa nến đỏ kèm `rvol >= 1.0`.
4. **`Kill Nến Xanh` (`killGreen`):** Trong `<= 5`p sau nến xanh breakout,
  nến đỏ thủng giá mở cửa nến xanh kèm `rvol >= 1.0` -> cắt ngay!

## 4. Máy Trạng Thái VPA Chuỗi `T+3`
- **`ChristmasTreeClimax` (🎄 Cây Thông Noel):** Tăng `>= 18%`/20p + tiết cung rồi nổ Vol `>= 1.70x` đỏ/râu dài
  -> **BÁO ĐỘNG ĐỈNH**!
- **`TietCung2A2`:** `rvol_sma5 <= 0.72` + biên `<= 0.85*ATR` -> nền nén đẹp.
- **`HealthyAbsorption`:** `rvol_sma5 >= 1.25` đóng xanh `1/3` trên -> bồi Lô 2/3.
- **`ShakeoutStageD`:** Rũ `4.5%..11.5%` cạn cung (`<= 0.75x`) trước sóng chính.
- **`StallingHighVol`:** `rvol_sma5 >= 1.50` nhưng thân hẹp `<= 0.32*ATR`.
- **`DistOnWayDown`:** Rơi kèm nến đỏ `>= 0.70*ATR`,
  `rvol >= 1.25` -> **CẤM `S2`**!

## 5. Đồng Bộ Toán Học `Rust == TypeScript` (`GOLDEN-05`)
```text
Rust Engine: sumi_core::indicators::qmv_vpa::compute_qmv_merged_vpa
Chart UI: computeQmvMergedVpaTs (QMV_GHOST_MERGED_CANDLE + QMV VPA)
Badges: 🎄NOEL -> UT✗ -> SPR -> UT -> KILL🔴 -> KILL🟢 -> 2A-2
```

## 6. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Giá đang ở **Vùng Đặc Biệt** (`atSpecialZone == true`)?
- [ ] Đã đọc cả nến đơn lẫn **Nến Ghép 2–3 phiên (`G2 / G3`)**?
- [ ] Nổ Vol lớn là `HealthyAbsorption` hay `StallingHighVol` / `NOEL`?
- [ ] Có cờ nhiễu đầu phiên `atoPaintTrap` không?
- [ ] Nếu xét `S2`, đã kiểm tra sạch cờ `DistOnWayDown`?

## 7. Kiểm Chứng Đồng Bộ Trên Sumi
- Gọi `sumi_symbol_6step_diagnosis` đối chiếu `qmvVpa` khớp 1:1 khung `QMV VPA`.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`
- `3 Lô 1/3 + Cut 1/2`
- `Hard Structural Veto`
- `SMA(Vol, 5) Baseline`
- `Quarantine Audit`
- `SHA-256 Rollback`
- `Open[t+1] Execution`
- `T+2 / T+3 FIFO`
- `Price Band Guard`
- `Optimal Fixed R`
- `No-Man's Land Guard`
- `Ghost 2-3 Bar Merge`
- `Z50_Safe Damped`
- `Civil-Day UTC Beta`
- `Anti-Delisting Gate`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- `M3 · Retest Flip-Zone Tiết Cung` (↔ Signal 3) cần `2A-2 / supplyDryupBull` và `RVOL[t-1] <= 0.75`.
- Plugin 3 Rổ QMV: `💼` Danh mục · `⭐` Theo dõi · `💡` Ý tưởng.
