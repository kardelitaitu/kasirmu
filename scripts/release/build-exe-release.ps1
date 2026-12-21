# build-exe-release.ps1 — Build Windows EXE for kasir.mu Desktop Client
[CmdletBinding()]
param(
    [ValidateSet('Debug', 'Release')]
    [string]$BuildConfig = 'Release',

    [switch]$SkipRustBuild = $false,
    [switch]$SkipFrontendBuild = $false,
    [switch]$SkipTauriBuild = $false,
    [switch]$SkipSign = $false,
    [switch]$SkipUpdaterSigning = $false,
    [switch]$NoInstaller = $false,
    [switch]$SkipNpmInstall = $false,

    [string]$TauriTarget = 'x86_64-pc-windows-msvc'
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$WorkspaceRoot = Split-Path -Parent (Split-Path -Parent $ScriptDir)
$DesktopClientDir = Join-Path $WorkspaceRoot "apps\desktop-tauri"

# Give this build its own temp directory.
#
# Why: `npm run build` runs vite -> esbuild, and esbuild writes transient chunks
# under %TEMP% and then deletes them. On a host whose %TEMP% carries an ACL the
# current user cannot fully control, that delete fails and vite reports
#   [vite:esbuild-transpile] remove C:\Windows\TEMP\esbuild-<hash>: Access is denied
# which reads like a SOURCE error and is not one: the build is fine, the temp
# directory is not. Measured 2026-11-13 -- the plain `cargo tauri build
# --bundles nsis,msi` invocation died exactly there, and the identical command
# succeeded unchanged once TMP/TEMP/TMPDIR pointed at a repo-owned directory.
# `scripts/checks/check-ui.mjs` already carries this remedy (target/mstmp) for the same
# class of failure on the same host, so this keeps the two paths consistent.
$BuildTemp = Join-Path $WorkspaceRoot "target\mstmp"
New-Item -ItemType Directory -Force -Path $BuildTemp | Out-Null
$env:TMP = $BuildTemp
$env:TEMP = $BuildTemp
$env:TMPDIR = $BuildTemp
Write-Host "[INFO] Build temp directory: $BuildTemp" -ForegroundColor Green

Write-Host "==========================================" -ForegroundColor Cyan
Write-Host " Building kasir.mu Windows EXE (Release)" -ForegroundColor Cyan
Write-Host "==========================================" -ForegroundColor Cyan

# Verify Rust toolchain
try {
    $rustcVersion = rustc --version 2>&1
    Write-Host "[INFO] Rust toolchain: $rustcVersion" -ForegroundColor Green
} catch {
    Write-Error "Rust is not installed or not on PATH. Please install Rust from https://rustup.rs/"
    exit 1
}

# Verify Node.js
try {
    $nodeVersion = node --version 2>&1
    Write-Host "[INFO] Node.js: $nodeVersion" -ForegroundColor Green
} catch {
    Write-Error "Node.js is not installed or not on PATH."
    exit 1
}

# Step 1: Build frontend
if (-not $SkipFrontendBuild) {
    Write-Host "`n[1/4] Building Frontend (React/TypeScript)..." -ForegroundColor Yellow
    Push-Location (Join-Path $WorkspaceRoot "ui")
    try {
        if (-not $SkipNpmInstall) {
            Write-Host "  Running: npm ci --no-audit --no-fund --ignore-scripts" -ForegroundColor Cyan
            npm ci --no-audit --no-fund --ignore-scripts
            if ($LASTEXITCODE -ne 0) {
                Write-Error "npm ci failed"
                exit 1
            }
        }
        Write-Host "  Running: npm run build" -ForegroundColor Cyan
        npm run build
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Frontend build failed"
            exit 1
        }
        Write-Host "[SUCCESS] Frontend built successfully" -ForegroundColor Green
    }
    finally {
        Pop-Location
    }
} else {
    Write-Host "`n[1/4] Skipping frontend build (--SkipFrontendBuild flag set)" -ForegroundColor Yellow
}

# Step 2: Build Rust binary
if (-not $SkipRustBuild) {
    Write-Host "`n[2/4] Building Rust Desktop Client..." -ForegroundColor Yellow
    Push-Location $DesktopClientDir
    try {
        Write-Host "  Config: $BuildConfig" -ForegroundColor Cyan
        Write-Host "  Target: $TauriTarget" -ForegroundColor Cyan

        if ($BuildConfig -eq 'Release') {
            Write-Host "  Running: cargo build --release --target $TauriTarget" -ForegroundColor Gray
            cargo build --release --target $TauriTarget
        } else {
            Write-Host "  Running: cargo build --debug --target $TauriTarget" -ForegroundColor Gray
            cargo build --debug --target $TauriTarget
        }

        if ($LASTEXITCODE -ne 0) {
            Write-Error "Cargo build failed with exit code $LASTEXITCODE"
            exit 1
        }

        Write-Host "[SUCCESS] Rust binary built successfully" -ForegroundColor Green
    }
    finally {
        Pop-Location
    }
} else {
    Write-Host "`n[2/4] Skipping Rust build (--SkipRustBuild flag set)" -ForegroundColor Yellow
}

# Step 3: Build with Tauri (creates installer)
if (-not $SkipTauriBuild) {
    Write-Host "`n[3/4] Building Tauri Application & Installer..." -ForegroundColor Yellow
    Push-Location $DesktopClientDir
    try {
        $tauriArgs = @("build")
        if ($BuildConfig -eq 'Debug') {
            $tauriArgs += "--debug"
        }
        if ($NoInstaller) {
            # --no-bundle compiles the app and stops before packaging, which is
            # what this switch always claimed to do (it used to be declared and
            # never read, so -NoInstaller still produced an installer).
            $tauriArgs += "--no-bundle"
        }

        # bundle.createUpdaterArtifacts is committed true, so any installer
        # build (either profile) signs updater payloads during `cargo tauri
        # build` and hard-fails when TAURI_SIGNING_PRIVATE_KEY is absent.
        # That is the release contract; a local build may opt out explicitly
        # instead of guessing which profile needs a key.
        if (-not $NoInstaller) {
            if ([string]::IsNullOrWhiteSpace($env:TAURI_SIGNING_PRIVATE_KEY)) {
                if ($SkipUpdaterSigning) {
                    $tauriArgs += @("--config", '{"bundle":{"createUpdaterArtifacts":false}}')
                    Write-Host "  Updater artifacts disabled (--SkipUpdaterSigning)" -ForegroundColor Yellow
                } else {
                    Write-Error "TAURI_SIGNING_PRIVATE_KEY is not set. The bundler signs updater payloads during a build with installers. Set it (wrap the seed with scripts/release/updater-key-from-seed.py) or pass -SkipUpdaterSigning."
                    exit 1
                }
            }
        }

        $tauriCmd = "cargo tauri $($tauriArgs -join ' ')"
        Write-Host "  Running: $tauriCmd" -ForegroundColor Cyan

        & cargo tauri @tauriArgs

        if ($LASTEXITCODE -ne 0) {
            Write-Error "Tauri build failed"
            exit 1
        }

        Write-Host "[SUCCESS] Tauri application built successfully" -ForegroundColor Green
    }
    finally {
        Pop-Location
    }
} else {
    Write-Host "`n[3/4] Skipping Tauri build (--SkipTauriBuild flag set)" -ForegroundColor Yellow
}

# Step 4: Code signing (optional, release only)
if (-not $SkipSign -and $BuildConfig -eq 'Release' -and -not $SkipTauriBuild) {
    Write-Host "`n[4/4] Code Signing (Optional)..." -ForegroundColor Yellow

    $SignTool = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($null -ne $SignTool) {
        $certThumb = $env:SIGN_CERT_THUMB
        $cert = $null

        if ([string]::IsNullOrWhiteSpace($certThumb)) {
            $cert = Get-ChildItem -Path Cert:\CurrentUser\My -CodeSigningCert | Select-Object -First 1
            if ($null -ne $cert) {
                $certThumb = $cert.Thumbprint
                Write-Host "  Found certificate: $($cert.Subject)" -ForegroundColor Gray
            }
        } else {
            $cert = Get-ChildItem -Path Cert:\CurrentUser\My | Where-Object { $_.Thumbprint -eq $certThumb }
        }

        if ($null -ne $cert -or -not [string]::IsNullOrWhiteSpace($certThumb)) {
            Write-Host "  Signing with certificate..." -ForegroundColor Cyan
            # Note: Tauri handles signing via signtool during build
            # This is just a fallback if needed
            Write-Host "  Code signing handled by Tauri build process" -ForegroundColor Gray
        } else {
            Write-Host "[INFO] No code signing certificate found" -ForegroundColor Cyan
        }
    } else {
        Write-Host "[INFO] signtool.exe not found on PATH" -ForegroundColor Cyan
        Write-Host "  Install Windows SDK for code signing support" -ForegroundColor Cyan
    }
} else {
    Write-Host "`n[4/4] Skipping code signing" -ForegroundColor Yellow
}

# Summary
Write-Host "`n==========================================" -ForegroundColor Cyan
Write-Host " Build Complete!" -ForegroundColor Cyan
Write-Host "==========================================" -ForegroundColor Cyan

# Find output artifacts
Write-Host "`n[OUTPUT ARTIFACTS]" -ForegroundColor Cyan

# apps/desktop-tauri is a workspace member, so cargo writes to the
# WORKSPACE target/ at the repo root, not apps/desktop-tauri/target/.
# With --target the profile sits under target/<triple>/; without it, under
# target/<profile>/. Look in both.
$ProfileDir = $BuildConfig.ToLower()
$TargetRoot = Join-Path $WorkspaceRoot "target"
$BundleRoots = @(
    (Join-Path $TargetRoot "$TauriTarget\$ProfileDir\bundle"),
    (Join-Path $TargetRoot "$ProfileDir\bundle")
) | Where-Object { Test-Path $_ }
$Installers = @()
foreach ($root in $BundleRoots) {
    $Installers += Get-ChildItem -Path $root -Recurse -File -Include "*.exe", "*.msi" |
        Where-Object { $_.Name -match "(setup|installer|bundle|_x64)" }
}
if ($Installers.Count -gt 0) {
    Write-Host "`n  Installers:" -ForegroundColor White
    foreach ($installer in ($Installers | Sort-Object FullName -Unique)) {
        Write-Host "    $("$($installer.Name)") - $([math]::Round($installer.Length / 1MB, 2)) MB" -ForegroundColor Yellow
        Write-Host "      Path: $($installer.FullName)" -ForegroundColor Gray
    }
} else {
    Write-Host "`n  No installer found under target\$ProfileDir\bundle." -ForegroundColor Yellow
}

$BinaryCandidates = @(
    (Join-Path $TargetRoot "$TauriTarget\$ProfileDir\kasirmu-app.exe"),
    (Join-Path $TargetRoot "$ProfileDir\kasirmu-app.exe")
)
$BinaryPath = $BinaryCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($BinaryPath) {
    $binary = Get-Item $BinaryPath
    Write-Host "`n  Standalone Binary:" -ForegroundColor White
    Write-Host "    $("$($binary.Name)") - $([math]::Round($binary.Length / 1KB, 2)) KB" -ForegroundColor Yellow
    Write-Host "      Path: $BinaryPath" -ForegroundColor Gray
}

Write-Host "`n[NEXT STEPS]" -ForegroundColor Cyan
Write-Host "  1. Test the installer: Double-click the .exe file above" -ForegroundColor White
Write-Host "  2. Upload to GitHub releases for public distribution" -ForegroundColor White
Write-Host "  3. Update version and publish to Microsoft Store if needed" -ForegroundColor White

Write-Host "`n[VERIFICATION]" -ForegroundColor Cyan
Write-Host "  To test standalone binary: $BinaryPath" -ForegroundColor White

if ($BinaryPath) {
    Write-Host "`n[STANDALONE BINARY]" -ForegroundColor Cyan
    Write-Host "  Location: $BinaryPath" -ForegroundColor White
    $binaryInfo = Get-Item $BinaryPath
    Write-Host "  Size: $([math]::Round($binaryInfo.Length / 1KB, 2)) KB" -ForegroundColor Gray
    Write-Host "  Last Modified: $($binaryInfo.LastWriteTime)" -ForegroundColor Gray
} else {
    Write-Host "`n[STANDALONE BINARY]" -ForegroundColor Cyan
    Write-Host "  Binary not found at expected location (may be bundled in installer)" -ForegroundColor Yellow
}
