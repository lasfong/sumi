# Sumi Supercharts v3.2.0 — Unified `QMV × Medio × Nukida` Trading Workstation, Dojo & `Sumi Agent` (Rust + Tauri v2 + KLineChart v10)

Ứng dụng Desktop chuyên sâu phân tích kỹ thuật thực chiến, tầm soát dòng tiền Top-Down **`9 Quả Bóng`**, kiểm định hệ thống giao dịch **`S1..S11`**, lò luyện thực chiến mù **`Dojo`** và trợ lý định lượng **`Sumi Agent` (`⌘J`)**, hoạt động độc lập hoặc song hành tức thời (`< 10ms` Loopback IPC + `0-Login` dùng chung phiên Google SSO) cùng **Yumeko v3.2.0+** trên **macOS (`~/Applications/Sumi.app`)** và **Windows 10/11 (`%LOCALAPPDATA%\Programs\Sumi\sumi-desktop.exe`)**.

---

## 1. Cấu Trúc Dự Án (7 Rust Crates + Agent Pack + React 19 UI)

```text
sumi/
├── AGENTS.md                           # Quy tắc vận hành & ranh giới an toàn cho AI Agent
├── Cargo.toml                          # Cargo Workspace v3.2.0 (Edition 2024, resolver = "3")
├── agent_pack/                         # Hiến pháp, quy tắc điều hướng & 12 Canonical SKILL.md chuẩn QMV × PA
├── scripts/
│   ├── build-macos-app.sh              # Đóng gói 1 bản duy nhất ~/Applications/Sumi.app + sumi CLI (sumi://)
│   └── build-windows-app.ps1           # Đóng gói bản chuẩn Windows 10/11 (%LOCALAPPDATA%\Programs\Sumi) + sumi://
├── crates/
│   ├── sumi-core/                      # Lõi định lượng thuần Rust: OHLCV, 37+ chỉ báo (7 QMV + Medio + Nukida),
│   │                                   # 135 tín hiệu lọc, 9 Quả Bóng, Fox DNA, S1..S11, Kho 6 Phần, Ablation, Dojo
│   ├── sumi-data/                      # SQLite WAL WITHOUT ROWID (sumi_market.db Adjusted + Raw), tradingview-rs,
│   │                                   # CafeF importer, Pre-warm Intraday & chuẩn hóa đường dẫn đa nền tảng
│   ├── sumi-yumeko-bridge/             # Đọc SQLite Yumeko (100% Read-Only): Top-Down VM01->DM01, Không được chết,
│   │                                   # Beneish M-Score, division_current (1,799 mã) & xuất KT01 manifest SHA-256
│   ├── sumi-agent-memory/              # Bộ nhớ Sumi Agent (agent_brain.sqlite), 12 Canonical Skills & WFO Skill Lab
│   ├── sumi-agent-acp/                 # Pooled `agy acp` stdio worker, Blind-Drill sandbox & Offline Advisor nội bộ
│   ├── sumi-cli/                       # CLI `sumi` kèm máy chủ `sumi mcp` (19 công cụ JSON-RPC <= 6 KB) & `sumi sync`
│   └── sumi-desktop/                   # Ứng dụng Tauri v2: VaultEnvelopeV1 AES-256-GCM (0-Login Mac + Windows DPAPI),
│                                       # đồng bộ đám mây Doraemi /sync/v1 & cầu nối hai chiều Yumeko <-> Sumi
└── ui/                                 # Giao diện Supercharts (React 19 + TypeScript + Tailwind CSS v4 + klinecharts v10)
```

---

## 2. Đóng Gói & Cài Đặt (1 Bản Chuẩn Duy Nhất Trên Mỗi Hệ Điều Hành)

### Trên macOS (Apple Silicon / Intel)

```bash
# Tự động dọn sạch các bản .app cũ/trùng lặp, đóng gói & cài đặt duy nhất ~/Applications/Sumi.app + ~/.local/bin/sumi
./scripts/build-macos-app.sh

# Tùy chọn xuất thêm file .dmg phân phối trong dist-macos/
./scripts/build-macos-app.sh --dmg
```

### Trên Windows 10/11 (PowerShell — Rust MSVC + Node.js 20+ + Edge WebView2)

```powershell
# Đóng gói Release + cài đặt bản duy nhất vào %LOCALAPPDATA%\Programs\Sumi\sumi-desktop.exe + Shortcut Sumi.lnk + sumi://
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows-app.ps1 `
  -InstallToLocalAppData `
  -CreateDesktopShortcut `
  -RegisterUriScheme
```

---

## 3. Liên Kết Đôi `Yumeko ↔ Sumi` & Đồng Bộ Đám Mây `0-Login`

- **`0-Login` Kho Phiên Chung (`VaultEnvelopeV1` `AES-256-GCM`):** Khi máy đã đăng nhập Google SSO trên `Yumeko v3.1+`, Sumi tự động giải mã kho phiên chung (`~/.config/yumeko/doraemi_sync.json` trên Mac hoặc `%APPDATA%\yumeko\doraemi_sync.json` bảo vệ bởi Windows DPAPI) để đẩy/kéo `sumi_workspace_bundle` & `sumi_kt01_verdict` qua `Doraemi /sync/v1` mà không cần đăng nhập lần thứ hai (vẫn có nút đăng nhập Google SSO độc lập khi máy chỉ cài riêng Sumi).
- **Mở chéo `< 10ms`:** Từ Yumeko bấm **`Mở Sumi IDE`** (`⌥S`) để nhảy thẳng tới đồ thị mã & ngày `as_of`; từ Sumi bấm **`Hỏi Yumeko AI`** trên thanh Header để xuất bằng chứng `KT01` sang thẳng khung hội thoại của Yumeko; hoặc nhấn **`⌘J` (`Ctrl+J` trên Windows)** để mở trực tiếp **`Sumi Agent`** ngay trong Sumi.

Xem chi tiết tại [docs/CROSS_PLATFORM_INSTALL_AND_SYNC.md](docs/CROSS_PLATFORM_INSTALL_AND_SYNC.md) và [docs/architecture/YUMEKO_DEEPLINK_INTEGRATION_GUIDE.md](docs/architecture/YUMEKO_DEEPLINK_INTEGRATION_GUIDE.md).

---

## 4. Cổng Kiểm Định Chất Lượng Cục Bộ

```bash
npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run build

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
