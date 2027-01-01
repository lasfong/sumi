# Sumi Supercharts v4.6.0 — Hướng Dẫn Cài Đặt Đa Nền Tảng, Vận Hành Tự Hành & Đồng Bộ Đa Máy (`macOS ↔ Windows PC`)

Sumi `v4.6.0` (Pure-Rust 8-Crate Workspace + Tauri v2 + React 19 / KLineChart v10) áp dụng kiến trúc đường dẫn chuẩn đa nền tảng (`crates/sumi-data/src/paths.rs`), đồng hồ phiên kép `VnSessionClock` (`171` ngày nghỉ lễ `VIETNAM_HOLIDAYS_V1`), cơ chế tự hành chốt phiên sau `15:10 ICT` ngay trong ứng dụng (`0` OS `launchd/crontab` hay Windows Task Scheduler), sao lưu kép `auto_daily` xoay vòng `7` ngày `< 150ms`, và kho phiên mã hóa `VaultEnvelopeV1` (`AES-256-GCM`) tương thích nhị phân 1–1 với **Yumeko `v3.7.2+`**, chạy sạch ngay trên máy cài mới (`Clean-Slate`).

---

## 1. Chuẩn Hóa Thư Mục Cấu Hình, Dữ Liệu, Bộ 3 Binary & Kho Sao Lưu

| Thành phần | macOS | Windows 10/11 (x64) | Linux | Biến môi trường ghi đè |
|---|---|---|---|---|
| **Bộ 3 Binary (`sumi-desktop`, `sumi`, `sumi-lab`)** | `~/Applications/Sumi.app` + `~/.local/bin/{sumi,sumi-lab}` | `%LOCALAPPDATA%\Programs\Sumi\{sumi-desktop.exe,sumi.exe,sumi-lab.exe}` | `~/.local/bin/{sumi-desktop,sumi,sumi-lab}` | `PATH` |
| **Cấu hình & Kho phiên (`config` / `VaultEnvelopeV1`)** | `~/.config/sumi/` (`.vault_master_v1.key` `0600`) | `%APPDATA%\sumi\` (`vault_master_v1.dpapi` DPAPI) | `~/.config/sumi/` | `SUMI_CONFIG_DIR` |
| **Kho dữ liệu (`data`)** | `~/.local/share/sumi/` | `%LOCALAPPDATA%\sumi\` | `~/.local/share/sumi/` | `SUMI_DATA_DIR` |
| **CSDL Thị trường (`OHLCV` + `59` cột PIT BCTC)** | `<data>/sumi_market.db` | `<data>\sumi_market.db` | `<data>/sumi_market.db` | `SUMI_MARKET_DB` |
| **CSDL Workspace** | `<data>/sumi_workspace.db` | `<data>\sumi_workspace.db` | `<data>/sumi_workspace.db` | `SUMI_WORKSPACE_DB` |
| **Bộ não `Sumi AI` (`FTS5`, Đa phiên & PIT Memory)** | `<data>/agent_brain/sumi_agent_memory.sqlite` | `<data>\agent_brain\sumi_agent_memory.sqlite` | `<data>/agent_brain/sumi_agent_memory.sqlite` | `SUMI_DATA_DIR` |
| **Kho Sao lưu Kép Cục bộ (`WAL-Safe Dual-DB`)** | `<data>/backups/` | `<data>\backups\` (`%LOCALAPPDATA%\sumi\backups\`) | `<data>/backups/` | `SUMI_DATA_DIR` |
| **Hồ sơ AI & Kết luận `KT01` 1 chiều** | `<data>/agent_brain/{TRADER_PROFILE.md,skills/learned/}` & `<data>/kt01_verdicts/` | `<data>\agent_brain\{TRADER_PROFILE.md,skills\learned\}` & `<data>\kt01_verdicts\` | `<data>/agent_brain/` & `<data>/kt01_verdicts/` | `SUMI_DATA_DIR` |
| **CSDL Yumeko (Chỉ Đọc `SQLITE_OPEN_READ_ONLY` + `query_only=ON`)** | `~/.local/share/yumeko/yumeko-app.sqlite` | `%LOCALAPPDATA%\yumeko\yumeko-app.sqlite` | `~/.local/share/yumeko/yumeko-app.sqlite` | `YUMEKO_DATA_DIR` / `YUMEKO_SQLITE_PATH` |

> **Di trú tự động không phá hủy (macOS `v2.2 -> v3.0+`):**
> Khi khởi chạy lần đầu trên máy Mac đã có dữ liệu v2.2 tại `~/Library/Application Support/com.sumi.supercharts/`, Sumi tự động sao lưu trực tuyến bằng **SQLite Online Backup API** (giữ nguyên toàn bộ WAL frames và `958.282+` nến), kiểm tra `PRAGMA integrity_check = ok`, ghi biên nhận SHA-256 tại `~/.local/share/sumi/.migration_v3_receipt.json`, và **giữ nguyên bản gốc không xóa**.

---

## 2. Đóng Gói & Cài Đặt Bộ 3 Binary (`sumi-desktop`, `sumi`, `sumi-lab`)

Mỗi bản build phát hành `v4.6.0` trên cả macOS và Windows 10/11 cung cấp đồng bộ 3 thực thể thực thi thuần Rust:
- **`sumi-desktop` (`Sumi.app` / `sumi-desktop.exe`):** Trạm giao dịch Tauri v2 (`🧭 Hôm Nay` · `📈 Phân Tích & Lọc Mã` · `🧪 Luyện Tập & Lab`, quản lý khung phụ `ChartSubPaneWindowManager`, chống đè nhãn `|Δy| >= 20px` và trợ lý `Sumi AI` 3 nấc `40px -> ⌘J -> ⌘⇧J`).
- **`sumi` (`~/.local/bin/sumi` / `sumi.exe`):** Máy chủ JSON-RPC 2.0 `stdio` **`sumi mcp`** (`24` công cụ Operator / **`18` công cụ Read-Only** khi `SUMI_MCP_READONLY=1`, tổng schema `< 45 KB`, phản hồi `<= 6,144 B`) và CLI đồng bộ theo yêu cầu (`sumi sync-eod`, `sumi sync-pit-bctc`, `sumi sync`).
- **`sumi-lab` (`~/.local/bin/sumi-lab` / `sumi-lab.exe`):** CLI Phòng Thí Nghiệm Định Lượng Độc Lập **7 Cổng** (`0-byte` SQLite mutation trên `sumi_market.db`, khóa cứng `Burn-on-Read` tập `Sealed Holdout 2025–2026`, sổ cái chuỗi băm `research_ledger.jsonl` và hậu kiểm `PromotionBundleV1`).

### A. Trên macOS (Apple Silicon / Intel)
```bash
# Đóng gói & ký ad-hoc ~/Applications/Sumi.app, cài ~/.local/bin/{sumi,sumi-lab} và đăng ký sumi://
bash scripts/build-macos-app.sh

# Kèm đóng gói file .dmg phân phối trong dist-macos/
bash scripts/build-macos-app.sh --dmg
```

### B. Trên Windows 10/11 (x64 — Yêu cầu Rust MSVC, Node.js 20+, Edge WebView2)
`scripts/build-windows-app.ps1` tự động đọc phiên bản `4.6.0` từ `crates\sumi-desktop\tauri.conf.json`, tự chữa Tauri 2 `OUT_DIR` ACL + kiểm định nhị phân `"allow-listen"`, xuất `dist-windows\Sumi-Supercharts-v4.6.0-windows-x64.zip`, và cài trọn bộ `sumi-desktop.exe`, `sumi.exe`, `sumi-lab.exe` vào `%LOCALAPPDATA%\Programs\Sumi\` (không ghi đè `sumi.exe` bằng `.cmd`):
```powershell
# Đóng gói Portable + ZIP v4.6.0 + cài vào %LOCALAPPDATA%\Programs\Sumi\ + Shortcut + đăng ký sumi://
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows-app.ps1 `
  -InstallToLocalAppData `
  -CreateDesktopShortcut `
  -RegisterUriScheme

# Tùy chọn: tạo thêm bộ cài NSIS / MSI
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows-app.ps1 -BuildInstaller
```

---

## 3. Clean-Slate Bootstrap & Tự Hành Chốt Phiên Sau `15:10 ICT` (`0` Cron / Task Scheduler)

### A. Khởi Tạo Máy Mới (`Clean-Slate` 1 Chạm)
Trên máy Windows hoặc Mac cài mới hoàn toàn chưa có `sumi_market.db`:
1. Mở **Sumi Supercharts** → nhấp biểu tượng **Kho Dữ Liệu** trên thanh Top Header.
2. Nhấn **`🔄 Làm Mới Toàn Bộ (1 Chạm)`** để tự động tải danh mục `~1.500+` mã `HOSE / HNX / UPCOM` + `HNX:VN30F1!`, nến EOD `Splits / Unadjusted` (`< 40s` lần đầu, `< 5s` lần kế tiếp nhờ preflight `"time"`) và kho BCTC `59` cột `8-Shard VNDirect Finfo v4 + Vietcap` trực tuyến.
3. *(Tùy chọn)* Mở mục mở rộng `<details>` CSV lịch sử dài hạn CafeF nếu muốn nạp thêm dữ liệu `RAW (D/S)` quá khứ sâu.

### B. Tự Hành Chốt EOD, Danh Mục & `Sổ Tiền Kiểm SHA-256` Sau `15:10 ICT` (`100%` Trong Ứng Dụng)
- **Không cần bất kỳ tác vụ nền hệ điều hành nào:** Tuyệt đối không cài đặt `launchd` (`vn.qmv.*.plist`), `crontab` trên macOS hay **Windows Task Scheduler** trên Windows PC, giúp máy nghỉ không bao giờ hao tốn hạn mức API hay đẩy snapshot xung đột lên `Doraemi`.
- Khi ứng dụng đang mở (hoặc ngay lần mở kế tiếp vào buổi tối / cuối tuần) và đồng hồ phiên kép `VnSessionClock` (`171` ngày lễ `VIETNAM_HOLIDAYS_V1`, tách mốc `09:00 ICT` giá sống khỏi mốc `15:10 ICT` nến EOD đã chốt) xác nhận có phiên EOD mới hoàn tất (khi không ở chế độ Ngoại tuyến / Replay / Thi mù Blind Dojo), khóa single-flight `eod_sync_lock` tự động thực thi ngầm đúng 1 lần cho phiên EOD đó:
  1. Đồng bộ đầy đủ nến EOD toàn sàn (`ALL_VN`, `1.500+` mã + `HNX:VN30F1!`).
  2. Đối soát khớp lệnh & làm tươi **Danh Mục / Khiên Danh Mục** (kể cả khi mở máy vào Thứ Bảy/Chủ Nhật để chốt bù phiên Thứ Sáu).
  3. Tự động niêm phong lô tín hiệu cuối ngày (`live_eod` daily batch seal) và đối soát kết quả kỳ hạn `T+3 / T+10 / T+20` vào **`Sổ Tiền Kiểm SHA-256`**.

---

## 4. Sao Lưu Kép Cục Bộ `< 150ms` (`auto_daily` 7 Ngày) & Đồng Bộ Đa Máy (`Mac ↔ Windows PC`)

### A. Sao Lưu Kép Tự Động Hàng Ngày `< 150ms` (`WAL-Safe Dual-DB Snapshot`, `0` Chạm R2)
- Mỗi `24` giờ khi mở ứng dụng (tạm hoãn khi đang Thi mù Blind Dojo), Sumi chạy nền `auto_daily` bằng `rusqlite::backup::Backup` trực tuyến trong **`< 150ms`** tại `<SUMI_DATA_DIR>/backups/` (`%LOCALAPPDATA%\sumi\backups\`), chụp nguyên vẹn cả 2 CSDL **`sumi_workspace.db`** và **`agent_brain/sumi_agent_memory.sqlite`** kèm `TRADER_PROFILE.md`, `skills/learned/`, `weekly_scenario_plans/`, `kt01_verdicts/` và `backup_manifest.json` kiểm chứng `SHA-256` sâu.
- Xoay vòng tự động giữ **`7` bản `auto_daily`**, `10` bản `manual` (`[💾 Sao Lưu Toàn Bộ Ngay]`), `5` bản `pre_sync`, và `3` bản `pre_restore` (hỗ trợ `[⏪ Khôi Phục]` trực tuyến ngay trong ứng dụng không cần khởi động lại).

### B. Đồng Bộ Đám Mây Tự Động `0-Click` 4-Shard `< 450 KB` Qua `Doraemi /sync/v1/*` (`0-Login` Dùng Chung `VaultEnvelopeV1` Với Yumeko)
- **Tự động nhận phiên `0-Login` & Đồng bộ `0-Click`:** Nếu trên máy Mac hoặc Windows bạn đã đăng nhập Google SSO trong **Yumeko (`v3.7.2+`)**, Sumi tự động giải mã `doraemi_sync.json` (`VaultEnvelopeV1` `AES-256-GCM`, `AAD = "doraemi_sync"`, khóa `.vault_master_v1.key` `0600` trên macOS / `vault_master_v1.dpapi` + entropy `vn.qmv.yumeko.vault.v1` Windows DPAPI) kèm cơ chế làm mới token đơn luồng + khóa tệp liên tiến trình `RefreshFileLockGuard` `16s` kiểm tra PID fail-closed — tự động kéo delta khi mở ứng dụng (`+350ms` UI / `+600ms` Rust) và khi chuyển tiêu điểm cửa sổ (`45s` cooldown), đồng thời tự đẩy gộp sau `2.5s` thao tác hoặc khi đóng ứng dụng qua **4 Shard `< 450 KB`** (`workspace:ai_memory`, `workspace:scorecard_recent`, `workspace:replay`, và `workspace:core` đẩy cuối cùng; vẫn giữ hai nút **Đẩy lên Doraemi** / **Kéo & Gộp từ Doraemi** trong **Kho Dữ Liệu → Đồng Bộ Đa Máy** khi cần đồng bộ tức thì).
- **Chế độ Độc lập (Máy chỉ cài Sumi):** Nếu máy chưa đăng nhập Yumeko, bấm **Đăng nhập Google SSO (Độc lập)** (`software_id = "vn.qmv.sumi.desktop"`, tự động Auto-Consent qua Cloudflare Zero Trust) để đồng bộ 4-Shard `sumi_workspace_bundle` (bao gồm Watchlists OR-Set, Drawings, Layouts, Indicators, `SymbolPlanNoteV1`, `price_alerts` strict `> updated_at_ms`, từng trường `settingsFieldUpdatedAtMs`, `agent_lessons`, `learned_skills`, `TRADER_PROFILE.md` và hội thoại đa phiên `Sumi AI` bảo toàn tên phiên `[✎]` đã kiểm duyệt qua `FinancialSkillsGuard`), các bản kết luận `sumi_kt01_verdict` và kịch bản tuần `weekly_scenario_plan`.

### C. Đồng Bộ 2 Chiều Qua Thư Mục Đám Mây Hoặc Xuất / Nhập `.sumi.json`
- **Thư mục Đám mây (`iCloud Drive, OneDrive, Google Drive, Dropbox, Syncthing`):** Mở **Kho Dữ Liệu → tab "Đồng Bộ Đa Máy"**, trỏ cùng thư mục đồng bộ trên cả 2 máy và nhấn **Đồng bộ 2 chiều ngay (LWW + SHA-256)**. Sumi tự chụp `.pre_sync`, kiểm chứng `SHA-256` của `sumi_workspace_sync.sumi.json` và gộp thông minh **Last-Write-Wins (LWW) + Tombstones** (tuyệt đối không đưa `sumi_market.db` hay `alerts_secrets.json` vào gói đồng bộ).
- **Xuất / Nhập Thủ công `.sumi.json`:** Bấm **Xuất `.sumi.json`** để tạo gói snapshot ký `SHA-256` trong `<SUMI_DATA_DIR>/exports/` và dùng ô **Nhập** trên máy còn lại để gộp an toàn.
