<#
.SYNOPSIS
    Sumi Supercharts v4.3.1 — Windows 10/11 (x64 WebView2) Single-App Portable + Installer Build Script
.DESCRIPTION
    Mirrors Yumeko's `scripts/build-windows-app.ps1` architecture:
    - Clean-slate compatible (requires Rust MSVC toolchain + Node.js >= 20 + Edge WebView2; zero hardcoded paths)
    - Uses `npm install --include=optional` to avoid cross-OS `package-lock.json` native binding issues (npm#4828)
    - Produces a single clean executable `sumi-desktop.exe` + `sumi.exe` CLI in `dist-windows\Sumi\`
    - Installs to `%LOCALAPPDATA%\Programs\Sumi\sumi-desktop.exe` (cleaning up legacy duplicate shortcuts/folders)
    - Registers `HKCU\Software\Classes\sumi` URI scheme (`sumi://inspect?...`) without admin rights
    - Optional `-BuildInstaller` invokes `tauri build` for NSIS / MSI installers.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\scripts\build-windows-app.ps1 -InstallToLocalAppData -CreateDesktopShortcut -RegisterUriScheme
#>
[CmdletBinding()]
param(
    [switch]$InstallToLocalAppData,
    [switch]$CreateDesktopShortcut,
    [switch]$RegisterUriScheme,
    [switch]$BuildInstaller,
    [switch]$SkipZip
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$DistRoot = Join-Path $RepoRoot "dist-windows"
$StageDir = Join-Path $DistRoot "Sumi"

# Ensure cargo is on PATH if rustup was just installed in current session
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
    if (Test-Path (Join-Path $CargoBin "cargo.exe")) {
        $env:PATH = "$CargoBin;$env:PATH"
    } else {
        throw "Rust cargo not found. Install Rust MSVC toolchain via https://rustup.rs and reopen PowerShell."
    }
}
if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
    throw "Node.js / npm not found. Install Node.js >= 20 LTS (https://nodejs.org) and reopen PowerShell."
}

$CargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw
$VersionMatch = [regex]::Match($CargoToml, '(?m)^version\s*=\s*"([^"]+)"')
$Version = if ($VersionMatch.Success) { $VersionMatch.Groups[1].Value } else { "4.3.1" }

Write-Host "==> Building Sumi Supercharts v$Version for Windows x64" -ForegroundColor Cyan

# Check WebView2 runtime presence (advisory)
$Wv2Reg = @(
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    "HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
)
$HasWv2 = $false
foreach ($k in $Wv2Reg) {
    if (Test-Path $k) { $HasWv2 = $true; break }
}
if (-not $HasWv2) {
    Write-Warning "Microsoft Edge WebView2 Runtime not detected in registry. Install Evergreen Bootstrapper if the app fails to open."
}

Write-Host "==> [1/4] Building React UI bundle..." -ForegroundColor Cyan
Push-Location (Join-Path $RepoRoot "ui")
try {
    npm install --include=optional --no-audit --no-fund
    if ($LASTEXITCODE -ne 0) { throw "npm install failed" }
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "UI build failed" }
} finally {
    Pop-Location
}

Write-Host "==> [2/4] Building Rust release binaries (sumi-desktop + sumi CLI)..." -ForegroundColor Cyan
Push-Location $RepoRoot
try {
    $CargoMetaJson = cargo metadata --format-version=1 --no-deps
    $TargetDir = if ($LASTEXITCODE -eq 0 -and $CargoMetaJson) {
        ($CargoMetaJson | ConvertFrom-Json).target_directory
    } else {
        Join-Path $RepoRoot "target"
    }

    # Tauri 2 Cargo OUT_DIR ACL & frontendDist freshness self-healing (prevents 0-capability WebView builds)
    $RelBuildDir = Join-Path $TargetDir "release\build"
    if (Test-Path $RelBuildDir) {
        Get-ChildItem -Path $RelBuildDir -Directory -Filter "libsqlite3-sys-*" -ErrorAction SilentlyContinue | ForEach-Object {
            $OutDir = Join-Path $_.FullName "out"
            if ((Test-Path $OutDir) -and -not (Test-Path (Join-Path $OutDir "bindgen.rs"))) {
                Remove-Item (Join-Path $RelBuildDir "libsqlite3-sys-*") -Recurse -Force -ErrorAction SilentlyContinue
                Remove-Item (Join-Path $TargetDir "release\.fingerprint\libsqlite3-sys-*") -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        Get-ChildItem -Path $RelBuildDir -Directory -Filter "tauri-*" -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^tauri-[0-9a-f]{16}$' } | ForEach-Object {
            $OutDir = Join-Path $_.FullName "out"
            $PermFiles = if (Test-Path $OutDir) { @(Get-ChildItem -Path $OutDir -Filter "tauri-core-*-permission-files" -ErrorAction SilentlyContinue) } else { @() }
            if ((Test-Path $OutDir) -and ((-not (Test-Path (Join-Path $OutDir "checked_features"))) -or ($PermFiles.Count -eq 0))) {
                Remove-Item (Join-Path $RelBuildDir "tauri-*") -Recurse -Force -ErrorAction SilentlyContinue
                Remove-Item (Join-Path $TargetDir "release\.fingerprint\tauri-*") -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        $UiIndex = Join-Path $RepoRoot "ui\dist\index.html"
        $NeedTauriRebuild = -not (Test-Path (Join-Path $TargetDir "release\sumi-desktop.exe"))
        Get-ChildItem -Path $RelBuildDir -Directory -Filter "sumi-desktop-*" -ErrorAction SilentlyContinue | ForEach-Object {
            $OutDir = Join-Path $_.FullName "out"
            $StampFile = Join-Path $_.FullName "invoked.timestamp"
            if (Test-Path $OutDir) {
                if ((-not (Test-Path (Join-Path $OutDir "acl-manifests.json"))) -or (-not (Test-Path (Join-Path $OutDir "capabilities.json")))) {
                    $NeedTauriRebuild = $true
                } elseif ((Test-Path $UiIndex) -and (Test-Path $StampFile) -and ((Get-Item $UiIndex).LastWriteTimeUtc -gt (Get-Item $StampFile).LastWriteTimeUtc)) {
                    $NeedTauriRebuild = $true
                }
            }
        }
        if ($NeedTauriRebuild) {
            Remove-Item (Join-Path $RelBuildDir "sumi-desktop-*") -Recurse -Force -ErrorAction SilentlyContinue
            Remove-Item (Join-Path $TargetDir "release\.fingerprint\sumi-desktop-*") -Recurse -Force -ErrorAction SilentlyContinue
            Remove-Item (Join-Path $TargetDir "release\deps\*sumi_desktop*") -Force -ErrorAction SilentlyContinue
            Remove-Item (Join-Path $TargetDir "release\sumi-desktop.exe") -Force -ErrorAction SilentlyContinue
        }
    }

    cargo build --release --package sumi-desktop --features custom-protocol
    if ($LASTEXITCODE -ne 0) { throw "cargo build sumi-desktop failed" }
    cargo build --release --package sumi-cli --package sumi-lab
    if ($LASTEXITCODE -ne 0) { throw "cargo build sumi-cli/sumi-lab failed" }

    # Fail-closed Tauri 2 ACL binary verification (`core:event allow-listen` must be embedded)
    $BuiltDesktopExe = Join-Path $TargetDir "release\sumi-desktop.exe"
    $ExeAscii = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($BuiltDesktopExe))
    if (-not $ExeAscii.Contains("allow-listen")) {
        throw "FATAL: Compiled sumi-desktop.exe is missing embedded Tauri 2 ACL capabilities (allow-listen)!"
    }
} finally {
    Pop-Location
}

Write-Host "==> [3/4] Staging single clean portable package in $StageDir..." -ForegroundColor Cyan
if (-not (Test-Path $DistRoot)) { New-Item -ItemType Directory -Path $DistRoot -Force | Out-Null }
if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

$DesktopExe = Join-Path $TargetDir "release\sumi-desktop.exe"
if (-not (Test-Path $DesktopExe)) { throw "Missing release executable: $DesktopExe" }
Copy-Item $DesktopExe (Join-Path $StageDir "sumi-desktop.exe")

$CliExe = Join-Path $TargetDir "release\sumi.exe"
if (-not (Test-Path $CliExe)) { throw "Missing CLI executable: $CliExe" }
Copy-Item $CliExe (Join-Path $StageDir "sumi.exe")

$LabExe = Join-Path $TargetDir "release\sumi-lab.exe"
if (Test-Path $LabExe) {
    Copy-Item $LabExe (Join-Path $StageDir "sumi-lab.exe")
} else {
    Write-Warning "Missing sumi-lab.exe: $LabExe"
}

$QmvDocsSrcDir = Join-Path $RepoRoot "docs\qmv_research"
if (Test-Path $QmvDocsSrcDir) {
    $StageQmvDir = Join-Path $StageDir "docs\qmv_research"
    New-Item -ItemType Directory -Path $StageQmvDir -Force | Out-Null
    Copy-Item -Path (Join-Path $QmvDocsSrcDir "*") -Destination $StageQmvDir -Recurse -Force -ErrorAction SilentlyContinue
}

$IconIco = Join-Path $RepoRoot "crates\sumi-desktop\icons\icon.ico"
if (Test-Path $IconIco) {
    Copy-Item $IconIco (Join-Path $StageDir "Sumi.ico")
}

$EvidenceSrcDir = Join-Path $RepoRoot "docs\qa\evidence_vn_2010_2026"
if (Test-Path $EvidenceSrcDir) {
    $StageEvidenceDir = Join-Path $StageDir "seed\evidence_vn_2010_2026"
    New-Item -ItemType Directory -Path $StageEvidenceDir -Force | Out-Null
    Copy-Item (Join-Path $EvidenceSrcDir "*.json") $StageEvidenceDir -Force -ErrorAction SilentlyContinue
}

$BctcSrcDir = Join-Path $RepoRoot "data\raw\bctc"
if (Test-Path $BctcSrcDir) {
    $StageBctcDir = Join-Path $StageDir "seed\bctc"
    New-Item -ItemType Directory -Path $StageBctcDir -Force | Out-Null
    Copy-Item (Join-Path $BctcSrcDir "*.csv") $StageBctcDir -Force -ErrorAction SilentlyContinue
    Copy-Item (Join-Path $BctcSrcDir "*.json") $StageBctcDir -Force -ErrorAction SilentlyContinue
}

$LauncherCmd = @"
@echo off
setlocal
start "" "%~dp0sumi-desktop.exe" %*
"@
Set-Content -Path (Join-Path $StageDir "sumi-desktop.cmd") -Value $LauncherCmd -Encoding ASCII

$ReadmeWin = @"
Sumi Supercharts v$Version (Windows x64 — QMV x Medio x Nukida + Sumi Agent)
============================================================================
- Double-click "sumi-desktop.exe" (or use the "Sumi" Desktop/Start Menu shortcut).
- Headless CLI & 24-tool MCP server: "sumi.exe" (in the same folder, unshadowed by .cmd).
- First-time Clean-Slate Bootstrap: click Database icon -> "Dong Bo Chot Phien 15:05" (auto-fetches ~1,500 VN symbols + multi-year 8-Shard PIT BCTC online).
- Local data directory: %LOCALAPPDATA%\sumi
- Local config directory: %APPDATA%\sumi
- Cross-device sync: Open Database icon -> "Dong Bo Da May" (Doraemi 0-Login or Cloud Folder).
"@
Set-Content -Path (Join-Path $StageDir "README-WINDOWS.txt") -Value $ReadmeWin -Encoding UTF8

if (-not $SkipZip) {
    $ZipPath = Join-Path $DistRoot "Sumi-Supercharts-v$Version-windows-x64.zip"
    if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal
    Write-Host "==> Created portable archive: $ZipPath" -ForegroundColor Green
}

$ActiveExe = Join-Path $StageDir "sumi-desktop.exe"
if ($InstallToLocalAppData) {
    $RunningProcs = @(Get-Process -Name @("sumi-desktop", "sumi", "sumi-lab") -ErrorAction SilentlyContinue)
    if ($RunningProcs.Count -gt 0) {
        $Names = ($RunningProcs | Select-Object -ExpandProperty ProcessName -Unique) -join ", "
        throw "Please close running Sumi process(es) before upgrading in place ($Names) so Windows NTFS does not lock executables."
    }

    # Clean up any legacy duplicate install directories
    $LegacyDir = Join-Path $env:LOCALAPPDATA "Programs\Sumi Supercharts"
    if (Test-Path $LegacyDir) { Remove-Item $LegacyDir -Recurse -Force -ErrorAction SilentlyContinue }

    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Sumi"
    if (Test-Path $InstallDir) { Remove-Item $InstallDir -Recurse -Force }
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    Copy-Item (Join-Path $StageDir "*") $InstallDir -Recurse -Force
    $ActiveExe = Join-Path $InstallDir "sumi-desktop.exe"
    Write-Host "==> Installed single canonical app to $InstallDir\sumi-desktop.exe" -ForegroundColor Green
}

if ($CreateDesktopShortcut) {
    $Desktop = [Environment]::GetFolderPath("Desktop")
    # Remove legacy duplicate shortcut name if present
    $LegacyLnk = Join-Path $Desktop "Sumi Supercharts.lnk"
    if (Test-Path $LegacyLnk) { Remove-Item $LegacyLnk -Force -ErrorAction SilentlyContinue }

    $LnkPath = Join-Path $Desktop "Sumi.lnk"
    $WshShell = New-Object -ComObject WScript.Shell
    $Shortcut = $WshShell.CreateShortcut($LnkPath)
    $Shortcut.TargetPath = $ActiveExe
    $Shortcut.WorkingDirectory = Split-Path $ActiveExe -Parent
    $IconInstalled = Join-Path (Split-Path $ActiveExe -Parent) "Sumi.ico"
    if (Test-Path $IconInstalled) { $Shortcut.IconLocation = $IconInstalled }
    $Shortcut.Description = "Sumi Supercharts v$Version — QMV x Medio x Nukida Workstation"
    $Shortcut.Save()
    Write-Host "==> Created Desktop shortcut: $LnkPath" -ForegroundColor Green
}

if ($RegisterUriScheme) {
    $BaseKey = "HKCU:\Software\Classes\sumi"
    New-Item -Path "$BaseKey\shell\open\command" -Force | Out-Null
    Set-ItemProperty -Path $BaseKey -Name "(Default)" -Value "URL:Sumi Supercharts Protocol"
    Set-ItemProperty -Path $BaseKey -Name "URL Protocol" -Value ""
    Set-ItemProperty -Path "$BaseKey\shell\open\command" -Name "(Default)" -Value "`"$ActiveExe`" `"%1`""
    Write-Host "==> Registered sumi:// URI handler in HKCU -> $ActiveExe" -ForegroundColor Green
}

if ($BuildInstaller) {
    Write-Host "==> [4/4] Building NSIS/MSI installer via Tauri CLI..." -ForegroundColor Cyan
    Push-Location (Join-Path $RepoRoot "crates\sumi-desktop")
    try {
        npx --prefix (Join-Path $RepoRoot "ui") tauri build --bundles nsis,msi
        if ($LASTEXITCODE -ne 0) { throw "tauri build installer failed" }
    } finally {
        Pop-Location
    }
}

Write-Host "==> Windows v$Version build complete! Launch: $ActiveExe" -ForegroundColor Green
