# Sumi Supercharts — Agent Instructions (`v3.1.0` Pure Rust + Tauri v2)

`Sumi` (`/Users/mizuhara/workspace/sumi`, canonical branch `master`) is the dedicated **Technical Analysis & Quantitative Confirmation (`KT01`) Companion IDE** paired with `Yumeko` (`v3.2.0+`).

## Owner Security & Operational Boundaries (Non-Negotiable)

- **Never access Portainer, SSH, VPS consoles, Cloudflare R2, or LIVE `*.hieupb.io.vn` endpoints.**
- **Never add `.github/workflows` GitHub Actions** to `sumi`. `Sumi` is a local desktop workstation packaged locally (`scripts/build-macos-app.sh` and `scripts/build-windows-app.ps1`) and must never consume private GitHub Actions runner minutes.
- **Never read, print, log, or commit `.env`, `secrets/`, `alerts_secrets.json`, or real files inside `~/.config/sumi/*` / `~/.config/yumeko/*`.** All vault/sync tests must run inside isolated `tempfile::TempDir` paths.
- **Strict Read-Only Access to Yumeko SQLite:** Every connection to `~/.local/share/yumeko/yumeko-app.sqlite` or `/Users/mizuhara/workspace/yumeko/data/qmv-shared.sqlite` in `sumi-yumeko-bridge` MUST open with `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`. Sumi never writes to Yumeko's SQLite databases; KT01 evidence handoffs write immutable JSON/Markdown files into `<YUMEKO_DATA_DIR>/sumi_evidence/<as_of>/`.

## Crate Architecture & Twin-Workstation Contracts

- `crates/sumi-core`: Pure-Rust quantitative engine (OHLCV, CafeF split normalization, 27+ indicators, 123 QMV/VSA scanner signals, Analog Forecast Cone, WFO + Monte Carlo backtest, `T+2` paper broker, drawings & kinetic viewport).
- `crates/sumi-data`: SQLite WAL `WITHOUT ROWID` market store (`sumi_market.db`), `tradingview-rs` (`rustls-tls`), CafeF importer, and cross-platform path resolution (`SUMI_CONFIG_DIR`, `SUMI_DATA_DIR`, `YUMEKO_CONFIG_DIR`, `YUMEKO_DATA_DIR`).
- `crates/sumi-yumeko-bridge`: Read-only Top-Down context & QMV Blackbox series reader (`sourceProvenance: "qmv_real" | "local_proxy"`), `KT01GateVerdictV1` evaluator, and SHA-256 pinned evidence exporter.
- `crates/sumi-cli`: Headless `sumi` binary including the 5-tool JSON-RPC 2.0 stdio server (`sumi mcp`: `sumi_kt01_analyze_symbol`, `sumi_mtf_screen`, `sumi_run_backtest`, `sumi_market_breadth_rrg`, `sumi_export_kt01_verdict`) and `sumi sync`.
- `crates/sumi-desktop` & `ui/`: Tauri v2 desktop app (`~/Applications/Sumi.app` on macOS, `%LOCALAPPDATA%\Programs\Sumi\sumi-desktop.exe` on Windows) + React 19 / TypeScript / KLineChart v10 frontend:
  - **`0-Login` Shared `VaultEnvelopeV1` (`vault.rs` & `sync.rs`):** Binary-compatible with `yumeko-contracts::vault` (`yumeko_vault_v: 1`, `AES-256-GCM`, `URL_SAFE_NO_PAD`, `AAD = "doraemi_sync"`, `.vault_master_v1.key` `0600` on macOS, `vault_master_v1.dpapi` + entropy `vn.qmv.yumeko.vault.v1` on Windows) with single-flight token refresh (`tokio::sync::Mutex`) and standalone `vn.qmv.sumi.desktop` Google SSO fallback for `Doraemi /sync/v1/{status,push,pull}` (`sumi_workspace_bundle`, `sumi_kt01_verdict`).
  - **Bidirectional Companion Bridge (`deeplink.rs` & `commands/yumeko.rs`):** Inbound `sumi://inspect?...` + `<SUMI_DATA_DIR>/runtime.lock` (`X-Sumi-Nonce` constant-time check); outbound *"Hỏi Yumeko AI"* (`yumeko://ask?...` + `<YUMEKO_DATA_DIR>/runtime.lock` `X-Yumeko-Nonce` + `sumi_evidence/`).

## Local Verification & Packaging

```bash
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run build

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Package & sign ~/Applications/Sumi.app (macOS)
./scripts/build-macos-app.sh
```
