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

echo "==> [2/8] Cross-platform LF/CRLF index verification"
BAD_CRLF="$(git ls-files --eol | awk '/i\/crlf/ && !/\.(ps1|cmd|bat)$/ {print $NF}' || true)"
if [ -n "$BAD_CRLF" ]; then
  echo "FAIL: non-Windows script files stored with CRLF in Git index:" >&2
  echo "$BAD_CRLF" >&2
  exit 1
fi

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
