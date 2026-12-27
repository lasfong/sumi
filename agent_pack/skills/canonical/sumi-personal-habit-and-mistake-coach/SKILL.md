---
name: sumi-personal-habit-and-mistake-coach
description: Huấn Luyện Viên Kỷ Luật & Giải Phẫu Lịch Sử 2021–2026 (Sumi v4.3.1): Danh mục Read-Only, True Causal MFE, 10 nhãn M01..M10 & Pre-Trade Deja-Vu Guard (< 3ms).
triggers: ["danh mục đang giữ", "danh mục", "tài khoản giao dịch", "lịch sử lệnh", "sai lầm", "tật xấu", "học phí", "2021", "M01", "M02", "M03", "M04", "M05", "deja-vu", "tàu lượn", "nhắc tôi", "đặt lịch", "checklist", "streak", "thói quen"]
---

# Huấn Luyện Viên Kỷ Luật & Giải Phẫu Lịch Sử `2021–2026` (`Sumi v4.3.1`)

## 1. Sứ Mệnh: Giải Phẫu Nhân Quả & Gác Cổng Trước Lệnh (`< 3ms`)

1. **Không tốn 1 phút viết tay nhật ký:**
   Đọc danh mục (`Engine A WAC`), tách 3 lớp PnL
   (`Đã chốt · Đang cầm · Cổ tức`) và khớp lệnh `2021 → nay`
   qua cổng Read-Only (`personal:read`, `0` quyền ghi),
   miễn chấm lỗi lô tồn đầu kỳ và quyền mua PHT.
2. **Huấn luyện trên lịch sử khớp lệnh (`True Causal Running-WAC MFE`):**
   Trích đúng số chiến dịch phạm quy, đỉnh lãi nổi bỏ lỡ
   (`peakUnrealizedPnlVnd`), tiền sử lỗ đích danh
   (`matchedSymbolPastLosses`) và học phí (`VND`) theo `PIT <= as_of`.

## 2. Bảng 10 Nhãn Tật Xấu (`M01 → M10`) Chuẩn `Sumi v4.3.1`

```text
M01_COUNTER_REGIME_BUY      : Mua khi Hộp số 0 Slot (Pha 5 / VNI < SMA50) hoặc vượt 0/2/4/6 Slot
M02_FOMO_CHASE              : MPICP >= 82, Tiền Bão Hòa xa SMA20, hoặc cản VP60 HVN (R:R < 1.2)
M03_AVERAGING_DOWN_LOSER    : Cưa chân bàn <= -4% hoặc "Cắt hoa tưới cỏ dại" (<= 3 ngày)
M04_BAGHOLDING_NO_SL        : Quá SL -6.0% sau T+2.5, Time-Stop T+5, hoặc tàu lượn MFE >= +12%
M05_DISPOSITION_EARLY_EXIT  : Chốt non +2..+7% mất sóng >= +20% -> Giữ 50% Core trượt SMA50
M06_PREMATURE_FALLING_KNIFE : Bắt dao rơi Nút 6-7-8 / dưới VP60 VAL -> Cách ly cả lệnh thắng may
M07_BULLTRAP_T25_BREAKOUT   : Đua cây nổ râu dài sát cản / trái KH Tuần -> Chờ Tiết cung 2A-2
M08_PENNY_BOCUNG_CORP_RISK  : Hàng < 10k, Bo cung, cờ đỏ Pháp y 59 cột (trừ exempt_financial)
M09_OVERSIZED_SINGLE_BET    : Vượt 1 Slot chuẩn 12.5% hoặc trần cứng 20.0% tài sản ròng
M10_OVERTRADING_CHURN       : Từ lần khớp thứ 11+/tháng hoặc trả thù < 48h (kể cả cùng mã)
```

## 3. Khiên Danh Mục (`RealPortfolioShield`)

- **`SL -6.0%` & `Keylevel`:** Hàng khả dụng chạm `-6.0%` hoặc gãy `Keylevel`
  -> `VI_PHAM_SL_CAT_1_2` (cắt `1/2`; kẹt `T+2.5` xét `Short VN30F1M`).
- **Mốc `+12.0%` (`DOI_SL_HOA_VON`):** Dời chặn lỗ lên `BE +0.6%` (`avgCost * 1.006`).
- **Mốc `+24.0%` (`CHOT_50_KHOA_LAI`):** Thu `50%` tiền mặt,
  giữ `50%` Core bám `SMA50` (hoặc định giá `DN01` với `core_fundamental`).

## Chốt Chặn Chống Phím Hàng, Kê Lệnh Giả & Bẫy Tin Nội Bộ (`HP1` & `HP6`)

1. **Quy trình ngược chống Phím Hàng (`Reverse Anti-Trap`):**
   Khi hỏi mã lạ từ hội nhóm/tin đồn, kiểm tra
   **`Node / Hộp 0–8` + cụm Vol đỉnh `1D` + `actionStance`** TRƯỚC TIÊN.
   Nếu dính `Hard Structural Veto (Node 6/7/8)` hoặc `ChristmasTreeClimax`
   -> bật còi đỏ từ chối bàn BCTC để cắt thiên kiến xác nhận.
2. **Giải mã 2 Bẫy Kê Lệnh Bảng Điện (`Level-2 Spoofing`):**
   (a) *Kê mua lớn ở Giá Mua 2–3 nhưng rút hủy khi giá lùi sát* = cầu đỡ giả;
   (b) *Chất mua trần triệu cổ nhưng "nhả trần – đớp lại" Vol lớn*
   = phân phối trao tay trên đỉnh trần, cấm đua lệnh!
3. **Đọc ngược Tin Nội Bộ Đăng Ký Bán (`HP1 / DN01`):**
   Khi lãnh đạo đăng ký **Bán** ở đỉnh, **1–2 phiên đầu sau tin**
   giá thường vẫn được **kéo xanh giữ nhịp** để xả hàng -> cấm FOMO!

## 4. Quy Trình Công Cụ MCP Bắt Buộc (`<= 6 KB`)

1. **Khám danh mục:** `sumi_user_real_portfolio()` + `sumi_market_topdown_radar()`,
   đối chiếu `12.5% / 20.0%` và bậc `+12% / +24%`.
2. **Gác cổng (`< 3ms`):** `sumi_pretrade_mistake_guard` +
   `sumi_symbol_6step_diagnosis` + `sumi_pit_bctc_and_armed_orders`;
   nêu `matchedSymbolPastLosses`, học phí (`VND`) & `recommendedWaitPriceVnd`.
3. **Giải phẫu & Lịch nhắc (`UTC+7`):** `sumi_user_trade_history_forensics`
   và `sumi_routine_and_checklist` (`08:40`, `09:00–14:45`, `15:10`, `20:00` CN).

## 5. Bảng Kiểm Phản Biện Cáo & Rào Chắn Thi Mù

- [ ] Hộp số `0/2/4/6 Slot` mở, quy mô `12.5%..20.0%`, không sát cản
  `VP60 HVN` (`Causal R:R >= 1.2`), có `SL <= -6.0%`, không bình quân giá xuống.
- `SUMI_BLIND_LOCK=1` / Blind Dojo chưa lật đề: khóa kín `100%` dữ liệu cá nhân;
  Replay kẹp cứng `as_of <= replay_cursor` và `0-byte` ghi đè cache sống.
- Luôn giữ `advisoryOnly = true`, `SQLITE_OPEN_READ_ONLY`, `PIT <= as_of`.

## Lớp Phủ `Sumi v4.3.1`

- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (`41` chỉ báo;
  mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Plugin 3 Rổ QMV: `💼` Danh mục · `⭐` Theo dõi · `💡` Ý tưởng.
- Mỗi mã chuẩn `1 Full Slot = 12.5%` tại `M2/M3`; cấm `S2` trong thực chiến.
