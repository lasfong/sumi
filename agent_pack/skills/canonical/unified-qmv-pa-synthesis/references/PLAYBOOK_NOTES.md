---
name: unified-qmv-pa-synthesis
description: Bản Giao Hưởng Hợp Nhất Tam Hợp QMV × Medio × Nukida (S9, S10, S11): Phân Vai 3 Trụ Cột Không Mâu Thuẫn, Cổng Chặn Cứng Hộp 6-7-8, Độc Chiêu Ngón Tay, Vi Cấu Trúc T+2 vs T+0 & Cách Ly Kỷ Luật Quarantine.
triggers: ["tam hợp", "hợp nhất", "unified", "S9", "S10", "S11", "max R", "MFE", "vào sai quy tắc", "quarantine", "tổng hợp"]
---

# Tổng Hợp Hệ Thống Tam Hợp `QMV × Medio × Nukida` (`unified-qmv-pa-synthesis`)

## 1. Phân Vai Tuyệt Đối Rõ Ràng Giữa 3 Trụ Cột (Không Mâu Thuẫn, Không Chồng Chéo)
1. **Trụ Cột 1 — `QMV Top-Down, Blackbox v2 & VPA SMA5` trả lời *"Thiên thời có cho đánh không, chọn mã nào và Dòng tiền Lớn đang gom hay xả?"*:**
   - Cổng **Không Được Chết + Beneish M-Score + Chống Bo Cung** $\rightarrow$ Trần vốn **`BBS20/50/200`** & **`9 Quả Bóng` (`DT1/DT2/DT3`)** $\rightarrow$ Chu kỳ **9 Nút `0..8`** (`Hộp 2` vs `Hộp 7`) $\rightarrow$ Sức mạnh **`TMC/TMA20/TMA50` + `Z50_Safe` + `0–5★`** & **`VPA SMA(Vol, 5)`** (Nến ghép động 2–3 phiên `Ghost Merged Candle`).
2. **Trụ Cột 2 — `Medio Keylevel Structure` trả lời *"Đang đứng ở đâu trên Bản đồ Cấu trúc để có Bảo hiểm Cứng?"*:**
   - Định vị **`Important Keylevel`** (lọc **Phá vỡ giả 2 nến** & **GAP lấp ngay**), tìm **`💎 Hợp Lưu Kim Cương` (`Đỉnh cũ == Fibo 0.5–0.618`)**, xác nhận **`CHoCH` kết thúc sóng hồi**, tránh vùng **`No-Man's Land`** và cảnh giác **`Nghịch lý TH4 (>= 3 nhịp đẩy)`**.
3. **Trụ Cột 3 — `Nukida 123BO & Empirical MFE` trả lời *"Bóp cò ở cây nến nào, SL/TP bao nhiêu R và kiểm toán kỷ luật ra sao?"*:**
   - Bóp cò tại mẫu hình cạn kiệt **`123BO`** (`P3 ∈ [50%..100%]`), `Room-to-Left >= 2.0R`, loại bỏ bẫy **`wickSweepPenalty`**, tận dụng độc chiêu **`🖐 Mô Hình Ngón Tay` (`isFingerPattern`, `Room >= 2.5R`)** cho đảo chiều đặc biệt, chốt lời theo **`Optimal Fixed R (MFE cắt trần 10R)`**.

## 2. Thứ Tự Ưu Tiên Giải Quyết Xung Đột (Zero-Contradiction Hierarchy)
Khi 3 trụ cột cho tín hiệu khác nhau, Sumi Agent **BẮT BUỘC** tuân thủ tháp ưu tiên cứng sau:
1. **Tầng 1 (Quyền Veto Tuyệt Đối):** Cổng `Không Được Chết` / `Bo Cung` / `Báo Động Đỏ Đổi Gác` (`guardChangeRedAlert`) $\rightarrow$ Chặn mở mới ngay lập tức!
2. **Tầng 2 (`Hard Structural Veto` — Chặn Hộp 6–7–8 & Downtrend Medio):**
   - Trên cổ phiếu cơ sở (`T+2` Long-Only): Nếu `cycleNode ∈ {Node6Breakdown, Node7Redistrib, Node8MarkdownPanic}` HOẶC `paMedio.trend == "downtrend"`, **TUYỆT ĐỐI CẤM** hô Mua (`ACCUMULATE`/`BUY`) kể cả khi Hộp đen ngắn hạn có 4–5 sao!
   - Bắt buộc trả về **`STAND_ASIDE_OR_REDUCE`**, ngoại lệ duy nhất là bộ `S2 Bắt Đáy An Toàn` (`Weekly EMA200 + 3 đáy MACD / 2 đáy RSI + Kill Nến Đỏ`).
   - Trên tài sản `T+0` (`VN30F1M / Crypto`): Chuyển sang canh **`SHORT` (`S11`)**; chỉ đánh ngược chiều `LONG` khi có **`🖐 Mô Hình Ngón Tay` (`counterTrendFingerAllowed == true`)**.
3. **Tầng 3 (Đồng Thuận Tam Hợp `S10`):** Khi Tầng 1 & 2 xanh đèn: `QMV >= 3★ (không Kém hơn)` + `Medio Uptrend` (ngoài No-Man's Land) + `Nukida 123BO / CHoCH / 2/3 Breakout` + `Vol >= SMA5` + `R:R > 1.0` $\rightarrow$ **`TAM_HOP_LONG_TRIGGER`**!

## 3. Thích Ứng Song Hành 2 Chế Độ Vi Cấu Trúc Sàn
| Thuộc tính | **Cổ phiếu Cơ sở VN (`S1..S10` — `T+2` Long-Only, `0 -> 8` CP)** | **Phái sinh `VN30F1M` & Crypto (`S11` — `T+0` 2 Chiều)** |
| :--- | :--- | :--- |
| **Chiều giao dịch** | Chỉ `Long` (cấm Short cơ sở, tuân biên độ động `±5%/±7%/±10%/±15%` `U2`) | Đánh cả `Long` & `Short` theo xu hướng `HTF` + Ngón Tay `>= 2.5R` |
| **Đi vốn & Tờ Lệnh Sáng** | Chia **3 Lô `1/3 – 1/3 – 1/3`**, bội số `100` CP, `RAW VND`, trần đuổi `ATO <= +1.5%` | Định cỡ theo **`1.0%–2.0% NAV / (1R * 100.000đ)`** (`ký quỹ >= 17%`) |
| **Phòng thủ `SL` & `Time-Stop`** | **`Time-Stop T+4`** cho nổ xịt (`S5, S10`); **`Cắt cứu hộ`** lô khả dụng `T+2`; `2 nến < SMA50` (đệm Vol cạn `1.2%`) thoát lõi | **1 tầng đứt khoát:** Ngay dưới/trên `Điểm 3` (`1R`); chạm **`+1.0R`** tự dời `SL` về **`Breakeven`**; hủy `Limit` ở **`>= 1.5R`** |
| **Gồng lãi & Cổng BCTC** | Chặn lỗ/pha loãng `U6 BCTC PIT IAS-33`, hạ trần kéo trụ `U7`, chốt `50%` tại `2/3` sóng (`>= +28%`) | Chốt theo `Optimal Fixed R` (`2R–3R`) hoặc `Medio Keylevel` đối diện |

## 4. Luật Thống Kê Bất Biến: Cách Ly `"Vào Sai Quy Tắc"` (`Quarantine`)
- Trong Nhật ký & Đấu trường **`Bạn vs. Sumi Agent` (`sumi_compare_with_user`)**, mọi giao dịch vi phạm quy tắc (`is_rule_violation_quarantined = true`, như không đặt SL lúc mở lệnh hoặc FOMO vào `Hộp 7`) được tách riêng thành **`Chi phí Rò rỉ Kỷ luật (Discipline Leak VND)`** để phân định rõ: *cần sửa chiến lược hay cần sửa kỷ luật thực thi!*

## 5. Chuỗi Gọi MCP Chuẩn Cho Phiên Tư Vấn Tam Hợp Toàn Diện
1. `sumi_market_topdown_radar()` $\rightarrow$ Xác nhận `exposureCeiling` & `9 Quả Bóng`.
2. `sumi_symbol_fox_dna(symbol=...)` $\rightarrow$ Kiểm tra `upsideBeta / downsideBeta`, `DT1/2/3`, ngành & `boCungAudit`.
3. `sumi_symbol_6step_diagnosis(symbol=..., interval="1D")` $\rightarrow$ Đọc toàn bộ 6 bước + `actionStance` + `paMedio` + `paNukida`.
4. `sumi_strategy_fit_ranker(symbol=..., lookback_bars=2500)` $\rightarrow$ Chọn Playbook hợp nhất trên 6–10 năm lịch sử thật.
5. `sumi_propose_trade_plan_overlay(symbol=..., strategy_id=...)` $\rightarrow$ Xuất thẻ vẽ Keylevel + 123BO + 3 Lô `1/3` (chỉ khi vượt qua Cổng Chặn Cứng!).

## 6. Bảng Giải Mã Nhanh Trạng Thái Hành Động (`actionStance`) Của Động Cơ Tam Hợp
| `actionStance` | Điều Kiện Kích Hoạt Định Lượng | Playbook Đề Xuất | Hành Động Cụ Thể Cho Chủ Hệ Thống |
| :--- | :--- | :--- | :--- |
| **`STAND_ASIDE_OR_REDUCE`** | Cơ sở ở `Node 6/7/8` HOẶC `paMedio.trend == "downtrend"` (không có `S2`) | `DEFENSE_S8` (`STAND_ASIDE`) | **Đứng ngoài 100%** hoặc canh hồi hạ tỷ trọng tránh bẫy Hộp 7; cấm mua mới! |
| **`BOTTOM_PROBE_S2_1_3`** | Cơ sở rơi sâu chạm `Weekly EMA200` + Phân kỳ 3 đáy MACD/2 đáy RSI + `Kill Nến Đỏ` | `S2` (`LONG`) | Chỉ thăm dò tối đa **Lô 1 (`1/3`)**, đặt SL cứng đáy Pivot, không bán non `RSI > 70`. |
| **`TAM_HOP_LONG_TRIGGER`** | `Medio Uptrend` + `QMV >= 3★` + `Nukida 123BO / CHoCH` + `Vol SMA5` + `R:R > 1.0` | `S10` (`LONG`) | Bóp cò Lô 1 (`1/3`), bồi Lô 2/3 khi có đệm lãi `>= +2.5%`, bật `Cut 1/2`. |
| **`ACCUMULATE_1_3`** | `Medio Uptrend` (không ở `Node 6/7/8`), `QMV >= 3★` tại hỗ trợ / `Hợp lưu Kim cương` | `S1 / S8 / S9` (`LONG`) | Gom dần Lô 1 (`1/3`) tại hỗ trợ chạm `#2+`, chờ Breakout `>= 2/3` thân vào Lô 2. |
| **`SHORT_TRIGGER_S11`** | Phái sinh/Crypto `T+0`, `Medio Downtrend` + `123BO Short` (hoặc Ngón Tay Short `>= 2.5R`) | `S11` (`SHORT`) | Mở vị thế Short `1% NAV / 1R`, tự dời `Breakeven` ở `+1.0R`. |
| **`FINGER_REVERSAL_LONG_S11`** | Phái sinh/Crypto `T+0`, đảo chiều bằng **`🖐 Mô Hình Ngón Tay`** (`Room >= 2.5R`) | `S11` (`LONG`) | Ngoại lệ đảo chiều duy nhất; SL chặt dưới Điểm 3 (`<= 2.6 * ATR`), hủy Limit ở `1.5R`. |
| **`WAIT_PULLBACK_OR_123BO`** | Xu hướng đúng nhưng đang ở `No-Man's Land` hoặc `R:R <= 1.0` | `S9 / S10` (`WATCH`) | Kiên nhẫn đứng chờ; đặt cảnh báo giá khi về `Keylevel / Fibo 0.5–0.618`. |

## 7. Giao Thức Hoạt Động Trong Chế Độ `Blind Drill` (`SUMI_BLIND_LOCK=1`)
- Khi người dùng bật **Luyện Tập Mù (`Blind Drill`)** chưa lật mở:
  1. Sumi Agent chạy trên sandbox ACP riêng (`agent_blind_acp_worker`) với **0 công cụ MCP đọc DB thô** (và `sumi mcp` khóa cứng các công cụ tra mã nếu `SUMI_BLIND_LOCK=1`).
  2. Chỉ nhận gói JSON chẩn đoán nhân quả đã ẩn danh (`MÃ ẨN #XX`, `cutoff <= bar_t`, ẩn hoàn toàn BCTC và tên doanh nghiệp).
  3. Thảo luận theo phương pháp **Socratic**: đặt câu hỏi gợi mở giúp người dùng tự nhận diện `Medio Keylevel`, `Ghost Merged Candle 2–3 phiên`, `Nukida 123BO / Ngón Tay`, và `R:R` mà **0% tiết lộ danh tính mã thật**!

## 8. Bảng Kiểm Phản Biện Cáo (`Devil's Advocate`) Toàn Hệ Thống
- [ ] **Thiên thời (`Top-Down`):** `guardChangeRedAlert` có đang tắt và `exposureCeiling` còn dư địa cho lệnh này không?
- [ ] **Cấu trúc (`Veto`):** Cổ phiếu có sạch bóng `Node 6/7/8` và `paMedio.trend != "downtrend"` không?
- [ ] **Dòng tiền & VPA:** `Z50_Safe` + `Blackbox >= 3★` + `SMA(Vol, 5)` có xác nhận không có `ChristmasTreeClimax / Kill Nến Xanh`?
- [ ] **Cò súng & `R:R`:** `causalRr > 1.0`, `Room-to-Left >= 2.0R`, sạch bóng `wickSweepPenalty`, và đã chọn đúng Playbook đứng đầu trên lịch sử `6–10 năm`?
- [ ] **Kỷ luật thực thi:** Đã ghi sẵn kế hoạch `3 Lô 1/3`, `SL` cứng từ lúc mở lệnh (không bị cách ly `Quarantine`), và `Cut 1/2` phòng biến cố `T+2` chưa?

## 9. Kiến Trúc Kết Nối Trực Tiếp `Sumi Agent` (`agy acp` + `sumi mcp`)
```text
Desktop UI (⌘J)     : SumiAgentDrawer.tsx -> mặc định bật `🟢 Live Antigravity ACP` khi online
Binary Resolver     : resolve_sumi_mcp_executable(): SUMI_CLI_BIN -> sibling current_exe
                      -> target/{release,debug} -> PATH -> fallback "sumi"
Blind Drill Sandbox : agent_blind_acp_worker (0 MCP đọc DB thô) + SUMI_BLIND_LOCK=1
                      => Thảo luận Socratic thông minh trên `MÃ ẨN` với 0% nguy cơ lộ mã thật!
Error Transparency  : Nếu `agy acp` lỗi OAuth/timeout => hiển thị rõ `acpErrorNote` kèm bản Rust dự phòng
```

## 10. Chuẩn Trình Bày Bản Tư Vấn Tam Hợp Cho Chủ Hệ Thống
Mỗi câu trả lời phân tích chuẩn của Sumi Agent luôn bám theo cấu trúc gọn, súc tích, không sáo rỗng:
1. **Kết Luận Trạng Thái (`actionStance` + `advisory_only = true`):** Đứng ngoài (`STAND_ASIDE_OR_REDUCE`), Chờ (`WAIT`), hay Kịch bản Long/Short có điều kiện.
2. **Bằng Chứng Định Lượng 3 Trụ Cột:** Dẫn thẳng số đo thực từ `sumi-core` (`BBS20/9-Ball`, `Beta/DT1`, `Node 0..8`, `TMC/Z50_Safe/VPA SMA5`, `Medio Keylevel`, `Nukida 123BO / Ngón Tay / Room R`).
3. **Kế Hoạch Hành Động & Đi Vốn:** Mức Entry, SL cứng, TP theo `Optimal Fixed R`, chia 3 lô `1/3` (`T+2`) hoặc `1% NAV` (`T+0`) kèm `Cut 1/2`.
4. **Phản Biện Cáo (`🦊 Devil's Advocate`):** Chỉ thẳng rủi ro ngược chiều lớn nhất có thể làm kịch bản thất bại và điều kiện hủy bỏ ngay lập tức!
