---
name: qmv-backtest-ablation-protocol
description: Chuẩn Kiểm Định Khoa Học Sumi: Zero Lookahead, Vi Cấu Trúc Sàn VN (T+2/T+3, Trần/Sàn), Walk-Forward 5-Fold (WFO), Ablation, MFE Optimal R & Cổng Kép Skill.
triggers: ["backtest", "WFO", "walk-forward", "ablation", "overfitting", "MFE", "optimal R", "kiểm định", "nâng cấp skill", "tiến hóa"]
---

# Chuẩn Kiểm Định WFO 5-Fold & Ablation (`qmv-backtest-ablation-protocol`)

## 1. Năm Nguyên Tắc Bất Khả Xâm Phạm Của `sumi-core`
1. **Zero Lookahead:** Tín hiệu `Close[t]` chỉ khớp tại **`Open[t+1]`**;
   mọi chỉ báo rolling chỉ đọc dữ liệu `<= t`.
2. **Vi Cấu Trúc Khớp Lệnh Sàn VN:**
   - Phí `15 bps`/chiều, thuế bán `10 bps`,
    trượt giá `10 bps`, lô `100` cổ.
   - Thanh toán PIT: trước `29/08/2022` khóa **`T+3`**,
    sau đó khóa **`T+2`**.
   - Khóa trần (`trắng bên bán` cấm Mua) & khóa sàn (`trắng bên mua` cấm Bán).
3. **Độ Dài Mẫu `6–10 Năm` (`1.500–2.500` phiên `1D`):** Bao phủ ít nhất
   2 chu kỳ Bò–Gấu; cấm tối ưu trên cửa sổ ngắn `300` phiên.
4. **Không Cắt Ngọn Đuôi Phải:** Dùng `BacktestConfig::for_qmv_playbook`
   (`take_profit_pct = None`,
    `max_pyramiding = 3`, `cut_half_rescue = true`).
5. **Cách Ly Vi Phạm (`Quarantine`):** Lệnh sai quy tắc tách thành `Discipline Leak`.

## 2. Giao Thức `Walk-Forward 5-Fold (WFO)` & `Ablation Study`
- **Ngưỡng vượt cổng `WFO 5-Fold` (`sumi_wfo_and_ablation`):**
  - Cỡ mẫu `sample_trades >= 30` cho đề xuất nâng cấp Skill.
  - **`WFE >= 50%`** (hiệu suất Out-of-Sample / In-Sample).
  - **`OOS Profit Factor >= 1.25`** và **`>= 3/5` lát cắt OOS dương**.
  - Kiểm soát `OOS Max Drawdown <= 25%–30%`.
- **5-Variant Ablation Study:**
  - Chạy `FULL`, `NO_RR_GATE`,
    `NO_TIMESTOP`, `NO_HYBRID_TRAIL`, `BASE_ONLY`.

## 3. Phân Phối Thực Nghiệm `MFE Optimal Fixed R`
- Quét `MFE` lịch sử trên lưới `1.0R..5.0R` (cắt trần outlier tại `10R`)
  tìm **`Optimal Fixed R`** sát `Fox DNA` từng mã.
- Khi vượt đỉnh hộp (`Blue-Sky`), đo `room_to_opp_r` vùng trời mở.

## 4. Cổng Kép Tiến Hóa Kỹ Năng (`Dual-Gate Skill Evolution`)
1. **Cổng 1 — Định Lượng Tự Động:** Có `wfo_run_id` đạt chuẩn WFO và
   tuân thủ 100% `CONSTITUTION.md` (cấm bỏ SL / bình quân giá xuống).
2. **Cổng 2 — Duyệt Tay & Ký `SHA-256`:** Chỉ ghi sau khi người dùng duyệt
   trong `Skills WFO`, kèm sổ cái hỗ trợ **Rollback 1 chạm**.

## 5. Chuỗi Gọi MCP Kiểm Định Chuẩn
1. `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)`.
2. `sumi_wfo_and_ablation(symbol=..., playbook=..., folds=5)`.
3. `sumi_compare_with_user(symbol=...,
  user_playbook=..., agent_playbook=...)`.

## 6. Trường Dữ Liệu Chuẩn Cổng Kiểm Định
```text
wfoRunId: Mã định danh bất biến cho đề xuất Learned Skill
passedSkillPromotionGate: true khi đạt mẫu + WFE>=50% + PF>=1.25
folds / profitableFolds: 5 lát cắt OOS (yêu cầu >= 3/5 dương)
ablationVariants: FULL | NO_RR_GATE | NO_TIMESTOP | NO_HYBRID_TRAIL | BASE
optimalFixedR: Mức chốt lời R tối ưu từ MFE thực nghiệm (trần 10R)
medianMfeR: Trung vị MFE đạt được trước khi chạm SL
```

## 7. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`)
- [ ] Đã kiểm định **`1.500–2.500` phiên** qua ít nhất 1 Bear Market?
- [ ] Đạt **`WFE >= 50%`**, **`OOS PF >= 1.25`**, `>= 3/5` folds dương?
- [ ] `Ablation Study` chứng minh bộ lọc mới thực sự giảm DD / tăng PF?
- [ ] Đã bật phí `15 bps`, thuế `10 bps`, lô `100` & khóa `T+2/T+3`?
- [ ] Hoàn toàn tuân thủ Hiến Pháp Bảo Vệ Vốn?

## 8. Quy Tắc Fail-Closed Khi Giả Thuyết Thất Bại
- Trượt `WFO 5-Fold`: từ chối nâng cấp Skill,
  cấm ép tham số quá khứ.
- Lưu bài học vào `AgentLessonRecord` cho các phiên Dojo tiếp theo.

- `advisoryOnly = true`
- `SQLITE_OPEN_READ_ONLY`
- `SUMI_BLIND_LOCK=1`
- `Rust == TypeScript`
- `WFO 5-Fold >= 50%`
- `Zero Lookahead`
- `3 Lô 1/3 + Cut 1/2`

## Lớp Phủ `Sumi v4.3.1`
- `Sumi v4.3.1` = `SUMI_V4_PA_STRUCTURE` + `SUMI_V4_FLOW_PULSE` (41 chỉ báo; mẫu 1 chạm `T0 · Chuẩn Sumi v4`).
- Kiểm định: `Plateau >= 65%` + `sumi-lab 7-Gate Sealed Holdout` trước khi tin một playbook.
- Backtest cơ sở dùng `BacktestConfig::for_qmv_playbook` (T+2.5, lô 100, VNINDEX gate) để khớp Chart == Screener == MCP.
