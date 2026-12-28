#!/usr/bin/env node
/**
 * scripts/csp-hashes.mjs — build-generated CSP hash allowlist (postbuild).
 *
 * The report-only CSP in public/_headers is the enforcing policy minus
 * script 'unsafe-inline'. The surviving executable inline bodies are
 * the pre-paint scripts (theme, region x2, header signed-in hint,
 * download platform detection) and the Astro island bootstrap x3 —
 * 8 production bodies, measured 2026-12-26. A hand-maintained hash list would silently block scripts
 * after any edit to those bodies or a bundler upgrade, so this step
 * computes sha256 over the exact inline bodies in dist HTML and
 * injects them into dist/_headers' Report-Only script-src. The
 * enforcing policy is untouched BY DEFAULT: promotion (hashes into
 * enforcing, script 'unsafe-inline' dropped) is staged behind
 * the durable marker scripts/csp-mode.json and waits for report
 * data showing zero violations — see the promotion runbook in
 * _headers. The marker owns the mode: every build (local or CI)
 * reads it, so no rebuild or CI deploy can silently revert a
 * promotion; CSP_PROMOTE env must agree with it or the build
 * fails. Rollback is a marker edit back to report-only.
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
 *        node scripts/csp-hashes.mjs --check-dist [distDir]  (dist mode == marker gate)
 */
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, sep } from 'node:path';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';
import { cspPromote, parseCspMode, resolveCspPromote } from './csp-mode.mjs';

/** Distinct executable inline bodies in production dist HTML. Pin: bump deliberately. */
export const EXPECTED_PRODUCTION_BODIES = 8;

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
  if (body.includes('data-detected-platform')) return 'platform-prepaint';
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
 * Rewrite the script-src directive of one CSP header line. `fn`
 * receives the directive text (hash tokens already stripped) and
 * returns its replacement. Other directives (style-src keeps its
 * own 'unsafe-inline') are untouched. Pure.
 */
function rewriteScriptSrc(line, fn) {
  const segments = line.split(';');
  const idx = segments.findIndex((seg) => /^\s*script-src\b/.test(seg) || /:\s*script-src\b/.test(seg));
  if (idx === -1) return null;
  segments[idx] = fn(segments[idx].replace(/\s*'sha256-[A-Za-z0-9+/=]+'/g, ''));
  return segments.join(';');
}

function injectAfterSelf(segment, hashes, label) {
  if (!/script-src\s+'self'/.test(segment)) {
    throw new Error(`${label} script-src has no 'self' anchor to inject after`);
  }
  return segment.replace(/(script-src\s+'self')/, `$1 ${hashes.join(' ')}`);
}

/**
 * Apply the hash allowlist to _headers text. Report-Only always
 * carries the hashes. Default mode: enforcing keeps script
 * 'unsafe-inline' and no hashes (restored if a promoted dist is
 * re-run without the flag — that IS the rollback). Promote mode
 * (CSP_PROMOTE=1): enforcing gains the hashes and drops script
 * 'unsafe-inline' only. Idempotent in both modes. Pure.
 */
export function applyCspHashes(headersText, hashes, { promote = false } = {}) {
  const lines = headersText.split('\n');
  const roIdx = lines.findIndex((l) => /^\s*Content-Security-Policy-Report-Only:/.test(l));
  if (roIdx === -1 || !lines[roIdx].includes('script-src')) {
    throw new Error('no Content-Security-Policy-Report-Only script-src in _headers');
  }
  lines[roIdx] = rewriteScriptSrc(lines[roIdx], (seg) => injectAfterSelf(seg, hashes, 'report-only'));
  const enIdx = lines.findIndex((l) => /^\s*Content-Security-Policy:/.test(l));
  if (enIdx === -1 || !lines[enIdx].includes('script-src')) {
    if (promote) throw new Error('CSP_PROMOTE=1 but no enforcing Content-Security-Policy script-src in _headers');
    return lines.join('\n');
  }
  lines[enIdx] = rewriteScriptSrc(lines[enIdx], (seg) => {
    if (promote) {
      return injectAfterSelf(seg.replace(/\s*'unsafe-inline'/, ''), hashes, 'enforcing');
    }
    return seg.includes("'unsafe-inline'")
      ? seg
      : seg.replace(/(script-src\s+'self')/, "$1 'unsafe-inline'");
  });
  return lines.join('\n');
}

/** Back-compat name: report-only injection is the default mode. Pure. */
export function injectReportOnlyHashes(headersText, hashes) {
  return applyCspHashes(headersText, hashes);
}

/** CSP_PROMOTE parsing: only '1' promotes, '0'/unset do not, rest is an error. Pure. */
export function cspPromoteFromEnv(env = process.env, markerPromote = false) {
  return resolveCspPromote(env, markerPromote);
}

/**
 * Dist gate: dist/_headers enforcing mode must match the marker, and
 * Report-Only must carry hashes. Catches a stale/hand-built dist
 * (SKIP_BUILD deploy, env-only promotion) before it ships. Pure.
 */
export function distModeProblems(headersText, promote, expectedHashes = null) {
  const problems = [];
  const line = (name) => headersText.split('\n').find((l) => new RegExp('^\\s*' + name + ':').test(l)) ?? '';
  const seg = (policy) => { const i = policy.indexOf('script-src'); return i === -1 ? '' : policy.slice(i).split(';')[0]; };
  const en = seg(line('Content-Security-Policy'));
  const ro = seg(line('Content-Security-Policy-Report-Only'));
  const hashed = /'sha256-[A-Za-z0-9+/=]+'/.test(en);
  const unsafe = en.includes("'unsafe-inline'");
  if (promote && (!hashed || unsafe)) problems.push('dist enforcing CSP is not promoted but csp-mode.json is promoted (stale dist?)');
  if (!promote && hashed && !unsafe) problems.push('dist enforcing CSP is promoted but csp-mode.json is report-only (env-only promotion would revert on next CI deploy)');
  if (!/'sha256-[A-Za-z0-9+/=]+'/.test(ro)) problems.push('dist Report-Only CSP has no sha256 hash sources (postbuild skipped?)');
  if (expectedHashes) {
    const setOf = (segText) => new Set(segText.match(/'sha256-[A-Za-z0-9+/=]+'/g) ?? []);
    const want = new Set(expectedHashes);
    const same = (a) => a.size === want.size && [...want].every((h) => a.has(h));
    if (!same(setOf(ro))) problems.push('dist Report-Only hash set does not match shipped inline bodies (stale dist?)');
    if (promote && !same(setOf(en))) problems.push('dist enforcing hash set does not match shipped inline bodies (stale dist?)');
  }
  return problems;
}

/** dist/dev must be absent in any shippable dist (see --check-dist). */
export function distDevProblems(distDir) {
  return existsSync(join(distDir, 'dev'))
    ? ['dist/dev present — prototypes must not ship (run full build so postbuild strips them)']
    : [];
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

function main(distDir, promote = false) {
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
  writeFileSync(headersPath, applyCspHashes(readFileSync(headersPath, 'utf8'), hashes, { promote }));
  console.log(
    `csp-hashes: injected ${hashes.length} sha256 sources into dist/_headers ` +
      `${promote ? 'report-only + ENFORCING (promoted marker, script unsafe-inline dropped)' : 'report-only'} ` +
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
  check(
    'classifies platform pre-paint',
    classifyInlineBody('data-detected-platform') === 'platform-prepaint',
  );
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
  const both = [
    "  Content-Security-Policy: script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
    "  Content-Security-Policy-Report-Only: script-src 'self' https://x.example",
  ].join('\n');
  const def = applyCspHashes(both, ["'sha256-a='"]);
  check('default keeps enforcing unsafe-inline, no hashes',
    def.includes("Content-Security-Policy: script-src 'self' 'unsafe-inline';") &&
    def.includes("Report-Only: script-src 'self' 'sha256-a='"));
  const pro = applyCspHashes(both, ["'sha256-a='"], { promote: true });
  check('promote hashes enforcing, drops script unsafe-inline only',
    pro.includes("Content-Security-Policy: script-src 'self' 'sha256-a='; style-src 'self' 'unsafe-inline'"));
  check('promote idempotent', applyCspHashes(pro, ["'sha256-a='"], { promote: true }) === pro);
  check('rollback restores default', applyCspHashes(pro, ["'sha256-a='"]) === def);
  check('env defers to marker', cspPromoteFromEnv({}, true) === true && cspPromoteFromEnv({ CSP_PROMOTE: '1' }, true) === true);
  let envThrew = false;
  try { cspPromoteFromEnv({ CSP_PROMOTE: 'yes' }); } catch { envThrew = true; }
  check('env garbage throws', envThrew);
  let disagreeThrew = false;
  try { cspPromoteFromEnv({ CSP_PROMOTE: '1' }, false); } catch { disagreeThrew = true; }
  check('env/marker disagreement throws (no env-only promotion)', disagreeThrew);
  check('marker parse', parseCspMode('{"mode":"promoted"}') === true && parseCspMode('{"mode":"report-only"}') === false);
  let markerThrew = false;
  try { parseCspMode('{"mode":"yolo"}'); } catch { markerThrew = true; }
  check('marker garbage throws', markerThrew);
  check('dist gate: promoted dist + report-only marker reddens', distModeProblems(pro, false).length === 1);
  check('dist gate: default dist + promoted marker reddens', distModeProblems(def, true).length === 1);
  check('dist gate: matching modes pass both ways', distModeProblems(pro, true).length === 0 && distModeProblems(def, false).length === 0);
  check('dist gate: bogus/stale hash set reddens', distModeProblems(pro, true, ["'sha256-b='"]).length > 0 && distModeProblems(def, false, ["'sha256-b='"]).length > 0);
  check('dist gate: exact hash set passes', distModeProblems(pro, true, ["'sha256-a='"]).length === 0);
  // Temp-dir fixture, not the live tree: public/dev is gitignored and only
  // exists where prototypes were synced, so reading cwd made this case fail
  // on a fresh checkout and pass on a synced one -- the opposite of a gate.
  const devFixture = mkdtempSync(join(tmpdir(), 'csp-hashes-dev-'));
  try {
    check('dist gate: dev/ present reddens, absent passes',
      distDevProblems(devFixture).length === 0
      && (mkdirSync(join(devFixture, 'dev')), distDevProblems(devFixture).length === 1));
  } finally {
    rmSync(devFixture, { recursive: true, force: true });
  }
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
    : (() => {
        try {
          const promote = cspPromote();
          if (process.argv.includes('--check-dist')) {
            const dir = process.argv.find((a, i) => i > 1 && !a.startsWith('--')) || join(process.cwd(), 'dist');
            const bodies = new Set();
            for (const file of htmlFiles(dir, dir)) for (const body of extractInlineScripts(readFileSync(file, 'utf8'))) bodies.add(hashInlineBody(body));
            const problems = distModeProblems(readFileSync(join(dir, '_headers'), 'utf8'), promote, [...bodies]);
            // /dev prototypes are local-only; postbuild strips them, but a
            // build:fast/build:clean + SKIP_BUILD deploy skips postbuild.
            // This gate runs unconditionally pre-deploy, so it refuses any
            // dist still carrying dev/ regardless of build path.
            problems.push(...distDevProblems(dir));
            for (const pr of problems) console.error(`csp-hashes: ${pr}`);
            if (problems.length === 0) console.log(`csp-hashes: dist mode matches csp-mode.json (${promote ? 'promoted' : 'report-only'})`);
            return problems.length === 0 ? 0 : 1;
          }
          return main(process.argv[2] || join(process.cwd(), 'dist'), promote);
        } catch (e) {
          console.error(`csp-hashes: ${e.message}`);
          return 1;
        }
      })();
}
