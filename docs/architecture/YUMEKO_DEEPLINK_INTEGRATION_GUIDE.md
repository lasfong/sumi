# Giao Thức Cầu Nối Máy Trạm Đôi `Yumeko v3.6.1+ ↔ Sumi IDE v3.4.2+` & `sumi mcp` (`24` Công Cụ)

*(Trạng thái: **ĐÃ KÍCH HOẠT CHÍNH THỨC HAI CHIỀU** trên cả `Yumeko v3.6.1` (`~/Applications/Yumeko.app`) và `Sumi v3.4.2` (`~/Applications/Sumi.app`) cho macOS & Windows 10/11).*

---

## 1. Chiều `Yumeko → Sumi` (`sumi://inspect` & Loopback `X-Sumi-Nonce`)

Sumi đăng ký chuẩn URI `sumi://` trên cả **macOS** (`CFBundleURLTypes` trong `scripts/build-macos-app.sh`) và **Windows 10/11** (`HKCU\Software\Classes\sumi` trong `scripts/build-windows-app.ps1`) kèm cơ chế **Single-Instance Loopback IPC** (`<SUMI_DATA_DIR>/runtime.lock`, quyền `0600`, so sánh hằng thời gian `X-Sumi-Nonce`):

```text
sumi://inspect?symbol=FPT&as_of=2026-11-28&tf=1D&tab=yumeko
```

| Tham số | Ý nghĩa | Ví dụ |
|---|---|---|
| `symbol` / `ticker` | Mã cổ phiếu (tự suy luận `HOSE/HNX/UPCOM` nếu không ghi sàn) | `FPT`, `HOSE:VCB`, `HNX:PVS` |
| `as_of` | Khóa ngày chốt Point-in-Time (`<= as_of`) | `2026-11-28` |
| `tf` | Khung thời gian mặc định khi mở biểu đồ | `1D`, `1W`, `4h`, `1h`, `15m` |
| `tab` | Mở thẳng tab tương ứng ở thanh bên phải | `yumeko`, `watchlist`, `alerts` |

**Đã tích hợp sẵn trong `Yumeko v3.6.1` (`crates/yumeko-app-service/src/sumi_companion.rs`):**
- Nút **`Mở Sumi IDE`** (`⌥S`, `⌘K`, menu `@SYM`, và trên các không gian `⌘1..⌘5`) gửi trực tiếp `POST /deeplink` kèm `X-Sumi-Nonce` tới tiến trình Sumi đang chạy (`< 10ms`, không mở trùng cửa sổ), hoặc tự khởi chạy `~/Applications/Sumi.app` / `%LOCALAPPDATA%\Programs\Sumi\sumi-desktop.exe` nếu Sumi đang tắt.
- Trong khung giờ giao dịch `08:30–15:15 ICT` ngày làm việc (`VIETNAM_HOLIDAYS_V1`), `Yumeko` tự giữ yên lặng để nhường quyền điều phối thực chiến trong phiên cho `Sumi`.

---

## 1B. Chiều `Sumi → Yumeko` (`yumeko://ask` & Loopback `X-Yumeko-Nonce`)

Khi bấm nút **`Hỏi Yumeko AI`** trên thanh `TopHeader` (hoặc trong `YumekoQmvPanel`) của Sumi:
1. Sumi tự động đánh giá và xuất gói bằng chứng `KT01GateVerdictV1` có ký `SHA-256` vào `<YUMEKO_DATA_DIR>/sumi_evidence/<as_of>/<SYM>_<sha8>.json`.
2. Sumi gửi lệnh `yumeko://ask?symbol=FPT&tf=1D&as_of=2026-11-28&evidence=...` qua `<YUMEKO_DATA_DIR>/runtime.lock` (`X-Yumeko-Nonce`) để đánh thức cửa sổ `Yumeko.app`, nạp thẻ bằng chứng KT01 cô lập theo đúng phiên & `bound_symbol` (`<= as_of`) tại không gian `⌘1`.

---

## 2. Khai Báo `sumi mcp` (`24` Công cụ `<= 6 KB`) cho AI Agent (`agy acp` / Claude / Codex)

Sumi cung cấp máy chủ MCP JSON-RPC 2.0 chuẩn `protocolVersion = "2025-03-26"` qua cả binary `sumi mcp` (`sumi mcp --readonly` bật `SUMI_MCP_READONLY=1` khóa cứng `0-byte` SQLite/WAL write) lẫn `sumi-desktop --mcp-serve`:

```json
{
  "mcpServers": {
    "sumi": {
      "command": "sumi",
      "args": ["mcp", "--readonly"]
    }
  }
}
```

Tổng cộng **`24` công cụ MCP** (`<= 6 KB` / phản hồi, khớp 1-1 với `SUMI_MCP_TOOL_NAMES` bên `Yumeko` và được kiểm định tự động tại `/Users/mizuhara/workspace/scripts/verify-cross-contracts.sh`):
- **`18` Công cụ Read-Only được cấp phép trong `agy acp` Chat Mode của `Yumeko` (`SUMI_CHAT_READONLY_MCP_TOOLS`):**
  1. `5` công cụ xác nhận kỹ thuật `KT01` & thị trường: `sumi_kt01_analyze_symbol`, `sumi_mtf_screen` (`136` tín hiệu `SIGNAL_CATALOG`), `sumi_run_backtest` (`S1..S11`, `T+2`), `sumi_market_breadth_rrg`, `sumi_pit_bctc_and_armed_orders` (`+45d` quý / `+90d` năm PIT).
  2. `10` công cụ `Sumi Agent` định lượng & tri thức (`QMV × Medio × Nukida`): `sumi_market_topdown_radar` (`9 Quả Bóng`), `sumi_symbol_6step_diagnosis`, `sumi_symbol_fox_dna`, `sumi_screener_scan`, `sumi_strategy_fit_ranker`, `sumi_backtest_run`, `sumi_wfo_and_ablation` (`WFO 5-Fold`), `sumi_compare_with_user`, `sumi_knowledge_search` (`FTS5`), `sumi_skill_view` (`14` Canonical + Learned Skills).
  3. `3` công cụ huấn luyện danh mục thật & hậu kiểm lỗi cá nhân: `sumi_user_real_portfolio`, `sumi_user_trade_history_forensics`, `sumi_pretrade_mistake_guard`.
- **`6` Công cụ Tác vụ / Huấn luyện (`SUMI_OPERATOR_MUTATING_MCP_TOOLS` — khi bật `SUMI_MCP_READONLY=1` tự động chạy thuần RAM `0-byte` disk write):**
  `sumi_export_kt01_verdict`, `sumi_propose_trade_plan_overlay`, `sumi_dojo_step_session`, `sumi_memory_recall_and_record`, `sumi_skill_propose_evolution`, `sumi_routine_and_checklist`.

---

## 3. Đường Dẫn Trao Đổi Bằng Chứng (`Sumi -> Yumeko`)

Mỗi lần bấm **"Lưu Luận Điểm KT01"** trên Sumi (hoặc gọi tool MCP `sumi_export_kt01_verdict`), Sumi tự động ghi bộ tệp bất biến (`.json` + `.md`) tại:
- Kho gốc của Sumi: `<SUMI_DATA_DIR>/kt01_verdicts/<as_of>/<SYM>_<sha8>.json`
- Dropzone tự chọn cho Yumeko *(tuyệt đối không ghi vào `yumeko-app.sqlite`)*: `<YUMEKO_DATA_DIR>/sumi_evidence/<as_of>/<SYM>_<sha8>.json`
