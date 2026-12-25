#!/usr/bin/env node
/**
 * Post-deploy guard for the kasir.mu Worker. Exists because
 * `wrangler deploy` replaces the zone route set with wrangler.toml's
 * `routes`: a missing apex route answered 522 while subdomains kept
 * 200 (2026-09-23) and the deploy reported success.
 *
 * Derives one origin per route, expands known hosts to the route
 * matrix (verify-deploy-headers.mjs: marketing _headers values,
 * admin's stricter policy, /dev/ 404, redirect hosts 3xx-to-apex;
 * extras probe root generic), retries propagation, and fails on
 * wrong status shape or weakened security headers.
 * CSP mode comes from the durable scripts/csp-mode.json marker.
 * Cache-Control is not asserted (admin legitimately no-store).
 * Content correctness is not this guard's job.
 * Exit: 0 reachable · 1 failed · 2 self-test failed.
 * `--self-test` grades all decisions on fixtures, no network.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';
import { cspPromoteWiringCase, headerProblems, kindHeaderProblems, probePlanFor, routeMatrixCases, statusProblem } from './verify-deploy-headers.mjs';
import { cspPromote } from './csp-mode.mjs';

export { headerProblems };

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WRANGLER_TOML = path.join(HERE, '..', 'wrangler.toml');

const RETRIES = Number(process.env.VERIFY_RETRIES ?? '6');
const TIMEOUT_MS = Number(process.env.VERIFY_TIMEOUT_MS ?? '20000');
const DELAY_MS = Number(process.env.VERIFY_DELAY_MS ?? '5000');
// Durable marker (scripts/csp-mode.json) is the mode source of truth;
// CSP_PROMOTE env must agree with it or this throws (see csp-mode.mjs).
const CSP_PROMOTE = cspPromote();

/**
 * The route patterns declared in wrangler.toml's `routes` array.
 *
 * Comments are stripped before the array is read: the array carries a long
 * comment explaining this very failure, and a quoted word inside a comment
 * would otherwise be read as a route.
 *
 * The key match is anchored to the line start because wrangler.toml's own header
 * records the shape that broke this config once: `routes` placed after a
 * [table] header becomes `observability.logs.routes`, which wrangler warns about
 * and drops. An unanchored match reads that dead key as the live one and a
 * deploy verifies a route set wrangler never applied.
 *
 * A DOTTED key is refused rather than ignored: `observability.logs.routes` is
 * the dropped array, so reading it would verify a route set wrangler never
 * applied, and returning [] would report a missing config where the config is
 * present but dead — the two failures need different fixes.
 *
 * Two top-level declarations throw rather than letting one win: whichever
 * array wrangler ignores, the other is what this guard would otherwise grade.
 */
export function routePatterns(routesText) {
  const withoutComments = routesText.replace(/#[^\n]*/g, '');
  /// The bare key a line declares, or '' when it declares none. A key is the
  /// first whitespace-free token, cut at '=', ':' or ']'; a [table] header yields
  /// its inner name. No regex: an anchored pattern here mis-read a
  /// bracket-leading line, which is exactly the shape a header has.
  const keyOf = (line) => {
    let word = '';
    for (const ch of line.trim()) {
      if (ch === ' ' || ch === String.fromCharCode(9)) break;
      word += ch;
    }
    let cut = [];
    for (const ch of word) {
      if (ch === '=' || ch === ':' || ch === ']') break;
      cut.push(ch);
    }
    const bare = cut.join('');
    if (!bare.startsWith('[')) return bare;
    return bare.slice(1, bare.length);
  };
  const lines = withoutComments.split('\n');
  for (let i = 0; i < lines.length; i += 1) {
    const isHeader = lines[i].trim().startsWith('[');
    const key = keyOf(lines[i]);
    // A header names a TABLE, and the next non-blank line's word nests under it.
    const nextLine = isHeader ? lines.slice(i + 1).find((l) => l.trim() !== '') ?? '' : '';
    const carried = keyOf(nextLine);
    const declared = isHeader && carried ? key + '.' + carried : key;
    const parts = declared.split('.');
    const last = parts[parts.length - 1];
    // `observability.logs.routes` is the array wrangler warns about and drops;
    // reporting it as "no routes" would send the reader to add a key that is
    // already there and dead, so it is named as the config error it is.
    if (parts.length > 1 && last === 'routes') {
      // Plain concatenation, no template literal: an earlier build of this line
      // threw on every input once this branch ran.
      throw new Error("wrangler.toml declares '" + String(declared) + "'; a dotted key is not a top-level routes key");
    }
  }
  const arrays = [...withoutComments.matchAll(/^[ \t]*routes[ \t]*=[ \t]*\[([\s\S]*?)\]/gm)];
  if (arrays.length > 1) {
    throw new Error(`wrangler.toml declares 'routes' ${arrays.length} times; wrangler honours one of them`);
  }
  if (arrays.length === 0) return [];
  return [...arrays[0][1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

/** `kasir.mu/*` -> `https://kasir.mu/`. Patterns this shape cannot express are skipped. */
export function originsFor(patterns) {
  const origins = [];
  for (const pattern of patterns) {
    const host = pattern.split('/')[0];
    if (!host || host.includes('*')) continue;
    const origin = `https://${host}/`;
    if (!origins.includes(origin)) origins.push(origin);
  }
  return origins;
}

/**
 * The origins to probe: the config's, then any given on the command line.
 *
 * A duplicate extra origin is an error, not a second check. Appending blind
 * meant the same URL was fetched twice and — when it answered — counted twice
 * in the "N probe(s) reachable" the run prints, so the total overstated the
 * number of routes actually covered.
 */
export function planOrigins(declared, extra = []) {
  const errors = [];
  const seen = new Set(declared);
  const extras = [];
  for (const origin of extra) {
    if (seen.has(origin)) {
      errors.push(`${origin} is on the command line but already comes from the config`);
      continue;
    }
    seen.add(origin);
    extras.push(origin);
  }
  return { declared, extras, origins: [...declared, ...extras], errors };
}

async function probeOf(origin) {
  try {
    const res = await fetch(origin, {
      redirect: 'manual',
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    return { status: res.status, headers: Object.fromEntries(res.headers.entries()) };
  } catch (error) {
    return error instanceof Error ? `error: ${error.name}` : 'error';
  }
}

// headerProblems: ./verify-deploy-headers.mjs (size-ratchet split),
// re-exported above so this module's surface is unchanged.

/** Reachable means "answers without a 5xx"; a 3xx is a pass (see the header). */
export function reachable(status) {
  return typeof status === 'number' && status < 500;
}

/**
 * The verdict for one origin. `attemptStatuses` holds one entry per fetch made,
 * in order; the last entry is what the origin finally answered. An empty list
 * is zero attempts — NOT reachable, because nothing was checked.
 */
export function verdict(attemptStatuses, { promote = CSP_PROMOTE, kind = 'generic' } = {}) {
  const attempts = attemptStatuses.length;
  const last = attempts > 0 ? attemptStatuses[attempts - 1] : undefined;
  // An attempt is a probe object { status, headers }, or — from the older
  // fakes in the self-test — a bare status / error string, which carries no
  // header evidence and so raises no header problems.
  const status = last !== null && typeof last === 'object' ? last.status : last;
  // Status shape applies even to a bare-status probe; only header
  // evidence (content-type, redirect location) needs the object form.
  // Bare marketing/admin 404 and redirect 200 passed before this: the
  // shape check was wired for generic only.
  const bareShape = typeof status !== 'number' ? null
    : kind === 'marketing' || kind === 'admin' ? (status === 200 ? null : `expected 200, got ${status}`)
    : kind === 'dev-absent' ? (status === 404 ? null : `expected 404 for /dev/ (prototypes must not ship), got ${status}`)
    : kind === 'redirect' ? (status >= 300 && status < 400 ? null : `expected 3xx redirect to apex, got ${status}`)
    : statusProblem('generic', status, {});
  const shape = last !== null && typeof last === 'object' ? statusProblem(kind, status, last.headers) : bareShape;
  const problems = [
    ...(shape ? [shape] : []),
    ...(last !== null && typeof last === 'object'
      ? [...headerProblems(status, last.headers, { promote, kind }), ...kindHeaderProblems(kind, status, last.headers, { promote })]
      : []),
  ];
  return { ok: reachable(status) && problems.length === 0, attempts, status, headerProblems: problems };
}

async function verify(origin, { retries = RETRIES, delayMs = DELAY_MS, fetchStatus = probeOf, promote = CSP_PROMOTE, kind = 'generic' } = {}) {
  const tried = [];
  for (let attempt = 1; attempt <= retries; attempt += 1) {
    tried.push(await fetchStatus(origin));
    // A reachable answer missing its security headers retries like a 5xx: a
    // deploy still propagating can serve the previous build's headers briefly.
    if (verdict(tried, { promote, kind }).ok) return verdict(tried, { promote, kind });
    // A fresh deploy can still be propagating; retry before calling it dead.
    if (attempt < retries) await new Promise((r) => setTimeout(r, delayMs));
  }
  return verdict(tried, { promote, kind });
}

/**
 * The whole-run verdict and the sentences it prints.
 *
 * An origin that never answered is already a failure, but it is labelled: the
 * old message called a DNS/TLS timeout "unreachable" with no hint that it had
 * produced no HTTP status at all, which reads like a 522 and sends the operator
 * to the route table instead of the DNS record.
 */
export function report(results, { declared = [] } = {}) {
  const lines = [];
  let failed = 0;
  for (const r of results) {
    const label = `${r.origin} -> ${r.status}`;
    const missing = typeof r.status === 'number' ? '' : ' (never answered: no HTTP status)';
    if (r.ok) {
      lines.push({
        stream: 'stdout',
        text: `  ok   ${label}${r.attempts > 1 ? ` (after ${r.attempts} attempts)` : ''}`,
      });
      continue;
    }
    failed += 1;
    const extra = declared.includes(r.origin) ? '' : ' (extra origin)';
    const headers = r.headerProblems?.length ? ` (security headers: ${r.headerProblems.join('; ')})` : '';
    lines.push({ stream: 'stderr', text: `  FAIL ${label}${extra}${missing}${headers}` });
  }

  if (results.length === 0) {
    // The vacuous pass this guard must never have: input checked nothing.
    return {
      exit: 1,
      lines: [
        {
          stream: 'stderr',
          text:
            'verify-deploy: nothing was checked — no origin came from wrangler.toml and none was given; ' +
            'an empty check is not a pass.',
        },
      ],
    };
  }
  if (failed > 0) {
    const anyUnreachable = results.some((r) => !r.ok && !reachable(r.status));
    const guidance = anyUnreachable
      ? 'A 5xx here after a deploy usually means the route is missing: `wrangler deploy`\n' +
        "replaces the zone route set with wrangler.toml's `routes` array, so a route\n" +
        'that lives only in the Cloudflare dashboard is deleted by the next deploy.'
      : 'Every origin answered; the failures above are security headers the /* rule\n' +
        'in website/public/_headers declares but the live HTML response did not carry.';
    return {
      exit: 1,
      lines: [
        ...lines,
        {
          stream: 'stderr',
          text: `\nverify-deploy: ${failed} of ${results.length} probe(s) failed verification.\n${guidance}`,
        },
      ],
    };
  }
  return {
    exit: 0,
    lines: [...lines, { stream: 'stdout', text: `verify-deploy: ${results.length} probe(s) reachable` }],
  };
}

/** Reads and derives the plan from a wrangler.toml body; keeps the parse errors. */
export function planFromConfig(routesText, extra = []) {
  try {
    return planOrigins(originsFor(routePatterns(routesText)), extra);
  } catch (error) {
    return { declared: [], extras: [], origins: [], errors: [error.message] };
  }
}

/**
 * The live path. `deps` exists so the self-test can grade THIS function rather
 * than a copy of it; production passes nothing and gets fs/fetch/process.
 */
async function main(extra = process.argv.slice(2), deps = {}) {
  const io = {
    readToml: () => fs.readFileSync(WRANGLER_TOML, 'utf8'),
    fetchStatus: probeOf,
    retries: RETRIES,
    delayMs: DELAY_MS,
    promote: CSP_PROMOTE,
    ...deps,
  };
  let plan;
  try {
    plan = planOrigins(originsFor(routePatterns(io.readToml())), extra);
  } catch (error) {
    plan = { declared: [], extras: [], origins: [], errors: [error.message] };
  }
  for (const error of plan.errors) console.error(`verify-deploy: config: ${error}`);
  if (plan.errors.length > 0) return 1;
  if (plan.origins.length === 0) {
    console.error('verify-deploy: no routes found in wrangler.toml and none given');
    return 1;
  }

  const results = [];
  for (const origin of plan.origins) {
    // Known hosts expand to the route matrix (marketing paths, admin
    // stricter policy, redirect hosts); extras probe root generic.
    for (const probe of probePlanFor(origin)) {
      results.push({ origin: probe.url, ...(await verify(probe.url, { ...io, fetchStatus: io.fetchStatus, promote: io.promote, kind: probe.kind })) });
    }
  }

  const outcome = report(results, plan);
  for (const line of outcome.lines) {
    if (line.stream === 'stdout') console.log(line.text);
    else console.error(line.text);
  }
  return outcome.exit;
}

// ── Self-test ───────────────────────────────────────────────────────────
// Most cases assert that a WRONG input reddens, because a case that only
// proves "the happy path stays happy" is the vacuous-pass class in test form.
// The two shapes this file was actually suspect of — an empty plan printing
// its clean sentence, and a skipped origin reading as a pass — are pinned both
// as a pure decision and, through main(), as wiring.

const TOML_REAL = `name = "oz-pos"
main = "worker.ts"
routes = [
  # a "quoted word" inside a comment must not become a route
  "kasir.mu/*",
  "www.kasir.mu/*",
  "dashboard.kasir.mu/*",
  "admin.kasir.mu/*",
]
[vars]
LICENSE_API_URL = "https://license.kasir.mu"
`;

const tomlWith = (body) => `name = "x"\n${body}\n`;

/** A fake fetchStatus keyed by origin: a status, a status list to drain, or an error name. */
function fakeFetch(byOrigin) {
  const calls = [];
  const fn = async (origin) => {
    calls.push(origin);
    const q = byOrigin[origin];
    // A list drains all but its last entry, so the final value repeats when retried.
    const next = Array.isArray(q) ? (q.length > 1 ? q.shift() : q[0]) : q;
    if (typeof next === 'number') return next;
    // probeOf() answers `error: <name>` when fetch throws, so the fake returns that
    // string rather than throwing: the cases grade the retry, not the catch block.
    return next;
  };
  fn.calls = calls;
  return fn;
}

function assert(cond, message) {
  if (!cond) throw new Error(message);
}

/** Runs the module's real main() with fs/fetch/console replaced; returns what it printed. */
async function runMain({ toml, extra = [], fetchStatus, promote = false }) {
  const saved = { log: console.log, error: console.error };
  const out = [];
  const err = [];
  console.log = (...a) => out.push(a.join(' '));
  console.error = (...a) => err.push(a.join(' '));
  try {
    const exit = await main(extra, {
      readToml: () => toml,
      fetchStatus: fetchStatus ?? (async () => 200),
      retries: 2,
      delayMs: 0,
      promote,
    });
    return { exit, stdout: out.join('\n'), stderr: err.join('\n') };
  } finally {
    console.log = saved.log;
    console.error = saved.error;
  }
}

const CASES = [
  // The invocation guard: it compared process.argv[1] with import.meta.url as raw
  // strings, and import.meta.url resolves a symlinked invocation to the REAL path
  // (/tmp -> /private/tmp on macOS), so `node /tmp/stage/verify-deploy.mjs --self-test`
  // exited 0 having run NOTHING and the sabotage survey scored every mutant clean.
  {
    name: 'a symlinked invocation runs the checker instead of exiting 0 silently',
    run: async () => {
      if (process.env.KASIRMU_SYMLINK_CASE_CHILD) return;
      const os = await import('node:os');
      const { spawnSync } = await import('node:child_process');
      const stage = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'verify-deploy-guard-'));
      const link = path.join(stage, 'verify-deploy.mjs');
      fs.symlinkSync(fileURLToPath(import.meta.url), link);
      const spawned = spawnSync(process.execPath, [link, '--self-test'], {
        encoding: 'utf8', env: { ...process.env, KASIRMU_SYMLINK_CASE_CHILD: '1' },
      });
      fs.rmSync(stage, { recursive: true, force: true });
      const out = spawned.stdout || '';
      assert(spawned.status === 0, `child exit ${spawned.status}`);
      assert(out.includes('case(s) passed'), `child produced ${out.length} byte(s) of self-test output -- the guard must resolve the symlink, not compare the string the caller typed`);
    },
  },
  // ── route parsing ──────────────────────────────────────────────────
  {
    name: 'parses the four declared routes, in order, from the real config shape',
    run: () => {
      const want = ['kasir.mu/*', 'www.kasir.mu/*', 'dashboard.kasir.mu/*', 'admin.kasir.mu/*'];
      const got = routePatterns(TOML_REAL);
      assert(JSON.stringify(got) === JSON.stringify(want), `parsed ${JSON.stringify(got)}`);
    },
  },
  {
    name: 'a "quoted word" in a comment is not read as a route',
    run: () => {
      const got = routePatterns(tomlWith('# "evil.example/*"\nroutes = [\n  "kasir.mu/*",\n]'));
      assert(JSON.stringify(got) === '["kasir.mu/*"]', `parsed ${JSON.stringify(got)}`);
    },
  },
  {
    name: 'a missing routes key yields [] so the caller can refuse it',
    run: () => {
      assert(routePatterns('name = "x"\n').length === 0, 'a missing routes key produced patterns');
    },
  },
  {
    name: 'a nested dotted routes key (the [observability.logs] shape) throws, never reads as []',
    run: () => {
      const text = '[observability.logs]\nroutes = [\n  "nested.example/*",\n]\n';
      let message = '';
      try {
        routePatterns(text);
      } catch (error) {
        message = error.message;
      }
      // Assert the KEY, not the sentence: an earlier version "passed" this case on a
      // generic comment match while the key check itself never fired.
      assert(message.includes("'observability.logs.routes'"), `dotted key not named: ${JSON.stringify(message)}`);
      assert(planFromConfig(text).origins.length === 0, 'a dotted key produced origins');
    },
  },
  {
    name: 'declaring routes twice throws instead of silently picking one',
    run: () => {
      let message = '';
      try {
        routePatterns(tomlWith('routes = ["a.example/*"]\nroutes = ["b.example/*"]'));
      } catch (error) {
        message = error.message;
      }
      assert(/2 times/.test(message), `accepted two routes arrays: ${JSON.stringify(message)}`);
    },
  },
  {
    name: 'the line-anchored match still spans a block whose list starts on the next line',
    run: () => {
      const got = routePatterns(tomlWith('routes = [\n  "a.example/*",\n]'));
      assert(got.length === 1 && got[0] === 'a.example/*', JSON.stringify(got));
    },
  },

  // ── origin derivation ──────────────────────────────────────────────
  {
    name: 'one https origin per host, deduplicated, in config order',
    run: () => {
      const got = originsFor(['kasir.mu/*', 'www.kasir.mu/*', 'kasir.mu/*', 'a.example/en/*']);
      const want = ['https://kasir.mu/', 'https://www.kasir.mu/', 'https://a.example/'];
      assert(JSON.stringify(got) === JSON.stringify(want), JSON.stringify(got));
    },
  },
  {
    name: 'a wildcard or empty host is skipped, never turned into https://*/',
    run: () => {
      const got = originsFor(['*/x', '/*']);
      assert(got.length === 0, JSON.stringify(got));
    },
  },

  // ── reachability ──────────────────────────────────────────────────
  {
    name: '2xx, 3xx and 4xx are reachable (a 4xx is a host answering; 302 is by design)',
    run: () => {
      for (const status of [200, 204, 301, 302, 404]) {
        assert(reachable(status) === true, `${status} read as unreachable`);
      }
    },
  },
  {
    name: '5xx, a fetch error and no status at all are unreachable (the 522 incident)',
    run: () => {
      for (const status of [500, 503, 522]) {
        assert(reachable(status) === false, `${status} read as reachable`);
      }
      assert(reachable('error: TimeoutError') === false, 'a fetch error read as reachable');
      assert(reachable(undefined) === false, 'no status at all read as reachable');
    },
  },
  {
    name: 'the LAST attempt decides: 200 then 503 is a fail, zero attempts is a fail',
    run: () => {
      assert(verdict([200, 503]).ok === false, 'a trailing 503 was forgiven');
      assert(verdict([200, 200]).ok === true, 'two 200s read as failed');
      assert(verdict([]).ok === false, 'zero attempts read as reachable');
      assert(verdict([404], { kind: 'marketing' }).ok === false, 'bare marketing 404 passed');
      assert(verdict([200], { kind: 'redirect' }).ok === false, 'bare redirect 200 passed');
      assert(verdict([404], { kind: 'admin' }).ok === false, 'bare admin 404 passed');
    },
  },

  // ── retry ─────────────────────────────────────────────────────────
  {
    name: 'a route that propagates late passes and reports how many attempts it took',
    run: async () => {
      const fetchStatus = fakeFetch({ 'https://a.example/': [503, 500, 200] });
      const r = await verify('https://a.example/', { retries: 6, delayMs: 0, fetchStatus });
      assert(r.ok === true && r.attempts === 3 && r.status === 200, JSON.stringify(r));
    },
  },
  {
    name: 'a route that is dead every time exhausts exactly retries attempts',
    run: async () => {
      const fetchStatus = fakeFetch({ 'https://a.example/': 522 });
      const r = await verify('https://a.example/', { retries: 4, delayMs: 0, fetchStatus });
      assert(r.ok === false && r.attempts === 4 && r.status === 522, JSON.stringify(r));
      assert(fetchStatus.calls.length === 4, `fetched ${fetchStatus.calls.length} times`);
    },
  },
  {
    name: 'a PASSING route is fetched exactly once (a retry loop that keeps going is not a pass)',
    run: async () => {
      const fetchStatus = fakeFetch({ 'https://a.example/': 200 });
      const r = await verify('https://a.example/', { retries: 6, delayMs: 0, fetchStatus });
      assert(r.ok === true && r.attempts === 1, JSON.stringify(r));
      assert(fetchStatus.calls.length === 1, `fetched ${fetchStatus.calls.length} times after a 200`);
    },
  },
  {
    name: 'a route that never answers is a fail, not a skipped origin',
    run: async () => {
      const fetchStatus = fakeFetch({ 'https://a.example/': 'error: TimeoutError' });
      const r = await verify('https://a.example/', { retries: 2, delayMs: 0, fetchStatus });
      assert(r.ok === false && r.status === 'error: TimeoutError', JSON.stringify(r));
      assert(fetchStatus.calls.length === 2, `a silent origin was retried ${fetchStatus.calls.length} times`);
    },
  },

  // ── the tally ─────────────────────────────────────────────────────
  {
    name: 'one dead route of four fails the run, names the count, prints no clean sentence',
    run: () => {
      const origins = ['https://a/', 'https://b/', 'https://c/', 'https://d/'];
      const results = origins.map((origin, i) => ({
        origin,
        ok: i !== 2,
        attempts: 1,
        status: i === 2 ? 522 : 200,
      }));
      const outcome = report(results, { declared: origins });
      assert(outcome.exit === 1, `exit ${outcome.exit}`);
      const text = outcome.lines.map((l) => l.text).join('\n');
      assert(/1 of 4 probe\(s\) failed verification/.test(text), text);
      assert(!/probe\(s\) reachable/.test(text), `clean sentence printed: ${text}`);
    },
  },
  {
    name: 'SKIPPED is not PASSED: a result marked ok:false (status "skipped") fails the run',
    run: () => {
      const origins = ['https://a/', 'https://b/'];
      const results = [
        { origin: 'https://a/', ok: true, attempts: 1, status: 200 },
        { origin: 'https://b/', ok: false, attempts: 0, status: 'skipped' },
      ];
      const outcome = report(results, { declared: origins });
      assert(outcome.exit === 1, `exit ${outcome.exit} for a skipped origin`);
      assert(/1 of 2 probe\(s\) failed verification/.test(outcome.lines.map((l) => l.text).join('\n')), 'no failing count');
    },
  },
  {
    name: 'VACUOUS: an empty result set exits 1 and never prints the clean sentence',
    run: () => {
      const outcome = report([], { declared: [] });
      const text = outcome.lines.map((l) => l.text).join('\n');
      assert(outcome.exit === 1, `empty run exited ${outcome.exit}`);
      assert(/nothing was checked/.test(text), text);
      assert(!/probe\(s\) reachable/.test(text), `clean sentence printed: ${text}`);
    },
  },
  {
    name: 'all four reachable prints exactly one clean sentence and exits 0',
    run: () => {
      const origins = ['https://a/', 'https://b/', 'https://c/', 'https://d/'];
      const results = origins.map((origin) => ({ origin, ok: true, attempts: 1, status: 200 }));
      const outcome = report(results, { declared: origins });
      assert(outcome.exit === 0, `exit ${outcome.exit}`);
      const texts = outcome.lines.map((l) => l.text);
      assert(texts.length === 5, `lines: ${texts.join(' | ')}`);
      assert(/^verify-deploy: 4 probe\(s\) reachable$/.test(texts[4]), texts[4]);
    },
  },
  {
    name: 'an extra origin and a silent origin are both labelled in the FAIL line',
    run: () => {
      const results = [{ origin: 'https://x/', ok: false, attempts: 2, status: 'error: TimeoutError' }];
      const text = report(results, { declared: [] }).lines.map((l) => l.text).join('\n');
      assert(/FAIL https:\/\/x\/ -> error: TimeoutError \(extra origin\) \(never answered/.test(text), text);
    },
  },

  // ── the plan ──────────────────────────────────────────────────────
  {
    name: 'a duplicate command-line origin is an error, not a second "reachable" origin',
    run: () => {
      const plan = planOrigins(['https://a.example/'], ['https://b.example/', 'https://a.example/']);
      assert(plan.errors.length === 1, JSON.stringify(plan.errors));
      assert(
        JSON.stringify(plan.origins) === JSON.stringify(['https://a.example/', 'https://b.example/']),
        JSON.stringify(plan.origins),
      );
    },
  },
  {
    name: 'an extra origin is still checked — the test-a-route-before-adding-it path',
    run: () => {
      const plan = planFromConfig(tomlWith('routes = ["a.example/*"]'), ['https://preview.example/']);
      assert(
        JSON.stringify(plan.origins) === JSON.stringify(['https://a.example/', 'https://preview.example/']),
        JSON.stringify(plan.origins),
      );
      assert(plan.errors.length === 0, JSON.stringify(plan.errors));
    },
  },
  {
    name: 'a config that declares routes twice is a plan error, not an empty plan',
    run: () => {
      const plan = planFromConfig(tomlWith('routes = ["a.example/*"]\nroutes = ["b.example/*"]'));
      assert(plan.origins.length === 0, JSON.stringify(plan.origins));
      assert(/2 times/.test(plan.errors.join(' ')), JSON.stringify(plan.errors));
    },
  },

  // ── wiring: the real main(), with fs and fetch injected ───────────
  {
    name: 'WIRING: main() on the real config probes the route matrix and exits 0 when all answer',
    run: async () => {
      const seen = [];
      const r = await runMain({
        toml: TOML_REAL,
        fetchStatus: async (origin) => {
          seen.push(origin);
          return origin.endsWith('/dev/') ? 404 : origin.includes('www.') || origin.includes('dashboard.') ? 302 : 200;
        },
      });
      assert(r.exit === 0, `exit ${r.exit}, stderr: ${r.stderr}`);
      assert(/^verify-deploy: 8 probe\(s\) reachable$/m.test(r.stdout), r.stdout);
      assert(seen.length === 8 && seen.includes('https://kasir.mu/en/pricing/'), `fetched ${JSON.stringify(seen)}`);
    },
  },
  {
    name: 'WIRING: main() exits 1 when the apex route answers 522 (the 2026-09-23 incident)',
    run: async () => {
      const r = await runMain({
        toml: TOML_REAL,
        fetchStatus: async (origin) => (origin === 'https://kasir.mu/' ? 522 : origin.endsWith('/dev/') ? 404 : origin.includes('www.') || origin.includes('dashboard.') ? 302 : 200),
      });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(/verify-deploy: 1 of 8 probe\(s\) failed verification/.test(r.stderr), r.stderr);
      assert(!/probe\(s\) reachable/.test(r.stdout), `clean sentence printed: ${r.stdout}`);
    },
  },
  {
    name: 'WIRING: main() exits 1 when a route never answers (timeout), not silently ok',
    run: async () => {
      const r = await runMain({
        toml: TOML_REAL,
        // The seam returns what probeOf() returns on a throw: an 'error: <name>' string.
        fetchStatus: async (origin) => (origin === 'https://www.kasir.mu/' ? 'error: TimeoutError' : origin.endsWith('/dev/') ? 404 : origin.includes('dashboard.') ? 302 : 200),
      });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(/never answered/.test(r.stderr), r.stderr);
    },
  },
  {
    name: 'WIRING: main() on a config with no routes exits 1 and prints nothing on stdout',
    run: async () => {
      const r = await runMain({ toml: 'name = "x"\n' });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(/no routes found in wrangler.toml and none given/.test(r.stderr), r.stderr);
      assert(r.stdout === '', `stdout was: ${r.stdout}`);
    },
  },
  {
    name: 'WIRING: main() with a duplicate routes key exits 1 before fetching anything',
    run: async () => {
      let fetched = 0;
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]\nroutes = ["b.example/*"]'),
        fetchStatus: async () => {
          fetched += 1;
          return 200;
        },
      });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(/config: wrangler.toml declares 'routes' 2 times/.test(r.stderr), r.stderr);
      assert(fetched === 0, `fetched ${fetched} times after a config error`);
    },
  },
  {
    name: 'WIRING: main() names a dotted key as the config error, not as "no routes found"',
    run: async () => {
      const r = await runMain({ toml: '[observability.logs]\nroutes = [\n  "nested.example/*",\n]\n' });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(/config: wrangler.toml declares 'observability\.logs\.routes'/.test(r.stderr), r.stderr);
      assert(!/no routes found/.test(r.stderr), `a dead-but-present key was reported as absent: ${r.stderr}`);
    },
  },
  {
    name: 'WIRING: main() with a duplicate command-line origin exits 1 without probing',
    run: async () => {
      let fetched = 0;
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]'),
        extra: ['https://a.example/'],
        fetchStatus: async () => {
          fetched += 1;
          return 200;
        },
      });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(/already comes from the config/.test(r.stderr), r.stderr);
      assert(fetched === 0, `fetched ${fetched} times`);
    },
  },
  // ── security headers on HTML answers ───────────────────────────────
  // The _headers audit (2026-12-25): CSP/nosniff/referrer-policy sat at
  // path-level indentation and no gate asserted the live response carried
  // them. A 200 HTML answer must carry all three; a 3xx (dashboard by
  // design) and non-HTML answers are not held to it.
  {
    name: 'WIRING: a 200 HTML answer missing CSP fails and names the header',
    run: async () => {
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]'),
        fetchStatus: async () => ({
          status: 200,
          headers: {
            'content-type': 'text/html; charset=utf-8',
            'x-content-type-options': 'nosniff',
            'referrer-policy': 'strict-origin-when-cross-origin',
          },
        }),
      });
      assert(r.exit === 1, `exit ${r.exit} for HTML without CSP`);
      assert(/content-security-policy/.test(r.stderr), r.stderr);
    },
  },
  {
    name: 'WIRING: a 200 HTML answer with CSP, nosniff and referrer-policy passes',
    run: async () => {
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]'),
        fetchStatus: async () => ({
          status: 200,
          headers: {
            'content-type': 'text/html; charset=utf-8',
            'content-security-policy': "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
            'x-content-type-options': 'nosniff',
            'referrer-policy': 'strict-origin-when-cross-origin',
            'content-security-policy-report-only': "default-src 'self'; script-src 'self' 'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='; report-to csp-endpoint",
            'reporting-endpoints': 'csp-endpoint="https://kasir.mu/__oz/csp-report"',
          },
        }),
      });
      assert(r.exit === 0, `exit ${r.exit}, stderr: ${r.stderr}`);
    },
  },
  {
    name: 'WIRING: a 200 HTML answer missing the CSP report-only trial headers fails and names them',
    run: async () => {
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]'),
        fetchStatus: async () => ({
          status: 200,
          headers: {
            'content-type': 'text/html',
            'content-security-policy': "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
            'x-content-type-options': 'nosniff',
            'referrer-policy': 'strict-origin-when-cross-origin',
          },
        }),
      });
      assert(r.exit === 1, `exit ${r.exit} for HTML without report-only headers`);
      assert(/content-security-policy-report-only/.test(r.stderr), r.stderr);
      assert(/reporting-endpoints/.test(r.stderr), r.stderr);
    },
  },
  {
    name: 'WIRING: a 302 without security headers still passes (dashboard by design)',
    run: async () => {
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]'),
        fetchStatus: async () => ({ status: 302, headers: { 'content-type': 'text/html' } }),
      });
      assert(r.exit === 0, `exit ${r.exit}, stderr: ${r.stderr}`);
    },
  },
  {
    name: 'WIRING: nosniff with the wrong value fails and names the header',
    run: async () => {
      const r = await runMain({
        toml: tomlWith('routes = ["a.example/*"]'),
        fetchStatus: async () => ({
          status: 200,
          headers: {
            'content-type': 'text/html',
            'content-security-policy': "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
            'x-content-type-options': 'sniff',
            'referrer-policy': 'strict-origin-when-cross-origin',
          },
        }),
      });
      assert(r.exit === 1, `exit ${r.exit} for a wrong nosniff value`);
      assert(/x-content-type-options/.test(r.stderr), r.stderr);
    },
  },
  cspPromoteWiringCase(runMain, tomlWith, assert),
  ...routeMatrixCases(runMain, tomlWith, assert),
  {
    name: 'WIRING: main() refuses a config probing zero origins even with no fetch (vacuous)',
    run: async () => {
      const r = await runMain({ toml: tomlWith('routes = ["*/x"]') });
      assert(r.exit === 1, `exit ${r.exit}`);
      assert(r.stdout === '', `stdout was: ${r.stdout}`);
    },
  },
];

async function selfTest() {
  let failed = 0;
  for (const c of CASES) {
    try {
      await c.run();
      console.log(`  ok   ${c.name}`);
    } catch (error) {
      failed += 1;
      console.error(`  FAIL ${c.name}\n       ${error instanceof Error ? error.message : String(error)}`);
    }
  }
  if (failed > 0) {
    console.error(`\nverify-deploy --self-test: ${failed} of ${CASES.length} case(s) failed.`);
    process.exitCode = 2;
    return;
  }
  console.log(`verify-deploy --self-test: ${CASES.length} case(s) passed`);
}

// The compare itself lives in ./lib/entry-point.mjs (TOOLING-SYMLINKGUARD-01,
// 9d953008d): six raw-string copies answered false under a symlinked invocation,
// so each file exited 0 without running anything.
if (invokedAsMain(process.argv[1], import.meta.url)) {
  if (process.argv.includes('--self-test')) {
    await selfTest();
  } else {
    process.exitCode = await main(process.argv.slice(2));
  }
}
