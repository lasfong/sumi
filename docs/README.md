# Sumi Supercharts — Documentation Index (`v4.6.0` Pure-Rust 8-Crate Workspace + Tauri v2 + React 19 / KLineChart v10)

Start with [`../AGENTS.md`](../AGENTS.md) and [`SUMI_CURRENT_PRODUCT_TRUTH.md`](SUMI_CURRENT_PRODUCT_TRUTH.md). `Sumi` (`v4.6.0`, Edition 2024) is a **Pure-Rust 8-Crate Workspace (`sumi-core`, `sumi-data`, `sumi-yumeko-bridge`, `sumi-agent-memory`, `sumi-agent-acp`, `sumi-cli`, `sumi-desktop`, `sumi-lab`) + Tauri v2 + React 19 / KLineChart v10** technical analysis (`QMV × Medio × Nukida`), standalone `59`-column PIT BCTC & `1:1` Forensic engine, `KT01` confirmation, `7`-Gate Sealed-Holdout Quant Lab (`sumi-lab`), Walk-Forward (`WFO`), immutable `SHA-256` Forward Scorecard, Blind-Drill `Dojo`, and 3-tier `Sumi AI` (`24/18`-tool `sumi mcp`) workstation paired bidirectionally with `Yumeko` (`v3.7.2+`).

## Canonical Operational & Doctrine References

| Document / Directory | Role |
|---|---|
| [`../AGENTS.md`](../AGENTS.md) | Repository rules, security & Google Antigravity ACP compliance boundaries, 8-crate map, and local verification gates |
| [`SUMI_CURRENT_PRODUCT_TRUTH.md`](SUMI_CURRENT_PRODUCT_TRUTH.md) | Active `v4.6.0` runtime capabilities, 8-crate architecture (`sumi-core`, `sumi-data`, `sumi-yumeko-bridge`, `sumi-agent-memory`, `sumi-agent-acp`, `sumi-cli`, `sumi-desktop`, `sumi-lab`), TradingView-parity chart engine, `0-Click` 4-Shard `< 450 KB` Doraemi Cloud Sync, autonomous post-`15:10 ICT` settle & `< 150ms` rolling 7-day Dual-DB auto-backup, and twin-workstation contracts (`<= 200` lines) |
| [`CROSS_PLATFORM_INSTALL_AND_SYNC.md`](CROSS_PLATFORM_INSTALL_AND_SYNC.md) | macOS & Windows 10/11 (`%LOCALAPPDATA%\Programs\Sumi\`) `v4.6.0` packaging (`sumi-desktop`, `sumi`, `sumi-lab`), in-app post-`15:10 ICT` settle & `auto_daily` Dual-DB backup, `0-Login` `VaultEnvelopeV1` shared SSO, and `0-Click` 4-Shard Doraemi `/sync/v1/*` setup |
| [`architecture/YUMEKO_DEEPLINK_INTEGRATION_GUIDE.md`](architecture/YUMEKO_DEEPLINK_INTEGRATION_GUIDE.md) | Bidirectional `< 10ms` loopback IPC (`X-Sumi-Nonce` / `X-Yumeko-Nonce`), `sumi://` & `yumeko://` deep-links, and SHA-256 `KT01GateVerdictV1` dropzones |
| [`qmv_research/`](qmv_research/) | Pure QMV (`KT01`), `Medio`, and `Nukida` (`123BO`) technical doctrine, custom indicator specifications, and unified PA trading system specs indexed live into `sumi_agent_memory.sqlite` `FTS5` (never place session `*_PROMPT.md` or agent roadmap files here) |
| [`qa/16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md`](qa/16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md) | Empirical regime & statistical trust audit across Vietnam market history |
| [`qa/17_SUMI_VN_2010_2026_AUTONOMOUS_TRADER_ACCEPTANCE_REPORT.md`](qa/17_SUMI_VN_2010_2026_AUTONOMOUS_TRADER_ACCEPTANCE_REPORT.md) | `2010–2026` WFO & Ablation acceptance report backing `qa/evidence_vn_2010_2026/` |

## Historical Provenance (`Read Only When Tracing History`)

- [`archive/egui-v1-v2/`](archive/egui-v1-v2/) — Historical single-crate `egui/eframe` prototype (`v0.1.0..v2.0`, Milestones `R01..R19`) specs, benchmarks, and decision logs.
- [`archive/prompts-and-audits/`](archive/prompts-and-audits/) — Superseded wave plans, historical QA reports, and closed session prompts moved out of active paths so they never pollute `Sumi Agent` `FTS5` or developer agent context.
- Cross-project external agent research (`Hermes`, `Orca`, `OpenMausBot`, and Google Antigravity compliance blueprints) lives at workspace level under `/Users/mizuhara/workspace/research/`.
