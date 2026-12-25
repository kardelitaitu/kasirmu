#!/usr/bin/env node
/**
 * Performance budget for the built site — a failing gate (exit 1 on breach).
 *
 * Budgets are set from the 2026-12-24 measurements with headroom, so design
 * work can grow pages a little without noise, but a regression like
 * re-inlining global CSS into every page (+14.6 KB gzip each) trips it.
 * Promoted from warning-only 2026-12-25 once every page sat within budget
 * on a fresh build. A missing dist/ also fails: a gate that cannot grade
 * must not report a pass.
 * Requires a build first: npm run build && npm run check:budgets
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const DIST = join(ROOT, 'dist');
const BUDGETS = [
  { label: 'homepage HTML gzip', pattern: /^(id|en)\/index\.html$/, max: 25_000 },
  { label: 'any HTML gzip', pattern: /\.html$/, max: 40_000 },
  { label: 'stylesheet gzip', pattern: /\.css$/, max: 20_000 },
];

/**
 * The budget verdict for a set of built files: one row per over-budget pair.
 * Pure so the self-test can grade it without a build on disk.
 */
export function evaluate(entries, budgets) {
  const violations = [];
  for (const { rel, gzip } of entries) {
    for (const budget of budgets) {
      if (!budget.pattern.test(rel)) continue;
      if (gzip > budget.max) violations.push({ rel, gzip, budget: budget.label, max: budget.max });
    }
  }
  return violations;
}

/** Exit code for a verdict: any breach fails the gate. Pure for the self-test. */
export function exitCodeFor(violations) {
  return violations.length === 0 ? 0 : 1;
}

function selfTest() {
  const budgets = [
    { label: 'html', pattern: /\.html$/, max: 100 },
    { label: 'css', pattern: /\.css$/, max: 50 },
  ];
  const rows = [];
  const want = (name, got, expected) =>
    rows.push({ name, ok: JSON.stringify(got) === JSON.stringify(expected), detail: JSON.stringify(got) });
  want('under budget passes', evaluate([{ rel: 'a.html', gzip: 90 }, { rel: 'b.css', gzip: 40 }], budgets), []);
  want(
    'an over-budget page is named with its class',
    evaluate([{ rel: 'a.html', gzip: 101 }], budgets).map((v) => [v.rel, v.budget]),
    [['a.html', 'html']],
  );
  want(
    'both classes can trip in one pass',
    evaluate([{ rel: 'a.html', gzip: 101 }, { rel: 'b.css', gzip: 51 }], budgets).length,
    2,
  );
  want('a path no budget names is untouched', evaluate([{ rel: 'x.js', gzip: 999 }], budgets), []);
  want('no violations exits 0', exitCodeFor([]), 0);
  want('a breach exits 1 (failing gate)', exitCodeFor([{ rel: 'a.html' }]), 1);
  for (const r of rows) console.log(`  ${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.ok ? '' : ` — ${r.detail}`}`);
  const failed = rows.filter((r) => !r.ok).length;
  console.log(`\ncheck-budgets self-test: ${rows.length - failed}/${rows.length} passed`);
  return failed === 0;
}

function walk(dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(path));
    else if (entry.isFile()) out.push(path);
  }
  return out;
}

function main() {
  if (!existsSync(DIST)) {
    console.log('check-budgets: no dist/ yet — run npm run build first');
    process.exitCode = 1;
    return;
  }
  const entries = walk(DIST).map((path) => ({ rel: relative(DIST, path), gzip: gzipSync(readFileSync(path)).length }));
  const violations = evaluate(entries, BUDGETS);
  for (const v of violations) {
    console.log(
      `  over budget: ${v.rel} ${(v.gzip / 1000).toFixed(1)} KB gzip > ${v.max / 1000} KB (${v.budget})`,
    );
  }
  console.log(
    violations.length === 0
      ? 'check-budgets: all pages within budget'
      : `check-budgets: ${violations.length} budget breach(es), see above`,
  );
  process.exitCode = exitCodeFor(violations);
}

const invokedDirectly = invokedAsMain(process.argv[1], import.meta.url);
if (invokedDirectly && process.argv.includes('--self-test')) process.exitCode = selfTest() ? 0 : 1;
else if (invokedDirectly) main();
