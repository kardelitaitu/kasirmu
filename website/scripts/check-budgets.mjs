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
  // Per-file JS ceiling: react-dom is 64.6 KB gzip today; a new chunk
  // heavier than that is a deliberate decision, not an accident.
  { label: 'JS chunk gzip', pattern: /\.js$/, max: 70_000 },
  // Brand/logo assets: the Android wordmark SVG gzipped to 32 KB at a
  // 120 CSS px display size before the 360px WebP raster (5 KB). Any
  // _astro image over this is an unoptimized asset, not a design need.
  { label: 'image asset gzip', pattern: /^_astro\/.*\.(svg|webp|png|jpg|jpeg|avif)$/, max: 12_000 },
];

// Per-page JS totals (sum of referenced _astro chunks, gzip): marketing
// pages ship no React (~8 KB), island pages 78-88 KB. The homepage row
// is what trips if React ever lands on it.
// Initial transitive JS closure ceilings (KB gzip, measured 2026-12-25
// + ~2 KB headroom): HTML-referenced chunks plus everything they statically
// import. This is the chunk-capture guard: astro.config codeSplitting
// groups are brittle — a new shared import in a deferred account section
// can recapture it (or React) into the initial closure of pricing/login,
// which the per-page referenced-chunk budgets above cannot see because the
// captured chunk arrives via static import, not an HTML reference.
const CLOSURE_BUDGETS = [
  { label: 'account closure gzip', pattern: /^(id|en)\/account\/index\.html$/, max: 90_000 },
  { label: 'pricing closure gzip', pattern: /^(id|en)\/pricing\/index\.html$/, max: 87_000 },
  { label: 'login closure gzip', pattern: /^(id|en)\/login\/index\.html$/, max: 89_000 },
  { label: 'signup closure gzip', pattern: /^(id|en)\/signup\/index\.html$/, max: 89_000 },
  { label: 'docs closure gzip', pattern: /^(id|en)\/docs\/index\.html$/, max: 13_000 },
  { label: 'homepage closure gzip', pattern: /^(id|en)\/index\.html$/, max: 12_000 },
  { label: 'download closure gzip', pattern: /^(id|en)\/download\/index\.html$/, max: 12_000 },
];
// The deferred account chunk must never be in ANY page's initial closure.
const DEFERRED_CHUNK = /^_astro\/account-deferred\.[\w-]+\.js$/;

const PAGE_JS_BUDGETS = [
  { label: 'homepage JS gzip', pattern: /^(id|en)\/index\.html$/, max: 15_000 },
  { label: 'any page JS gzip', pattern: /\.html$/, max: 95_000 },
];

/**
 * Referenced _astro JS chunks per HTML page: rel -> [chunk rels].
 * Pure so the self-test can grade it without a build on disk.
 */
export function pageJsRefs(htmlByRel) {
  const out = {};
  for (const [rel, html] of Object.entries(htmlByRel)) {
    const refs = new Set();
    // Quoted or unquoted, any case/spacing: the double-quote-only form
    // let a single-quoted or queried chunk escape every page budget and
    // the missing-chunk verdict alike. Absolute refs count only on the
    // own host; a foreign /_astro/ path is not a dist chunk.
    const re = /(?<![-\w])(?:src|href|component-url|renderer-url)\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))/gi;
    for (const m of html.matchAll(re)) {
      const value = (m[1] ?? m[2] ?? m[3] ?? '').trim();
      if (/^(?:https?:)?\/\//i.test(value)) {
        let host = '';
        try { host = new URL(value.startsWith('//') ? `https:${value}` : value).hostname.toLowerCase().replace(/\.$/, ''); } catch { continue; }
        if (host !== 'kasir.mu' && host !== 'www.kasir.mu') continue;
      }
      const chunk = /(?:^|\/)(_astro\/[^\s"'?#]+\.js)(?:[?#]|$)/.exec(value)?.[1];
      if (chunk) refs.add(chunk);
    }
    out[rel] = [...refs];
  }
  return out;
}

/** Page JS verdicts: one row per over-budget page/class pair. Pure. */
export function evaluatePageJs(htmlByRel, gzipByRel, budgets) {
  const violations = [];
  for (const [rel, refs] of Object.entries(pageJsRefs(htmlByRel))) {
    // A referenced chunk absent from dist is a broken page, not 0 bytes:
    // ?? 0 let a missing seed shrink every total and pass.
    for (const ref of refs) {
      if (!(ref in gzipByRel)) violations.push({ rel, gzip: 0, budget: `missing chunk ${ref}`, max: 0 });
    }
    const gzip = refs.reduce((sum, ref) => sum + (gzipByRel[ref] ?? 0), 0);
    for (const budget of budgets) {
      if (!budget.pattern.test(rel)) continue;
      if (gzip > budget.max) violations.push({ rel, gzip, budget: budget.label, max: budget.max });
    }
  }
  return violations;
}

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

/** Static (non-dynamic) chunk imports of one chunk's source. Pure. */
export function staticImports(source) {
  const out = new Set();
  // Static only: `import(` is the deferred path and stays excluded.
  // Absolute /_astro/ and queried specifiers resolve to the same chunk;
  // the ./-only form let either shape escape the closure ceiling.
  const re = /(?:from\s*|import\s*(?!\())(?:\/\*[\s\S]*?\*\/\s*)?["']([^"']+)["']/g;
  for (const m of source.matchAll(re)) {
    const spec = m[1].split(/[?#]/)[0];
    if (!spec.endsWith('.js')) continue;
    if (spec.startsWith('./')) out.add(`_astro/${spec.slice(2)}`);
    else if (spec.startsWith('/_astro/')) out.add(spec.slice(1));
    else if (spec.startsWith('../_astro/')) out.add(spec.slice(3));
    else if (spec.startsWith('../')) out.add(spec.slice(3));
  }
  return [...out];
}

/**
 * Initial transitive closure per page: HTML seeds + static-import graph.
 * Dynamic import() is deliberately excluded — that is the deferred path.
 * Pure: chunkSources maps chunk rel -> source text.
 */
export function transitiveClosures(htmlByRel, chunkSources) {
  const graph = Object.fromEntries(
    Object.entries(chunkSources).map(([rel, src]) => [rel, staticImports(src)]),
  );
  const out = {};
  for (const [rel, seeds] of Object.entries(pageJsRefs(htmlByRel))) {
    const seen = new Set();
    const stack = [...seeds];
    while (stack.length) {
      const chunk = stack.pop();
      if (seen.has(chunk)) continue;
      seen.add(chunk); // missing chunks stay in closure so verdicts name them
      if (chunk in graph) stack.push(...graph[chunk]);
    }
    out[rel] = [...seen];
  }
  return out;
}

/** Closure verdicts: ceiling breaches + deferred-chunk capture. Pure. */
export function evaluateClosures(htmlByRel, chunkSources, gzipByRel, budgets = CLOSURE_BUDGETS) {
  const violations = [];
  for (const [rel, closure] of Object.entries(transitiveClosures(htmlByRel, chunkSources))) {
    for (const chunk of closure) {
      if (!(chunk in chunkSources) || !(chunk in gzipByRel)) {
        violations.push({ rel, gzip: 0, budget: `missing chunk ${chunk}`, max: 0 });
      }
    }
    const captured = closure.filter((chunk) => DEFERRED_CHUNK.test(chunk));
    for (const chunk of captured) {
      violations.push({ rel, gzip: gzipByRel[chunk] ?? 0, budget: 'deferred chunk captured', max: 0 });
    }
    const gzip = closure.reduce((sum, chunk) => sum + (gzipByRel[chunk] ?? 0), 0);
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
  const pageBudgets = [
    { label: 'home js', pattern: /^en\/index\.html$/, max: 15 },
    { label: 'page js', pattern: /\.html$/, max: 95 },
  ];
  const html = {
    'en/index.html': '<script src="/_astro/a.js"></script><link href="/_astro/a.js">',
    'en/pricing/index.html': '<script src="/_astro/a.js"></script><script src="/_astro/b.js"></script>',
  };
  want('page JS refs dedupe per page', pageJsRefs(html)['en/index.html'], ['_astro/a.js']);
  want(
    'homepage JS over budget is named',
    evaluatePageJs(html, { '_astro/a.js': 20, '_astro/b.js': 10 }, pageBudgets).map((v) => [v.rel, v.budget]),
    [['en/index.html', 'home js']],
  );
  want(
    'island page within page JS budget passes',
    evaluatePageJs(html, { '_astro/a.js': 60, '_astro/b.js': 30 }, pageBudgets).filter(
      (v) => v.rel.includes('pricing'),
    ),
    [],
  );
  const chunkSources = {
    '_astro/a.js': 'import "./b.js"; const x = () => import("./account-deferred.HASH.js");',
    '_astro/b.js': 'export const b = 1;',
    '_astro/account-deferred.HASH.js': 'export const d = 1;',
    '_astro/c.js': 'import { d } from "./account-deferred.HASH.js";',
  };
  want('static imports exclude dynamic import()', staticImports(chunkSources['_astro/a.js']), ['_astro/b.js']);
  want(
    'closure follows static graph only',
    transitiveClosures({ 'en/pricing/index.html': '<script src="/_astro/a.js"></script>' }, chunkSources)[
      'en/pricing/index.html'
    ].sort(),
    ['_astro/a.js', '_astro/b.js'],
  );
  want(
    'deferred capture via static import is named',
    evaluateClosures(
      { 'en/pricing/index.html': '<script src="/_astro/c.js"></script>' },
      chunkSources,
      { '_astro/c.js': 10, '_astro/account-deferred.HASH.js': 10 },
      [],
    ).map((v) => [v.rel, v.budget]),
    [['en/pricing/index.html', 'deferred chunk captured']],
  );
  want(
    'closure ceiling breach is named',
    evaluateClosures(
      { 'en/pricing/index.html': '<script src="/_astro/a.js"></script>' },
      chunkSources,
      { '_astro/a.js': 80, '_astro/b.js': 30 },
      [{ label: 'pricing closure gzip', pattern: /pricing/, max: 100 }],
    ).map((v) => [v.rel, v.gzip, v.budget]),
    [['en/pricing/index.html', 110, 'pricing closure gzip']],
  );
  want(
    'missing referenced chunk is named, not counted as zero',
    evaluatePageJs({ 'en/index.html': '<script src="/_astro/gone.js"></script>' }, {}, pageBudgets).map((v) => v.budget),
    ['missing chunk _astro/gone.js'],
  );
  want(
    'missing imported chunk is named in closure verdict',
    evaluateClosures(
      { 'en/pricing/index.html': '<script src="/_astro/a.js"></script>' },
      { '_astro/a.js': 'import "./gone.js";' },
      { '_astro/a.js': 10 },
      [],
    ).map((v) => v.budget),
    ['missing chunk _astro/gone.js'],
  );
  want(
    'chunk present in source but absent from gzip map is named',
    evaluateClosures(
      { 'en/pricing/index.html': '<script src="/_astro/a.js"></script>' },
      { '_astro/a.js': 'export const a = 1;' },
      {},
      [],
    ).map((v) => v.budget),
    ['missing chunk _astro/a.js'],
  );
  want(
    'page JS refs see single-quoted, spaced, uppercase, queried and absolute refs',
    pageJsRefs({
      'en/index.html': "<script SRC = '/_astro/a.js?v=1'></script><link href=https://kasir.mu/_astro/b.js><astro-island component-url=\"/_astro/c.js\"></astro-island>",
    })['en/index.html'].sort(),
    ['_astro/a.js', '_astro/b.js', '_astro/c.js'],
  );
  want(
    'static imports see absolute and queried chunk paths',
    staticImports('import {x} from "/_astro/b.js"; import "./c.js?v=2"; export {y} from \'./d.js\';').sort(),
    ['_astro/b.js', '_astro/c.js', '_astro/d.js'],
  );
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
  const files = walk(DIST);
  if (files.filter((f) => f.endsWith('.html')).length < 50) {
    console.log('check-budgets: dist population below floor (50 HTML) — empty/stale dist cannot pass');
    process.exitCode = 1;
    return;
  }
  const entries = files.map((path) => ({ rel: relative(DIST, path), gzip: gzipSync(readFileSync(path)).length }));
  const gzipByRel = Object.fromEntries(entries.map((e) => [e.rel, e.gzip]));
  const htmlByRel = Object.fromEntries(
    files
      .filter((path) => path.endsWith('.html'))
      .map((path) => [relative(DIST, path), readFileSync(path, 'utf8')]),
  );
  const chunkSources = Object.fromEntries(
    files
      .filter((path) => /_astro\/[\w.-]+\.js$/.test(relative(DIST, path)))
      .map((path) => [relative(DIST, path), readFileSync(path, 'utf8')]),
  );
  const violations = [
    ...evaluate(entries, BUDGETS),
    ...evaluatePageJs(htmlByRel, gzipByRel, PAGE_JS_BUDGETS),
    ...evaluateClosures(htmlByRel, chunkSources, gzipByRel),
  ];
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
