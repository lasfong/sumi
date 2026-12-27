#!/usr/bin/env bash
# ==============================================================================
# Sumi Supercharts v4.6.0 — macOS Single-App Release Packager (`~/Applications/Sumi.app`)
# ==============================================================================
# Mirrors Yumeko's macOS packaging conventions:
#   - Builds UI (`npm --prefix ui run build`) + Rust Tauri v2 release binary + `sumi` & `sumi-lab` CLIs
#   - Packages `Sumi.app` with `CFBundleURLTypes` (`sumi://` URI scheme)
#   - Applies ad-hoc `codesign --force --deep --sign -` (no Apple Developer ID needed)
#   - Purges legacy/staging `.app` duplicates so macOS Spotlight & LaunchServices index
#     STRICTLY ONE canonical app: `~/Applications/Sumi.app`
#   - Optional `--dmg` creates a compressed distributable `.dmg` in `dist-macos/`
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
APP_NAME="Sumi"
DISPLAY_NAME="Sumi Supercharts"
BUNDLE_ID="com.sumi.supercharts"
INSTALL_DIR="${HOME}/Applications"
DIST_DIR="${REPO_ROOT}/dist-macos"
MAKE_DMG=0
SKIP_INSTALL=0

for arg in "$@"; do
  case "$arg" in
    --dmg) MAKE_DMG=1 ;;
    --no-install) SKIP_INSTALL=1 ;;
    --help|-h)
      echo "Usage: $0 [--dmg] [--no-install]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

export PATH="${HOME}/.rustup/toolchains/stable-aarch64-apple-darwin/bin:/opt/homebrew/opt/rustup/bin:${HOME}/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:${PATH}"

if ! command -v cargo >/dev/null 2>&1; then
  echo "ERROR: cargo not found on PATH. Install Rust via rustup first." >&2
  exit 1
fi
if ! command -v npm >/dev/null 2>&1; then
  echo "ERROR: npm not found on PATH. Install Node.js >= 20 first." >&2
  exit 1
fi

VERSION="$(node -e "const fs=require('fs');process.stdout.write(JSON.parse(fs.readFileSync('${REPO_ROOT}/crates/sumi-desktop/tauri.conf.json','utf8')).version||'');" 2>/dev/null || true)"
if [[ -z "${VERSION}" ]]; then
  VERSION="$(awk -F'"' '/^version = / { print $2; exit }' "${REPO_ROOT}/Cargo.toml")"
fi
VERSION="${VERSION:-4.6.0}"
echo "==> Building ${DISPLAY_NAME} (${APP_NAME}.app) v${VERSION} for macOS ($(uname -m))"

echo "==> [1/4] Building React UI bundle..."
npm --prefix "${REPO_ROOT}/ui" ci --no-audit --no-fund >/dev/null 2>&1 || npm --prefix "${REPO_ROOT}/ui" install --no-audit --no-fund
npm --prefix "${REPO_ROOT}/ui" run build

# ---- Tauri 2 OUT_DIR ACL self-healing (a partially pruned Cargo OUT_DIR yields a 0-capability binary) ----
TARGET_DIR="$(cd "${REPO_ROOT}" && cargo metadata --format-version=1 --no-deps | node -e "const fs = require('fs'); process.stdout.write(JSON.parse(fs.readFileSync(0,'utf8')).target_directory || '');" 2>/dev/null || true)"
TARGET_DIR="${TARGET_DIR:-${CARGO_TARGET_DIR:-${REPO_ROOT}/target}}"

for sqlite_out in "${TARGET_DIR}"/release/build/libsqlite3-sys-*/out; do
  if [[ -d "${sqlite_out}" && ! -f "${sqlite_out}/bindgen.rs" ]]; then
    rm -rf "${TARGET_DIR}"/release/build/libsqlite3-sys-* \
      "${TARGET_DIR}"/release/.fingerprint/libsqlite3-sys-* \
      "${TARGET_DIR}"/release/deps/liblibsqlite3_sys-*
    break
  fi
done

for tauri_out in "${TARGET_DIR}"/release/build/tauri-????????????????/out; do
  if [[ -d "${tauri_out}" ]]; then
    perm_count="$(find "${tauri_out}" -maxdepth 1 -name 'tauri-core-*-permission-files' 2>/dev/null | wc -l | tr -d ' ')"
    if [[ ! -f "${tauri_out}/checked_features" || "${perm_count}" -eq 0 ]]; then
      rm -rf "${TARGET_DIR}"/release/build/tauri-* \
        "${TARGET_DIR}"/release/.fingerprint/tauri-* \
        "${TARGET_DIR}"/release/deps/libtauri-* \
        "${TARGET_DIR}"/release/deps/libtauri_*
      break
    fi
  fi
done

NEED_TAURI_REBUILD=0
if [[ ! -f "${TARGET_DIR}/release/sumi-desktop" ]]; then
  NEED_TAURI_REBUILD=1
fi
sd_found=0
for sd_out in "${TARGET_DIR}"/release/build/sumi-desktop-*/out; do
  if [[ -d "${sd_out}" ]]; then
    sd_found=1
    if [[ ! -f "${sd_out}/acl-manifests.json" || ! -f "${sd_out}/capabilities.json" || "${REPO_ROOT}/ui/dist/index.html" -nt "${sd_out}/../invoked.timestamp" ]]; then
      NEED_TAURI_REBUILD=1
      break
    fi
  fi
done
if [[ "${sd_found}" -eq 0 ]]; then
  NEED_TAURI_REBUILD=1
fi
if [[ "${NEED_TAURI_REBUILD}" -eq 1 ]]; then
  rm -rf "${TARGET_DIR}"/release/build/sumi-desktop-* \
    "${TARGET_DIR}"/release/.fingerprint/sumi-desktop-* \
    "${TARGET_DIR}"/release/deps/*sumi_desktop* \
    "${TARGET_DIR}"/release/sumi-desktop
fi

echo "==> [2/4] Building Rust Tauri v2 desktop binary (custom-protocol), sumi CLI & sumi-lab CLI (release)..."
(cd "${REPO_ROOT}" && cargo build --release --package sumi-desktop --features custom-protocol)
(cd "${REPO_ROOT}" && cargo build --release --package sumi-cli --package sumi-lab)


BIN_PATH="${TARGET_DIR}/release/sumi-desktop"
if [[ ! -x "${BIN_PATH}" ]]; then
  echo "ERROR: Expected release binary at ${BIN_PATH}" >&2
  exit 1
fi

# SIGPIPE-safe fail-closed capability gate (never `grep -q` under pipefail)
if ! /usr/bin/strings "${BIN_PATH}" | grep -c "allow-listen" >/dev/null; then
  echo "FATAL: Compiled sumi-desktop is missing embedded Tauri ACL capabilities (core:event allow-listen)!" >&2
  exit 1
fi

CLI_BIN_PATH="${TARGET_DIR}/release/sumi"
if [[ ! -x "${CLI_BIN_PATH}" ]]; then
  echo "ERROR: Expected release CLI binary at ${CLI_BIN_PATH}" >&2
  exit 1
fi

LAB_BIN_PATH="${TARGET_DIR}/release/sumi-lab"
if [[ ! -x "${LAB_BIN_PATH}" ]]; then
  echo "ERROR: Expected release sumi-lab binary at ${LAB_BIN_PATH}" >&2
  exit 1
fi

echo "==> [3/4] Assembling ${APP_NAME}.app bundle..."
STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/sumi_macos_stage.XXXXXX")"
trap 'rm -rf "${STAGE_ROOT}"' EXIT
STAGE_APP="${STAGE_ROOT}/${APP_NAME}.app"
mkdir -p "${STAGE_APP}/Contents/MacOS" "${STAGE_APP}/Contents/Resources"

cp "${BIN_PATH}" "${STAGE_APP}/Contents/MacOS/sumi-desktop"
chmod +x "${STAGE_APP}/Contents/MacOS/sumi-desktop"

cp "${CLI_BIN_PATH}" "${STAGE_APP}/Contents/MacOS/sumi"
chmod +x "${STAGE_APP}/Contents/MacOS/sumi"

cp "${LAB_BIN_PATH}" "${STAGE_APP}/Contents/MacOS/sumi-lab"
chmod +x "${STAGE_APP}/Contents/MacOS/sumi-lab"

ICON_SRC="${REPO_ROOT}/crates/sumi-desktop/icons/icon.icns"
if [[ -f "${ICON_SRC}" ]]; then
  cp "${ICON_SRC}" "${STAGE_APP}/Contents/Resources/icon.icns"
fi

EVIDENCE_SRC_DIR="${REPO_ROOT}/docs/qa/evidence_vn_2010_2026"
if [[ -d "${EVIDENCE_SRC_DIR}" ]]; then
  mkdir -p "${STAGE_APP}/Contents/Resources/evidence_vn_2010_2026"
  cp "${EVIDENCE_SRC_DIR}"/*.json "${STAGE_APP}/Contents/Resources/evidence_vn_2010_2026/" 2>/dev/null || true
fi

QMV_DOCS_SRC_DIR="${REPO_ROOT}/docs/qmv_research"
if [[ -d "${QMV_DOCS_SRC_DIR}" ]]; then
  mkdir -p "${STAGE_APP}/Contents/Resources/qmv_research"
  cp -R "${QMV_DOCS_SRC_DIR}/." "${STAGE_APP}/Contents/Resources/qmv_research/" 2>/dev/null || true
fi

BCTC_SRC_DIR="${REPO_ROOT}/data/raw/bctc"
if [[ -d "${BCTC_SRC_DIR}" ]]; then
  mkdir -p "${STAGE_APP}/Contents/Resources/bctc"
  cp "${BCTC_SRC_DIR}"/*.csv "${BCTC_SRC_DIR}"/*.json "${STAGE_APP}/Contents/Resources/bctc/" 2>/dev/null || true
fi

cat > "${STAGE_APP}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>vi</string>
  <key>CFBundleDisplayName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleExecutable</key>
  <string>sumi-desktop</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.finance</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>${BUNDLE_ID}.deeplink</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>sumi</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
EOF

echo "==> [4/4] Applying ad-hoc codesign & consolidating single canonical app..."
codesign --force --deep --sign - "${STAGE_APP}"

LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

# Purge duplicate/legacy app bundles so Spotlight & Launchpad show ONLY ~/Applications/Sumi.app
for legacy_app in \
  "${INSTALL_DIR}/Sumi Supercharts.app" \
  "${INSTALL_DIR}/Sumi Workstation.app" \
  "/Applications/Sumi Supercharts.app" \
  "/Applications/Sumi Workstation.app" \
  "/Applications/Sumi.app" \
  "${DIST_DIR}/${APP_NAME}.app" \
  "${REPO_ROOT}/dist/Sumi Workstation.app" \
  "${TARGET_DIR}/release/bundle/macos/Sumi Supercharts.app"
do
  if [[ -x "${LSREGISTER}" ]]; then
    "${LSREGISTER}" -u "${legacy_app}" >/dev/null 2>&1 || true
  fi
  if [[ -d "${legacy_app}" ]]; then
    rm -rf "${legacy_app}" 2>/dev/null || echo "==> [Notice] Could not remove '${legacy_app}' (permission denied); remove manually if needed."
  fi
done

if [[ "${SKIP_INSTALL}" -eq 0 ]]; then
  mkdir -p "${INSTALL_DIR}" "${HOME}/.local/bin"
  rm -rf "${INSTALL_DIR}/${APP_NAME}.app"
  cp -R "${STAGE_APP}" "${INSTALL_DIR}/${APP_NAME}.app"
  codesign --force --deep --sign - "${INSTALL_DIR}/${APP_NAME}.app"
  cp "${CLI_BIN_PATH}" "${HOME}/.local/bin/sumi"
  chmod +x "${HOME}/.local/bin/sumi"
  codesign --force --sign - "${HOME}/.local/bin/sumi" >/dev/null 2>&1 || true
  cp "${LAB_BIN_PATH}" "${HOME}/.local/bin/sumi-lab"
  chmod +x "${HOME}/.local/bin/sumi-lab"
  codesign --force --sign - "${HOME}/.local/bin/sumi-lab" >/dev/null 2>&1 || true
  if [[ -x "${LSREGISTER}" ]]; then
    "${LSREGISTER}" -u "${STAGE_APP}" >/dev/null 2>&1 || true
    "${LSREGISTER}" -f "${INSTALL_DIR}/${APP_NAME}.app" || true
  fi
  echo "==> Installed single canonical app: ${INSTALL_DIR}/${APP_NAME}.app, ${HOME}/.local/bin/sumi, and ${HOME}/.local/bin/sumi-lab"
else
  mkdir -p "${DIST_DIR}"
  rm -rf "${DIST_DIR}/${APP_NAME}.app"
  cp -R "${STAGE_APP}" "${DIST_DIR}/${APP_NAME}.app"
  echo "==> Staged app bundle at: ${DIST_DIR}/${APP_NAME}.app"
fi

if [[ "${MAKE_DMG}" -eq 1 ]]; then
  mkdir -p "${DIST_DIR}"
  DMG_PATH="${DIST_DIR}/Sumi-Supercharts-${VERSION}-macos-$(uname -m).dmg"
  rm -f "${DMG_PATH}"
  hdiutil create -volname "${APP_NAME}" -srcfolder "${STAGE_APP}" -ov -format UDZO "${DMG_PATH}"
  echo "==> Created DMG: ${DMG_PATH}"
fi

echo "==> Done! Launch with: open \"${INSTALL_DIR}/${APP_NAME}.app\""
