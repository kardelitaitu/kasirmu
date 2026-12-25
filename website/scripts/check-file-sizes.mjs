#!/usr/bin/env node
/**
 * File-size ratchet for the website source tree (src/, scripts/,
 * worker.ts, and the admin console JS under public/admin/; generated
 * public/dev/ is excluded).
 *
 * Sixteen files already sit over the 25 KB threshold, so a cliff-edge
 * failure would block everything and be disabled within a week. Instead
 * file-size-baseline.json records each over-threshold file's size and
 * this gate fails only on movement the wrong way: a baselined file
 * growing past its baseline, or a new file crossing the threshold.
 * Shrinking is reported as a stale-baseline warning (regenerate with
 * --update-baseline when convenient), never a failure, so a refactor
 * is not taxed with a churn commit. Promoted from warning-only
 * 2026-12-25.
 * Run: npm run check:sizes [-- --update-baseline]
 */
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const THRESHOLD_BYTES = 25_000;
const BASELINE_PATH = join(ROOT, 'scripts', 'file-size-baseline.json');
const SKIP_DIRS = new Set(['node_modules', 'dist', '.astro']);
const SOURCE_EXT = /\.(ts|tsx|astro|mjs|css|js)$/;

function walk(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!SKIP_DIRS.has(entry.name)) walk(join(dir, entry.name), out);
    } else if (SOURCE_EXT.test(entry.name)) {
      const path = join(dir, entry.name);
      out.push({ path: relative(ROOT, path), bytes: statSync(path).size });
    }
  }
  return out;
}

/**
 * The source files over `threshold`, largest first. Pure so the self-test can
 * grade the ordering and the filter without touching the tree.
 */
/**
 * Whether a website-relative path is in the measured source scope.
 * Pure so the self-test can pin the scope without touching the tree.
 */
export function isMeasuredPath(path) {
  if (path === 'worker.ts') return true;
  if (/^public\/admin\/[^/]+\.js$/.test(path)) return true;
  return /^(src|scripts)\//.test(path) && SOURCE_EXT.test(path);
}

export function classify(files, threshold) {
  return files.filter((f) => f.bytes > threshold).sort((a, b) => b.bytes - a.bytes);
}

/**
 * The ratchet verdict: failures for growth past baseline / new crossings,
 * stale warnings for baselined files that shrank (or vanished). Pure so
 * the self-test can grade it without touching the tree.
 */
export function ratchet(files, baseline, threshold) {
  const failures = [];
  const stale = [];
  const seen = new Set();
  for (const f of files) {
    seen.add(f.path);
    const base = baseline[f.path];
    if (base === undefined) {
      if (f.bytes > threshold) failures.push({ ...f, kind: 'new' });
    } else if (f.bytes > base) {
      failures.push({ ...f, baseline: base, kind: 'grown' });
    } else if (f.bytes < base) {
      stale.push({ ...f, baseline: base });
    }
  }
  for (const [path, base] of Object.entries(baseline)) {
    if (!seen.has(path)) stale.push({ path, bytes: 0, baseline: base });
  }
  return { failures, stale };
}

function selfTest() {
  const files = [
    { path: 'small.ts', bytes: 100 },
    { path: 'large.astro', bytes: 30_000 },
    { path: 'mid.css', bytes: 25_000 },
    { path: 'bigger.mjs', bytes: 40_000 },
  ];
  const rows = [];
  const want = (name, got, expected) =>
    rows.push({ name, ok: JSON.stringify(got) === JSON.stringify(expected), detail: JSON.stringify(got) });
  want('only strictly-over files are named', classify(files, 25_000).map((f) => f.path), ['bigger.mjs', 'large.astro']);
  want('largest first', classify(files, 25_000).map((f) => f.bytes), [40_000, 30_000]);
  want('an all-small tree is silent', classify([{ path: 'a.ts', bytes: 1 }], 25_000), []);
  want('worker.ts is measured', isMeasuredPath('worker.ts'), true);
  want('admin console JS is measured', isMeasuredPath('public/admin/admin.js'), true);
  want('generated public/dev is not measured', isMeasuredPath('public/dev/bundle.js'), false);
  want('src sources stay measured', isMeasuredPath('src/lib/foo.ts'), true);
  want('build output is not measured', isMeasuredPath('dist/chunk.js'), false);
  want('static assets are not measured', isMeasuredPath('public/images/logo.svg'), false);
  const base = { 'big.ts': 40_000, 'shrunk.ts': 40_000 };
  want('baselined file at baseline passes',
    ratchet([{ path: 'big.ts', bytes: 40_000 }], base, 25_000).failures, []);
  want('baselined file growing fails',
    ratchet([{ path: 'big.ts', bytes: 40_001 }], base, 25_000).failures.map((f) => f.kind), ['grown']);
  want('new file crossing threshold fails',
    ratchet([{ path: 'new.ts', bytes: 25_001 }], base, 25_000).failures.map((f) => f.kind), ['new']);
  want('shrinking is stale warning, not failure',
    ratchet([{ path: 'shrunk.ts', bytes: 30_000 }], base, 25_000).failures, []);
  want('shrinking and vanished baselines are reported stale',
    ratchet([{ path: 'shrunk.ts', bytes: 30_000 }], base, 25_000).stale.map((f) => f.path),
    ['shrunk.ts', 'big.ts']);
  want('under-threshold non-baselined passes',
    ratchet([{ path: 'ok.ts', bytes: 25_000 }], base, 25_000).failures, []);
  for (const r of rows) console.log(`  ${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.ok ? '' : ` — ${r.detail}`}`);
  const failed = rows.filter((r) => !r.ok).length;
  console.log(`\ncheck-file-sizes self-test: ${rows.length - failed}/${rows.length} passed`);
  return failed === 0;
}

function collect() {
  return [
    ...walk(join(ROOT, 'src')),
    ...walk(join(ROOT, 'scripts')),
    ...walk(join(ROOT, 'public', 'admin')),
    { path: 'worker.ts', bytes: statSync(join(ROOT, 'worker.ts')).size },
  ].filter((f) => isMeasuredPath(f.path));
}

function main() {
  const candidates = collect();
  const large = classify(candidates, THRESHOLD_BYTES);
  if (process.argv.includes('--update-baseline')) {
    const files = Object.fromEntries(
      [...large].sort((a, b) => a.path.localeCompare(b.path)).map((f) => [f.path, f.bytes]),
    );
    const doc = {
      _note:
        'File-size ratchet baseline: every measured source file over thresholdBytes, ' +
        'at its size when recorded. check-file-sizes.mjs fails if a listed file grows ' +
        'past its baseline or an unlisted file crosses the threshold; shrinking only ' +
        'warns. Regenerate: node scripts/check-file-sizes.mjs --update-baseline',
      thresholdBytes: THRESHOLD_BYTES,
      files,
    };
    writeFileSync(BASELINE_PATH, JSON.stringify(doc, null, 2) + '\n');
    console.log(`check-file-sizes: baseline updated (${large.length} file(s) over ${THRESHOLD_BYTES / 1000} KB)`);
    return;
  }
  if (large.length === 0) {
    console.log(`check-file-sizes: no source file over ${THRESHOLD_BYTES / 1000} KB`);
  } else {
    console.log(`check-file-sizes: ${large.length} file(s) over ${THRESHOLD_BYTES / 1000} KB:`);
    for (const f of large) console.log(`  ${(f.bytes / 1000).toFixed(1)} KB  ${f.path}`);
  }
  if (!existsSync(BASELINE_PATH)) {
    console.log('check-file-sizes: no baseline — run node scripts/check-file-sizes.mjs --update-baseline');
    process.exitCode = 1;
    return;
  }
  const baseline = JSON.parse(readFileSync(BASELINE_PATH, 'utf8')).files ?? {};
  const { failures, stale } = ratchet(candidates, baseline, THRESHOLD_BYTES);
  for (const f of stale) {
    console.log(
      `  stale baseline: ${f.path} now ${(f.bytes / 1000).toFixed(1)} KB < baseline ${(f.baseline / 1000).toFixed(1)} KB (warning; --update-baseline to refresh)`,
    );
  }
  for (const f of failures) {
    console.log(
      f.kind === 'grown'
        ? `  FAIL grown: ${f.path} ${(f.bytes / 1000).toFixed(1)} KB > baseline ${(f.baseline / 1000).toFixed(1)} KB`
        : `  FAIL new: ${f.path} ${(f.bytes / 1000).toFixed(1)} KB crosses ${THRESHOLD_BYTES / 1000} KB with no baseline`,
    );
  }
  if (failures.length > 0) {
    console.log(`check-file-sizes: ${failures.length} ratchet failure(s) — shrink the file, split it, or deliberately re-baseline`);
    process.exitCode = 1;
  }
}

const invokedDirectly = invokedAsMain(process.argv[1], import.meta.url);
if (invokedDirectly && process.argv.includes('--self-test')) process.exitCode = selfTest() ? 0 : 1;
else if (invokedDirectly) main();
