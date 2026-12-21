#!/usr/bin/env node
/**
 * scripts/__tests__/install-sh.test.mjs
 *
 * Drives the LIVE ops/install/install.sh bootstrap against a throwaway release
 * fixture (stubbed curl and uname on PATH) and checks the one contract that
 * decides whether an install succeeds at all: the verified artifact path.
 *
 * WHY THIS FILE EXISTS. install.sh's verify_asset() printed its progress lines
 * with plain `echo`, and every call site captures its result with
 * `X="$(verify_asset ...)"`. So the captured path was three lines long --
 * "==> Downloading ..." plus "    Checksum verified: ..." plus the real path --
 * and the next `install` / `ditto` / `dpkg` call failed with
 * "No such file or directory" AFTER the download had been verified. The dry-run
 * path never noticed because it only prints the variable and exits 0.
 *
 * The test extracts nothing: it executes the real script with a fake PATH, so a
 * re-introduced stdout `echo` in verify_asset fails the assertion that the
 * AppImage actually landed at $HOME/.local/bin/kasir.mu.AppImage.
 *
 * Run:  node --test scripts/__tests__/install-sh.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync, statSync, writeFileSync, chmodSync } from 'node:fs';
import { spawnSync, execSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const INSTALL_SH = join(ROOT, 'ops', 'install', 'install.sh');
const UNINSTALL_SH = join(ROOT, 'ops', 'install', 'uninstall.sh');

/**
 * Resolve a bash that is actually bash, not WSL (see pipefail.test.mjs).
 * Returns null when no usable bash is found; callers must skip visibly.
 */
function resolveBash() {
  if (process.platform !== 'win32') return 'bash';
  let execPath = '';
  try {
    execPath = execSync('git --exec-path', { encoding: 'utf8' }).trim();
  } catch {
    return null;
  }
  const candidates = [];
  let dir = execPath.replace(/[\\/]$/, '');
  for (let up = 0; up < 5; up++) {
    dir = resolve(dir, '..');
    candidates.push(join(dir, 'bin', 'bash.exe'));
    candidates.push(join(dir, 'usr', 'bin', 'bash.exe'));
  }
  for (const c of candidates) {
    if (!existsSync(c)) continue;
    if (/\\(system32|syswow64)\\/i.test(c)) continue;
    return c;
  }
  return null;
}

const BASH = resolveBash();

const PAYLOAD_BYTES = Buffer.from('kasir.mu install fixture payload');

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

/** Build a throwaway release server + fake PATH whose curl serves the fixture. */
function makeFixture() {
  const root = mkdtempSync(join(tmpdir(), 'kasirmu-install-test-'));
  const bin = join(root, 'bin');
  const srv = join(root, 'srv');
  const home = join(root, 'home');
  mkdirSync(bin, { recursive: true });
  mkdirSync(srv, { recursive: true });
  mkdirSync(home, { recursive: true });

  writeFileSync(join(bin, 'uname'), [
    '#!/bin/sh',
    'case "$1" in',
    '  -s) echo Linux ;;',
    '  -m) echo x86_64 ;;',
    '  *) echo Linux ;;',
    'esac',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'curl'), [
    '#!/bin/sh',
    'out=""',
    'url=""',
    'while [ $# -gt 0 ]; do',
    '  case "$1" in',
    '    -o) out="$2"; shift 2 ;;',
    '    -*) shift ;;',
    '    *) url="$1"; shift ;;',
    '  esac',
    'done',
    'base=$(basename "$url")',
    'if [ -f "' + srv + '/$base" ]; then',
    '  cp "' + srv + '/$base" "$out"',
    'else',
    '  exit 22',
    'fi',
    '',
  ].join('\n'));
  chmodSync(join(bin, 'uname'), 0o755);
  chmodSync(join(bin, 'curl'), 0o755);

  writeFileSync(join(srv, 'kasir.mu_0.0.42_amd64.AppImage'), PAYLOAD_BYTES);
  const sums = sha256(PAYLOAD_BYTES) + '  kasir.mu_0.0.42_amd64.AppImage\n';
  writeFileSync(join(srv, 'SHA256SUMS.txt'), sums);
  writeFileSync(join(srv, 'latest.json'), [
    '{',
    '  "version": "0.0.42",',
    '  "notes": "fixture",',
    '  "pub_date": "2026-01-01T00:00:00Z",',
    '  "platforms": {',
    '    "linux-x86_64": {',
    '      "signature": "fixture",',
    '      "url": "https://example.test/kasir.mu_0.0.42_amd64.AppImage"',
    '    }',
    '  }',
    '}',
    '',
  ].join('\n'));

  return { root, bin, srv, home };
}


/**
 * Darwin fixture: the manifest's darwin-aarch64 entry names the in-app
 * UPDATE payload (*.app.tar.gz), while the real installer is the *.dmg
 * asset release.yml attaches alongside it and lists in SHA256SUMS.txt.
 * The hdiutil stub mimics the real one: only a .dmg mounts.
 */
const DMG_BYTES = Buffer.from('kasir.mu dmg fixture payload');
const TAR_BYTES = Buffer.from('kasir.mu app tar.gz updater payload');

function makeDarwinFixture() {
  const root = mkdtempSync(join(tmpdir(), 'kasirmu-install-darwin-'));
  const bin = join(root, 'bin');
  const srv = join(root, 'srv');
  const home = join(root, 'home');
  mkdirSync(bin, { recursive: true });
  mkdirSync(srv, { recursive: true });
  mkdirSync(home, { recursive: true });

  writeFileSync(join(bin, 'uname'), [
    '#!/bin/sh',
    'case "$1" in',
    '  -s) echo Darwin ;;',
    '  -m) echo arm64 ;;',
    '  *) echo Darwin ;;',
    'esac',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'curl'), [
    '#!/bin/sh',
    'out=""',
    'url=""',
    'while [ $# -gt 0 ]; do',
    '  case "$1" in',
    '    -o) out="$2"; shift 2 ;;',
    '    -*) shift ;;',
    '    *) url="$1"; shift ;;',
    '  esac',
    'done',
    'base=$(basename "$url")',
    'if [ -f "' + srv + '/$base" ]; then',
    '  cp "' + srv + '/$base" "$out"',
    'else',
    '  exit 22',
    'fi',
    '',
  ].join('\n'));
  const attachLog = join(root, 'hdiutil.log');
  writeFileSync(join(bin, 'hdiutil'), [
    '#!/bin/sh',
    'arg="$1"',
    'case "$arg" in',
    '  attach)',
    '    printf "attach %s\\n" "$*" >> "' + attachLog + '"',
    '    shift',
    '    mp=""; src=""',
    '    while [ $# -gt 0 ]; do',
    '      case "$1" in',
    '        -mountpoint) mp="$2"; shift 2 ;;',
    '        -*) shift ;;',
    '        *) src="$1"; shift ;;',
    '      esac',
    '    done',
    '    case "$src" in',
    '      *.dmg) mkdir -p "$mp/kasir.mu.app"; if [ -n "$FAKE_TWO_APPS" ]; then mkdir -p "$mp/kasir.mu Helper.app"; fi; exit 0 ;;',
    '      *) echo "hdiutil: attach failed - not recognized" >&2; exit 1 ;;',
    '    esac ;;',
    '  detach) exit 0 ;;',
    'esac',
    'exit 1',
    '',
  ].join('\n'));
  const dittoLog = join(root, 'ditto.log');
  writeFileSync(join(bin, 'ditto'), [
    '#!/bin/sh',
    'printf "ditto %s\\n" "$*" >> "' + dittoLog + '"',
    'exit 0',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'open'), '#!/bin/sh\nexit 0\n');
  for (const name of ['uname', 'curl', 'hdiutil', 'ditto', 'open']) {
    chmodSync(join(bin, name), 0o755);
  }

  writeFileSync(join(srv, 'kasir.mu.app.tar.gz'), TAR_BYTES);
  writeFileSync(join(srv, 'kasir.mu_0.0.42_universal.dmg'), DMG_BYTES);
  writeFileSync(
    join(srv, 'SHA256SUMS.txt'),
    sha256(TAR_BYTES) + '  kasir.mu.app.tar.gz\n' +
      sha256(DMG_BYTES) + '  kasir.mu_0.0.42_universal.dmg\n',
  );
  writeFileSync(join(srv, 'latest.json'), [
    '{',
    '  "version": "0.0.42",',
    '  "notes": "fixture",',
    '  "pub_date": "2026-01-01T00:00:00Z",',
    '  "platforms": {',
    '    "darwin-aarch64": {',
    '      "signature": "fixture",',
    '      "url": "https://example.test/kasir.mu.app.tar.gz"',
    '    }',
    '  }',
    '}',
    '',
  ].join('\n'));

  return { root, bin, srv, home, attachLog, dittoLog };
}

function runInstall(fixture, args = []) {
  return spawnSync(BASH, [INSTALL_SH, '--no-launch', ...args], {
    cwd: fixture.root,
    env: {
      ...process.env,
      HOME: fixture.home,
      PATH: fixture.bin + ':' + (process.env.PATH ?? ''),
    },
    encoding: 'utf8',
    timeout: 30_000,
  });
}

describe('ops/install/install.sh verified asset path', () => {
  it('installs the verified AppImage at the destination the installer names', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeFixture();
    try {
      const r = runInstall(fx);
      assert.strictEqual(r.status, 0, 'install.sh failed: ' + r.stdout + r.stderr);
      const dest = join(fx.home, '.local', 'bin', 'kasir.mu.AppImage');
      assert.ok(existsSync(dest), 'the verified AppImage was not installed to ' + dest);
      assert.deepStrictEqual(readFileSync(dest), PAYLOAD_BYTES);

      const desktop = join(fx.home, '.local', 'share', 'applications', 'kasir.mu.desktop');
      assert.ok(existsSync(desktop), 'the .desktop launcher was not written');
      assert.match(readFileSync(desktop, 'utf8'), /Exec=.*kasir\.mu\.AppImage/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('refuses a checksum mismatch and installs nothing', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeFixture();
    try {
      writeFileSync(join(fx.srv, 'SHA256SUMS.txt'), '0'.repeat(64) + '  kasir.mu_0.0.42_amd64.AppImage\n');
      const r = runInstall(fx);
      assert.strictEqual(r.status, 3, 'expected exit 3: ' + r.stdout + r.stderr);
      assert.match(r.stderr + r.stdout, /Checksum mismatch/);
      assert.ok(
        !existsSync(join(fx.home, '.local', 'bin', 'kasir.mu.AppImage')),
        'nothing may be installed after a failed checksum',
      );
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/install.sh macOS installer resolution', () => {
  it('mounts the release DMG, not the updater tarball the manifest names', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeDarwinFixture();
    try {
      const r = runInstall(fx);
      assert.strictEqual(r.status, 0, 'install.sh failed: ' + r.stdout + r.stderr);
      const attach = readFileSync(fx.attachLog, 'utf8');
      assert.match(attach, /kasir\.mu_0\.0\.42_universal\.dmg/);
      assert.doesNotMatch(attach, /\.tar\.gz/);
      const ditto = readFileSync(fx.dittoLog, 'utf8');
      assert.match(ditto, /ditto .*kasir\.mu\.app \/Applications\/kasir\.mu\.app/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('still resolves the app bundle when the DMG carries two .app directories', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeDarwinFixture();
    try {
      const r = spawnSync(BASH, [INSTALL_SH, '--no-launch'], {
        cwd: fx.root,
        env: {
          ...process.env,
          HOME: fx.home,
          PATH: fx.bin + ':' + (process.env.PATH ?? ''),
          FAKE_TWO_APPS: '1',
        },
        encoding: 'utf8',
        timeout: 30_000,
      });
      assert.strictEqual(r.status, 0, 'install.sh failed with two .app bundles: ' + r.stdout + r.stderr);
      const ditto = readFileSync(fx.dittoLog, 'utf8');
      assert.match(ditto, /ditto .*\/Applications\/kasir\.mu\.app/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('fails with a clear message when the release has no DMG asset', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeDarwinFixture();
    try {
      writeFileSync(
        join(fx.srv, 'SHA256SUMS.txt'),
        sha256(TAR_BYTES) + '  kasir.mu.app.tar.gz\n',
      );
      const r = runInstall(fx);
      assert.strictEqual(r.status, 2, 'expected exit 2: ' + r.stdout + r.stderr);
      assert.match(r.stderr + r.stdout, /no macOS DMG/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

/**
 * Linux --system fixture. tauri-bundler writes the Debian Package field
 * through heck::AsKebabCase(productName), so "kasir.mu" becomes "kasir-mu"
 * (not "kasir.mu"). The fake dpkg records the package name the .deb declares
 * when dpkg -i runs and only answers dpkg -s for THAT name: a script that
 * checks the wrong name dies at exit 5 after a successful install.
 */
const DEB_BYTES = Buffer.from('kasir.mu deb fixture payload');

function makeLinuxSystemFixture(packageName = 'kasir-mu') {
  const root = mkdtempSync(join(tmpdir(), 'kasirmu-install-deb-'));
  const bin = join(root, 'bin');
  const srv = join(root, 'srv');
  const home = join(root, 'home');
  mkdirSync(bin, { recursive: true });
  mkdirSync(srv, { recursive: true });
  mkdirSync(home, { recursive: true });
  const state = join(root, 'dpkg.state');

  writeFileSync(join(bin, 'uname'), [
    '#!/bin/sh',
    'case "$1" in',
    '  -s) echo Linux ;;',
    '  -m) echo x86_64 ;;',
    '  *) echo Linux ;;',
    'esac',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'curl'), [
    '#!/bin/sh',
    'out=""',
    'url=""',
    'while [ $# -gt 0 ]; do',
    '  case "$1" in',
    '    -o) out="$2"; shift 2 ;;',
    '    -*) shift ;;',
    '    *) url="$1"; shift ;;',
    '  esac',
    'done',
    'base=$(basename "$url")',
    'if [ -f "' + srv + '/$base" ]; then',
    '  cp "' + srv + '/$base" "$out"',
    'else',
    '  exit 22',
    'fi',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'sudo'), [
    '#!/bin/sh',
    'exec "$@"',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'dpkg-deb'), [
    '#!/bin/sh',
    'if [ "$1" = "-f" ]; then echo "' + packageName + '"; exit 0; fi',
    'exit 1',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'dpkg'), [
    '#!/bin/sh',
    'if [ "$1" = "-i" ]; then',
    '  if [ -n "$FAKE_DPKG_INSTALL_FAIL" ]; then',
    '    echo "dpkg: dependency problems prevent configuration" >&2',
    '    [ -n "$FAKE_DPKG_UNPACKED" ] && echo "' + packageName + '" >> "' + state + '"',
    '    exit 1',
    '  fi',
    '  echo "' + packageName + '" >> "' + state + '"; exit 0',
    'fi',
    'if [ "$1" = "-s" ]; then',
    '  [ -f "' + state + '" ] && grep -qx "$2" "' + state + '" || exit 1',
    '  if [ -n "$FAKE_DPKG_HALF_CONFIGURED" ]; then',
    '    echo "Status: install ok half-configured"',
    '  else',
    '    echo "Status: install ok installed"',
    '  fi',
    '  exit 0',
    'fi',
    'if [ "$1" = "-L" ]; then',
    '  if [ -n "$FAKE_DPKG_NO_LIST" ]; then exit 1; fi',
    '  echo "/usr/bin"',
    '  echo "/usr/bin/kasirmu-app"',
    '  echo "/usr/share/applications/kasir.mu.desktop"',
    '  exit 0',
    'fi',
    'if [ "$1" = "-r" ]; then',
    '  if [ -f "' + state + '" ] && grep -qx "$2" "' + state + '"; then',
    '    if [ -n "$FAKE_DPKG_FAIL_PACKAGE" ] && [ "$2" = "$FAKE_DPKG_FAIL_PACKAGE" ]; then exit 1; fi',
    '    grep -vx "$2" "' + state + '" > "' + state + '.tmp" || true',
    '    mv "' + state + '.tmp" "' + state + '"',
    '    exit 0',
    '  fi',
    '  exit 1',
    'fi',
    'exit 1',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'apt-get'), [
    '#!/bin/sh',
    'if [ -n "$FAKE_APT_FAIL" ]; then echo "apt-get: unmet dependencies" >&2; exit 100; fi',
    'exit 0',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'nohup'), [
    '#!/bin/sh',
    'echo "$@" >> "' + join(root, 'nohup.log') + '"',
    'exit 0',
    '',
  ].join('\n'));
  for (const name of ['uname', 'curl', 'sudo', 'dpkg-deb', 'dpkg', 'apt-get', 'nohup']) {
    chmodSync(join(bin, name), 0o755);
  }

  writeFileSync(join(srv, 'kasir.mu_0.0.42_amd64.AppImage'), PAYLOAD_BYTES);
  writeFileSync(join(srv, 'kasir.mu_0.0.42_amd64.deb'), DEB_BYTES);
  writeFileSync(
    join(srv, 'SHA256SUMS.txt'),
    sha256(PAYLOAD_BYTES) + '  kasir.mu_0.0.42_amd64.AppImage\n' +
      sha256(DEB_BYTES) + '  kasir.mu_0.0.42_amd64.deb\n',
  );
  writeFileSync(join(srv, 'latest.json'), [
    '{',
    '  "version": "0.0.42",',
    '  "notes": "fixture",',
    '  "pub_date": "2026-01-01T00:00:00Z",',
    '  "platforms": {',
    '    "linux-x86_64": {',
    '      "signature": "fixture",',
    '      "url": "https://example.test/kasir.mu_0.0.42_amd64.AppImage"',
    '    }',
    '  }',
    '}',
    '',
  ].join('\n'));

  return { root, bin, srv, home, state };
}

/**
 * Linux --system AppImage fixture: a non-Debian distro (no .deb in
 * SHA256SUMS.txt, dpkg absent) so install.sh --system takes the /opt AppImage
 * branch. The sudo stub remaps the absolute /opt and /usr paths into the
 * fixture's rootfs so the script can run unprivileged while still exercising
 * install -m755 and the launcher file it writes.
 */
function makeLinuxOptFixture() {
  const root = mkdtempSync(join(tmpdir(), 'kasirmu-install-opt-'));
  const bin = join(root, 'bin');
  const srv = join(root, 'srv');
  const home = join(root, 'home');
  const rootfs = join(root, 'rootfs');
  mkdirSync(bin, { recursive: true });
  mkdirSync(srv, { recursive: true });
  mkdirSync(home, { recursive: true });
  mkdirSync(join(rootfs, 'opt'), { recursive: true });
  mkdirSync(join(rootfs, 'usr', 'local', 'bin'), { recursive: true });
  mkdirSync(join(rootfs, 'usr', 'share', 'applications'), { recursive: true });

  writeFileSync(join(bin, 'uname'), [
    '#!/bin/sh',
    'case "$1" in',
    '  -s) echo Linux ;;',
    '  -m) echo x86_64 ;;',
    '  *) echo Linux ;;',
    'esac',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'curl'), [
    '#!/bin/sh',
    'out=""',
    'url=""',
    'while [ $# -gt 0 ]; do',
    '  case "$1" in',
    '    -o) out="$2"; shift 2 ;;',
    '    -*) shift ;;',
    '    *) url="$1"; shift ;;',
    '  esac',
    'done',
    'base=$(basename "$url")',
    'if [ -f "' + srv + '/$base" ]; then',
    '  cp "' + srv + '/$base" "$out"',
    'else',
    '  exit 22',
    'fi',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'sudo'), [
    '#!/bin/sh',
    'root="' + rootfs + '"',
    'cmd="$1"; shift',
    'case "$cmd" in',
    '  mkdir)',
    '    for a in "$@"; do',
    '      case "$a" in /*) mkdir -p "$root$a" ;; esac',
    '    done ;;',
    '  install)',
    '    if [ "$1" = "-m755" ]; then shift; fi',
    '    src="$1"; dst="$2"',
    '    case "$dst" in /*) dst="$root$dst" ;; esac',
    '    mkdir -p "$(dirname "$dst")"',
    '    cp "$src" "$dst" && chmod 755 "$dst" ;;',
    '  ln)',
    '    shift; for a in "$@"; do case "$a" in -*) shift ;; *) break ;; esac; done',
    '    src="$1"; dst="$2"',
    '    case "$dst" in /*) dst="$root$dst" ;; esac',
    '    ln -sf "$src" "$dst" ;;',
    '  *)',
    '    echo "sudo stub: unsupported command: $cmd $*" >&2; exit 1 ;;',
    'esac',
    '',
  ].join('\n'));

  writeFileSync(join(srv, 'kasir.mu_0.0.42_amd64.AppImage'), PAYLOAD_BYTES);
  writeFileSync(
    join(srv, 'SHA256SUMS.txt'),
    sha256(PAYLOAD_BYTES) + '  kasir.mu_0.0.42_amd64.AppImage\n',
  );
  writeFileSync(join(srv, 'latest.json'), [
    '{',
    '  "version": "0.0.42",',
    '  "notes": "fixture",',
    '  "pub_date": "2026-01-01T00:00:00Z",',
    '  "platforms": {',
    '    "linux-x86_64": {',
    '      "signature": "fixture",',
    '      "url": "https://example.test/kasir.mu_0.0.42_amd64.AppImage"',
    '    }',
    '  }',
    '}',
    '',
  ].join('\n'));
  writeFileSync(join(bin, 'nohup'), [
    '#!/bin/sh',
    'echo "$@" >> "' + join(root, 'nohup.log') + '"',
    'exit 0',
    '',
  ].join('\n'));
  for (const name of ['uname', 'curl', 'sudo', 'nohup']) {
    chmodSync(join(bin, name), 0o755);
  }
  return { root, bin, srv, home, rootfs };
}

function runOptInstall(fixture, args = []) {
  return spawnSync(BASH, [INSTALL_SH, '--no-launch', ...args], {
    cwd: fixture.root,
    env: {
      ...process.env,
      HOME: fixture.home,
      PATH: fixture.bin + ':' + (process.env.PATH ?? ''),
    },
    encoding: 'utf8',
    timeout: 30_000,
  });
}

function runUninstall(fixture, args = []) {
  return spawnSync(BASH, [UNINSTALL_SH, ...args], {
    cwd: fixture.root,
    env: {
      ...process.env,
      HOME: fixture.home,
      PATH: fixture.bin + ':' + (process.env.PATH ?? ''),
    },
    encoding: 'utf8',
    timeout: 30_000,
  });
}

/** Spawn install.sh without the baked-in --no-launch of runInstall. */
function spawnInstall(fixture, args, extraEnv = {}) {
  return spawnSync(BASH, [INSTALL_SH, ...args], {
    cwd: fixture.root,
    env: {
      ...process.env,
      HOME: fixture.home,
      PATH: fixture.bin + ':' + (process.env.PATH ?? ''),
      ...extraEnv,
    },
    encoding: 'utf8',
    timeout: 30_000,
  });
}

/** The launch runs in a background subshell; wait briefly for its log. */
function waitForNohupLog(fixture, timeoutMs = 2000) {
  const log = join(fixture.root, 'nohup.log');
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    if (existsSync(log) && readFileSync(log, 'utf8').trim() !== '') return readFileSync(log, 'utf8');
    if (Date.now() > deadline) return existsSync(log) ? readFileSync(log, 'utf8') : '';
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 25);
  }
}

describe('ops/install Linux .deb package name', () => {
  it('accepts the kebab-cased package name tauri-bundler writes (kasir-mu)', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const r = runInstall(fx, ['--system']);
      assert.strictEqual(r.status, 0, 'install --system failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Installed via dpkg \(kasir-mu\)/);
      assert.strictEqual(readFileSync(fx.state, 'utf8').trim(), 'kasir-mu');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('reads the package name from the .deb instead of guessing it', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('some-future-name');
    try {
      const r = runInstall(fx, ['--system']);
      assert.strictEqual(r.status, 0, 'install --system failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Installed via dpkg \(some-future-name\)/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('fails when dpkg leaves the package half-configured', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const r = spawnSync(BASH, [INSTALL_SH, '--system'], {
        cwd: fx.root,
        env: {
          ...process.env,
          HOME: fx.home,
          PATH: fx.bin + ':' + (process.env.PATH ?? ''),
          FAKE_DPKG_HALF_CONFIGURED: '1',
        },
        encoding: 'utf8',
        timeout: 30_000,
      });
      assert.strictEqual(r.status, 5, 'half-configured must exit 5: ' + r.stdout + r.stderr);
      assert.match(r.stderr + r.stdout, /half-configured/);
      assert.doesNotMatch(r.stdout + r.stderr, /Installed via dpkg/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('fails when dpkg -i fails and apt-get cannot repair the dependencies', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const r = spawnSync(BASH, [INSTALL_SH, '--system'], {
        cwd: fx.root,
        env: {
          ...process.env,
          HOME: fx.home,
          PATH: fx.bin + ':' + (process.env.PATH ?? ''),
          FAKE_DPKG_INSTALL_FAIL: '1',
          FAKE_APT_FAIL: '1',
        },
        encoding: 'utf8',
        timeout: 30_000,
      });
      assert.strictEqual(r.status, 5, 'unrepaired dpkg failure must exit 5: ' + r.stdout + r.stderr);
      assert.match(r.stderr + r.stdout, /dpkg -i and apt-get install -f both failed/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('uninstalls the kasir-mu package dpkg actually registered', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      writeFileSync(fx.state, 'kasir-mu\n');
      const r = runUninstall(fx);
      assert.strictEqual(r.status, 0, 'uninstall.sh failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Removing kasir-mu package/);
      assert.ok(!readFileSync(fx.state, 'utf8').includes('kasir-mu'), 'the kasir-mu package was not removed');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install Linux .deb removal leaves nothing behind', () => {
  it('removes BOTH kasir-mu and the legacy kasir.mu package when both are installed', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      writeFileSync(fx.state, 'kasir-mu\nkasir.mu\n');
      const r = runUninstall(fx);
      assert.strictEqual(r.status, 0, 'uninstall.sh failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Removing kasir-mu package/);
      assert.match(r.stdout, /Removing kasir\.mu package/);
      assert.strictEqual(readFileSync(fx.state, 'utf8').trim(), '', 'both packages must be removed');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('keeps removing the other package when one dpkg -r fails, then exits 2', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      writeFileSync(fx.state, 'kasir-mu\nkasir.mu\n');
      const r = spawnSync(BASH, [UNINSTALL_SH], {
        cwd: fx.root,
        env: {
          ...process.env,
          HOME: fx.home,
          PATH: fx.bin + ':' + (process.env.PATH ?? ''),
          FAKE_DPKG_FAIL_PACKAGE: 'kasir-mu',
        },
        encoding: 'utf8',
        timeout: 30_000,
      });
      assert.strictEqual(r.status, 2, 'failed package must surface as exit 2: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Removing kasir\.mu package/);
      assert.ok(!readFileSync(fx.state, 'utf8').includes('kasir.mu'), 'the other package must still be removed');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install Linux --purge cache directory', () => {
  /**
   * Tauri's app_cache_dir on Linux is $XDG_CACHE_HOME/<identifier>, so the
   * desktop app keeps product images, updater downloads and pre-update
   * backups under ~/.cache/mu.kasir.app. --purge used to remove only
   * ~/.local/share/mu.kasir.app and ~/.config/mu.kasir.app, claiming
   * "Local app data purged." while leaving the cache behind. The macOS and
   * Windows uninstallers already purge their cache roots.
   */
  it('removes ~/.cache/mu.kasir.app when --purge is passed', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const binFile = join(fx.home, '.local', 'bin', 'kasir.mu.AppImage');
      const cacheFile = join(fx.home, '.cache', 'mu.kasir.app', 'updates', 'kasirmu-0.0.42.apk');
      const dataFile = join(fx.home, '.local', 'share', 'mu.kasir.app', 'kasir.db');
      const configFile = join(fx.home, '.config', 'mu.kasir.app', 'settings.json');
      for (const f of [binFile, cacheFile, dataFile, configFile]) {
        mkdirSync(dirname(f), { recursive: true });
        writeFileSync(f, 'fixture');
      }

      const r = runUninstall(fx, ['--purge']);
      assert.strictEqual(r.status, 0, 'uninstall.sh --purge failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Removing .*mu\.kasir\.app/);
      assert.match(r.stdout, /Local app data purged\./);
      assert.ok(!existsSync(cacheFile), 'the Linux app cache directory was not purged');
      assert.ok(!existsSync(dataFile), 'the local data directory was not purged');
      assert.ok(!existsSync(configFile), 'the config directory was not purged');
      assert.ok(!existsSync(binFile), 'the per-user AppImage was not removed');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('keeps the cache when --purge is not passed', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const binFile = join(fx.home, '.local', 'bin', 'kasir.mu.AppImage');
      const cacheFile = join(fx.home, '.cache', 'mu.kasir.app', 'images', 'abc.webp');
      for (const f of [binFile, cacheFile]) {
        mkdirSync(dirname(f), { recursive: true });
        writeFileSync(f, 'fixture');
      }

      const r = runUninstall(fx);
      assert.strictEqual(r.status, 0, 'uninstall.sh failed: ' + r.stdout + r.stderr);
      assert.ok(!existsSync(binFile), 'the per-user AppImage was not removed');
      assert.ok(existsSync(cacheFile), 'the app cache must survive an uninstall without --purge');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install uninstall.sh --purge removes leftover app data when the app is gone', () => {
  /**
   * The --purge loops removed the data/cache dirs but never set the
   * "something was removed" marker. On a machine where only leftovers remain
   * (a manual deletion of the AppImage, a crashed uninstall), the script
   * deleted the user's database and cache and then exited 1 "kasir.mu is not
   * installed (nothing to remove)" — telling the caller the opposite of what
   * happened. A successful purge is a successful uninstall.
   */
  it('exits 0 when --purge removed leftover app data and no app is installed', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const cacheFile = join(fx.home, '.cache', 'mu.kasir.app', 'updates', 'kasirmu-0.0.42.apk');
      const dataFile = join(fx.home, '.local', 'share', 'mu.kasir.app', 'kasir.db');
      for (const f of [cacheFile, dataFile]) {
        mkdirSync(dirname(f), { recursive: true });
        writeFileSync(f, 'fixture');
      }

      const r = runUninstall(fx, ['--purge']);
      assert.strictEqual(
        r.status,
        0,
        'purging leftover app data must exit 0: ' + r.stdout + r.stderr,
      );
      assert.ok(!existsSync(cacheFile), 'the leftover cache directory was not purged');
      assert.ok(!existsSync(dataFile), 'the leftover data directory was not purged');
      assert.match(r.stdout, /Local app data purged\./);
      assert.doesNotMatch(r.stdout + r.stderr, /not installed/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('keeps leftover app data and exits 1 when --purge is not passed', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const cacheFile = join(fx.home, '.cache', 'mu.kasir.app', 'images', 'abc.webp');
      mkdirSync(dirname(cacheFile), { recursive: true });
      writeFileSync(cacheFile, 'fixture');

      const r = runUninstall(fx);
      assert.strictEqual(r.status, 1, 'nothing installed and no --purge must exit 1: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /not installed/);
      assert.ok(existsSync(cacheFile), 'leftover app data must survive without --purge');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('rejects an unknown option anywhere on the command line, before purging', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      for (const args of [['--purge', '--bogus'], ['--bogus', '--purge']]) {
        const cacheFile = join(fx.home, '.cache', 'mu.kasir.app', 'updates', 'kasirmu-0.0.42.apk');
        mkdirSync(dirname(cacheFile), { recursive: true });
        writeFileSync(cacheFile, 'fixture');

        const r = runUninstall(fx, args);
        assert.strictEqual(
          r.status,
          1,
          args.join(' ') + ' must be rejected: ' + r.stdout + r.stderr,
        );
        assert.match(r.stderr + r.stdout, /Unknown option: --bogus/);
        assert.ok(existsSync(cacheFile), 'a rejected option must not purge app data');
      }
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('exits 1 when --purge finds no app and no app data', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const r = runUninstall(fx, ['--purge']);
      assert.strictEqual(r.status, 1, 'nothing to remove must still exit 1: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /nothing to remove/);
      assert.doesNotMatch(r.stdout, /Local app data purged/);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install Linux --system AppImage (/opt fallback)', () => {
  /**
   * On a non-Debian distro install.sh --system falls back to the AppImage:
   * /opt/kasir.mu + /usr/local/bin/kasir.mu + a desktop launcher. The launcher
   * was written with a root-redirection heredoc and never chmod +x'd (the
   * per-user branch does chmod +x), and it had no StartupWMClass, so the
   * desktop shell could not match the window to the launcher.
   */
  it('installs an executable AppImage, symlink, and an executable launcher', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxOptFixture();
    try {
      const r = runOptInstall(fx, ['--system']);
      assert.strictEqual(r.status, 0, 'install --system (AppImage) failed: ' + r.stdout + r.stderr);
      const appImage = join(fx.rootfs, 'opt', 'kasir.mu', 'kasir.mu.AppImage');
      assert.deepStrictEqual(readFileSync(appImage), PAYLOAD_BYTES, 'the verified AppImage was not installed');
      assert.ok((statSync(appImage).mode & 0o111) !== 0, 'the installed AppImage must be executable');

      const link = join(fx.rootfs, 'usr', 'local', 'bin', 'kasir.mu');
      assert.ok(lstatSync(link).isSymbolicLink(), '/usr/local/bin/kasir.mu must be a symlink');
      assert.strictEqual(readlinkSync(link), '/opt/kasir.mu/kasir.mu.AppImage');

      const launcher = join(fx.rootfs, 'usr', 'share', 'applications', 'kasir.mu.desktop');
      assert.ok(existsSync(launcher), 'the system .desktop launcher was not written');
      assert.ok((statSync(launcher).mode & 0o111) !== 0, 'the system .desktop launcher must be executable');
      const text = readFileSync(launcher, 'utf8');
      assert.match(text, /^Exec=\/opt\/kasir\.mu\/kasir\.mu\.AppImage$/m);
      assert.match(text, /^StartupWMClass=kasir\.mu$/m);
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install Linux --system launch follows --no-launch', () => {
  /**
   * The help promises '-n, --no-launch  Do not launch kasir.mu after install',
   * and the macOS and per-user branches launch unless it is passed. Both
   * --system branches used to ignore the flag and never launch at all, so a
   * plain 'install.sh --system' finished without starting the app.
   */
  it('launches the dpkg-installed binary unless --no-launch is given', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const r = spawnInstall(fx, ['--system']);
      assert.strictEqual(r.status, 0, 'install --system failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Launching kasir\.mu\./);
      assert.strictEqual(waitForNohupLog(fx).trim(), '/usr/bin/kasirmu-app');
      const quiet = spawnInstall(fx, ['--system', '--no-launch']);
      assert.strictEqual(quiet.status, 0, 'install --system --no-launch failed: ' + quiet.stdout + quiet.stderr);
      assert.doesNotMatch(quiet.stdout, /Launching kasir\.mu\./);
      assert.strictEqual(readFileSync(join(fx.root, 'nohup.log'), 'utf8').trim(), '/usr/bin/kasirmu-app');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('falls back to /usr/bin/kasirmu-app when dpkg cannot list the package files', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const r = spawnInstall(fx, ['--system'], { FAKE_DPKG_NO_LIST: '1' });
      assert.strictEqual(r.status, 0, 'install --system failed: ' + r.stdout + r.stderr);
      assert.strictEqual(waitForNohupLog(fx).trim(), '/usr/bin/kasirmu-app');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('launches the /opt AppImage unless --no-launch is given', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxOptFixture();
    try {
      const r = spawnInstall(fx, ['--system']);
      assert.strictEqual(r.status, 0, 'install --system (AppImage) failed: ' + r.stdout + r.stderr);
      assert.match(r.stdout, /Launching kasir\.mu\./);
      assert.strictEqual(waitForNohupLog(fx).trim(), '/opt/kasir.mu/kasir.mu.AppImage');
      const quiet = spawnInstall(fx, ['--system', '--no-launch']);
      assert.strictEqual(quiet.status, 0, 'install --system --no-launch failed: ' + quiet.stdout + quiet.stderr);
      assert.doesNotMatch(quiet.stdout, /Launching kasir\.mu\./);
      assert.strictEqual(readFileSync(join(fx.root, 'nohup.log'), 'utf8').trim(), '/opt/kasir.mu/kasir.mu.AppImage');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/uninstall.sh system file removal failures', () => {
  /**
   * /usr/local/bin/kasir.mu and the system .desktop launcher are removed by
   * plain `$SUDO rm -f`. The loop used to append `|| true`, so a refused
   * deletion (sudo declined, read-only /usr) still printed "uninstalled" and
   * exited 0 with the files behind. The helper reports the failure and the
   * script turns it into exit 2, like the dpkg half already does.
   */
  const script = readFileSync(UNINSTALL_SH, 'utf8');
  const fnStart = script.indexOf('remove_system_file() {');
  const fnEnd = script.indexOf('if [ "$OS" = "Darwin" ]');
  const fnSource = script.slice(fnStart, fnEnd);

  it('defines the helper and routes every system file through it', () => {
    assert.ok(fnStart > 0 && fnEnd > fnStart, 'remove_system_file helper missing from uninstall.sh');
    assert.match(script, /if ! remove_system_file "\$f"; then/);
    assert.ok(script.includes('SYS_FAILED=1'), 'a failed system removal must be remembered');
    assert.ok(
      script.includes('[ "$DEB_FAILED" = 1 ] || [ "$SYS_FAILED" = 1 ]'),
      'SYS_FAILED must turn into exit 2 alongside DEB_FAILED',
    );
    // Comment lines explain the old removal on purpose; only code counts.
    const code = script
      .split('\n')
      .filter((line) => !line.trimStart().startsWith('#'))
      .join('\n');
    assert.doesNotMatch(code, /\$SUDO rm -f "\$f" 2>\/dev\/null \|\| true/, 'the swallowed rm failure must stay gone');
  });

  it('reports a refused removal and clears found only on success', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-uninstall-fn-'));
    try {
      const present = join(root, 'kasir.mu.desktop');
      const absent = join(root, 'absent.desktop');
      writeFileSync(present, 'fixture');
      const base = 'set -uo pipefail; eval "$1"; ';

      // SUDO=false makes the removal command itself fail, proving the helper
      // does not claim success.
      const failed = spawnSync(
        BASH,
        ['-c', base + 'found=0; SUDO=false; remove_system_file "$2"; echo "RC=$? FOUND=$found"', '_', fnSource, present],
        { encoding: 'utf8', timeout: 30_000 },
      );
      assert.strictEqual(failed.status, 0, 'helper probe failed: ' + failed.stdout + failed.stderr);
      assert.match(failed.stderr, /could not remove/);
      assert.match(failed.stdout, /RC=1 FOUND=0/);
      assert.ok(existsSync(present), 'the file must remain when the removal is refused');

      // With SUDO empty the helper really removes the file and marks found.
      const removed = spawnSync(
        BASH,
        ['-c', base + 'found=0; SUDO=""; remove_system_file "$2"; echo "RC=$? FOUND=$found"', '_', fnSource, present],
        { encoding: 'utf8', timeout: 30_000 },
      );
      assert.strictEqual(removed.status, 0, 'helper probe failed: ' + removed.stdout + removed.stderr);
      assert.match(removed.stdout, /Removing /);
      assert.match(removed.stdout, /RC=0 FOUND=1/);
      assert.ok(!existsSync(present), 'the file must be gone after a successful removal');

      // An absent path is not an error and must not mark found.
      const missing = spawnSync(
        BASH,
        ['-c', base + 'found=0; SUDO=false; remove_system_file "$2"; echo "RC=$? FOUND=$found"', '_', fnSource, absent],
        { encoding: 'utf8', timeout: 30_000 },
      );
      assert.strictEqual(missing.status, 0, 'helper probe failed: ' + missing.stdout + missing.stderr);
      assert.match(missing.stdout, /RC=0 FOUND=0/);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/uninstall.sh per-user removals report failure', () => {
  /**
   * The per-user loop and the --purge loops used to run `rm -f` / `rm -rf`
   * bare under `set -euo pipefail`, so ONE refused deletion (a locked file, a
   * read-only directory) aborted the whole uninstaller at exit 1 before the
   * remaining files, the system footprint or --purge were even attempted, and
   * printed no reason. They now report the path, keep going, and exit 2.
   */
  function refuseRm(fixture, pattern) {
    writeFileSync(join(fixture.bin, 'rm'), [
      '#!/bin/sh',
      'case "$*" in',
      '  *' + pattern + '*) echo "rm: Permission denied" >&2; exit 1 ;;',
      'esac',
      'exec /bin/rm "$@"',
      '',
    ].join('\n'));
    chmodSync(join(fixture.bin, 'rm'), 0o755);
  }

  it('continues after a refused per-user rm, keeps the file, and exits 2', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const binFile = join(fx.home, '.local', 'bin', 'kasir.mu.AppImage');
      const desktopFile = join(fx.home, '.local', 'share', 'applications', 'kasir.mu.desktop');
      for (const f of [binFile, desktopFile]) {
        mkdirSync(dirname(f), { recursive: true });
        writeFileSync(f, 'fixture');
      }
      refuseRm(fx, 'kasir.mu.AppImage');
      const r = runUninstall(fx);
      assert.strictEqual(r.status, 2, 'a refused removal must exit 2: ' + r.stdout + r.stderr);
      assert.match(r.stderr, /could not remove .*kasir\.mu\.AppImage/);
      assert.ok(existsSync(binFile), 'the refused file must remain');
      assert.ok(!existsSync(desktopFile), 'the remaining files must still be removed');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });

  it('reports a refused --purge removal and exits 2', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const fx = makeLinuxSystemFixture('kasir-mu');
    try {
      const binFile = join(fx.home, '.local', 'bin', 'kasir.mu.AppImage');
      const cacheFile = join(fx.home, '.cache', 'mu.kasir.app', 'updates', 'kasirmu-0.0.42.apk');
      for (const f of [binFile, cacheFile]) {
        mkdirSync(dirname(f), { recursive: true });
        writeFileSync(f, 'fixture');
      }
      refuseRm(fx, 'mu.kasir.app');
      const r = runUninstall(fx, ['--purge']);
      assert.strictEqual(r.status, 2, 'a refused purge must exit 2: ' + r.stdout + r.stderr);
      assert.match(r.stderr, /could not purge .*mu\.kasir\.app/);
      assert.ok(existsSync(cacheFile), 'the refused cache directory must remain');
      assert.ok(!existsSync(binFile), 'the app itself must still be removed');
    } finally {
      rmSync(fx.root, { recursive: true, force: true });
    }
  });
});

describe('ops/install/uninstall.sh remove_app_dir helper', () => {
  /**
   * The macOS /Applications bundle and the Linux /opt install used to `exit 2`
   * on a refused recursive delete, so the remaining system files and --purge
   * were never attempted. The helper mirrors remove_system_file: report, keep
   * going, and let the caller turn the failure into exit 2.
   */
  const script = readFileSync(UNINSTALL_SH, 'utf8');
  const fnStart = script.indexOf('remove_app_dir() {');
  const fnEnd = script.indexOf('if [ "$OS" = "Darwin" ]');
  const fnSource = script.slice(fnStart, fnEnd);

  it('defines the helper and routes both app trees through it', () => {
    assert.ok(fnStart > 0 && fnEnd > fnStart, 'remove_app_dir helper missing from uninstall.sh');
    assert.match(script, /remove_app_dir "\$APP"/);
    assert.match(script, /remove_app_dir \/opt\/kasir\.mu/);
  });

  it('reports a refused directory removal and marks found only on success', (t) => {
    if (!BASH) return t.skip('no non-WSL bash resolved');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-remove-app-dir-'));
    try {
      const appDir = join(root, 'kasir.mu.app');
      mkdirSync(join(appDir, 'Contents'), { recursive: true });
      writeFileSync(join(appDir, 'Contents', 'Info.plist'), 'fixture');
      const base = 'set -uo pipefail; eval "$1"; ';
      // A refusing rm + SUDO=false makes both the plain rm and the sudo fallback fail.
      const bin = join(root, 'bin');
      mkdirSync(bin, { recursive: true });
      writeFileSync(join(bin, 'rm'), ['#!/bin/sh', 'echo "rm: Permission denied" >&2', 'exit 1', ''].join('\n'));
      chmodSync(join(bin, 'rm'), 0o755);

      const failed = spawnSync(
        BASH,
        ['-c', base + 'found=0; SUDO=false; remove_app_dir "$2"; echo "RC=$? FOUND=$found"', '_', fnSource, appDir],
        { encoding: 'utf8', timeout: 30_000, env: { ...process.env, PATH: bin + ':' + (process.env.PATH ?? '') } },
      );
      assert.strictEqual(failed.status, 0, 'helper probe failed: ' + failed.stdout + failed.stderr);
      assert.match(failed.stderr, /could not remove/);
      assert.match(failed.stdout, /RC=1 FOUND=0/);
      assert.ok(existsSync(appDir), 'the directory must remain when the removal is refused');

      const removed = spawnSync(
        BASH,
        ['-c', base + 'found=0; SUDO=""; remove_app_dir "$2"; echo "RC=$? FOUND=$found"', '_', fnSource, appDir],
        { encoding: 'utf8', timeout: 30_000 },
      );
      assert.strictEqual(removed.status, 0, 'helper probe failed: ' + removed.stdout + removed.stderr);
      assert.match(removed.stdout, /RC=0 FOUND=1/);
      assert.ok(!existsSync(appDir), 'the directory must be gone after a successful removal');

      const missing = spawnSync(
        BASH,
        ['-c', base + 'found=0; SUDO=false; remove_app_dir "$2"; echo "RC=$? FOUND=$found"', '_', fnSource, join(root, 'absent.app')],
        { encoding: 'utf8', timeout: 30_000 },
      );
      assert.strictEqual(missing.status, 0, 'helper probe failed: ' + missing.stdout + missing.stderr);
      assert.match(missing.stdout, /RC=0 FOUND=0/);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
