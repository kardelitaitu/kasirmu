#!/usr/bin/env node
/**
 * Soft performance budget for the built site (warning only, always exit 0).
 *
 * Budgets are set from the 2026-12-24 measurements with headroom, so design
 * work can grow pages a little without noise, but a regression like
 * re-inlining global CSS into every page (+14.6 KB gzip each) trips it.
 * Requires a build first: npm run build && npm run check:budgets
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const DIST = join(ROOT, 'dist');
const BUDGETS = [
  { label: 'homepage HTML gzip', pattern: /^(id|en)\/index\.html$/, max: 25_000 },
  { label: 'any HTML gzip', pattern: /\.html$/, max: 40_000 },
  { label: 'stylesheet gzip', pattern: /\.css$/, max: 20_000 },
];

if (!existsSync(DIST)) {
  console.log('check-budgets: no dist/ yet — run npm run build first (warning only)');
  process.exit(0);
}

function walk(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) walk(path, out);
    else out.push(path);
  }
  return out;
}

let warnings = 0;
for (const path of walk(DIST)) {
  const rel = relative(DIST, path);
  for (const budget of BUDGETS) {
    if (!budget.pattern.test(rel)) continue;
    const gzip = gzipSync(readFileSync(path)).length;
    if (gzip > budget.max) {
      warnings += 1;
      console.log(`  over budget: ${rel} ${(gzip / 1000).toFixed(1)} KB gzip > ${budget.max / 1000} KB (${budget.label})`);
    }
  }
}
console.log(warnings === 0
  ? 'check-budgets: all pages within budget'
  : `check-budgets: ${warnings} warning(s), see above (warning only)`);
