#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

# 1. Forbid tracked .env, private keys, SQLite databases, or raw .eml/.mbox dumps
if git ls-files | grep -E '(^|/)\.env($|\.)|\.(key|pem|pfx|p12|sqlite|sqlite3|db|eml|mbox)$' | grep -vE '(^|/)\.env\.(example|sample)$'; then
  echo "sumi tracked secret/DB scan: FAIL (tracked .env, key, SQLite DB, or raw .eml/.mbox detected)" >&2
  exit 1
fi

# 2. Scan tracked file contents for high-confidence secret shapes
PATTERN='(dk_[A-Za-z0-9_-]{32,}|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{40,}|(AKIA|ASIA)[A-Z0-9]{16}|AIza[A-Za-z0-9_-]{35}|sk-(proj-)?[A-Za-z0-9_-]{20,}|sk_live_[A-Za-z0-9]{20,}|-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----)'

MATCHES="$(git grep -I -n -E "$PATTERN" -- . ':(exclude)scripts/check_tracked_secrets.sh' || true)"
if [ -n "$MATCHES" ]; then
  echo "sumi tracked secret/DB scan: FAIL (high-confidence credential pattern detected)" >&2
  echo "$MATCHES" | cut -d: -f1,2 >&2
  exit 1
fi

echo "sumi tracked secret/DB scan: PASS (0 tracked secrets or live DBs)"
