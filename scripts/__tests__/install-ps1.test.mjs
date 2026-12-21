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
    "function Invoke-WebRequest { param([string]$Uri, [string]$OutFile) Log ('WEB ' + $Uri + ' | ' + $OutFile); $leaf = Split-Path -Leaf $Uri; Copy-Item -LiteralPath (Join-Path " + psQuote(srv) + " $leaf) -Destination $OutFile }",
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
  // Dot-sourcing does not propagate the script's `exit N` to this process, so
  // forward $LASTEXITCODE or every failure would read as exit 0.
  lines.push('exit $LASTEXITCODE');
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
      "function Remove-Item { param([string]$Path, [string]$LiteralPath, [switch]$Recurse, [switch]$Force) Log ('REMOVE ' + $(if ($LiteralPath) { $LiteralPath } else { $Path })) }",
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

  it('reports a refused -Purge removal and exits 2 while purging the rest', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-purge-fail-'));
    const local = join(root, 'localappdata');
    const appdata = join(root, 'appdata');
    const locked = join(appdata, 'mu.kasir.app');
    const other = join(local, 'kasir.mu');
    mkdirSync(locked, { recursive: true });
    mkdirSync(other, { recursive: true });
    const calls = join(root, 'calls.log');
    const harness = join(root, 'harness.ps1');
    writeFileSync(harness, [
      "$ErrorActionPreference = 'Stop'",
      '$env:LOCALAPPDATA = ' + psQuote(local),
      '$env:APPDATA = ' + psQuote(appdata),
      '$script:logPath = ' + psQuote(calls),
      'function Log { param([string]$m) Add-Content -LiteralPath $script:logPath -Value $m }',
      'function Test-Path { param([string]$Path) if ($Path -like "*Uninstall") { return $true }; return ($Path -eq ' + psQuote(other) + ' -or $Path -eq ' + psQuote(locked) + ') }',
      "function Get-ChildItem { param([string]$Path) return @([pscustomobject]@{ PSPath = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\kasir.mu' }) }",
      "function Get-ItemProperty { param([string]$Path) return [pscustomobject]@{ DisplayName = 'kasir.mu'; QuietUninstallString = '\"C:\\Users\\tester\\AppData\\Local\\kasir.mu\\uninstall.exe\"' } }",
      'function Get-Process { param([string]$Name) return @() }',
      'function Stop-Process { param([Parameter(ValueFromPipeline=$true)]$InputObject,[switch]$Force) process { } }',
      "function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) if ($PassThru) { return [pscustomobject]@{ ExitCode = 0 } } }",
      "function Remove-Item { param([string]$Path, [string]$LiteralPath, [switch]$Recurse, [switch]$Force) $p = if ($LiteralPath) { $LiteralPath } else { $Path }; Log ('REMOVE ' + $p); if ($p -eq '" + locked.replace(/'/g, "''") + "') { throw 'file is locked' } }",
      ". '" + UNINSTALL_PS1 + "' -Purge",
    ].join('\n'));
    // Harness has the same dot-source exit problem as runInstall: forward $LASTEXITCODE.
    writeFileSync(harness, readFileSync(harness, 'utf8') + '\nexit $LASTEXITCODE');
    try {
      const r = runPs1(harness, []);
      assert.strictEqual(r.status, 2, 'a refused purge must exit 2: ' + r.stdout + r.stderr);
      assert.match(r.stdout + r.stderr, /could not purge .*mu\.kasir\.app/);
      const log = readFileSync(calls, 'utf8');
      assert.match(log, /REMOVE .*mu\.kasir\.app/);
      assert.match(log, /REMOVE .*kasir\.mu/, 'the other roots must still be purged');
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  /**
   * -Purge with no uninstall entry: the registry lookup used to exit 1 before
   * the purge loop ran, so on a machine where only leftovers remained (app
   * folder removed by hand, a failed uninstall) -Purge did nothing at all and
   * reported "not installed". A successful purge is a successful uninstall;
   * with nothing to purge the script still exits 1.
   */
  function runPurgeOnlyHarness(root, existingDirs) {
    const local = join(root, 'localappdata');
    const appdata = join(root, 'appdata');
    mkdirSync(local, { recursive: true });
    mkdirSync(appdata, { recursive: true });
    for (const d of existingDirs) mkdirSync(join(appdata, 'mu.kasir.app'), { recursive: true });
    const calls = join(root, 'calls.log');
    const harness = join(root, 'harness.ps1');
    const checks = existingDirs.map((d) => '$Path -eq ' + psQuote(d)).join(' -or ');
    writeFileSync(harness, [
      "$ErrorActionPreference = 'Stop'",
      '$env:LOCALAPPDATA = ' + psQuote(local),
      '$env:APPDATA = ' + psQuote(appdata),
      '$script:logPath = ' + psQuote(calls),
      'function Log { param([string]$m) Add-Content -LiteralPath $script:logPath -Value $m }',
      'function Test-Path { param([string]$Path) if ($Path -like "*Uninstall") { return $true }; return (' + (checks || '$false') + ') }',
      'function Get-ChildItem { param([string]$Path) return @() }',
      'function Get-ItemProperty { param([string]$Path) return $null }',
      'function Get-Process { param([string]$Name) return @() }',
      'function Stop-Process { param([Parameter(ValueFromPipeline=$true)]$InputObject,[switch]$Force) process { } }',
      "function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) if ($PassThru) { return [pscustomobject]@{ ExitCode = 0 } } }",
      "function Remove-Item { param([string]$Path, [string]$LiteralPath, [switch]$Recurse, [switch]$Force) Log ('REMOVE ' + $(if ($LiteralPath) { $LiteralPath } else { $Path })) }",
      ". '" + UNINSTALL_PS1 + "' -Purge",
      'exit $LASTEXITCODE',
    ].join('\n'));
    return { harness, calls };
  }

  it('exits 0 and purges leftovers when -Purge finds no uninstall entry', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-purge-only-'));
    try {
      const appdata = join(root, 'appdata');
      const { harness, calls } = runPurgeOnlyHarness(root, [join(appdata, 'mu.kasir.app')]);
      const r = runPs1(harness, []);
      assert.strictEqual(r.status, 0, 'purge-only uninstall must exit 0: ' + r.stdout + r.stderr);
      assert.doesNotMatch(r.stdout + r.stderr, /not installed/);
      assert.match(readFileSync(calls, 'utf8'), /REMOVE .*mu\.kasir\.app/);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  it('exits 1 when -Purge finds neither an uninstall entry nor app data', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-purge-none-'));
    try {
      const { harness } = runPurgeOnlyHarness(root, []);
      const r = runPs1(harness, []);
      assert.strictEqual(r.status, 1, 'nothing to remove must still exit 1: ' + r.stdout + r.stderr);
      assert.match(r.stdout + r.stderr, /not installed/);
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

describe('ops/install/win/install.ps1 -System launch follows -NoLaunch', () => {
  /**
   * The docstring documents the MSI as per-machine in Program Files; Tauri's
   * main.wxs puts the Cargo main binary at <INSTALLDIR>\kasirmu-app.exe under
   * ProgramFiles64Folder. The -System ran msiexec /qn and stopped there, so a
   * plain 'install.ps1 -System' finished without starting the app while the
   * per-user branch launched unless -NoLaunch was passed.
   */
  function makeSystemLaunchFixture(msiexecExit = 0) {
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
    const programFiles = join(fx.root, 'programfiles');
    mkdirSync(join(programFiles, 'kasir.mu'), { recursive: true });
    const appExe = join(programFiles, 'kasir.mu', 'kasirmu-app.exe');
    writeFileSync(appExe, 'stub app');
    // The harness sets the Program Files env vars before dot-sourcing; make
    // the helper carry them for every runInstall call.
    const base = readFileSync(fx.harness, 'utf8').split('\n');
    const insertAt = base.findIndex((l) => l.startsWith(". '"));
    base.splice(insertAt, 0, '$env:ProgramFiles = ' + psQuote(programFiles), '$env:ProgramW6432 = ' + psQuote(programFiles));
    writeFileSync(fx.harness, base.join('\n'));
    if (msiexecExit !== 0) {
      // Re-stub Start-Process so the msiexec call reports the requested exit
      // code; only the msiexec call passes -PassThru.
      const h = readFileSync(fx.harness, 'utf8');
      const stub0 = "function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) Log ('START ' + $FilePath + ' | ' + (@($ArgumentList) -join ' ')); if ($PassThru) { return [pscustomobject]@{ ExitCode = 0 } } }";
      const stubN = "function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) Log ('START ' + $FilePath + ' | ' + (@($ArgumentList) -join ' ')); if ($PassThru) { return [pscustomobject]@{ ExitCode = " + msiexecExit + " } } }";
      assert.ok(h.includes(stub0), 'Start-Process stub missing from harness');
      writeFileSync(fx.harness, h.replace(stub0, stubN));
    }
    return { ...fx, appExe, programFiles };
  }

  it('launches the MSI-installed binary under Program Files unless -NoLaunch is given', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeSystemLaunchFixture();
    try {
      const r = runInstall(fx, ['-System']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 0, 'install.ps1 -System failed: ' + out);
      const calls = readCalls(fx);
      assert.match(calls, /START msiexec\.exe \| \/i .* \/qn \/norestart/, 'msiexec must still run quietly:\n' + calls);
      assert.ok(calls.includes('START ' + fx.appExe + ' |'), 'the installed app should be launched:\n' + calls);
      assert.match(out, /Launching kasir\.mu\./);

      const before = readCalls(fx);
      const quiet = runInstall(fx, ['-System', '-NoLaunch']);
      assert.strictEqual(quiet.status, 0, 'install.ps1 -System -NoLaunch failed: ' + quiet.stdout + quiet.stderr);
      const added = readCalls(fx).slice(before.length);
      assert.match(added, /START msiexec\.exe/, 'the MSI installer must still run with -NoLaunch:\n' + added);
      assert.doesNotMatch(added, /START .*kasirmu-app\.exe/, '-NoLaunch must not launch the app:\n' + added);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('treats msiexec exit 3010 (reboot required) as a successful install', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeSystemLaunchFixture(3010);
    try {
      const r = runInstall(fx, ['-System']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 0, 'a 3010 msiexec result is success, not a failure: ' + out);
      assert.match(out, /requested a reboot/, 'the operator should be told a reboot was requested:\n' + out);
      assert.doesNotMatch(out, /msiexec failed/);
      const calls = readCalls(fx);
      assert.match(calls, /START msiexec\.exe \| \/i .* \/qn \/norestart/);
      assert.ok(calls.includes('START ' + fx.appExe + ' |'), 'the installed app should still be launched:\n' + calls);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('warns instead of failing when the installed app is missing', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeSystemLaunchFixture();
    try {
      rmSync(fx.appExe);
      const r = runInstall(fx, ['-System']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 0, 'a missing app must not fail the install: ' + out);
      assert.match(out, /App not found at /);
      assert.match(readCalls(fx), /START msiexec\.exe/, 'msiexec must still run:\n' + readCalls(fx));
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/win/install.ps1 work directory isolation', () => {
  it('uses a unique per-run temp directory and cleans it up', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      const r1 = runInstall(fx, ['-DryRun']);
      assert.strictEqual(r1.status, 0, 'first run failed: ' + r1.stdout + r1.stderr);
      const calls1 = readCalls(fx);
      const web1 = calls1.match(/^WEB .* \| (.+)$/m);
      assert.ok(web1, 'the harness should log the download path:\n' + calls1);
      const work1 = dirname(web1[1]);
      assert.ok(work1.startsWith(fx.root), 'the work dir should live under TEMP: ' + work1);
      assert.notStrictEqual(work1, join(fx.root, 'kasirmu-install'), 'the fixed shared work dir was used: ' + work1);
      assert.ok(!existsSync(work1), 'the per-run work dir should be cleaned up after the run: ' + work1);

      // A second run must pick a DIFFERENT directory: two concurrent
      // installers must never share one work dir, or one run's finally block
      // deletes the other run's verified download.
      const callsBefore = readCalls(fx);
      const r2 = runInstall(fx, ['-DryRun']);
      assert.strictEqual(r2.status, 0, 'second run failed: ' + r2.stdout + r2.stderr);
      const added = readCalls(fx).slice(callsBefore.length);
      const web2 = added.match(/^WEB .* \| (.+)$/m);
      assert.ok(web2, 'the second run should log its download path:\n' + added);
      const work2 = dirname(web2[1]);
      assert.notStrictEqual(work2, work1, 'two runs shared one work directory: ' + work1);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/win/uninstall.ps1 removes every kasir.mu install entry', () => {
  const HKLM_UNINSTALL = 'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall';
  const WOW_UNINSTALL = 'HKLM:\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall';

  function psArray(items) {
    if (items.length === 0) return '@()';
    return '@(' + items.join(', ') + ')';
  }

  function makeMultiFixture(entries) {
    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-multi-'));
    const calls = join(root, 'calls.log');
    const harness = join(root, 'harness.ps1');
    const childCases = Object.entries(entries).map(([rootPath, e]) =>
      '    ' + psQuote(rootPath) + ' { return @([pscustomobject]@{ PSPath = ' + psQuote(e.psPath) + ' }) }');
    const propCases = Object.entries(entries).map(([, e]) => {
      const props = ['DisplayName = ' + psQuote(e.properties.DisplayName)];
      if (e.properties.QuietUninstallString) props.push('QuietUninstallString = ' + psQuote(e.properties.QuietUninstallString));
      if (e.properties.UninstallString) props.push('UninstallString = ' + psQuote(e.properties.UninstallString));
      return '    ' + psQuote(e.psPath) + ' { return [pscustomobject]@{ ' + props.join('; ') + ' } }';
    });
    const exitCases = Object.entries(entries).map(([, e]) =>
      '  if ($FilePath -like ' + psQuote('*' + (e.exitMatch || '')) + ') { return [pscustomobject]@{ ExitCode = ' + (e.exitCode ?? 0) + ' } }');
    writeFileSync(harness, [
      "$ErrorActionPreference = 'Stop'",
      '$script:logPath = ' + psQuote(calls),
      'function Log { param([string]$m) Add-Content -LiteralPath $script:logPath -Value $m }',
      'function Test-Path { param([string]$Path) return ($Path -like "*Uninstall") }',
      'function Get-ChildItem { param([string]$Path) switch ($Path) {',
      ...childCases,
      '    default { return @() }',
      '  } }',
      'function Get-ItemProperty { param([string]$Path) switch ($Path) {',
      ...propCases,
      '    default { throw "unknown PSPath $Path" }',
      '  } }',
      'function Get-Process { param([string]$Name) return @() }',
      'function Stop-Process { param([Parameter(ValueFromPipeline=$true)]$InputObject,[switch]$Force) process { } }',
      'function Start-Process { param([string]$FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru) Log ($FilePath + " | " + (@($ArgumentList) -join " "));',
      ...exitCases,
      '  return [pscustomobject]@{ ExitCode = 0 } }',
      ". '" + UNINSTALL_PS1 + "'",
      'exit $LASTEXITCODE',
    ].join('\n'));
    return { root, calls, run: () => runPs1(harness, []) };
  }

  function nsEntry(suffix, exitCode = 0) {
    return {
      psPath: 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\' + suffix,
      properties: {
        DisplayName: 'kasir.mu',
        QuietUninstallString: '"C:\\Users\\tester\\AppData\\Local\\kasir.mu\\uninstall.exe"',
      },
      exitMatch: 'uninstall.exe',
      exitCode,
    };
  }

  function msiEntry(suffix, exitCode = 0) {
    return {
      psPath: HKLM_UNINSTALL + '\\' + suffix,
      properties: {
        DisplayName: 'kasir.mu (machine)',
        UninstallString: 'MsiExec.exe /I{' + suffix + '}',
      },
      // The stub matches with -like, so the pattern needs a trailing
      // wildcard: 'msiexec' never matched 'MsiExec.exe' and every msiexec
      // exitCode below was silently ignored (the stub returned 0).
      exitMatch: 'msiexec*',
      exitCode,
    };
  }

  const HKCU_UNINSTALL = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall';
  const MSI_GUID = '11111111-2222-3333-4444-555555555555';

  it('runs both the per-user NSIS and the per-machine MSI uninstallers', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');
    const fx = makeMultiFixture({ [HKCU_UNINSTALL]: nsEntry('kasir.mu'), [HKLM_UNINSTALL]: msiEntry(MSI_GUID) });
    try {
      const r = fx.run();
      assert.strictEqual(r.status, 0, 'uninstall.ps1 failed: ' + r.stdout + r.stderr);
      const log = readFileSync(fx.calls, 'utf8');
      assert.match(log, /uninstall\.exe \| \/S/, 'the NSIS uninstaller must run:\n' + log);
      assert.match(log, new RegExp('MsiExec\\.exe \\| \\/I\\{' + MSI_GUID + '\\} \\/qn'), 'the MSI uninstaller must run:\n' + log);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('runs a command seen in two registry views only once', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');
    const dup = msiEntry(MSI_GUID);
    const wow = { psPath: WOW_UNINSTALL + '\\' + MSI_GUID, properties: dup.properties, exitMatch: 'msiexec*', exitCode: 0 };
    const fx = makeMultiFixture({ [HKLM_UNINSTALL]: dup, [WOW_UNINSTALL]: wow });
    try {
      const r = fx.run();
      assert.strictEqual(r.status, 0, 'uninstall.ps1 failed: ' + r.stdout + r.stderr);
      const log = readFileSync(fx.calls, 'utf8');
      const runs = log.split('\n').filter((l) => l.startsWith('MsiExec.exe '));
      assert.strictEqual(runs.length, 1, 'the same uninstall command must run once:\n' + log);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('accepts msiexec 3010 and 1641 (reboot) as successful uninstalls', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');
    for (const code of [3010, 1641]) {
      const fx = makeMultiFixture({ [HKLM_UNINSTALL]: msiEntry(MSI_GUID, code) });
      try {
        const r = fx.run();
        assert.strictEqual(r.status, 0, 'msiexec exit ' + code + ' must count as success: ' + r.stdout + r.stderr);
        assert.match(readFileSync(fx.calls, 'utf8'), new RegExp('MsiExec\\.exe \\| \\/I\\{' + MSI_GUID + '\\} \\/qn'), 'the MSI uninstaller must run');
      } finally {
        rmSync(fx.root, { recursive: true, force: true });
      }
    }
  });

  it('still uninstalls the other entry when one uninstaller fails, then exits 2', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');
    const fx = makeMultiFixture({
      [HKCU_UNINSTALL]: nsEntry('kasir.mu', 1602),
      [HKLM_UNINSTALL]: msiEntry(MSI_GUID, 0),
    });
    try {
      const r = fx.run();
      assert.strictEqual(r.status, 2, 'a failed uninstaller must exit 2: ' + r.stdout + r.stderr);
      const log = readFileSync(fx.calls, 'utf8');
      assert.match(log, new RegExp('MsiExec\\.exe \\| \\/I\\{' + MSI_GUID + '\\} \\/qn'), 'the other entry must still be uninstalled:\n' + log);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/win/install.ps1 manifest validation vs fetch', () => {
  function writeManifest(fx, manifest) {
    writeFileSync(join(fx.srv, 'latest.json'), JSON.stringify(manifest, null, 2));
  }

  it('reports a manifest without platforms as invalid, not as a fetch failure', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      writeManifest(fx, { version: '0.0.42' });
      const r = runInstall(fx, ['-DryRun']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 4, 'a malformed manifest must fail closed with the manifest error class: ' + out);
      assert.match(out, /missing a 'platforms' object/);
      assert.doesNotMatch(out, /Could not fetch the release manifest/, 'a malformed manifest is not a network failure:\n' + out);
      assert.doesNotMatch(readCalls(fx), /^(WEB|START) /m, 'no download may run for a malformed manifest');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('reports a manifest without a version string as invalid', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      writeManifest(fx, { platforms: {} });
      const r = runInstall(fx, ['-DryRun']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 4, out);
      assert.match(out, /missing a 'version' string/);
      assert.doesNotMatch(out, /Could not fetch the release manifest/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('reports a platform entry without a url string as invalid', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      writeManifest(fx, { version: '0.0.42', platforms: { 'windows-x86_64': { signature: 'x' } } });
      const r = runInstall(fx, ['-DryRun']);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 4, out);
      assert.match(out, /has no 'url' string/);
      assert.doesNotMatch(out, /Could not fetch the release manifest/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('still reports a network failure with the fetch error class', (t) => {
    if (!PWSH) return t.skip('pwsh not found on PATH');

    const fx = makeInstallFixture();
    try {
      const harness = join(fx.root, 'run-fetch-fail.ps1');
      const base = readFileSync(fx.harness, 'utf8').split('\n');
      const lines = base.map((line) =>
        line.startsWith('function Invoke-RestMethod')
          ? "function Invoke-RestMethod { param([string]$Uri) throw 'connection refused' }"
          : line,
      );
      const last = lines.pop();
      lines.push(". '" + INSTALL_PS1 + "' -DryRun");
      lines.push('exit $LASTEXITCODE');
      writeFileSync(harness, lines.join('\n'));
      const r = runPs1(harness, []);
      const out = r.stdout + r.stderr;
      assert.strictEqual(r.status, 4, out);
      assert.match(out, /Could not fetch the release manifest/);
      assert.match(out, /connection refused/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});
