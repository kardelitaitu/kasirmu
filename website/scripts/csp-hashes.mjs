#!/usr/bin/env node
/**
 * scripts/csp-hashes.mjs — build-generated CSP hash allowlist (postbuild).
 *
 * The report-only CSP in public/_headers is the enforcing policy minus
 * script 'unsafe-inline'. The surviving executable inline bodies are
 * the pre-paint scripts (theme, region x2, header signed-in hint) and
 * the Astro island bootstrap x3 — 7 production bodies, measured
 * 2026-12-25. A hand-maintained hash list would silently block scripts
 * after any edit to those bodies or a bundler upgrade, so this step
 * computes sha256 over the exact inline bodies in dist HTML and
 * injects them into dist/_headers' Report-Only script-src. The
 * enforcing policy is untouched: promotion to enforcing (drop
 * 'unsafe-inline', move the hashes over) waits for report data
 * showing zero violations — see the promotion note in _headers.
 *
 * Guards: the distinct production body count is pinned
 * (EXPECTED_PRODUCTION_BODIES) — a new inline script fails the build
 * until a human decides it belongs; bodies matching no known
 * pre-paint/bootstrap signature warn by name. dist/dev/ is excluded:
 * the internal prototype pages carry their own inline app and are
 * noindex; their report-only violations are accepted noise, and
 * allowlisting the prototype would bless it in the shared header.
 *
 * Idempotent: previously injected sha256 tokens are stripped before
 * re-injection, so re-running on a dirty dist is always correct.
 *
 * Usage: node scripts/csp-hashes.mjs [distDir] | --self-test
 */
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

/** Distinct executable inline bodies in production dist HTML. Pin: bump deliberately. */
export const EXPECTED_PRODUCTION_BODIES = 7;

const EXECUTABLE_TYPES = new Set(['', 'module', 'text/javascript', 'application/javascript']);

/** Executable inline script bodies in one HTML document (data blocks excluded). Pure. */
export function extractInlineScripts(html) {
  const bodies = [];
  for (const m of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)) {
    const [, attrs, body] = m;
    if (/\bsrc\s*=/.test(attrs)) continue;
    const type = (attrs.match(/\btype\s*=\s*"([^"]*)"/i)?.[1] ?? '').toLowerCase();
    if (!EXECUTABLE_TYPES.has(type)) continue;
    if (!body.trim()) continue;
    bodies.push(body);
  }
  return bodies;
}

/** CSP hash source for one exact body. Pure. */
export function hashInlineBody(body) {
  return `'sha256-${createHash('sha256').update(body, 'utf8').digest('base64')}'`;
}

/** Which survivor class a body belongs to, by signature. Pure. */
export function classifyInlineBody(body) {
  if (body.includes('applyTheme') || body.includes('kasirmu_theme')) return 'theme-prepaint';
  if (body.includes('applyRegion') || body.includes('oz_region')) return 'region-prepaint';
  if (body.includes('oz_signed_in') || body.includes('data-auth-nav')) return 'header-hint';
  if (
    body.includes('self.Astro') ||
    body.includes('astro:load') ||
    body.includes('@babel/helpers') ||
    (body.includes('IntersectionObserver') && body.includes('rootMargin'))
  ) {
    return 'astro-bootstrap';
  }
  return 'unexpected';
}

/**
 * Verdict over the distinct production bodies (hash -> class): the
 * count pin is a hard failure, unexpected classes warn. Pure.
 */
export function evaluateInlineBodies(bodies, expected = EXPECTED_PRODUCTION_BODIES) {
  const warnings = [...bodies.entries()]
    .filter(([, cls]) => cls === 'unexpected')
    .map(([hash]) => `unexpected inline body ${hash} (no pre-paint/bootstrap signature)`);
  return { ok: bodies.size === expected, count: bodies.size, expected, warnings };
}

/**
 * Inject hash sources into the Report-Only script-src of _headers
 * text, stripping any previously injected sha256 tokens first.
 * Throws when no report-only script-src exists to inject into. Pure.
 */
export function injectReportOnlyHashes(headersText, hashes) {
  const lines = headersText.split('\n');
  const idx = lines.findIndex((l) => /^\s*Content-Security-Policy-Report-Only:/.test(l));
  if (idx === -1 || !lines[idx].includes('script-src')) {
    throw new Error('no Content-Security-Policy-Report-Only script-src in _headers');
  }
  const stripped = lines[idx].replace(/\s*'sha256-[A-Za-z0-9+/=]+'/g, '');
  lines[idx] = stripped.replace(
    /(script-src\s+'self')/,
    `$1 ${hashes.join(' ')}`,
  );
  if (!lines[idx].includes(hashes[0])) {
    throw new Error("report-only script-src has no 'self' anchor to inject after");
  }
  return lines.join('\n');
}

function htmlFiles(dir, distDir) {
  const out = [];
  for (const name of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, name.name);
    if (name.isDirectory()) out.push(...htmlFiles(p, distDir));
    else if (name.name.endsWith('.html')) {
      const rel = relative(distDir, p).split(sep).join('/');
      if (!rel.startsWith('dev/')) out.push(p);
    }
  }
  return out;
}

function main(distDir) {
  const headersPath = join(distDir, '_headers');
  if (!existsSync(headersPath)) {
    console.error(`csp-hashes: ${headersPath} missing — run after astro build`);
    return 1;
  }
  const bodies = new Map();
  for (const file of htmlFiles(distDir, distDir)) {
    for (const body of extractInlineScripts(readFileSync(file, 'utf8'))) {
      bodies.set(hashInlineBody(body), classifyInlineBody(body));
    }
  }
  const verdict = evaluateInlineBodies(bodies);
  for (const w of verdict.warnings) console.warn(`csp-hashes: WARNING ${w}`);
  if (!verdict.ok) {
    console.error(
      `csp-hashes: ${verdict.count} distinct production inline bodies, pin is ${verdict.expected} — ` +
        'a new inline script appeared (or one vanished). Externalise it, or bump ' +
        'EXPECTED_PRODUCTION_BODIES deliberately in scripts/csp-hashes.mjs.',
    );
    for (const [hash, cls] of bodies) console.error(`  ${cls} ${hash}`);
    return 1;
  }
  const hashes = [...bodies.keys()].sort();
  writeFileSync(headersPath, injectReportOnlyHashes(readFileSync(headersPath, 'utf8'), hashes));
  console.log(
    `csp-hashes: injected ${hashes.length} sha256 sources into dist/_headers report-only ` +
      `(${[...bodies.values()].sort().join(', ')})`,
  );
  return 0;
}

function selfTest() {
  const cases = [];
  const check = (name, cond) => cases.push([name, Boolean(cond)]);
  const fixture = [
    '<script>applyTheme kasirmu_theme</script>',
    '<script type="application/ld+json">{"x":1}</script>',
    '<script src="/x.js">ignored()</script>',
    '<script type="module">self.Astro.load=1</script>',
  ].join('\n');
  check('extracts executable inline only', extractInlineScripts(fixture).length === 2);
  check(
    'known sha256 vector',
    hashInlineBody('abc') === "'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='",
  );
  check('classifies survivors', classifyInlineBody('oz_signed_in') === 'header-hint');
  check('unexpected class', classifyInlineBody('alert(1)') === 'unexpected');
  check('count pin reddens', !evaluateInlineBodies(new Map(), 7).ok);
  const headers = "  Content-Security-Policy-Report-Only: script-src 'self' https://x.example";
  const once = injectReportOnlyHashes(headers, ["'sha256-a='"]);
  check('injects after self', once.includes("script-src 'self' 'sha256-a=' https://x.example"));
  check('idempotent', injectReportOnlyHashes(once, ["'sha256-a='"]) === once);
  let threw = false;
  try {
    injectReportOnlyHashes('/*\n  X: y', ["'sha256-a='"]);
  } catch {
    threw = true;
  }
  check('missing report-only throws', threw);
  const failed = cases.filter(([, ok]) => !ok);
  for (const [name, ok] of cases) console.log(`${ok ? 'ok' : 'FAIL'} ${name}`);
  console.log(`csp-hashes self-test: ${cases.length - failed.length}/${cases.length} passed`);
  return failed.length === 0;
}

const invokedDirectly = invokedAsMain(process.argv[1], import.meta.url);
if (invokedDirectly) {
  process.exitCode = process.argv.includes('--self-test')
    ? selfTest()
      ? 0
      : 1
    : main(process.argv[2] || join(process.cwd(), 'dist'));
}
