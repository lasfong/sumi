---
name: qmv-strategy-router
description: Bộ Định Tuyến Chiến Lược QMV × PA (S1..S11): Khớp pha thị trường + Fox DNA + Kết quả Backtest dài hạn 6–10 năm (`sumi_strategy_fit_ranker`) để chọn đúng Playbook.
triggers: ["chọn chiến lược", "playbook", "router", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "fit ranker"]
---

# Bộ Định Tuyến 11 Chiến Lược QMV × Medio × Nukida (`qmv-strategy-router`)

## 1. Nguyên Tắc Cốt Lõi: "Đúng Mã — Đúng Pha — Đúng Playbook"
- Không tồn tại một chiến lược duy nhất thắng trên mọi mã và mọi pha thị trường. Cổ phiếu tăng trưởng êm như `HOSE:FPT` phát huy sức mạnh vượt trội với các chiến lược bám xu hướng không chặn trần chốt non (`S1, S3, S5, S6, S7, S8`), trong khi cổ phiếu chu kỳ biên rộng (`VCI, SSI`) đòi hỏi kỷ luật `Hard Veto Hộp 7` và `S1/S4/S9/S10`.
- Để đánh giá độ hợp chiến lược trên từng mã, **BẮT BUỘC** chạy `sumi_strategy_fit_ranker` trên cửa sổ lịch sử dài hạn **`1.500 – 2.500` phiên (`6–10 năm` `1D`)** bao trọn ít nhất 2 chu kỳ Bò–Gấu! Không bao giờ kết luận một chiến lược từ mẫu ngắn `300–400` phiên.

## 2. Bản Đồ 11 Playbook Chuẩn Hóa Trong Động Cơ `sumi-core`
| Mã | Tên Chiến Lược | Pha Thị Trường & Cấu Trúc Tối Ưu | Nguyên Tắc Cắt Lỗ & Giữ Lãi |
| :--- | :--- | :--- | :--- |
| **`S1`** | **Mua Hỗ Trợ KT01 (VPA)** | Tích lũy / Uptrend về vùng hỗ trợ chạm `#2+`, cạn cung `2A-2` / `Spring` / `Kill Nến Đỏ` | SL dưới hỗ trợ (`~8%`), không chặn trần TP cứng, trailing `MA50` + `2/3` sóng parabolic. |
| **`S2`** | **Bắt Đáy An Toàn Đa Khung** | Điều chỉnh sâu `>= 15%` về `Weekly EMA200`, phân kỳ 3 đáy MACD / 2 đáy RSI + `Kill Nến Đỏ` | **Cấm bán non khi `RSI >= 70`** ở pha hồi lên Uptrend; SL đáy pivot, giữ theo cấu trúc. |
| **`S3`** | **Ichimoku V7 (`6-18-36`)** | Sóng Trending mạnh (`Pha 1–2`); hỗ trợ **Setup 3A** (Vượt Mây/TK) & **Setup 3B** (Bear-Trap dưới Kijun bật lại) | Giữ lệnh suốt sóng lớn; chỉ thoát khi đóng dưới đáy Mây Kumo, 2 nến `< SMA50` hoặc `Cây Thông Noel`. |
| **`S4`** | **Chu Kỳ Dòng Tiền (`Z50_Safe`)** | Uptrend trên `SMA50` + `TMC >= TMA50`, `Z50_Safe` uốn lên từ `<= 35` xác nhận `SMA(Vol,5)` | Khử sạch bẫy `Z-50` biên độ chết; khóa bán non khi `TrendingUp`, thoát khi gãy `SMA50`. |
| **`S5`** | **Tắc Nghẽn & Bứt Phá Hộp** | Hộp nén `BB Squeeze` / `Tiết cung 2A-2`, nến bứt phá đóng **`>= 2/3` thân thực** trên trần hộp + `Vol >= SMA5` | Không chốt non `12%`; chỉ cắt nếu gãy đáy hộp / `SMA50` hoặc `Kill Nến Xanh` đỉnh. |
| **`S6`** | **Hội Tụ Đa Cổng 4 Trụ** | Đồng thuận 3–4 trụ (`VNINDEX + Trend SMA50 + Blackbox >=3★ Z50_Safe + VPA/Ichi + Vol SMA5`) | Chia 3 lô `1/3` bồi dần theo đà có lãi (`+2.5%` cushion); `Cut 1/2` khi thủng hỗ trợ. |
| **`S7`** | **Mua Chỉnh Sóng Tăng `BB(15,2)`** | Uptrend mạnh (`Close >= SMA50`, `SMA20 >= SMA50`), tụt dải dưới `BB(15,2)` lần 2 hoặc Phân kỳ Ẩn | **Khóa bán non `RSI > 70`**; chỉ thoát khi đóng 2 nến dưới `SMA50` hoặc đỉnh Cây Thông Noel. |
| **`S8`** | **Vượt Cản & Retest `2A-2`** | `Node 0/1/2/3`, vượt cản `>= 2/3` thân nến rồi test lại đỉnh cũ cạn cung `2A-2` | Thoát dứt khoát khi chuyển sang `Node 6/7` hoặc mất `SMA50`. |
| **`S9`** | **Medio Keylevel `CHoCH`** | Uptrend Medio, sóng hồi về Hợp lưu Kim cương (`Đỉnh cũ == Fibo 0.5–0.618`) & đóng `CHoCH` | Tôn trọng luật **Phá vỡ giả 2 nến** của Medio; thoát khi `paMedio.trend == Downtrend`. |
| **`S10`** | **Tam Hợp Chủ Lực (`QMV×PA`)** | `QMV >= 3★` + `Medio Uptrend` (ngoài No-Man's Land) + `123BO / CHoCH / 2/3 Break` + `Vol SMA5` | Ngoại lệ đảo chiều DUY NHẤT: **Mô hình Ngón Tay (`Room >= 2.5R`)** không bị quét râu. |
| **`S11`** | **PA 2 Chiều `T+0` (`VN30F/Crypto`)** | Đánh cả `Long` & `Short` theo `HTF Medio Keylevel + LTF Nukida 123BO` (+ Ngón Tay `>= 2.5R`) | Dời `SL` về `Breakeven` ở `+1.0R`; tự hủy `Limit` nếu giá chạy bỏ xa `>= 1.5R`. |

## 3. Cấu Hình Chuẩn Việt Nam Cho Backtest (`BacktestConfig::for_qmv_playbook`)
- Phí giao dịch `15 bps`, thuế bán `10 bps`, trượt giá `10 bps`, lô chẵn `100` cổ phiếu, khóa thanh toán `T+2` (và `T+3` trước `29/08/2022`), biên độ khóa trần/sàn `trắng bên bán / trắng bên mua`.
- Chia vốn **3 Lô (`max_pyramiding = 3`)**, bật **`cut_half_rescue_on_support_break = true`** (chỉ cắt 1/2 phần hàng đã về `T+2` khi gãy hỗ trợ gần giá vốn), và **BỎ HOÀN TOÀN chốt lời cứng `12%` (`take_profit_pct = None`)** để không tự tay chặt đứt siêu sóng!

## 4. Quy Trình Định Tuyến Thực Chiến (MCP Workflow)
1. Kiểm tra `sumi_symbol_6step_diagnosis(symbol=...)`:
   - Nếu `actionStance == "STAND_ASIDE_OR_REDUCE"` $\rightarrow$ **KHÓA ĐỊNH TUYẾN MUA**, chuyển thẳng sang `qmv-active-exit-rebalance-s8` (hoặc `S11 Short` nếu là `T+0`).
2. Gọi `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)` $\rightarrow$ Chọn Top 2–3 chiến lược có **`Total Return > 0`**, **`Profit Factor > 1.3`**, và **`MaxDD` chấp nhận được** trên lịch sử 6–10 năm.
3. Đối chiếu chiến lược thắng thực nghiệm với trạng thái hiện tại ở Bước 1:
   - Đang nén hộp / retest nền `Hộp 2` $\rightarrow$ Ưu tiên `S1 / S5 / S8 / S10`.
   - Đang trong sóng đẩy mạnh & chỉnh nhẹ `BB(15,2)` / `Kijun` $\rightarrow$ Ưu tiên `S3 / S7 / S9`.
   - Đang rơi sâu về `Weekly EMA200` tạo 3 đáy MACD $\rightarrow$ Chỉ xét `S2`.
4. Kiểm chứng bền vững bằng `sumi_wfo_and_ablation(symbol=..., playbook=...)` trước khi nâng hạng quy tắc vào sổ tay dài hạn.

## 5. Kết Quả Kiểm Chứng Thực Nghiệm 10 Năm Trên `HOSE:FPT` (`2.500` Phiên `1D`)
- Khi chạy với đúng cấu hình chuẩn Việt Nam (`BacktestConfig::for_qmv_playbook`: phí `15 bps`, thuế bán `10 bps`, trượt giá `10 bps`, lô `100` cổ, khóa `T+2/T+3`, chia 3 lô `1/3`, bỏ TP cứng `12%`):
  - **`S1 · Mua Hỗ Trợ KT01`:** Lợi nhuận `~+145.9%`, `MaxDD ~23.4%`, **`Profit Factor ~2.44`** — tối ưu cho gom hàng tại hỗ trợ chạm `#2+` kết hợp cạn cung/Spring.
  - **`S8 · Vượt Cản Retest 2A-2`:** Lợi nhuận `~+107.1%`, `MaxDD ~25.2%`, **`Profit Factor ~2.02`** — bắt chuẩn cú vượt hộp `>= 2/3` thân nến và test cung.
  - **`S3 · Ichimoku V7 (6-18-36)`:** Lợi nhuận `~+99.3%`, `MaxDD ~25.6%`, **`Profit Factor ~1.97`** — vượt trội trong các siêu chu kỳ kéo dài nhờ Setup 3A + 3B Bear-Trap.
  - **`S6 · Hội Tụ Đa Cổng`:** Lợi nhuận `~+99.8%`, `MaxDD ~26.4%`, **`Profit Factor ~1.75`**.
  - **`S5 · Tắc Nghẽn Bứt Phá`:** Lợi nhuận `~+76.8%`, `WinRate ~45.9%`, **`Profit Factor ~2.69`** — chất lượng kèo cao nhất nhờ lọc `>= 2/3` thân trên trần hộp.
  - **`S4 · Chu Kỳ Dòng Tiền (Z50_Safe)`:** Lợi nhuận `~+70.6%`, `MaxDD ~19.6%`, **`Profit Factor ~2.02`**.
  - **`S7 · Mua Chỉnh BB(15,2)`:** Lợi nhuận `~+52.5%`, `MaxDD ~21.5%`, **`Profit Factor ~2.02`**.
  - **`S2 · Đáy An Toàn`:** Lợi nhuận `~+49.6%`, `WinRate ~50.0%`, **`Profit Factor ~2.34`** sau khi loại bỏ triệt để lệnh bán non `RSI >= 70`.

## 6. Ma Trận Quyết Định Nhanh Theo Tính Cách Cổ Phiếu (`Fox DNA`)
| Tính Cách Cổ Phiếu (`Fox DNA`) | Chiến Lược Ưu Tiên #1 | Chiến Lược Bổ Trợ #2 | Chiến Lược Cần Tránh |
| :--- | :--- | :--- | :--- |
| **Tăng trưởng bền vững `DT1` (`Beta 0.7–1.0`, VD: `FPT, REE, VCB`)** | `S1`, `S3`, `S8` | `S5`, `S7`, `S6` | Giao dịch lướt T+ quá ngắn chốt non ở `+8%–12%` |
| **Chu kỳ biên rộng `DT1` (`Beta 1.3–2.0`, VD: `SSI, VCI, HPG`)** | `S1`, `S4`, `S10` | `S8`, `S9` (+ `S2` ở đáy vĩ mô) | Ôm lỳ không cắt lỗ khi chuyển sang `Node 6/7` |
| **Midcap bứt phá `DT2` (`Nền nén chặt`)** | `S5`, `S8`, `S10` | `S4`, `S1` | Mua đuổi sau khi đã chạy `>= 3` nhịp đẩy (`TH4`) |
| **Phái sinh `VN30F1M` & Crypto `T+0`** | **`S11` (2 Chiều)** | `S10` (Long thuận HTF) | Các chiến lược thiết kế riêng cho `T+2` cơ sở |

## 7. Checklist Phản Biện Cáo Trước Khi Chốt Playbook
- [ ] Chiến lược được chọn đã kiểm chứng trên tối thiểu **`1.500 – 2.500` phiên (`6–10 năm`)** chưa?
- [ ] Đã kiểm tra `Profit Factor > 1.3` và `MaxDD` nằm trong sức chịu đựng của tài khoản chưa?
- [ ] Chiến lược chọn có khớp với **trạng thái hiện tại** của mã (không dùng `S3` khi giá đang dưới Mây Kumo; không dùng `S2` khi giá đang sát đỉnh 52 tuần)?
- [ ] Đã tắt chốt lời cứng `12%` để tôn trọng luật để lãi chạy của QMV chưa?
- [ ] Đã có kế hoạch chia **3 lô `1/3`** và phương án **`Cut 1/2`** nếu Lô 2 gặp cú rũ gãy hỗ trợ chưa?

## 8. Chuẩn Đọc Nhanh Trường Dữ Liệu MCP (`sumi_strategy_fit_ranker`)
```text
symbol        : Mã chuẩn hóa (VD: HOSE:FPT, HOSE:SSI, HOSE:VCI)
barsEvaluated : Số phiên lịch sử đã đánh giá (mặc định 2.500 phiên ~ 10 năm 1D)
bestPlaybook  : Mã Playbook đứng #1 theo điểm tổng hợp Return - 0.4*MaxDD + PF_Bonus + WR
rankings[]    : Danh sách đủ 11 Playbook S1..S11 sắp xếp giảm dần:
                { playbook, label, returnPct, maxDdPct, winRatePct,
                  profitFactor, trades, optimalFixedR }
```

## 9. Quy Tắc Kết Hợp `Fit Ranker` Với Đánh Giá Thực Tế Hiện Tại
- Không bao giờ chọn mù quáng chiến lược `#1` nếu trạng thái hiện tại của cổ phiếu trái pha với điều kiện vào lệnh của chiến lược đó:
  - Ví dụ: Nếu `S1` và `S3` đứng đầu trên `HOSE:FPT`, nhưng hiện tại `FPT` đang đi ngang điều chỉnh dưới `SMA50` tạo đáy phân kỳ $\rightarrow$ chỉ dùng `S1` (tại hỗ trợ `Spring`) hoặc chờ vượt lại Mây Kumo mới bật `S3`, tuyệt đối không ép mua khi chưa có tín hiệu.
- Khi có sự thay đổi cấu trúc dài hạn (cổ phiếu chuyển từ cổ phiếu tăng trưởng êm sang giai đoạn chu kỳ biến động mạnh), ưu tiên kiểm chứng lại bằng `sumi_wfo_and_ablation` 5 lát cắt gần nhất trước khi tăng tỷ trọng vốn.
- Luôn báo cáo rõ cả **Lợi nhuận (`returnPct`)**, **Profit Factor (`profitFactor`)**, **Sụt giảm tối đa (`maxDdPct`)**, và **Số lượng lệnh (`trades`)** để Chủ hệ thống đánh giá đầy đủ rủi ro.
