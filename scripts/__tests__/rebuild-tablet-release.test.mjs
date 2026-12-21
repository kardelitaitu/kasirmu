#!/usr/bin/env node
/**
 * scripts/__tests__/rebuild-tablet-release.test.mjs
 *
 * Guards the tablet release rebuild helper against regressing to the Windows
 * machine it was written on: the original hardcoded /c/dev/kasirmu and
 * C:\Users\Dika paths, so every other checkout failed before compiling.
 *
 * Run:  node --test scripts/__tests__/rebuild-tablet-release.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const SCRIPT = join(ROOT, 'scripts', 'android', 'rebuild-tablet-release.sh');
const SRC = readFileSync(SCRIPT, 'utf8');

describe('rebuild-tablet-release.sh portability', () => {
  it('resolves the checkout and NDK instead of naming one machine', () => {
    assert.ok(SRC.includes('git rev-parse --show-toplevel'), 'the repo root must be resolved at run time');
    assert.ok(SRC.includes('ANDROID_HOME/ndk'), 'the NDK must come from ANDROID_HOME');
    assert.ok(SRC.includes('tail -n 1'), 'the NDK must be the highest installed version');
    assert.ok(!SRC.includes('/c/dev/kasirmu'), 'no hardcoded Windows checkout path');
    assert.ok(!/Users\\\\Dika/.test(SRC), 'no hardcoded per-user path');
    assert.ok(!SRC.includes('C:\\Users\\Dika'), 'no hardcoded per-user path');
  });

  it('builds a release APK for the tablet target', () => {
    assert.ok(SRC.includes('cargo tauri android build --apk --target aarch64'), 'the release command must target aarch64');
    assert.ok(!SRC.includes('--debug --apk'), 'the release helper must not silently build a debug APK');
    assert.ok(SRC.includes('npm run build:mobile'), 'the mobile UI must be rebuilt before bundling');
  });

  it('warns before compiling when no signing keystore is present', () => {
    const warn = SRC.indexOf('WARNING: gen/android/keystore.properties is absent');
    const build = SRC.indexOf('cargo tauri android build');
    assert.ok(warn > 0 && build > warn, 'the unsigned-APK warning must precede the build');
  });

  it('passes bash syntax check', (t) => {
    const r = spawnSync('bash', ['-n', SCRIPT], { encoding: 'utf8', timeout: 30000 });
    if (r.error && r.error.code === 'ENOENT') return t.skip('bash unavailable');
    assert.strictEqual(r.status, 0, r.stderr || 'bash -n failed');
  });
});
