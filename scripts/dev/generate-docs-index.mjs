#!/usr/bin/env node
// Generate docs/index.json — the machine-readable retrieval index over the
// documentation tree. Agents search this before grepping 875 markdown files.
//
// Deterministic: sorted paths, stable key order, no timestamps. `--check`
// exits 1 when the committed index differs from a fresh generation, so CI
// can gate drift the same way generate-records-index.mjs does.
import { readFileSync, writeFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const docsDir = join(root, 'docs');
const outPath = join(docsDir, 'index.json');

const CLAIM_DIRS = new Set(['architecture', 'guides', 'operations', 'security', 'legal', 'decisions']);
const GENERATED = new Set(['docs/records/README.md', 'docs/architecture/codebase-map.md', 'docs/index.json']);

function classify(rel) {
  if (GENERATED.has(rel) || rel.startsWith('docs/src/')) return 'generated';
  const parts = rel.split('/');
  const top = parts[1];
  if (CLAIM_DIRS.has(top) || rel === 'docs/README.md') return 'claims';
  if (top === 'plans' || top === 'specs') return 'in-flight';
  if (top === 'records' || top === 'archived') return 'records';
  return 'claims';
}

function walk(dir) {
  const out = [];
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...walk(p));
    else if (name.endsWith('.md')) out.push(p);
  }
  return out;
}

function parseDoc(rel, text) {
  const lines = text.split('\n');
  const headings = [];
  let title = null;
  let inFence = false;
  for (const line of lines) {
    if (line.startsWith('```')) inFence = !inFence;
    if (inFence) continue;
    const m = line.match(/^(#{1,2})\s+(.+?)\s*$/);
    if (m) {
      const heading = m[2].replace(/[`*_]/g, '').trim();
      if (m[1] === '#') {
        if (!title) title = heading;
        headings.push(heading);
      } else if (headings.length < 24) {
        headings.push(heading);
      }
    }
  }
  if (!title) title = rel.split('/').pop().replace(/\.md$/, '').replace(/[-_]/g, ' ');
  const audit = text.match(/audit(?:ed)?[^0-9]{0,24}(20\d\d-\d\d-\d\d)/i);
  const entry = {
    path: rel,
    class: classify(rel),
    title,
    lines: lines.length,
    headings,
  };
  if (audit) entry.audited = audit[1];
  const token = rel.match(/(done-todo-|todo-|plan-|prd-)/);
  if (token) entry.token = token[1].replace(/-$/, '');
  return entry;
}

const docs = walk(docsDir)
  .map((p) => relative(root, p).split('\\').join('/'))
  .sort()
  .map((rel) => parseDoc(rel, readFileSync(join(root, rel), 'utf8')));

const index = {
  _generated_by: 'scripts/dev/generate-docs-index.mjs',
  _note: 'GENERATED — never hand-edit. Regenerate: node scripts/dev/generate-docs-index.mjs',
  count: docs.length,
  docs,
};
const rendered = JSON.stringify(index, null, 1) + '\n';

if (process.argv.includes('--check')) {
  let current = '';
  try { current = readFileSync(outPath, 'utf8'); } catch { /* missing */ }
  if (current !== rendered) {
    console.error('docs/index.json is stale — run: node scripts/dev/generate-docs-index.mjs');
    process.exit(1);
  }
  console.log(`docs/index.json current (${docs.length} docs)`);
} else {
  writeFileSync(outPath, rendered);
  console.log(`wrote docs/index.json (${docs.length} docs)`);
}
