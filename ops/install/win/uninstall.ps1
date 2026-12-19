# ops/install/win/uninstall.ps1 — kasir.mu Windows uninstaller
<#
.SYNOPSIS
    Removes kasir.mu from Windows using the uninstaller registered by the
    NSIS (per-user) or MSI (per-machine) installer.

.DESCRIPTION
    Finds every kasir.mu uninstall entry in the registry (HKCU for per-user
    installs, HKLM/WOW6432Node for per-machine), stops a running app, and runs
    each distinct uninstaller silently (/S for NSIS; /qn appended for msiexec).
    A machine that carries both a per-user NSIS install and a per-machine MSI
    install has both removed; duplicate registry views of one product run once.
    Local app data (databases, settings) is preserved unless -Purge is given.

.EXAMPLE
    irm https://github.com/kardelitaitu/kasirmu/releases/latest/download/uninstall.ps1 | iex
.EXAMPLE
    ./uninstall.ps1
.EXAMPLE
    ./uninstall.ps1 -Purge

.NOTES
    Exit codes: 0 success | 1 not installed | 2 uninstaller failed.
    The uninstaller is found from the registry the installer itself wrote,
    so this works for both currentUser and per-machine installs and never
    guesses an install path.
#>
[CmdletBinding()]
param(
    [switch]$Purge
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Fail { param([string]$m, [int]$code) Write-Host "ERROR: $m" -ForegroundColor Red; exit $code }

# ── Locate the uninstall entry ───────────────────────────────────────────
$roots = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
)
$found = @()
foreach ($root in $roots) {
    if (-not (Test-Path $root)) { continue }
    $found += Get-ChildItem $root | ForEach-Object {
        $props = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
        # PSObject.Properties guard: registry keys without a DisplayName must
        # not throw under Set-StrictMode.
        if ($props.PSObject.Properties['DisplayName'] -and $props.DisplayName -like 'kasir.mu*') { $props }
    }
}
# With -Purge, a machine that has no uninstall entry can still carry
# leftovers (databases, settings, a hand-deleted app folder) — the purge runs
# below and its removals count as the uninstall. Without -Purge there is
# nothing this script can do.
if ($found.Count -eq 0 -and -not $Purge) {
    Write-Host 'kasir.mu is not installed (no uninstall entry found).'
    exit 1
}

# ── Collect every distinct uninstall action ──────────────────────────────
# A machine can legally carry TWO kasir.mu installs: a per-user NSIS install
# (HKCU) and a per-machine MSI install (HKLM). Selecting only the first entry
# uninstalled one and left the other installed, so a following reinstall kept
# the old registry/product state around and the user still saw kasir.mu in
# Apps & features. Dedupe by the command itself: the same product can appear
# under more than one registry view (HKLM and WOW6432Node) and must be run once.
$seenCommands = @{}
$actions = @()
foreach ($entry in $found) {
    # Guard under Set-StrictMode: either property may be absent on the entry.
    $command = ''
    if ($entry.PSObject.Properties['QuietUninstallString']) { $command = $entry.QuietUninstallString }
    if (-not $command -and $entry.PSObject.Properties['UninstallString']) { $command = $entry.UninstallString }
    if (-not $command) { Fail "Uninstall entry '$($entry.DisplayName)' carries no uninstall command." 1 }
    if ($seenCommands.ContainsKey($command)) { continue }
    $seenCommands[$command] = $true
    $actions += [pscustomobject]@{ DisplayName = $entry.DisplayName; Command = $command }
}
if ($actions.Count -eq 0 -and -not $Purge) {
    Write-Host 'kasir.mu is not installed (no uninstall entry found).'
    exit 1
}

# ── Stop a running app (NSIS aborts uninstall if the app is running) ─────
# The installed executable is kasirmu-app.exe (Cargo [[bin]] name); older
# builds may still run as kasir.mu.exe, so stop both names.
foreach ($processName in @('kasirmu-app', 'kasir.mu')) {
    Get-Process -Name $processName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}

$failed = @()
foreach ($action in $actions) {
    Write-Host "Found: $($action.DisplayName)"
    $command = $action.Command
    Write-Host "Uninstall command: $command"

    # UninstallString is usually a quoted exe path + args ("C:\...\uninstall.exe");
    # QuietUninstallString (NSIS) is already the silent form.
    if ($command -match '"([^"]+)"') {
        $exePath = $matches[1]
        $installArgs = ($command -replace '^\s*"[^"]+"\s*', '')
    } else {
        # Windows Installer writes an UNQUOTED command (MsiExec.exe /I{GUID}).
        # Treating the whole value as an exe path made Start-Process look for a
        # file literally named "MsiExec.exe /I{GUID}", so an MSI install could
        # never be uninstalled by this script. Split the first token off as the
        # executable and keep the rest as its arguments.
        $firstSpace = $command.IndexOf(' ')
        if ($firstSpace -gt 0) {
            $exePath = $command.Substring(0, $firstSpace)
            $installArgs = $command.Substring($firstSpace + 1).TrimStart()
        } else {
            $exePath = $command
            $installArgs = ''
        }
    }
    # msiexec uses /qn for silent, NSIS uninstallers use /S.
    if ($exePath -match '(?i)msiexec') {
        if ($installArgs -notmatch '(?i)/(qn|qb|quiet)') { $installArgs = ("$installArgs /qn").Trim() }
    } elseif ($installArgs -notmatch '(?i)/S') {
        $installArgs = ("$installArgs /S").Trim()
    }

    Write-Host "Running: $exePath $installArgs"
    $p = Start-Process -FilePath $exePath -ArgumentList $installArgs -Wait -PassThru
    # 0 = success, 3010 = success, reboot required (MSI),
    # 1641 = success, reboot initiated.
    if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010 -and $p.ExitCode -ne 1641) {
        # Keep going: the OTHER install may still uninstall cleanly, and
        # stopping now is what left a half-removed machine before.
        $failed += "Uninstaller for '$($action.DisplayName)' exited with code $($p.ExitCode)."
        continue
    }
}

if ($failed.Count -gt 0) {
    foreach ($m in $failed) { Write-Host "ERROR: $m" -ForegroundColor Red }
    exit 2
}
if ($actions.Count -gt 0) {
    Write-Host 'kasir.mu uninstalled.'
}

# ── Optional data purge ──────────────────────────────────────────────────
$purgedAny = $false
if ($Purge) {
    $dirs = @(
        (Join-Path $env:APPDATA 'mu.kasir.app'),
        (Join-Path $env:LOCALAPPDATA 'mu.kasir.app'),
        # Tauri's NSIS currentUser install directory, plus the old guessed
        # Programs\ path that no Tauri version ever produced.
        (Join-Path $env:LOCALAPPDATA 'kasir.mu'),
        (Join-Path $env:LOCALAPPDATA 'Programs\kasir.mu')
    )
    $purgeFailed = @()
    foreach ($d in $dirs) {
        if (Test-Path $d) {
            Write-Host "Removing $d"
            # Report a refused deletion instead of hiding it with
            # -ErrorAction SilentlyContinue: a locked file or a permission
            # error used to print "Local app data purged." and exit 0 while
            # the database was still on disk. Keep purging the other roots and
            # fail at the end, like the Linux uninstaller does.
            try {
                Remove-Item -Recurse -Force -LiteralPath $d -ErrorAction Stop
                $purgedAny = $true
            } catch {
                if (Test-Path $d) {
                    Write-Host "ERROR: could not purge $d ($($_.Exception.Message))." -ForegroundColor Red
                    $purgeFailed += $d
                }
            }
        }
    }
    if ($purgeFailed.Count -gt 0) {
        exit 2
    }
    if (-not $purgedAny -and $actions.Count -eq 0) {
        # Nothing installed and no leftovers purged: still "not installed".
        Write-Host 'kasir.mu is not installed (nothing to remove).'
        exit 1
    }
    Write-Host 'Local app data purged.'
}

exit 0
