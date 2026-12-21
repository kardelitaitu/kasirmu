#!/usr/bin/env node
/**
 * scripts/__tests__/build-dmg-macos.test.mjs
 *
 * Guards the local macOS DMG builder's updater path. The committed
 * bundle.createUpdaterArtifacts is true, so a release build must produce the
 * signed *.app.tar.gz updater payload as well as the DMG; a Dmg-only bundle
 * list emits no updater payload at all, and a missing signing key fails the
 * bundler after the full compile.
 *
 * Run:  node --test scripts/__tests__/build-dmg-macos.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const SCRIPT = join(ROOT, 'scripts', 'release', 'build-dmg-macos.sh');
const SRC = readFileSync(SCRIPT, 'utf8');

describe('build-dmg-macos.sh updater artifacts', () => {
  it('builds app,dmg so the macOS updater payload is emitted', () => {
    assert.ok(
      SRC.includes('TAURI_ARGS="build --bundles app,dmg --target $TARGET"'),
      'the DMG build must request the app bundle too; --bundles dmg alone emits no updater payload',
    );
    assert.ok(
      !SRC.includes('TAURI_ARGS="build --bundles dmg '),
      'a dmg-only bundle list silently drops the .app.tar.gz updater payload',
    );
  });

  it('fails closed before compiling when the updater signing key is missing', () => {
    assert.ok(SRC.includes('TAURI_SIGNING_PRIVATE_KEY:-'), 'the preflight must test the signing key');
    assert.ok(SRC.includes('TAURI_SIGNING_PRIVATE_KEY is not set'));
    const keyGuard = SRC.indexOf('TAURI_SIGNING_PRIVATE_KEY:-');
    const build = SRC.indexOf('cargo tauri $TAURI_ARGS');
    assert.ok(keyGuard > 0 && build > keyGuard, 'the key preflight must precede the build');
  });

  it('offers --skip-updater-signing as an explicit local opt-out', () => {
    assert.ok(SRC.includes('--skip-updater-signing) SKIP_UPDATER_SIGNING=1'));
    assert.ok(
      SRC.includes('createUpdaterArtifacts\\":false'),
      'the opt-out must disable createUpdaterArtifacts in the merged config',
    );
  });

  it('refuses to report success when the signed updater payload is missing', () => {
    assert.ok(SRC.includes('macos/*.app.tar.gz'));
    assert.ok(SRC.includes('UPDATER_PAYLOAD.sig'));
    assert.ok(SRC.includes('the DMG was built but the signed macOS updater payload'));
  });

  it('picks the newest artifact without a pipe that dies on SIGPIPE', (t) => {
    if (process.platform === 'win32') return t.skip('bash fixture; Windows uses Git bash by full path');

    // `ls -t "$dir"/*.dmg | head -1` exits 141 under `set -o pipefail` once
    // the directory holds enough matches that `ls` keeps writing after head
    // closes. The helper loops over the glob instead, and this fixture proves
    // it selects the newest file even with a large directory.
    const fnSource = SRC.slice(SRC.indexOf('newest_matching() {'), SRC.indexOf('DMG=""'));
    assert.ok(fnSource.includes('newest_matching'), 'newest_matching helper missing from the script');

    const root = mkdtempSync(join(tmpdir(), 'kasirmu-dmg-test-'));
    try {
      const dir = join(root, 'dmg');
      mkdirSync(dir, { recursive: true });
      const old = join(dir, 'kasir.mu_0.0.41_x64.dmg');
      const fresh = join(dir, 'kasir.mu_0.0.42_aarch64.dmg');
      writeFileSync(old, 'old');
      writeFileSync(fresh, 'new');
      utimesSync(old, new Date(1_000_000), new Date(1_000_000));
      utimesSync(fresh, new Date(2_000_000), new Date(2_000_000));
      for (let i = 0; i < 1200; i++) {
        writeFileSync(join(dir, `pad-${i}.dmg`), 'pad');
        utimesSync(join(dir, `pad-${i}.dmg`), new Date(500_000), new Date(500_000));
      }

      const r = spawnSync('bash', ['-c', 'set -euo pipefail; eval "$1"; newest_matching "$2" dmg', '_', fnSource, dir], {
        encoding: 'utf8',
        timeout: 30_000,
      });
      assert.strictEqual(r.status, 0, 'newest_matching failed: ' + r.stdout + r.stderr);
      assert.strictEqual(r.stdout, fresh, 'newest .dmg by mtime must win');
      const codeLines = SRC.split('\n').filter((line) => !line.trimStart().startsWith('#'));
      assert.ok(
        !codeLines.some((line) => /ls -t[^\n]*\|\s*head/.test(line)),
        'the script must not pipe ls -t into head under pipefail',
      );
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  it('rejects a missing signing key without starting the build', (t) => {
    if (process.platform !== 'darwin') return t.skip('macOS-only preflight');
    const env = { ...process.env };
    delete env.TAURI_SIGNING_PRIVATE_KEY;
    const r = spawnSync('bash', [SCRIPT, '--target', 'aarch64-apple-darwin'], {
      encoding: 'utf8',
      env,
      cwd: ROOT,
      timeout: 120000,
    });
    assert.notStrictEqual(r.status, 0, 'missing key must not build');
    const out = (r.stdout || '') + (r.stderr || '');
    assert.ok(out.includes('TAURI_SIGNING_PRIVATE_KEY is not set'));
    assert.ok(!out.includes('cargo tauri build'), 'the build must not be invoked');
  });
});
