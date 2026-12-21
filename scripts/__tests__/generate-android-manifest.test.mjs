#!/usr/bin/env node
/**
 * scripts/__tests__/generate-android-manifest.test.mjs
 *
 * Drives scripts/android/generate-android-manifest.mjs against a throwaway APK and
 * tauri.properties fixture to prove the manifest's version is cross-checked
 * against the versionName the APK was actually built with.
 *
 * The Android CLI updates the versionCode, not the app's version: a tag whose
 * manifest version disagrees with tauri.properties publishes an "update" whose
 * installed version never changes. That mismatch must refuse to build.
 *
 * Run:  node --test scripts/__tests__/generate-android-manifest.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const GENERATOR = join(ROOT, 'scripts', 'android', 'generate-android-manifest.mjs');

function fixture(properties) {
  const dir = mkdtempSync(join(tmpdir(), 'kasirmu-android-manifest-'));
  // resolveAbiKey reads the central-directory entry name as latin1 bytes.
  const apk = join(dir, 'app-arm64-release.apk');
  writeFileSync(
    apk,
    Buffer.from('PK\x03\x04lib/arm64-v8a/libkasirmu_mobile_lib.soPK', 'latin1')
  );
  const props = join(dir, 'tauri.properties');
  writeFileSync(props, properties);
  const out = join(dir, 'latest-android.json');
  return { dir, apk, props, out };
}

function runGenerator(fx, version, extra = []) {
  return spawnSync(
    process.execPath,
    [
      GENERATOR,
      version,
      fx.apk,
      '--tauri-properties', fx.props,
      '--out', fx.out,
      ...extra,
    ],
    { cwd: ROOT, encoding: 'utf8', timeout: 30_000 }
  );
}

describe('generate-android-manifest.mjs — tag version vs APK versionName', () => {
  it('publishes a manifest whose version matches tauri.properties', () => {
    const fx = fixture('tauri.android.versionCode=42\ntauri.android.versionName=0.0.42\n');
    try {
      const r = runGenerator(fx, 'v0.0.42');
      assert.strictEqual(r.status, 0, r.stderr || r.stdout);
      const manifest = JSON.parse(readFileSync(fx.out, 'utf8'));
      assert.strictEqual(manifest.version, '0.0.42');
      assert.strictEqual(manifest.version_code, 42);
    } finally {
      rmSync(fx.dir, { recursive: true, force: true });
    }
  });

  it('refuses a manifest whose version differs from the APK versionName', () => {
    const fx = fixture('tauri.android.versionCode=42\ntauri.android.versionName=0.0.42\n');
    try {
      const r = runGenerator(fx, '0.0.43');
      assert.strictEqual(r.status, 1, r.stdout);
      assert.match(r.stderr, /VERSION MISMATCH/);
      assert.match(r.stderr, /0\.0\.42/);
    } finally {
      rmSync(fx.dir, { recursive: true, force: true });
    }
  });

  it('refuses a properties file with no versionName rather than skipping the check', () => {
    const fx = fixture('tauri.android.versionCode=42\n');
    try {
      const r = runGenerator(fx, '0.0.42');
      assert.strictEqual(r.status, 1, r.stdout);
      assert.match(r.stderr, /no tauri\.android\.versionName/);
    } finally {
      rmSync(fx.dir, { recursive: true, force: true });
    }
  });
});
