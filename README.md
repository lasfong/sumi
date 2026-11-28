# Sumi Supercharts v3.1.0 — Quantitative Technical IDE & `KT01` Companion Workstation (Rust + Tauri v2 + KLineChart v10)

Ứng dụng Desktop chuyên sâu phân tích kỹ thuật, kiểm định chiến lược định lượng và cổng xác nhận **`KT01`** (**Sumi Supercharts v3.1.0**), hoạt động độc lập hoặc song hành tức thời (`< 10ms` Loopback IPC + `0-Login` dùng chung phiên Google SSO) cùng **Yumeko v3.2.0+** trên cả **macOS (`~/Applications/Sumi.app`)** và **Windows 10/11 (`x86_64-pc-windows-msvc` / WebView2)**.

---

## 1. Cấu Trúc Dự Án (5 Rust Crates + React 19 UI)

```text
sumi/
├── AGENTS.md                           # Quy tắc vận hành & ranh giới an toàn cho AI Agent
├── Cargo.toml                          # Cargo Workspace v3.1.0 (Edition 2024, resolver = "3")
├── scripts/
│   ├── build-macos-app.sh              # Đóng gói & ký ad-hoc ~/Applications/Sumi.app + sumi CLI (sumi://)
│   └── build-windows-app.ps1           # Đóng gói Portable/Installer trên Windows 10/11 + đăng ký sumi://
├── crates/
│   ├── sumi-core/                      # Lõi định lượng thuần Rust (OHLCV, CafeF split norm, 27+ chỉ báo,
│   │                                   # 123 tín hiệu QMV/VSA, Analog Cone, WFO/Monte Carlo, Paper Broker T+2)
│   ├── sumi-data/                      # SQLite WAL WITHOUT ROWID (sumi_market.db), tradingview-rs (rustls-tls),
│   │                                   # CafeF importer & đường dẫn đa nền tảng chuẩn hóa với Yumeko
│   ├── sumi-yumeko-bridge/             # Cầu nối đọc SQLite Yumeko (100% Read-Only), ngữ cảnh Top-Down VM01->DM01,
│   │                                   # chuỗi QMV Blackbox thật vs Proxy & xuất KT01GateVerdictV1 ký SHA-256
│   ├── sumi-cli/                       # CLI `sumi` kèm máy chủ `sumi mcp` (5 công cụ định lượng JSON-RPC 2.0)
│   └── sumi-desktop/                   # Ứng dụng Tauri v2: VaultEnvelopeV1 AES-256-GCM (0-Login Mac + Windows DPAPI),
│                                       # đồng bộ đám mây Doraemi /sync/v1 & cầu nối hai chiều Yumeko <-> Sumi
└── ui/                                 # Giao diện Supercharts (React 19 + TypeScript + Tailwind CSS v4 + klinecharts v10)
```

---

## 2. Đóng Gói & Cài Đặt

### Trên macOS (Apple Silicon / Intel)

```bash
# Đóng gói UI + Rust release (sumi-desktop + sumi CLI) và cài vào ~/Applications/Sumi.app
./scripts/build-macos-app.sh

# Tùy chọn xuất thêm file .dmg trong dist-macos/
./scripts/build-macos-app.sh --dmg
```

### Trên Windows 10/11 (PowerShell — Rust MSVC + Node.js 20+ + Edge WebView2)

```powershell
# Đóng gói bản Portable + cài vào %LOCALAPPDATA%\Programs\Sumi + Shortcut + đăng ký sumi://
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows-app.ps1 `
  -InstallToLocalAppData `
  -CreateDesktopShortcut `
  -RegisterUriScheme
```

---

## 3. Liên Kết Đôi `Yumeko ↔ Sumi` & Đồng Bộ Đám Mây `0-Login`

- **`0-Login` Kho Phiên Chung (`VaultEnvelopeV1` `AES-256-GCM`):** Khi máy đã đăng nhập Google SSO trên `Yumeko v3.1+`, Sumi tự động giải mã kho phiên chung (`~/.config/yumeko/doraemi_sync.json` trên Mac hoặc `%APPDATA%\yumeko\doraemi_sync.json` bảo vệ bởi Windows DPAPI) để đẩy/kéo `sumi_workspace_bundle` & `sumi_kt01_verdict` qua `Doraemi /sync/v1` mà không cần đăng nhập lần thứ hai (vẫn có nút đăng nhập Google SSO độc lập khi máy chỉ cài riêng Sumi).
- **Mở chéo `< 10ms`:** Từ Yumeko bấm **`Mở Sumi IDE`** (`⌥S`) để nhảy thẳng tới đồ thị mã & ngày `as_of`; từ Sumi bấm **`Hỏi Yumeko AI`** trên thanh Header để xuất bằng chứng `KT01` sang thẳng khung hội thoại của Yumeko.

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
