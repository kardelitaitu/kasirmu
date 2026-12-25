#!/usr/bin/env node
/**
 * Soft file-size warning for the website source tree (src/, scripts/,
 * worker.ts, and the admin console JS under public/admin/; generated
 * public/dev/ is excluded).
 *
 * Large files are refactor candidates, not build failures: this script
 * always exits 0 and only prints the files over the threshold, largest
 * first, so growth is visible in check output without blocking work.
 * Run: npm run check:sizes
 */
import { readdirSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const THRESHOLD_BYTES = 25_000;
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
  for (const r of rows) console.log(`  ${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.ok ? '' : ` — ${r.detail}`}`);
  const failed = rows.filter((r) => !r.ok).length;
  console.log(`\ncheck-file-sizes self-test: ${rows.length - failed}/${rows.length} passed`);
  return failed === 0;
}

function main() {
  const candidates = [
    ...walk(join(ROOT, 'src')),
    ...walk(join(ROOT, 'scripts')),
    ...walk(join(ROOT, 'public', 'admin')),
    { path: 'worker.ts', bytes: statSync(join(ROOT, 'worker.ts')).size },
  ].filter((f) => isMeasuredPath(f.path));
  const large = classify(candidates, THRESHOLD_BYTES);
  if (large.length === 0) {
    console.log(`check-file-sizes: no source file over ${THRESHOLD_BYTES / 1000} KB`);
    return;
  }
  console.log(`check-file-sizes: ${large.length} file(s) over ${THRESHOLD_BYTES / 1000} KB (warning only):`);
  for (const f of large) console.log(`  ${(f.bytes / 1000).toFixed(1)} KB  ${f.path}`);
}

const invokedDirectly = invokedAsMain(process.argv[1], import.meta.url);
if (invokedDirectly && process.argv.includes('--self-test')) process.exitCode = selfTest() ? 0 : 1;
else if (invokedDirectly) main();
