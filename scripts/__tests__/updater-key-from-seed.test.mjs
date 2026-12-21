#!/usr/bin/env node
/**
 * scripts/__tests__/updater-key-from-seed.test.mjs
 *
 * Drives the live scripts/release/updater-key-from-seed.py against a throwaway
 * keypair fixture and checks the two facts the release build depends on:
 *
 *   1. A seed that derives the committed pubkey writes a signing key.
 *   2. A seed that does NOT derive the committed pubkey is refused (exit 1,
 *      no key file written) instead of building a box that tauri-cli signs
 *      with using the committed keyid but minisign-verify rejects.
 *
 * The second fact is the defect this test guards: the rsign box stores
 * `seed || pubkey`, with pubkey copied from the committed file, so a wrong
 * seed produced a structurally valid box and only failed at publish
 * (--verify-pubkey) on the first platform to finish building.
 *
 * Run:  node --test scripts/__tests__/updater-key-from-seed.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { pythonInterpreter } from '../python-interpreter.mjs';
import { buildMinisignPubkey, testKeypair } from '../updater-crypto.mjs';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..', '..');
const WRAPPER = join(ROOT, 'scripts', 'release', 'updater-key-from-seed.py');

// Cheap scrypt params (--opslimit/--memlimit) so the fixture does not spend
// real release-key cost; the wrapper's own self-test exercises the defaults.
const FAST = ['--opslimit', '32768', '--memlimit', '16777216'];

function fixture() {
  const dir = mkdtempSync(join(tmpdir(), 'kasirmu-updater-key-'));
  const kp = testKeypair();
  const pubkey = buildMinisignPubkey(kp.raw, kp.keyid);
  const pubFile = join(dir, 'kasirmu-updater.key.pub');
  const confFile = join(dir, 'tauri.conf.json');
  const outFile = join(dir, 'tauri-updater.key');
  writeFileSync(pubFile, pubkey);
  writeFileSync(confFile, JSON.stringify({ plugins: { updater: { pubkey } } }));
  return { dir, kp, pubFile, confFile, outFile };
}

function runWrapper(fx, seedHex, extraArgs = []) {
  return spawnSync(
    pythonInterpreter(),
    [
      WRAPPER,
      '--pubkey-file', fx.pubFile,
      '--tauri-conf', fx.confFile,
      '--out', fx.outFile,
      ...FAST,
      ...extraArgs,
    ],
    {
      cwd: fx.dir,
      encoding: 'utf8',
      env: { ...process.env, UPDATER_PRIVATE_KEY: seedHex },
      timeout: 30_000,
    }
  );
}

describe('updater-key-from-seed.py — seed and pubkey must belong to one keypair', () => {
  it('writes the signing key when the seed derives the committed pubkey', () => {
    const fx = fixture();
    try {
      const r = runWrapper(fx, fx.kp.seed.toString('hex'));
      assert.strictEqual(r.status, 0, r.stderr || r.stdout);
      assert.ok(existsSync(fx.outFile), 'expected the key file to be written');
      const box = readFileSync(fx.outFile, 'utf8').trim();
      assert.match(box, /^[A-Za-z0-9+/=]+$/, 'key file must be base64');
      const inner = Buffer.from(box, 'base64').toString('utf8');
      assert.match(inner, /^untrusted comment: rsign encrypted secret key\n/);
      assert.match(r.stderr, /wrote Tauri signing key for keyid/);
    } finally {
      rmSync(fx.dir, { recursive: true, force: true });
    }
  });

  it('refuses a seed that derives a different pubkey, writing no key file', () => {
    const fx = fixture();
    try {
      const wrongSeed = Buffer.alloc(32, 0x24).toString('hex');
      const r = runWrapper(fx, wrongSeed);
      assert.strictEqual(r.status, 1, r.stderr || r.stdout);
      assert.match(r.stderr, /derives a different public key/);
      assert.ok(!existsSync(fx.outFile), 'a mismatched seed must not write a key file');
    } finally {
      rmSync(fx.dir, { recursive: true, force: true });
    }
  });

  it('refuses a pubkey file that disagrees with tauri.conf.json', () => {
    const fx = fixture();
    try {
      writeFileSync(
        fx.confFile,
        JSON.stringify({ plugins: { updater: { pubkey: buildMinisignPubkey(Buffer.alloc(32, 7), fx.kp.keyid) } } })
      );
      const r = runWrapper(fx, fx.kp.seed.toString('hex'));
      assert.strictEqual(r.status, 1, r.stderr || r.stdout);
      assert.match(r.stderr, /does not match the committed plugins\.updater\.pubkey/);
      assert.ok(!existsSync(fx.outFile), 'a pubkey mismatch must not write a key file');
    } finally {
      rmSync(fx.dir, { recursive: true, force: true });
    }
  });
});
