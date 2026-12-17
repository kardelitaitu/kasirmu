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
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const SCRIPT = join(ROOT, 'scripts', 'build-dmg-macos.sh');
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
