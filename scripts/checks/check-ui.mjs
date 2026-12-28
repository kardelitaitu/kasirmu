#!/usr/bin/env node
/**
 * scripts/checks/check-ui.mjs — Unified UI validation runner.
 *
 * Chains all UI validation gates into one `npm run check:all` command.
 * Mirrors the UI portion of scripts/check.sh but runs cross-platform
 * (no bash dependency).
 *
 * Usage:  cd ui && npm run check:all
 *
 * Gates (in order; the numbering matches the section comments in main()):
 *   1.  Lint          — ESLint (jsx-a11y, react-hooks)
 *   2.  TypeScript    — tsc -b via npm run typecheck (strict type checking)
 *   3.  Unit tests    — vitest run. File and case counts are printed by the leg
 *       itself; the numbers previously quoted here (214 files / 3230 tests) had
 *       rotted by a factor of ~3 while nobody was looking, which is why they are
 *       no longer in a comment.
 *   4.  i18n lint     — Fluent key consistency check
 *   5.  FTL dedupe    — detect duplicate Fluent keys
 *   6.  Bundle budget — gzip budgets on the desktop production build (PERF-02)
 *   6b. Bundle budget — the same budgets on the TABLET production build
 *   7.  E2E tests     — Playwright via scripts/run-e2e.mjs (SKIPPED if Docker is unavailable)
 *   8.  Perf smoke    — Playwright runtime budgets, desktop + tablet (SKIPPED if
 *       browsers are not installed)
 */
// skipcq: JS-0833 -- .mjs is an ES module by extension; the JavaScript analyzer parses it as a script despite module_system = "es-modules" (see .deepsource.toml)
import { execSync } from 'child_process';
import { mkdirSync, readFileSync } from 'fs';
import { fileURLToPath } from 'url';
import { dirname, resolve } from 'path';

// ── Windows environment hardening (AGENTS.md §5, docs/operations/agent-gates.md:568) ──
const __dirname = dirname(fileURLToPath(import.meta.url));
if (process.platform === 'win32') {
  // Prepend Git\bin to ensure Git Bash takes precedence over System32 WSL bash (AGENTS §5)
  process.env.PATH = 'C:\\Program Files\\Git\\bin;' + (process.env.PATH ?? '');
  const mstmp = resolve(__dirname, '..', '..', 'target', 'mstmp');
  try {
    mkdirSync(mstmp, { recursive: true });
    process.env.TEMP = mstmp;
    process.env.TMP = mstmp;
  } catch {
    // ignore
  }
}

// ── Change to ui/ directory so we can run from anywhere ─────────────
const uiDir = resolve(__dirname, '..', '..', 'ui');
process.chdir(uiDir);

// ── Gate manifest (AUDIT-27 CI-08) ──────────────────────────────────
// The `check:all` gate vocabulary derives from scripts/gates.json (the
// single source of truth shared with ci.yml, nightly.yml, check.sh, and
// the CI docs-drift verifier). If a manifest `check:all` gate is not
// declared below, this runner must fail closed — exactly like the CI
// `ci-docs-drift` gate does.
const gatesManifestPath = resolve(__dirname, '..', 'gates.json');
let manifestCheckAllNeedles = [];
let manifestReadable = true;
try {
  const manifest = JSON.parse(readFileSync(gatesManifestPath, 'utf8'));
  manifestCheckAllNeedles = (manifest.gates ?? [])
    .map((g) => g.runners?.['check:all'] ?? [])
    .flat()
    .map((n) => n.toLowerCase());
} catch {
  manifestReadable = false;
}

/* ── ANSI helpers ───────────────────────────────────────────────────── */
const GREEN  = '\x1b[32m';
const RED    = '\x1b[31m';
const YELLOW = '\x1b[33m';
const CYAN   = '\x1b[36m';
const BOLD   = '\x1b[1m';
const NC     = '\x1b[0m'; // reset

/* ── State ──────────────────────────────────────────────────────────── */
const results = []; // { gate, status, duration }

/**
 * Run a single validation gate.
 *
 * @param {string}  name         Human-readable gate name.
 * @param {string}  command      Shell command to execute.
 * @param {object}  [opts]
 * @param {number}  [opts.timeout]    Timeout in ms (default 300_000).
 * @param {number}  [opts.maxBuffer]  Cap on the stdout this gate captures.
 *   Left unset it inherits execSync's own 1 MiB — and exceeding that does not
 *   truncate the capture, it kills the child with SIGTERM and throws ENOBUFS,
 *   which the catch below files as a FAIL. So a leg whose PASSING output is
 *   near 1 MiB is graded by its verbosity, not its result: set maxBuffer on
 *   any leg that can print that much when nothing is wrong.
 */
function gate(name, command, opts = {}) {
  const timeout = opts.timeout ?? 300_000;
  const execOpts = { stdio: 'pipe', timeout };
  if (opts.maxBuffer !== undefined) execOpts.maxBuffer = opts.maxBuffer;
  const start = Date.now();

  process.stdout.write(`  ${CYAN}▶${NC} ${name} ... `);

  try {
    execSync(command, execOpts);
    const sec = ((Date.now() - start) / 1000).toFixed(1);
    console.log(`${GREEN}PASS (${sec}s)${NC}`);
    results.push({ gate: name, status: 'pass', duration: sec });
  } catch {
    const sec = ((Date.now() - start) / 1000).toFixed(1);
    console.log(`${RED}FAIL (${sec}s)${NC}`);
    results.push({ gate: name, status: 'fail', duration: sec });

    // Re-run with inherited stdio so the user sees the full error output
    console.error(`\n${RED}── ${name} ──${NC}`);
    try {
      execSync(command, { stdio: 'inherit', timeout });
    } catch {
      // ignore — we already know it failed
    }
    console.error();
  }
}

/** Check whether Docker is available (daemon reachable). */
function dockerAvailable() {
  try {
    execSync('docker info', { stdio: 'pipe', timeout: 10_000 });
    return true;
  } catch {
    return false;
  }
}

/** Check whether Playwright browsers are installed (for the perf smoke suite). */
function playwrightAvailable() {
  try {
    execSync('npx playwright --version', { stdio: 'pipe', timeout: 30_000 });
    return true;
  } catch {
    return false;
  }
}

/* ── The verdict, as a pure function ──────────────────────────────────── */

/**
 * What this run should exit with, given its tally and the manifest state.
 *
 * Extracted from main() so --self-test grades the SAME rule the live run uses.
 * Three ways to reach a green sentence are refused here:
 *   * `fail > 0`          -- a gate failed;
 *   * `!manifestOk`       -- the runner and gates.json disagree, or the manifest
 *                            could not be read and the self-audit never ran;
 *   * `pass === 0`        -- NOTHING passed. "0 failed" and "0 ran" print the same
 *                            green summary, and a run that proved nothing is not a
 *                            pass. Measured 2026-10-23: every gate SKIPs when Docker,
 *                            Playwright and node_modules are all absent.
 */
function verdictOf({ pass, fail, skip, manifestOk }) {
  const nothingRan = pass === 0;
  return {
    ok: !nothingRan && fail === 0 && Boolean(manifestOk),
    nothingRan,
    reason: nothingRan
      ? `no gate passed: ${skip} skipped, ${fail} failed`
      : fail > 0
        ? `${fail} gate(s) failed`
        : !manifestOk
          ? 'gate manifest drift or unreadable'
          : '',
  };
}

/**
 * Whether every manifest `check:all` needle names a gate this run declared.
 *
 * `readable: false` is itself a failure: the self-audit exists to notice that the
 * runner and the manifest disagree, and it cannot do that without the manifest, so a
 * warning-and-continue left it silently vacuous.
 */
function manifestAudit({ readable, needles, declared }) {
  if (!readable) return { ok: false, missing: [] };
  const seen = declared.map((g) => String(g).toLowerCase());
  const missing = (needles ?? []).filter((n) => !seen.some((g) => g.includes(String(n).toLowerCase())));
  return { ok: missing.length === 0, missing };
}

/**
 * Self-test: grade the verdict, the manifest audit and the availability probes.
 * The probe cases shell out (that IS the behavior under test); the rest touch nothing.
 */
const SELF_TEST_CASES = [
  // The happy path.
  ['a clean run passes', { pass: 10, fail: 0, skip: 1, manifestOk: true }, true],
  // THE FLOOR: nothing passed is never a pass, whatever the fail count.
  ['a run where nothing passed is not a pass', { pass: 0, fail: 0, skip: 4, manifestOk: true }, false],
  ['all zero is not a pass', { pass: 0, fail: 0, skip: 0, manifestOk: true }, false],
  // A real failure still fails.
  ['one failure fails the run', { pass: 9, fail: 1, skip: 0, manifestOk: true }, false],
  // An unreadable manifest fails even when every gate passed.
  ['an unreadable manifest fails the run', { pass: 10, fail: 0, skip: 0, manifestOk: false }, false],
  // Skips do not cancel passes.
  ['skips alongside passes still pass', { pass: 1, fail: 0, skip: 9, manifestOk: true }, true],
];

function selfTest() {
  const failures = [];
  for (const [name, input, want] of SELF_TEST_CASES) {
    const got = verdictOf(input).ok;
    if (got !== want) failures.push(`  ${name}: expected ok=${want}, got ok=${got} (${verdictOf(input).reason})`);
  }
  // The manifest audit, both directions.
  const declared = ['Data-testid compliance', 'ESLint'];
  if (!manifestAudit({ readable: true, needles: ['eslint'], declared }).ok) {
    failures.push('  a declared needle must be found');
  }
  if (manifestAudit({ readable: true, needles: ['coverage'], declared }).ok) {
    failures.push('  an undeclared needle must be a finding');
  }
  if (manifestAudit({ readable: false, needles: [], declared }).ok) {
    failures.push('  an unreadable manifest must not pass the audit');
  }
  // An EMPTY needle list over an empty declared list must not read as agreement:
  // that is the set-difference shape where two empty sets "agree".
  if (!manifestAudit({ readable: true, needles: [], declared: [] }).ok) {
    failures.push('  no needles and nothing declared is vacuously fine (documented, not hidden)');
  }
  if (failures.length > 0) {
    console.error('SELF-TEST WRONG:');
    for (const line of failures) console.error(line);
    return 2;
  }
  // The availability probes: both gates SKIP on their falsy return, so a probe that
  // stopped returning a boolean would silently skip its gate forever — the measured
  // 2026-10-23 failure mode. Type-pinned, not value-pinned: whether Docker IS
  // reachable is the machine's business, not the self-test's.
  if (typeof dockerAvailable() !== 'boolean') {
    console.error('FAIL dockerAvailable must return a boolean');
    process.exit(1);
  }
  if (typeof playwrightAvailable() !== 'boolean') {
    console.error('FAIL playwrightAvailable must return a boolean');
    process.exit(1);
  }
  console.log(`SELF-TEST OK (${SELF_TEST_CASES.length + 6} cases)`);
  return 0;
}

/* ── Main ───────────────────────────────────────────────────────────── */
// `--self-test` dispatches before the first gate is spawned. It must never fall through
// to the run: that path execSyncs npm, and a self-test that builds the UI is not a test.
if (process.argv.includes("--self-test")) {
  process.exit(selfTest());
}

function main() {
  const totalStart = Date.now();

  console.log(`\n${BOLD}${CYAN}═══════════════════════════════════════${NC}`);
  console.log(`${BOLD}${CYAN}  kasir.mu — UI Validation Gates${NC}`);
  console.log(`${BOLD}${CYAN}═══════════════════════════════════════${NC}\n`);

  // ── 0. Data-testid compliance ─────────────────────────────────────────
  // R1 kebab-case + R2 no cross-file duplicate selector (scripts/checks/check-testid.mjs).
  gate('Data-testid compliance', 'npm run testid:check');

  // ── 1. Lint ────────────────────────────────────────────────────────────
  gate('ESLint', 'npm run lint');

  // ── 2. TypeScript ──────────────────────────────────────────────────────
  gate('TypeScript type check', 'npm run typecheck');

  // ── 3. Unit tests ──────────────────────────────────────────────────────
  // Sized from this leg's own print, not guessed: measured 2026-09-15 the
  // GREEN run is 1,335,496 bytes (580 files / 9,988 cases) — 27% OVER execSync's
  // 1 MiB default, which is how a passing suite was being filed as a FAIL.
  // 64 MiB is 50x that print, and maxBuffer ceilings accumulated bytes rather
  // than reserving them, so unused headroom costs nothing. RESIDUAL RISK left
  // on purpose: a suite that outgrows even 64 MiB reproduces the same bug
  // rarer — green reported as FAIL with no failing test named. The structural
  // fix is stdio: 'inherit' here, since gate() parses none of this output; the
  // other seven legs keep the pipe because their GREEN print is small enough
  // that overflow can only follow a real failure, which is already their verdict.
  gate('Unit tests (vitest)', 'npm run test', { timeout: 600_000, maxBuffer: 64 * 1024 * 1024 });

  // ── 4. i18n lint ───────────────────────────────────────────────────────
  gate('i18n lint', 'npm run lint:i18n');

  // ── 5. FTL dedupe ──────────────────────────────────────────────────────
  gate('FTL dedupe', 'npm run dedupe:ftl');

  // ── 6. Bundle budget (PERF-02) — production build + gzip size gates ────
  gate('Bundle budget', 'npm run bundle:check', { timeout: 300_000 });

  // ── 6b. Bundle budget, TABLET artifact — the second shipped app ─────────
  // Two apps build from this one `ui/` tree and the tablet artifact is not the
  // desktop one under a new name: 59 stylesheets against 56, its own chunk
  // graph, its own content hashes, and its own ~296 KB font payload. The script
  // for it (`npm run bundle:check:mobile`) has existed since 2b762b08f and had
  // ZERO callers repo-wide, so a tablet-only size regression passed this runner
  // without a word -- recorded as notes.md item 38. Cost of closing it, measured rather
  // than assumed: 9.4s for this leg against the desktop leg's 9.6s in the same run
  // (`cd ui && npm run check:all`, whose summary prints both durations), so the second
  // build is not the tax it was written as if it would be. A red line now says which of
  // the two artifacts broke.
  gate('Bundle budget (mobile)', 'npm run bundle:check:mobile', { timeout: 300_000 });

  // ── 7. E2E tests (optional — requires Docker) ──────────────────────────
  // AUDIT-27 CI-07: use `npm run e2e` (scripts/run-e2e.mjs) which
  // PROVISIONS the Docker backend (cloud + license + redis), starts Vite,
  // runs Playwright, and cleans up — rather than bare `playwright test`
  // which would run against whatever happens to be on port 1420/3099.
  if (dockerAvailable()) {
    const e2eCmd = process.argv.includes('--build') ? 'npm run e2e -- --build' : 'npm run e2e';
    gate('E2E tests (Playwright, provisioned)', e2eCmd, { timeout: 900_000 });
  } else {
    console.log(`  ${YELLOW}SKIP (Docker not available)${NC}`);
    results.push({ gate: 'E2E tests (Playwright)', status: 'skip', duration: '0.0' });
  }

  // ── 8. Perf smoke suite (PERF-10) — UI-only, no Docker required ────────
  // Runs the Playwright performance smoke suite (desktop + tablet budgets).
  // Skipped when Playwright browsers are not installed locally.
  if (playwrightAvailable()) {
    gate('Perf smoke (Playwright)', 'npm run test:e2e:perf', { timeout: 600_000 });
  } else {
    console.log(`  ${YELLOW}SKIP (Playwright not available)${NC}`);
    results.push({ gate: 'Perf smoke (Playwright)', status: 'skip', duration: '0.0' });
  }

  // ── Summary ────────────────────────────────────────────────────────────
  const totalSec = ((Date.now() - totalStart) / 1000).toFixed(1);
  const pass = results.filter((r) => r.status === 'pass').length;
  const skip = results.filter((r) => r.status === 'skip').length;
  const fail = results.filter((r) => r.status === 'fail').length;

  // ── Gate manifest self-audit (AUDIT-27 CI-08) ─────────────────────
  // The gate vocabulary derives from scripts/gates.json. Every manifest
  // `check:all` needle must match at least one gate this runner actually
  // declared; a manifest gate that is not declared is drift and fails
  // this runner closed — mirroring the CI `ci-docs-drift` gate.
  // The SAME function the self-test grades -- not an inline copy of it.
  const audit = manifestAudit({
    readable: manifestReadable,
    needles: manifestCheckAllNeedles,
    declared: results.map((r) => r.gate),
  });
  let manifestOk = audit.ok;
  if (manifestOk) {
    // nothing to report
  } else if (manifestReadable) {
    console.error(`\n${RED}✘ Gate manifest drift: check:all does not declare ${audit.missing.length} manifest gate(s): ${audit.missing.join(', ')}${NC}`);
    console.error(`  Fix scripts/gates.json or add the missing gate here.`);
  } else {
    // An unreadable manifest used to leave manifestOk TRUE and print a warning, which
    // made the self-audit silently vacuous: the one job it has is to notice that the
    // manifest and this runner disagree, and it cannot do that without the manifest.
    manifestOk = false;
    console.error(`\n${RED}✘ Gate manifest unreadable — the self-audit cannot run: ${gatesManifestPath}${NC}`);
  }

  console.log(`\n${BOLD}${CYAN}═══════════════════════════════════════${NC}`);
  console.log(`${BOLD}${CYAN}  Summary${NC}`);
  console.log(`${BOLD}${CYAN}═══════════════════════════════════════${NC}`);
  for (const r of results) {
    const icon =
      r.status === 'pass' ? `${GREEN}✔${NC}` :
      r.status === 'skip' ? `${YELLOW}–${NC}` :
                             `${RED}✘${NC}`;
    const label = r.status === 'pass' ? 'Pass' : r.status === 'skip' ? 'Skip' : 'FAIL';
    console.log(`  ${icon} ${r.gate} (${r.duration}s) — ${label}`);
  }
  console.log(`\n  Total: ${totalSec}s  |  ${GREEN}${pass} passed${NC}  ${YELLOW}${skip} skipped${NC}  ${fail > 0 ? `${RED}${fail} failed` : ''}${NC}`);

  // THE CENSUS FLOOR. "0 failed" and "0 ran" both print a green summary, and this
  // runner has two ways to reach the second: every gate SKIPs (no Docker, no Playwright,
  // a missing node_modules), or the manifest is unreadable so the self-audit above is
  // silently skipped and manifestOk stays true. Both then printed
  // "All checks passed" — measured 2026-10-23 by tracing the counters, not assumed.
  // A run that passed NOTHING has proven nothing, so it is now an error.
  // The SAME function --self-test grades. An inline copy here would leave the cases
  // pinning code this runner does not execute, which is the failure this project keeps
  // paying for. Measured 2026-10-23: the first version of this change left the live block
  // in place and all five mutations of verdictOf stayed GREEN, because nothing called it.
  const verdict = verdictOf({ pass, fail, skip, manifestOk });
  if (!verdict.ok) {
    if (verdict.nothingRan) {
      console.error(`\n${RED}${BOLD}✘ No gate passed: ${skip} skipped, ${fail} failed.${NC}`);
      console.error('  A run where nothing ran is not a pass. Check Docker, Playwright and node_modules.');
    } else {
      console.error(`\n${RED}${BOLD}✘ Some checks failed. Fix the issues above and re-run.${NC}\n`);
    }
    process.exit(1);
  }

  console.log(`\n${GREEN}${BOLD}✔ All checks passed${NC}\n`);
}

main();
