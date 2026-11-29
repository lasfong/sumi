---
name: qmv-backtest-ablation-protocol
description: Chuẩn Kiểm Định Khoa Học & Chống Overfitting Của Sumi: Zero Lookahead, Vi Cấu Trúc Sàn VN (T+2/T+3, Trần/Sàn), Walk-Forward 5-Fold (WFO), Ablation Study, MFE Optimal Fixed R & Cổng Kép Tiến Hóa Skill.
triggers: ["backtest", "WFO", "walk-forward", "ablation", "overfitting", "MFE", "optimal R", "kiểm định", "nâng cấp skill", "tiến hóa"]
---

# Chuẩn Kiểm Định Định Lượng, WFO 5-Fold & Ablation (`qmv-backtest-ablation-protocol`)

## 1. 5 Nguyên Tắc Bất Khả Xâm Phạm Của Động Cơ Backtest `sumi-core`
1. **Nhân Quả Tuyệt Đối (`Zero Lookahead`):**
   - Mọi tín hiệu tính tại `Close[t]` chỉ được khớp tại **`Open[t + 1]`** (có tính trượt giá `slippage_bps`).
   - Mọi chỉ báo rolling (`ATR`, `prior_box`, `Weekly EMA200`, `Medio Keylevel`, `Nukida Pivot`, `Z50_Safe`) chỉ đọc dữ liệu `<= t`; cây nến cuối cùng chưa đóng bị khóa không sinh tín hiệu.
2. **Vi Cấu Trúc Sàn Chứng Khoán Việt Nam Thật:**
   - **Phí & Thuế chuẩn:** Hoa hồng `15 bps` mỗi chiều + thuế bán `10 bps` (`0.10%`) + trượt giá `10 bps` + lô chẵn `100` cổ phiếu (`lot_step = 100.0`).
   - **Thanh toán theo mốc lịch sử thật (`PIT Settlement`):** Trước `29/08/2022` khóa cứng **`T+3`** (`3` phiên); từ `29/08/2022` trở đi khóa cứng **`T+2`** (`2` phiên), theo dõi theo từng lô FIFO (`tranches`).
   - **Khóa Trần / Khóa Sàn (`Limit Locked`):** Phiên `trắng bên bán` (kịch trần không dư bán) **cấm khớp lệnh Mua**; phiên `trắng bên mua` (kịch sàn không dư mua) **cấm khớp lệnh Bán** và phải đẩy lệnh sang phiên kế tiếp!
   - **Chống Thiên Kiến Sống Sót (`Point-In-Time Universe`):** Kiểm định rổ mã phải tôn trọng ngày niêm yết/hủy niêm yết; nếu chạy rổ cố định phải gắn cờ cảnh báo `RETROSPECTIVE_FIXED`.
3. **Độ Dài Mẫu Lịch Sử Bắt Buộc (`6–10 Năm`):**
   - Đánh giá chiến lược trên khung `1D` bắt buộc dùng **`1.500 – 2.500` phiên** (`~6–10 năm`) để quét qua ít nhất 2 chu kỳ Uptrend + Bear Market + Sideways. Tuyệt đối không tối ưu tham số trên cửa sổ `300–400` phiên!
4. **Không Cắt Ngọn Lệnh Thắng Bằng TP Cứng Giả Tạo:**
   - Luôn dùng `BacktestConfig::for_qmv_playbook` (`take_profit_pct = None`, `max_pyramiding = 3`, `cut_half_rescue_on_support_break = true`) cho 11 Playbook `S1..S11`.
5. **Cách Ly Lệnh Vi Phạm Quy Tắc (`Nukida Quarantine`):**
   - Mọi lệnh vào sai quy tắc (`is_rule_violation_quarantined = true`, VD: không đặt SL từ lúc mở lệnh) bị tách riêng thành **`Chi phí Rò rỉ Kỷ luật (Discipline Leak)`** để không làm nhiễu thống kê kỳ vọng thật của phương pháp!

## 2. Giao Thức `Walk-Forward Optimization (WFO 5-Fold)` & `Ablation Study`
- **Kiểm định `WFO 5-Fold` (`sumi_wfo_and_ablation`):**
  - Chia dữ liệu tuần tự thành `5` lát cắt In-Sample / Out-of-Sample cuốn chiếu (`Anchored` hoặc `Rolling`).
  - Các chỉ tiêu định lượng bắt buộc đánh giá:
    - **`WFE` (Walk-Forward Efficiency):** Tỷ lệ hiệu suất OOS / IS $\rightarrow$ Yêu cầu **`WFE >= 50%`**.
    - **`OOS Profit Factor`:** Yêu cầu **`>= 1.25`** (các chiến lược chủ lực trên siêu cổ phiếu như `HOSE:FPT` đạt `1.5–2.6`).
    - **`Profitable Folds`:** Ít nhất `>= 3/5` lát cắt OOS có lãi dương.
    - **`OOS Max Drawdown`:** Kiểm soát chặt `<= 25%–30%`.
- **Phân Tích Bóc Tách (`Ablation Study` — 5 Biến Thể):**
  - Chạy đồng thời 5 cấu hình (`FULL`, `NO_RR_GATE`, `NO_TIMESTOP`, `NO_HYBRID_TRAIL`, `BASE_ONLY`) trên cùng chuỗi giá để chứng minh định lượng từng thành phần (Cổng `R:R > 1.0`, `Time-Stop T+4`, `Trailing 2/3`) thực sự cộng thêm lợi nhuận hoặc giảm Drawdown — loại bỏ ngay các bộ lọc rườm rà không có giá trị thực nghiệm!

## 3. Phân Phối Thực Nghiệm `MFE Optimal Fixed R` (`1.0R .. 5.0R`, Cắt Trần `10R`)
- Thay vì đoán mò nên chốt lời ở `2R` hay `3R`, động cơ thống kê `Maximum Favorable Excursion (MFE)` của từng giao dịch lịch sử (cắt trần outlier tại `10R` để tránh 1 lệnh cực đoan bóp méo trung bình) và quét lưới `1.0R, 1.5R, 2.0R, ..., 5.0R` để tìm ra mức **`Optimal Fixed R`** tối đa hóa tổng R kỳ vọng cho đúng đặc tính (`Fox DNA`) của từng mã!

## 4. Cổng Kép Tiến Hóa Kỹ Năng (`Dual-Gate Skill Evolution`)
- Khi Sumi Agent rút ra bài học mới từ Dojo tự thực hành (`sumi_dojo_step_session`) và muốn nâng cấp thành `Learned Skill` (`sumi_skill_propose_evolution`), đề xuất **BẮT BUỘC** vượt qua đủ 2 cổng:
  1. **Cổng 1 — Kiểm Định Định Lượng Tự Động:** Có `wfo_run_id` hợp lệ vượt ngưỡng (`sample_trades >= 20`, `WFE >= 50%`, `OOS PF >= 1.25`) VÀ không vi phạm Hiến Pháp Bảo Vệ Vốn (cấm tuyệt đối đề xuất "bỏ cắt lỗ" hay "trung bình giá xuống").
  2. **Cổng 2 — Chủ Hệ Thống Duyệt Tay & Ký `SHA-256`:** Chỉ ghi vào `skills/learned/` sau khi người dùng bấm duyệt trong `Skills WFO`, kèm nhật ký bất biến hỗ trợ **Rollback 1 chạm** về phiên bản trước đó.

## 5. Chuỗi Gọi MCP Kiểm Định Chuẩn
1. `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)` $\rightarrow$ Xếp hạng toàn bộ `S1..S11` trên lịch sử 10 năm.
2. `sumi_wfo_and_ablation(symbol=..., playbook=..., folds=5)` $\rightarrow$ Kiểm chứng OOS + Ablation + cấp mã `wfoRunId`.
3. `sumi_compare_with_user(symbol=..., user_playbook=..., agent_playbook=...)` $\rightarrow$ So găng công bằng trên cùng vốn, phí, thuế và `T+2`.

## 6. Các Bẫy Tự Lừa Dối Trong Backtest Cần Kiểm Toán Nghiêm Ngặt
1. **Bẫy Cửa Sổ Quá Ngắn (`Recency Bias`):**
   - Ví dụ thực tế: chạy `sumi_strategy_fit_ranker` trên `420–600` phiên gần nhất của `HOSE:FPT` (giai đoạn chỉnh/tích lũy 2024–2026) từng khiến cả 11 chiến lược trông như thua lỗ âm!
   - Khi mở rộng đúng chuẩn lên **`2.500` phiên (`10 năm`)** và bỏ TP cứng `12%`, toàn bộ 11 chiến lược bộc lộ đúng bản chất thực nghiệm (`S1: +145.9% PF 2.44`, `S8: +107.1% PF 2.02`, `S3: +99.3% PF 1.97`, `S5: +76.8% PF 2.69`, `S2: +49.6% PF 2.34`).
2. **Bẫy "TP Cứng `12%`" Cắt Đứt Đuôi Phải (`Truncated Right Tail`):**
   - Trong chứng khoán, phân phối lợi nhuận của cổ phiếu tăng trưởng lệch phải mạnh: 10%–15% lệnh thắng lớn mang lại 70%–80% tổng lợi nhuận. Đặt `take_profit_pct = Some(12.0)` sẽ triệt tiêu toàn bộ lợi thế toán học của các chiến lược xu hướng!
3. **Bẫy `R:R` Giả Khi Breakout Vượt Đỉnh (`Blue-Sky Bug`):**
   - Nếu lấy đỉnh hộp cũ `resistance_zone_mid` mà giá **vừa phá vượt qua** để tính `Reward = max(0, resistance - entry) = 0`, cổng `min_pretrade_rr >= 1.0` sẽ chặn nhầm toàn bộ các cú Breakout mạnh nhất! Chỉ dùng `resistance_zone_mid` làm trần khi `resistance > entry * 1.005`; nếu đã vượt đỉnh thì dùng `room_to_opp_r` vùng trời mở!
4. **Bẫy Quên Thuế, Phí, Lô `100` & Khóa `T+2 / T+3`:**
   - Mọi báo cáo backtest trình Chủ hệ thống bắt buộc ghi rõ đã bật `enforce_vn_microstructure = true`, `commission_bps = 15`, `tax_sell_bps = 10`, `slippage_bps = 10`, `lot_step = 100`.

## 7. Checklist Phản Biện Cáo (`Devil's Advocate`) Trước Khi Đề Xuất Nâng Cấp Skill
- [ ] Chiến lược đã kiểm định trên **tối thiểu `1.500 – 2.500` phiên (`6–10 năm`)** và trải qua ít nhất 1 giai đoạn Bear Market (như 2018, 2020, 2022) chưa?
- [ ] Đã kiểm tra **`WFO 5-Fold`**: `WFE >= 50%`, `OOS Profit Factor >= 1.25`, và `>= 3/5` lát cắt OOS có lãi?
- [ ] Đã chạy **5-Variant Ablation Study** chứng minh từng bộ lọc bổ sung thực sự cải thiện `Sharpe / PF / MaxDD` chứ không phải nhồi tham số quá khớp?
- [ ] Quy tắc mới có tuyệt đối tôn trọng **Hiến Pháp Bảo Vệ Vốn** (có SL cứng, không trung bình giá xuống, không mua trên `Node 6/7/8`)?
- [ ] Đã chạy **Autonomous Dojo Sparring** kiểm chứng lại bài học rút ra từ đúng các lệnh thua thật (MAE, exit reason, vi phạm kỷ luật) chưa?

## 8. Chuẩn Tham Số & Đầu Ra Của Cổng Kiểm Định (`sumi_wfo_and_ablation` & `sumi_backtest_run`)
```text
wfoRunId                 : Mã định danh bất biến dùng để vượt Cổng 1 khi đề xuất Learned Skill
passedSkillPromotionGate : true IFF sample_trades >= 20 && wfePct >= 50% && oosProfitFactor >= 1.25
folds / profitableFolds  : Số lát cắt cuốn chiếu OOS (mặc định 5 lát cắt, yêu cầu >= 3/5 có lãi)
ablationVariants[0..4]   : FULL | NO_RR_GATE | NO_TIMESTOP | NO_HYBRID_TRAIL | BASE_ONLY
optimalFixedR            : Mức chốt lời R tối ưu từ phân phối MFE thực nghiệm (cắt trần 10R)
medianMfeR               : Trung vị biên độ đi thuận chiều lớn nhất trước khi chạm SL
```

## 9. Quy Trình Phản Hồi Khi Một Giả Thuyết Thất Bại Kiểm Định (`Fail-Closed`)
- Nếu một ý tưởng tối ưu chiến lược không vượt qua `WFO 5-Fold` (`WFE < 50%` hoặc `OOS PF < 1.25` hoặc quá ít mẫu `< 20` lệnh):
  1. **Từ chối thẳng thắn** việc nâng cấp thành `Learned Skill` — tuyệt đối không cố "ép tham số" (`curve-fitting`) cho đẹp trên quá khứ!
  2. Ghi nhận nguyên nhân thất bại vào `AgentLessonRecord` (kèm ngày cắt, `MAE`, `exit_reason`, trạng thái `paMedio / qmvCycle / qmvVpa` tại phiên lỗi) để tránh lặp lại sai lầm trong các phiên Dojo sau.
  3. Đề xuất quay lại rà soát phân tầng `Fox DNA` hoặc kiểm tra xem chiến lược có đang áp sai pha thị trường hay không.
