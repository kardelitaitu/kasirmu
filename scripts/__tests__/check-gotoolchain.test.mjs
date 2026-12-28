#!/usr/bin/env node
/**
 * scripts/__tests__/check-gotoolchain.test.mjs
 *
 * Pin for the GOTOOLCHAIN derivation in scripts/check.sh. go.mod may
 * declare only major.minor ("go 1.27"), but GOTOOLCHAIN takes a full
 * release name: "go1.27" is not one and the go command refuses it, so
 * the derivation must append the .0 patch, keep a declared patch, and
 * let a go.mod toolchain line (already a full release name) win.
 *
 * The awk program is extracted from check.sh itself rather than copied
 * here, so this test grades the live derivation and fails if the line
 * is reworded away -- a copy would keep passing over a broken original.
 *
 * Run:  node --test scripts/__tests__/check-gotoolchain.test.mjs
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const checkSh = readFileSync(join(root, 'scripts', 'check.sh'), 'utf8');

function derivationProgram() {
  const line = checkSh.split('\n').find((l) => l.includes('GO_PINNED="$(awk '));
  assert.ok(line, 'check.sh must derive GO_PINNED with awk');
  const m = line.match(/awk '([^']+)' apps\/license-server\/go\.mod/);
  assert.ok(m, 'GO_PINNED derivation must run awk over apps/license-server/go.mod');
  return m[1];
}

function derive(goMod, t) {
  const run = spawnSync('awk', [derivationProgram()], {
    input: goMod, encoding: 'utf8',
  });
  if (run.error && run.error.code === 'ENOENT') {
    t.skip('awk not available on this host');
    return null;
  }
  assert.equal(run.status, 0, run.stderr);
  return run.stdout.trim();
}

test('bare major.minor gains its .0 patch', (t) => {
  assert.equal(derive('module x\n\ngo 1.27\n', t), 'go1.27.0');
});

test('declared patch is kept', (t) => {
  assert.equal(derive('module x\n\ngo 1.25.0\n', t), 'go1.25.0');
});

test('toolchain line wins over the go directive', (t) => {
  assert.equal(
    derive('module x\n\ngo 1.27\n\ntoolchain go1.27.4\n', t), 'go1.27.4');
});

test('the live go.mod derives a full release name', (t) => {
  const goMod = readFileSync(
    join(root, 'apps', 'license-server', 'go.mod'), 'utf8');
  const derived = derive(goMod, t);
  if (derived === null) return;
  assert.match(derived, /^go[0-9]+\.[0-9]+\.[0-9]+$/,
    `GOTOOLCHAIN=${derived} is not a full release name`);
});
