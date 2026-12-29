#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
export NO_PROXY="127.0.0.1,localhost"
export no_proxy="127.0.0.1,localhost"

VERIFY_TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/sumi-verify-gates.XXXXXX")"
trap 'rm -rf "$VERIFY_TMP_DIR"' EXIT
export SUMI_DATA_DIR="$VERIFY_TMP_DIR/sumi-data"
export SUMI_CONFIG_DIR="$VERIFY_TMP_DIR/sumi-config"
export SUMI_MARKET_DB="$VERIFY_TMP_DIR/sumi-data/sumi_market.db"
export YUMEKO_DATA_DIR="$VERIFY_TMP_DIR/yumeko-data"
export YUMEKO_CONFIG_DIR="$VERIFY_TMP_DIR/yumeko-config"
export YUMEKO_SQLITE_PATH="$VERIFY_TMP_DIR/yumeko-data/yumeko-app.sqlite"
export YUMEKO_QMV_SHARED_SQLITE="$VERIFY_TMP_DIR/yumeko-data/qmv-shared.sqlite"
mkdir -p "$SUMI_DATA_DIR" "$SUMI_CONFIG_DIR" "$YUMEKO_DATA_DIR" "$YUMEKO_CONFIG_DIR"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/8] Tracked secret & SQLite hygiene scan"
bash scripts/check_tracked_secrets.sh

echo "==> [2/8] Cross-platform LF/CRLF, Anti-Doc-Bloat / FTS5 Hygiene & Guide-to-UI Parity Gate"
BAD_CRLF="$(git ls-files --eol | awk '/i\/crlf/ && !/\.(ps1|cmd|bat)$/ {print $NF}' || true)"
if [ -n "$BAD_CRLF" ]; then
  echo "FAIL: non-Windows script files stored with CRLF in Git index:" >&2
  echo "$BAD_CRLF" >&2
  exit 1
fi
python3 - <<'PY'
import pathlib, sys

root = pathlib.Path(".")
truth = root / "docs/SUMI_CURRENT_PRODUCT_TRUTH.md"
if not truth.is_file():
    print("FAIL: missing canonical docs/SUMI_CURRENT_PRODUCT_TRUTH.md", file=sys.stderr)
    sys.exit(1)
lines = len(truth.read_text(encoding="utf-8").splitlines())
if not (20 <= lines <= 200):
    print(f"FAIL: docs/SUMI_CURRENT_PRODUCT_TRUTH.md must stay 20..=200 lines, got {lines}", file=sys.stderr)
    sys.exit(1)

for retired in [
    "research_repos",
    "docs/ARCHITECTURE.md",
    "docs/EXECUTION_STATE.md",
    "docs/DECISION_LOG.md",
    "docs/QA_BUG_REPORT_V2.md",
    "docs/qmv_research/04_SUMI_GAP_ANALYSIS_AND_IMPLEMENTATION_ROADMAP.md",
    "docs/qmv_research/05_SUMI_QMV_WORKSTATION_BRD.md",
    "docs/qmv_research/06_NEXT_SESSION_IMPLEMENTATION_PROMPT.md",
    "docs/qmv_research/07_SUMI_AGENT_ARCHITECTURE_AND_SPEC.md",
    "docs/qmv_research/08_PA_MEDIO_NUKIDA_RESEARCH_PROMPT.md",
    "docs/qmv_research/QMV_DEEP_RESEARCH_SESSION_PROMPT.md",
]:
    if (root / retired).exists():
        print(f"FAIL: retired legacy/prompt doc or reference repo reappeared in active path: {retired}", file=sys.stderr)
        sys.exit(1)

master_idx = (root / "docs/qmv_research/00_QMV_KNOWLEDGE_MASTER_INDEX.md").read_text(encoding="utf-8")
for stale_ref in [
    "04_SUMI_GAP_ANALYSIS_AND_IMPLEMENTATION_ROADMAP.md",
    "05_SUMI_QMV_WORKSTATION_BRD.md",
    "06_NEXT_SESSION_IMPLEMENTATION_PROMPT.md",
    "07_SUMI_AGENT_ARCHITECTURE_AND_SPEC.md",
]:
    if stale_ref in master_idx:
        print(f"FAIL: dead/stale milestone reference in 00_QMV_KNOWLEDGE_MASTER_INDEX.md: {stale_ref}", file=sys.stderr)
        sys.exit(1)

leaked_prompts = [
    str(p)
    for p in sorted((root / "docs").rglob("*.md"))
    if "archive" not in p.parts and (p.name.endswith("_PROMPT.md") or p.name.endswith("_HANDOFF.md"))
]
if leaked_prompts:
    print(f"FAIL: session PROMPT/HANDOFF files found in active docs/ outside docs/archive/: {leaked_prompts}", file=sys.stderr)
    sys.exit(1)

# Guide-to-UI Parity, Anti-Patchwork & Trader Terminology Gate (v4.6.0 lock)
parity_files = sorted((root / "agent_pack/guides").glob("guide_0*.md")) + [
    root / "agent_pack/skills/canonical/sumi-app-onboarding-mentor/SKILL.md",
    root / "crates/sumi-agent-memory/src/companion_chat.rs",
    root / "crates/sumi-agent-memory/src/vn_text.rs",
    root / "crates/sumi-agent-acp/src/lib.rs",
    root / "ui/src/components/modals/HelpAndGuideModal.tsx",
    root / "ui/src/components/modals/CommandPaletteModal.tsx",
    root / "ui/src/components/SumiAgentDrawer.tsx",
    root / "ui/src/components/BottomTradingDock.tsx",
    root / "ui/src/components/TopHeader.tsx",
    root / "ui/src/components/QmvPaCopilotPanel.tsx",
]
banned_case_insensitive = [
    "chế độ đồng hành",
    "về chế độ đồng hành",
    "supercharts chuyên sâu",
    "kỷ luật & sai lầm",
    "mở gương sai lầm",
    "gương sai lầm 2021",
    "danh mục thật",
    "giá vốn thật",
    "tiền mặt thật",
    "sức mua thật",
    "so găng thật vs máy",
    "khiên danh mục thật",
    "tại dock dưới",
]
banned_exact = [
    "setBottomDockTab('strategy')",
    'setBottomDockTab("strategy")',
    "setBottomDockTab('scorecard')",
    'setBottomDockTab("scorecard")',
    "setCompanionCard('checklist')",
    'setCompanionCard("checklist")',
    "setCompanionCard('forensics')",
    'setCompanionCard("forensics")',
    "setCompanionCard('discipline')",
    'setCompanionCard("discipline")',
    'target: Some("checklist"',
    'target: Some("forensics"',
    'target: Some("discipline"',
    "dock-toggle-hide-chart-btn",
    "companion-preset-focus-ai",
    "companion-layout-presets",
]
for pf in parity_files:
    if not pf.is_file():
        print(f"FAIL: missing Guide-to-UI parity file: {pf}", file=sys.stderr)
        sys.exit(1)
    raw = pf.read_text(encoding="utf-8")
    prod_text = raw.split("#[cfg(test)]", 1)[0] if pf.suffix == ".rs" else raw
    lowered = prod_text.lower()
    for needle in banned_case_insensitive:
        if needle in lowered:
            print(f"FAIL: stale/developer-speak UI phrase '{needle}' reappeared in {pf}", file=sys.stderr)
            sys.exit(1)
    for needle in banned_exact:
        if needle in prod_text:
            print(f"FAIL: dead/patchwork UI target or duplicate button '{needle}' reappeared in {pf}", file=sys.stderr)
            sys.exit(1)

print(f"Sumi canonical doc truth ({lines} lines), active FTS5 hygiene & Guide-to-UI parity ({len(parity_files)} files): PASS")
PY

echo "==> [3/8] npm --prefix ui run typecheck"
npm --prefix ui run typecheck

echo "==> [4/8] npm --prefix ui run test"
npm --prefix ui run test

echo "==> [5/8] npm --prefix ui run build"
npm --prefix ui run build

echo "==> [6/8] cargo fmt --all -- --check"
cargo fmt --all -- --check

echo "==> [7/8] cargo clippy --workspace --all-targets -- -D warnings"
cargo clippy --workspace --all-targets -- -D warnings

echo "==> [8/8] cargo test --workspace"
cargo test --workspace

git diff --check
echo "ALL SUMI ARCHITECTURAL & QUALITY GATES PASSED."
