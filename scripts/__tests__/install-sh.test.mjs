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
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, chmodSync } from 'node:fs';
import { spawnSync, execSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const INSTALL_SH = join(ROOT, 'ops', 'install', 'install.sh');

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
