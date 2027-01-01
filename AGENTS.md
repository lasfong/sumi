# Sumi Supercharts — Agent Instructions (`v4.6.0` Pure Rust 8-Crate Workspace + Tauri v2 + Sumi Agent)

`Sumi` (`/Users/mizuhara/workspace/sumi`, canonical branch `master`) is the dedicated **Technical Analysis (`QMV × Medio × Nukida`), Standalone `59`-Column 3-Statement PIT BCTC & Forensic Engine, Quantitative Confirmation (`KT01`), `7`-Gate Sealed-Holdout Quant Lab (`sumi-lab`), Immutable `SHA-256` Forward Shadow Scorecard & Dojo Companion IDE** paired with `Yumeko` (`v3.7.2+`).

## Start Here

1. Read `docs/SUMI_CURRENT_PRODUCT_TRUTH.md` and `docs/README.md` (`<= 200` lines; never load `docs/archive/` unless tracing historical provenance, and never place `*_PROMPT.md` / `*_PLAN.md` / `*_HANDOFF.md` inside `docs/qmv_research/`, which is indexed live into `Sumi Agent` `FTS5`).
2. Inspect `git status --short`.

## Owner Security & Operational Boundaries (Non-Negotiable)

- **Never access Portainer, SSH, VPS consoles, Cloudflare R2, or LIVE `*.hieupb.io.vn` endpoints.**
- **Never add `.github/workflows` GitHub Actions** to `sumi`. `Sumi` is a local desktop workstation packaged locally (`scripts/build-macos-app.sh` and `scripts/build-windows-app.ps1`) and must never consume private GitHub Actions runner minutes.
- **Never read, print, log, or commit `.env`, `secrets/`, `alerts_secrets.json`, or real files inside `~/.config/sumi/*` / `~/.config/yumeko/*`.** All vault/sync tests must run inside isolated `tempfile::TempDir` paths.
- **Strict Read-Only Access to Yumeko SQLite & One-Way `kt01_verdicts/` Isolation:** Every connection to `~/.local/share/yumeko/yumeko-app.sqlite` or `/Users/mizuhara/workspace/yumeko/data/qmv-shared.sqlite` in `sumi-yumeko-bridge` MUST open with `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`. Sumi never writes to Yumeko's SQLite databases or `<YUMEKO_DATA_DIR>/sumi_evidence/`; KT01 verdicts are persisted exclusively inside Sumi's own `<SUMI_DATA_DIR>/kt01_verdicts/` directory (read one-way by Yumeko and push-synced to Doraemi).
- **Google Antigravity ToS & Account Safety Guardrails (`https://antigravity.google/terms` clauses 5 & 6, `https://antigravity.google/docs/ide/extensions/acp`):**
  - Run ONLY the **unmodified official `agy` binary** over `stdio` ACP (`oauth-personal`) with honest `clientInfo` (`"sumi-agent"`, never spoof IDE names and never pass `--dangerously-skip-permissions` or `mode: "yolo"`), local `stdio` MCP (`sumi mcp`), and `--disable-telemetry` + `AGY_CLI_DISABLE_AUTO_UPDATE=true`.
  - Never extract, copy, decode, or rotate raw Antigravity OAuth tokens from OS Keychain/DPAPI, and never override `GEMINI_HOME` / `AGY_CLI_FORCE_FILE_TOKEN_STORAGE` / `AGY_ACP_FORCE_FILE_STORAGE`.
  - Never repurpose `agy acp` as a raw model proxy for an external `<tool_call>` text loop or unattended background sparring/cron loop; autonomous `Dojo` / `Arena` simulations MUST use the deterministic Rust quantitative engine (`sumi-core` / `DeterministicOfflineAdvisor`), reserving live `agy acp` strictly for human-initiated interactive `⌘J` coaching turns with quota-group cooldown backoff.

## Crate Architecture & Twin-Workstation Contracts

- `crates/sumi-core`: Pure-Rust quantitative engine (OHLCV, CafeF split normalization, `41` QMV/Medio/Nukida/PIT-BCTC indicators, `142` `SIGNAL_CATALOG` scanner signals, `9-Ball` Top-Down Radar, `Fox DNA`, Analog Forecast Cone, `19` strategy presets [`SumiV4PaFlipzoneVp` + `S1..S11` + `7` baselines] WFO + Ablation + `Six-Part Inventory` + Monte Carlo backtest, `T+2` paper broker, Nukida Quarantine Journal & Dojo).
- `crates/sumi-data`: SQLite WAL `WITHOUT ROWID` market store (`sumi_market.db`, `59`-column `symbol_pit_quarterly_fundamentals` via `8`-Shard `VNDirect Finfo v4 + Vietcap IQ` with `MIN` authentic `published_at_ms` & `27`-bank `CASA/NPL/LLR/NIM` notes, full `L2–L4` ICB taxonomy from `/v4/industry_classification`, `< 40s` `sync-eod` via `vietnam/scan` `"time"` preflight + `10`-bar corporate-action overlap delta), `tradingview-rs` (`rustls-tls`), CafeF importer, intraday pre-warm, and cross-platform path resolution (`SUMI_CONFIG_DIR`, `SUMI_DATA_DIR`, `YUMEKO_CONFIG_DIR`, `YUMEKO_DATA_DIR`).
- `crates/sumi-yumeko-bridge`: Read-only Top-Down context, standalone `59`-column Corporate Safety & `1:1` Forensic Kernel (`Beneish M + Dechow F + Altman Z''`, Fail-Honest `"insufficient_data"`, `L2–L4` ICB `exempt_financial`), unified read-only PIT portfolio resolver, QMV Blackbox series reader (`sourceProvenance: "qmv_real" | "local_proxy"`), `KT01GateVerdictV1` evaluator, and one-way `<SUMI_DATA_DIR>/kt01_verdicts/` SHA-256 `manifest.json` exporter.
- `crates/sumi-agent-memory` & `crates/sumi-agent-acp` (`+ agent_pack/`): `Sumi Agent` brain (`agent_brain/sumi_agent_memory.sqlite`, 14 Canonical `SKILL.md` skills, `WFO 5-Fold + Plateau >= 65%` dual-gate learned skills with SHA-256 rollback, Advisory-Only `Kill-Line 2x OOS DD` health telemetry) and pooled `agy acp` / Blind-Drill sandbox / deterministic offline advisor runtime.
- `crates/sumi-cli`: Headless `sumi` binary including the JSON-RPC 2.0 stdio server (`sumi mcp`: `24` Operator tools / `18` Read-Only tools under `SUMI_MCP_READONLY=1`, `< 25 KB` standalone / `< 45 KB` combined with `Yumeko --chat-mode`, bounded `<= 6,000 B` payload / `<= 6,144 B` envelope per tool response), autonomous Dojo sparring, twin-track Arena, `sumi sync-eod` + `sumi sync-pit-bctc`, and `sumi sync`.
- `crates/sumi-lab`: Standalone On-Demand Headless Quant Lab CLI (`sumi-lab`, `0` reverse dependency from `sumi-desktop`/`sumi-cli`, Rayon parallel `LabDataVault` `0-byte` SQLite mutation, `sumi-lab bakeoff` peer-to-peer benchmark arena with dual `TradeLevelMetrics + 1B VND 8-Slot Capped Portfolio` & `Canonical Single-Lot vs Native Playbook Exit`, 7-gate anti-overfitting funnel, `Burn-on-Read` `2025–2026` holdout seal, `research_ledger.jsonl` SHA-256 hash-chain, and `PromotionBundleV1`).
- `crates/sumi-desktop` & `ui/`: Tauri v2 desktop app (`~/Applications/Sumi.app` on macOS via `scripts/build-macos-app.sh` and `%LOCALAPPDATA%\Programs\Sumi\sumi-desktop.exe` on Windows 10/11 PC via `scripts/build-windows-app.ps1` — both actively used and synced via `Doraemi /sync/v1/*`; **100% in-app on-demand EOD/BCTC sync — never auto-install `vn.qmv.sumi.eod-sync.plist` into `~/Library/LaunchAgents/`**) + React 19 / TypeScript / KLineChart v10 frontend:
  - **`0-Login` Shared `VaultEnvelopeV1` (`vault.rs` & `sync.rs`):** Binary-compatible with `yumeko-contracts::vault` (`yumeko_vault_v: 1`, `AES-256-GCM`, `URL_SAFE_NO_PAD`, `AAD = "doraemi_sync"`, `.vault_master_v1.key` `0600` on macOS, `vault_master_v1.dpapi` + entropy `vn.qmv.yumeko.vault.v1` on Windows) with single-flight token refresh (`tokio::sync::Mutex`) and standalone `vn.qmv.sumi.desktop` Google SSO fallback for `0-Click` 4-Shard `< 450 KB` `Doraemi /sync/v1/{status,push,pull}` (`sumi_workspace_bundle` across `workspace:{ai_memory, scorecard_recent, replay, core}`, `sumi_kt01_verdict`, and `weekly_scenario_plan` pull).
  - **Bidirectional Companion Bridge (`deeplink.rs` & `commands/yumeko.rs`):** Inbound `sumi://inspect?...` + `<SUMI_DATA_DIR>/runtime.lock` (`X-Sumi-Nonce` constant-time check); outbound *"Hỏi Yumeko AI"* (`yumeko://ask?...` + `<YUMEKO_DATA_DIR>/runtime.lock` `X-Yumeko-Nonce` + one-way `<SUMI_DATA_DIR>/kt01_verdicts/`).

## Local Verification & Packaging

```bash
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

# Full 8/8 repository quality, FTS5/Guide-to-UI parity & Rust/UI gates
./scripts/verify-gates.sh

# Package & sign ~/Applications/Sumi.app (macOS)
./scripts/build-macos-app.sh
```
