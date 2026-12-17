#!/usr/bin/env node
/**
 * scripts/__tests__/install-ps1.test.mjs
 *
 * Drives the LIVE ops/install/win/install.ps1 and uninstall.ps1 against a
 * throwaway release fixture, with PowerShell cmdlets stubbed in a harness
 * script (pwsh on PATH; skipped visibly when no PowerShell is installed).
 *
 * WHY THIS FILE EXISTS. install.ps1 launched the app after a per-user install
 * from %LOCALAPPDATA%\Programs\kasir.mu\kasir.mu.exe. Tauri's NSIS
 * currentUser mode writes $INSTDIR to $LOCALAPPDATA\${PRODUCTNAME} and copies
 * the Cargo main binary unchanged (kasirmu-app.exe), so that path never
 * exists: the script always printed "App not found" and -NoLaunch was never
 * honoured. uninstall.ps1 also only stopped the process named kasir.mu, while
 * the running process is kasirmu-app, and -Purge never removed the real
 * install directory.
 *
 * Run:  node --test scripts/__tests__/install-ps1.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const INSTALL_PS1 = join(ROOT, 'ops', 'install', 'win', 'install.ps1');
const UNINSTALL_PS1 = join(ROOT, 'ops', 'install', 'win', 'uninstall.ps1');

function resolvePwsh() {
  const probe = spawnSync('pwsh', ['-NoProfile', '-Command', '$PSVersionTable.PSVersion.ToString()'], {
    encoding: 'utf8',
  });
  return probe.status === 0 ? 'pwsh' : null;
}

const PWSH = resolvePwsh();

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

function psQuote(value) {
  return "'" + String(value).replace(/'/g, "''") + "'";
}

const EXE_BYTES = Buffer.from('kasir.mu windows fixture installer');

/** Fixture for install.ps1: release server, temp work dir, LOCALAPPDATA app. */
function makeInstallFixture() {
  const root = mkdtempSync(join(tmpdir(), 'kasirmu-install-ps1-'));
  const srv = join(root, 'srv');
  const local = join(root, 'localappdata');
  mkdirSync(srv, { recursive: true });
  mkdirSync(join(local, 'kasir.mu'), { recursive: true });
  const appExe = join(local, 'kasir.mu', 'kasirmu-app.exe');
  writeFileSync(appExe, 'stub app');

  const exeName = 'kasir.mu_0.0.42_x64-setup.exe';
  writeFileSync(join(srv, exeName), EXE_BYTES);
  writeFileSync(join(srv, 'latest.json'), JSON.stringify({
    version: '0.0.42',
    notes: 'fixture',
    platforms: {
      'windows-x86_64': {
        signature: 'fixture',
        url: 'https://github.com/kardelitaitu/kasirmu/releases/download/v0.0.42/' + exeName,
      },
    },
  }, null, 2));
  const installBytes = readFileSync(INSTALL_PS1);
  writeFileSync(join(srv, 'SHA256SUMS.txt'), [
    sha256(EXE_BYTES) + '  ' + exeName,
    sha256(installBytes) + '  install.ps1',
    '',
  ].join('\n'));

  const calls = join(root, 'calls.log');
  const harness = join(root, 'harness.ps1');
  writeFileSync(harness, [
    "$ErrorActionPreference = 'Stop'",
    "$env:OS = 'Windows_NT'",
    "$env:PROCESSOR_ARCHITECTURE = 'AMD64'",
    '$env:TEMP = ' + psQuote(root),
    '$env:LOCALAPPDATA = ' + psQuote(local),
    '$script:logPath = ' + psQuote(calls),
    'function Log { param([string]$m) Add-Content -LiteralPath $script:logPath -Value $m }',
    "function Invoke-RestMethod { param([string]$Uri) Log ('REST ' + $Uri); return (Get-Content -Raw -LiteralPath " + psQuote(join(srv, 'latest.json')) + " | ConvertFrom-Json) }",
    "function Invoke-WebRequest { param([string]$Uri, [string]$OutFile) Log ('WEB ' + $Uri); $leaf = Split-Path -Leaf $Uri; Copy-Item -LiteralPath (Join-Path " + psQuote(srv) + " $leaf) -Destination $OutFile }",
    "function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) Log ('START ' + $FilePath + ' | ' + (@($ArgumentList) -join ' ')); if ($PassThru) { return [pscustomobject]@{ ExitCode = 0 } } }",
    "function Get-AuthenticodeSignature { param([string]$LiteralPath) return [pscustomobject]@{ Status = 'NotSigned' } }",
    ". '" + INSTALL_PS1 + "'",
  ].join('\n'));
  return { root, srv, local, appExe, calls, harness };
}

function runPs1(harness, args) {
  return spawnSync(PWSH, ['-NoProfile', '-File', harness, ...args], { encoding: 'utf8' });
}

/** Build a harness that invokes install.ps1 with the given flags. */
function runInstall(fx, args) {
  const harness = join(fx.root, 'run.ps1');
  const base = readFileSync(fx.harness, 'utf8').split('\n');
  // Replace the trailing dot-source line with one carrying the flags.
  const lines = base.slice(0, -1);
  lines.push(". '" + INSTALL_PS1 + "' " + args.join(' '));
  writeFileSync(harness, lines.join('\n'));
  return runPs1(harness, []);
}

function readCalls(fx) {
  return existsSync(fx.calls) ? readFileSync(fx.calls, 'utf8') : '';
}

describe('ops/install/win/install.ps1 post-install launch', () => {
  it('launches the executable Tauri actually installs, not a guessed path', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      const r = runInstall(fx, []);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 0, 'install.ps1 failed: ' + out);
      const calls = readCalls(fx);
      assert.ok(calls.includes('START ' + fx.appExe + ' |'), 'the installed executable should be launched:\n' + calls);
      assert.doesNotMatch(out, /App not found/);
      assert.doesNotMatch(out, /Programs\\kasir\.mu/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('honours -NoLaunch and does not start the app after installing', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      const r = runInstall(fx, ['-NoLaunch']);
      assert.strictEqual(r.status, 0, 'install.ps1 failed: ' + r.stdout + r.stderr);
      const calls = readCalls(fx);
      assert.match(calls, /kasir\.mu_0\.0\.42_x64-setup\.exe \| \/S/, 'the installer should still run');
      assert.doesNotMatch(calls, /START .*kasirmu-app\.exe/, '-NoLaunch must not launch the app');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/win/install.ps1 -System without a manifest platform entry', () => {
  /** Fixture whose latest.json has no windows-x86_64 entry but ships an MSI. */
  function makeSystemFixture() {
    const fx = makeInstallFixture();
    const msiName = 'kasir.mu_0.0.42_x64_en-US.msi';
    const msiBytes = Buffer.from('kasir.mu windows msi fixture');
    writeFileSync(join(fx.srv, msiName), msiBytes);
    writeFileSync(join(fx.srv, 'latest.json'), JSON.stringify({
      version: '0.0.42',
      notes: 'fixture',
      platforms: {},
    }, null, 2));
    const installBytes = readFileSync(INSTALL_PS1);
    writeFileSync(join(fx.srv, 'SHA256SUMS.txt'), [
      sha256(msiBytes) + '  ' + msiName,
      sha256(installBytes) + '  install.ps1',
      '',
    ].join('\n'));
    return fx;
  }

  it('installs the MSI from SHA256SUMS even when latest.json omits the platform entry', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeSystemFixture();
    try {
      const r = runInstall(fx, ['-System', '-DryRun']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 0, 'install.ps1 -System should find the MSI without a manifest entry: ' + out);
      assert.match(out, /Dry run: would run 'msiexec \/i /, 'it should verify and select the MSI:\n' + out);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('still refuses a per-user install when the manifest omits the platform entry', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeSystemFixture();
    try {
      const r = runInstall(fx, ['-DryRun']);
      const out = r.stdout + r.stderr;
      assert.match(out, /has no windows-x86_64 build yet/, 'the NSIS path needs the manifest exe entry: ' + out);
      assert.doesNotMatch(readCalls(fx), /START /, 'it must not run an installer: ' + readCalls(fx));
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/win/uninstall.ps1 process and purge targets', () => {
  it('stops both the real process name and the legacy one, and purges the real install dir', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-ps1-'));
    const local = join(root, 'localappdata');
    const appdata = join(root, 'appdata');
    mkdirSync(join(local, 'kasir.mu'), { recursive: true });
    mkdirSync(join(appdata, 'mu.kasir.app'), { recursive: true });
    const calls = join(root, 'calls.log');
    const purgeDir = join(local, 'kasir.mu');
    const harness = join(root, 'harness.ps1');
    writeFileSync(harness, [
      "$ErrorActionPreference = 'Stop'",
      '$env:LOCALAPPDATA = ' + psQuote(local),
      '$env:APPDATA = ' + psQuote(appdata),
      '$script:logPath = ' + psQuote(calls),
      'function Log { param([string]$m) Add-Content -LiteralPath $script:logPath -Value $m }',
      'function Test-Path { param([string]$Path) if ($Path -like "*Uninstall") { return $true }; return ($Path -eq ' + psQuote(purgeDir) + ' -or $Path -eq ' + psQuote(join(appdata, 'mu.kasir.app')) + ') }',
      "function Get-ChildItem { param([string]$Path) return @([pscustomobject]@{ PSPath = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\kasir.mu' }) }",
      "function Get-ItemProperty { param([string]$Path) return [pscustomobject]@{ DisplayName = 'kasir.mu'; QuietUninstallString = '\"C:\\Users\\tester\\AppData\\Local\\kasir.mu\\uninstall.exe\"' } }",
      "function Get-Process { param([string]$Name) Log ('PROCESS ' + $Name); return @([pscustomobject]@{ Id = 4242; ProcessName = $Name }) }",
      "function Stop-Process { param([Parameter(ValueFromPipeline=$true)]$InputObject,[switch]$Force) process { Log ('STOP ' + $InputObject.ProcessName) } }",
      "function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) Log ('START ' + $FilePath + ' | ' + (@($ArgumentList) -join ' ')); if ($PassThru) { return [pscustomobject]@{ ExitCode = 0 } } }",
      "function Remove-Item { param([string]$Path, [switch]$Recurse, [switch]$Force) Log ('REMOVE ' + $Path) }",
      ". '" + UNINSTALL_PS1 + "' -Purge",
    ].join('\n'));
    try {
      const r = runPs1(harness, []);
      assert.strictEqual(r.status, 0, 'uninstall.ps1 failed: ' + r.stdout + r.stderr);
      const log = readFileSync(calls, 'utf8');
      assert.match(log, /PROCESS kasirmu-app\nSTOP kasirmu-app/);
      assert.match(log, /PROCESS kasir\.mu\nSTOP kasir\.mu/);
      assert.match(log, /REMOVE .*kasir\.mu/, 'the NSIS currentUser install dir must be purged');
      assert.match(log, /REMOVE .*mu\.kasir\.app/);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/win/uninstall.ps1 MSI uninstall string parsing', () => {
  function runUninstallWith(entryProperties) {
    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-msi-'));
    const calls = join(root, 'calls.log');
    const harness = join(root, 'harness.ps1');
    const propertyLines = [
      "DisplayName = 'kasir.mu'",
      ...Object.entries(entryProperties).map(
        ([key, value]) => key + " = '" + String(value).replace(/'/g, "''") + "'",
      ),
    ].join('; ');
    writeFileSync(harness, [
      "$ErrorActionPreference = 'Stop'",
      '$script:logPath = ' + psQuote(calls),
      'function Log { param([string]$m) Add-Content -LiteralPath $script:logPath -Value $m }',
      'function Test-Path { param([string]$Path) return $true }',
      "function Get-ChildItem { param([string]$Path) return @([pscustomobject]@{ PSPath = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\kasir.mu' }) }",
      'function Get-ItemProperty { param([string]$Path) return [pscustomobject]@{ ' + propertyLines + ' } }',
      'function Get-Process { param([string]$Name) return @() }',
      'function Stop-Process { param([Parameter(ValueFromPipeline=$true)]$InputObject,[switch]$Force) process { } }',
      'function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) Log ($FilePath + " | " + (@($ArgumentList) -join " ")); if ($PassThru) { return [pscustomobject]@{ ExitCode = 0 } } }',
      ". '" + UNINSTALL_PS1 + "'",
    ].join('\n'));
    const r = runPs1(harness, []);
    const log = existsSync(calls) ? readFileSync(calls, 'utf8') : '';
    rmSync(root, { recursive: true, force: true });
    return { r, log };
  }

  it('splits an unquoted MsiExec.exe /I{GUID} entry into exe + args', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');
    const { r, log } = runUninstallWith({ UninstallString: 'MsiExec.exe /I{11111111-2222-3333-4444-555555555555}' });
    const out = r.stdout + r.stderr;
    assert.strictEqual(r.status, 0, 'uninstall.ps1 failed: ' + out);
    assert.match(log, /MsiExec\.exe \| \/I\{11111111-2222-3333-4444-555555555555\} \/qn/, 'msiexec must run with its product code and /qn:\n' + log);
  });

  it('splits an unquoted msiexec /x /qn QuietUninstallString into exe + args', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');
    const { r, log } = runUninstallWith({ QuietUninstallString: 'MsiExec.exe /X{11111111-2222-3333-4444-555555555555} /qn' });
    assert.strictEqual(r.status, 0, 'uninstall.ps1 failed: ' + r.stdout + r.stderr);
    assert.match(log, /MsiExec\.exe \| \/X\{11111111-2222-3333-4444-555555555555\} \/qn/, 'msiexec must keep its /X argument and stay one /qn:\n' + log);
  });
});
