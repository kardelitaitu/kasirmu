#!/usr/bin/env node
/**
 * scripts/__tests__/generate-docs-index.test.mjs
 *
 * Pins the retrieval-index semantics the 2026-12-25 audit found broken:
 * `audited` parsed from pointer filenames (the ADR's date, not an audit
 * date), a 24-heading cap that dropped register entries, and an
 * unanchored lifecycle-token regex (`floor-plan-drag` read as `plan`,
 * `done-plan-*` losing its done-ness).
 *
 * Driven through KASIRMU_DOCS_ROOT against a throwaway tree — the live
 * generator, never a copy of its logic.
 *
 * Run:  node --test scripts/__tests__/generate-docs-index.test.mjs
 */

import { describe, it } from 'node:test';
import assert from 'node:assert';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const GENERATOR = join(dirname(dirname(fileURLToPath(import.meta.url))), 'dev', 'generate-docs-index.mjs');

function makeTree() {
  const root = mkdtempSync(join(tmpdir(), 'docs-index-'));
  for (const d of ['docs/decisions', 'docs/records/audits', 'docs/plans/_done', 'docs/guides']) {
    mkdirSync(join(root, d), { recursive: true });
  }
  // Pointer claim: audited must come from the stamp target, not the
  // 2026-01-15 date inside the pointer filename.
  writeFileSync(join(root, 'docs/decisions/2026-01-15-adr1-probe.md'), [
    '---', 'num: 1', 'area: probe', 'title: ADR #1: Probe', 'status: Implemented', '---', '',
    '<!-- Audited — full stamp history: docs/records/audits/decisions-2026-01-15-adr1-probe-audit-stamps.md -->',
    '', '# ADR #1: Probe', '',
  ].join('\n'));
  writeFileSync(join(root, 'docs/records/audits/decisions-2026-01-15-adr1-probe-audit-stamps.md'), [
    '# Stamp history', '',
    '<!-- Audit stamp: 2026-09-29 · docs-auditor · first -->', '',
    '<!-- Audit stamp: 2026-10-11 · docs-auditor · newest -->', '',
  ].join('\n'));
  // Register with more than 24 H2s: none may be dropped.
  const register = ['# Register', ''];
  for (let i = 1; i <= 40; i++) register.push(`## Entry ${i}`, '', 'body', '');
  writeFileSync(join(root, 'docs/guides/register.md'), register.join('\n'));
  // Token anchoring.
  writeFileSync(join(root, 'docs/plans/_done/done-plan-probe.md'), '# Done plan\n');
  writeFileSync(join(root, 'docs/guides/floor-plan-drag.md'), '# Floor plan drag\n');
  // Keyword probe: body-only terms, heading terms, stopwords, hashes,
  // fenced code, comments, tf threshold, plural merging.
  writeFileSync(join(root, 'docs/guides/keyworded.md'), [
    '# Keyworded floors', '',
    'The coverage floor and floors bind. Coverage coverage coverage.',
    'A bluetooth printer pairs; bluetooth again. Singleton zebra.',
    'The the the and and of of. Hash e3e5fcf54 e3e5fcf54.',
    '', '```', 'fencedterm fencedterm', '```', '',
    '<!-- commentterm commentterm -->', '',
  ].join('\n'));
  // H3 probe: claims sub-sections indexed, records H3s not (mass).
  writeFileSync(join(root, 'docs/guides/subsectioned.md'), [
    '# Subsectioned', '', '## Top', '', '### Deep claim heading', '', '#### Deeper claim heading', '', 'body', '',
  ].join('\n'));
  writeFileSync(join(root, 'docs/records/audits/subsectioned-record.md'), [
    '# Record', '', '## Top', '', '### Deep record heading', '', 'body', '',
  ].join('\n'));
  // Long claims doc: length-scaled K must surface terms past rank 32.
  const longTerms = [];
  for (let i = 0; i < 40; i++) longTerms.push('kwterm' + String.fromCharCode(97 + Math.floor(i / 26)) + String.fromCharCode(97 + (i % 26)));
  const longDoc = ['# Longdoc', ''];
  for (const w of longTerms) longDoc.push(`${w} ${w}.`);
  while (longDoc.length < 1600) longDoc.push('filler line about registers and terminals.');
  writeFileSync(join(root, 'docs/guides/longdoc.md'), longDoc.join('\n'));
  // Synonym probe: licence/refund in body must pull their mates.
  writeFileSync(join(root, 'docs/guides/synonymed.md'), [
    '# Synonymed', '', 'The licence licence and refund refund paths.', '',
  ].join('\n'));
  // Footer-only audit evidence.
  // Must-index probe: curated domain terms at tf=1 / below K, version token.
  writeFileSync(join(root, 'docs/guides/mustindexed.md'), [
    '# Mustindexed', '',
    'Pause the subscription. The envelope v2 format. Specta dispatch.',
    'Filler filler filler filler filler filler filler filler.',
    '',
  ].join('\n'));
  writeFileSync(join(root, 'docs/guides/footered.md'),
    '# Footered\n\n> last audited 29-09-26 by docs-auditor\n');
  return root;
}

function generate(root) {
  const r = spawnSync('node', [GENERATOR], {
    env: { ...process.env, KASIRMU_DOCS_ROOT: root }, encoding: 'utf8',
  });
  assert.equal(r.status, 0, r.stderr);
  return JSON.parse(readFileSync(join(root, 'docs/index.json'), 'utf8'));
}

function runCli(root, args) {
  return spawnSync('node', [GENERATOR, ...args], {
    env: { ...process.env, KASIRMU_DOCS_ROOT: root }, encoding: 'utf8',
  });
}

describe('generate-docs-index', () => {
  it('derives audited from stamp evidence, never the pointer filename', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const adr = idx.docs.find((d) => d.path.endsWith('adr1-probe.md'));
      assert.equal(adr.audited, '2026-10-11');
      const footered = idx.docs.find((d) => d.path.endsWith('footered.md'));
      assert.equal(footered.audited, '2026-09-29');
      const register = idx.docs.find((d) => d.path.endsWith('register.md'));
      assert.equal(register.audited, undefined);
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('indexes every H2, past the old 24-heading cap', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const register = idx.docs.find((d) => d.path.endsWith('register.md'));
      assert.equal(register.headings.length, 41);
      assert.equal(register.headings[40], 'Entry 40');
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('extracts novel body keywords: no heading terms, stopwords, hashes, code or comments', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const kw = idx.docs.find((d) => d.path.endsWith('keyworded.md')).keywords;
      assert.equal(typeof kw, 'string');
      const terms = kw.split(' ');
      assert.ok(terms.includes('coverage'), kw);
      assert.ok(terms.includes('bluetooth'), kw);
      assert.ok(!terms.includes('floors') && !terms.includes('floor'), 'heading term excluded: ' + kw);
      assert.ok(!terms.includes('keyworded'), 'title term excluded: ' + kw);
      assert.ok(!terms.includes('zebra'), 'tf=1 excluded: ' + kw);
      assert.ok(!terms.includes('the') && !terms.includes('and'), 'stopwords excluded: ' + kw);
      assert.ok(!terms.some((x) => x.includes('e3e5')), 'hash excluded: ' + kw);
      assert.ok(!terms.includes('fencedterm') && !terms.includes('commentterm'), kw);
      assert.deepEqual(terms, [...terms].sort(), 'alpha-sorted for stable diffs');
      const generated = idx.docs.find((d) => d.class === 'generated');
      if (generated) assert.equal(generated.keywords, undefined);
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('indexes H3 sub-sections for claims only, not records mass', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const claim = idx.docs.find((d) => d.path.endsWith('guides/subsectioned.md'));
      assert.ok(claim.headings.includes('Deep claim heading'), JSON.stringify(claim.headings));
      assert.ok(claim.headings.includes('Deeper claim heading'), 'claims H4 indexed: ' + JSON.stringify(claim.headings));
      const record = idx.docs.find((d) => d.path.endsWith('subsectioned-record.md'));
      assert.ok(!record.headings.includes('Deep record heading'), JSON.stringify(record.headings));
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('bakes curated synonym mates into keywords', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const kw = idx.docs.find((d) => d.path.endsWith('synonymed.md')).keywords;
      const terms = kw.split(' ');
      for (const mate of ['license', 'lisensi', 'retur']) {
        assert.ok(terms.includes(mate), mate + ' missing: ' + kw);
      }
      assert.deepEqual(terms, [...terms].sort(), 'alpha-sorted for stable diffs');
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('scales claims keyword K with document length', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const kw = idx.docs.find((d) => d.path.endsWith('longdoc.md')).keywords;
      const terms = kw.split(' ');
      assert.ok(terms.length > 32, 'long doc K>32: ' + terms.length);
      assert.ok(terms.includes('kwtermbn'), 'rank-40 term present: ' + kw);
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('must-indexes curated domain terms below K/tf and version tokens', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      const kw = idx.docs.find((d) => d.path.endsWith('mustindexed.md')).keywords;
      const terms = kw.split(' ');
      for (const term of ['pause', 'jeda', 'envelope', 'amplop', 'v2', 'specta']) {
        assert.ok(terms.includes(term), term + ' missing: ' + kw);
      }
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('anchors the lifecycle token to the filename prefix', () => {
    const root = makeTree();
    try {
      const idx = generate(root);
      assert.equal(idx.docs.find((d) => d.path.endsWith('done-plan-probe.md')).token, 'done-plan');
      assert.equal(idx.docs.find((d) => d.path.endsWith('floor-plan-drag.md')).token, undefined);
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  // The --check drift guard is the gate (check.sh "docs index freshness",
  // CI, pre-commit), yet until now this suite only ever drove write mode:
  // nothing proved --check can FAIL, so a comparison that always passed
  // would have shipped green. Both directions, plus the missing-index
  // case, are pinned here against the throwaway tree.
  it('--check passes on a freshly generated index', () => {
    const root = makeTree();
    try {
      generate(root);
      const r = runCli(root, ['--check']);
      assert.equal(r.status, 0, r.stderr);
      assert.match(r.stdout, /docs\/index\.json current/);
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('--check fails on a stale (hand-edited) index and does not rewrite it', () => {
    const root = makeTree();
    try {
      generate(root);
      const indexPath = join(root, 'docs/index.json');
      writeFileSync(indexPath, '{"tampered": true}\n');
      const r = runCli(root, ['--check']);
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.match(r.stderr, /docs\/index\.json is stale/);
      assert.equal(readFileSync(indexPath, 'utf8'), '{"tampered": true}\n',
        '--check must report drift, never repair it as a side effect');
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('--check fails when the index is missing and does not create it', () => {
    const root = makeTree();
    try {
      generate(root);
      const indexPath = join(root, 'docs/index.json');
      rmSync(indexPath);
      const r = runCli(root, ['--check']);
      assert.equal(r.status, 1, r.stdout + r.stderr);
      assert.match(r.stderr, /docs\/index\.json is stale/);
      assert.equal(existsSync(indexPath), false, '--check must not create the index');
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  it('refuses an unknown argument instead of rewriting the index', () => {
    const root = makeTree();
    try {
      generate(root);
      const indexPath = join(root, 'docs/index.json');
      const before = readFileSync(indexPath, 'utf8');
      // A typo'd flag (--chek) used to fall through to write mode and
      // silently regenerate the index -- the exact opposite of refusing.
      for (const args of [['--chek'], ['--bogus'], ['--check', 'extra']]) {
        const r = runCli(root, args);
        assert.equal(r.status, 2, args.join(' ') + ': ' + r.stdout + r.stderr);
        assert.match(r.stderr, /unknown argument/);
        assert.equal(readFileSync(indexPath, 'utf8'), before,
          'refused run must not modify the index: ' + args.join(' '));
      }
    } finally { rmSync(root, { recursive: true, force: true }); }
  });
});
