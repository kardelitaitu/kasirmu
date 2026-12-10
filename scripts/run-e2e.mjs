#!/usr/bin/env node
/**
 * scripts/run-e2e.mjs — Unified E2E test runner.
 *
 * Orchestrates the full E2E test suite cross-platform (no bash dependency):
 *   1. Start Docker backend (cloud server, license server, Redis)
 *   2. Start Vite dev server (with Tauri IPC mock)
 *   3. Run Playwright tests
 *   4. Cleanup and report results
 *
 * Usage:
 *   cd ui && npm run e2e                    # full suite
 *   cd ui && npm run e2e:headed             # watch browser
 *   cd ui && npm run e2e:api                # API tests only
 *   cd ui && npm run e2e:ui                 # UI tests only
 *   cd ui && npm run e2e -- --no-docker     # skip Docker (use existing servers)
 *   cd ui && npm run e2e -- e2e/auth.spec.ts  # single spec
 *   cd ui && npm run e2e -- --project=desktop # one Playwright project only
 *   cd ui && npm run e2e -- --build         # rebuild stale E2E images first
 *   cd ui && E2E_LICENSE_PORT=8090 npm run e2e   # PIN the license server's host port
 *                                             (a busy DEFAULT moves by itself)
 *
 * Server isolation: the runner starts its OWN Vite dev server on its own
 * port (E2E_PORT, default 1421 — NOT the Tauri devUrl port 1420) and kills
 * only the PID it spawned. It never probes-for/reuses a server it did not
 * start and never kills by port, so a sibling session's `npm run dev` on
 * 1420 can be neither adopted nor terminated by an E2E run.
 *
 * Published host ports: the stack publishes three (license 8080, cloud 3099,
 * redis 6379 by default) and a developer host very often runs the PRODUCT
 * stack, which holds exactly that trio — so the DEFAULTS were a trap: the
 * suite aborted on a port before running a single test, and the fix was three
 * variables to remember. A busy DEFAULT is now re-guessed (next free port,
 * logged, URLs re-derived); a busy port the caller named in an E2E_*_PORT is
 * still a hard refusal, because silently moving a port someone asked for
 * would test something other than what they asked for.
 *
 * Docker absent: a run that needs the backend (the default, and --api-only)
 * is a SETUP failure — exit 3, zero tests executed — and never a "skipping"
 * line followed by connection errors blamed on the suite. The two flags that
 * legitimately run without a daemon are --no-docker (you supply the servers)
 * and --ui-only (those specs use the Vite dev server + IPC mock).
 *
 * Image freshness: `compose up --pull=missing` never rebuilds a tag that
 * already exists, so a stale e2e-{cloud,license}-server:latest would silently
 * test outdated binaries. The runner therefore refuses to start when a
 * locally-built image predates its own sources — pass --build to rebuild them.
 * Skipped under CI, where the workflow builds the images from the checkout.
 */

import { execSync, spawn } from 'child_process';
import { existsSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { generateKeyPairSync } from 'crypto';
import { fileURLToPath, pathToFileURL } from 'url';
import { dirname, resolve } from 'path';
import http from 'node:http';
import net from 'node:net';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(__dirname, '..');
const UI_DIR = resolve(ROOT, 'ui');

// Parse args
const args = process.argv.slice(2);

/**
 * True when the caller asked to skip Docker — from our own argv, or from
 * npm's swallowed form of the same flag.
 *
 * The form without a separator (npm run e2e:ui --no-docker) is consumed by
 * npm as one of its OWN config flags: it never reaches this script's argv,
 * and npm instead exports npm_config_docker (empty for --no-docker, 'true'
 * for --docker). The runner then read NO_DOCKER as false, took the Docker
 * path and died in the image freshness guard — aborting a run that had
 * explicitly asked for no Docker at all. Honour npm's signal too, so both
 * spellings behave identically. The documented form
 * (npm run e2e:ui -- --no-docker) still arrives through argv, unchanged.
 */
function noDockerRequested() {
  if (args.includes('--no-docker')) return true;
  const npmFlag = process.env.npm_config_docker;
  return npmFlag !== undefined && npmFlag !== 'true';
}

const HEADED = args.includes('--headed');
const API_ONLY = args.includes('--api-only');
const UI_ONLY = args.includes('--ui-only');
const NO_DOCKER = noDockerRequested();
const CHANGED_ONLY = args.includes('--changed-only');
// Rebuild the locally-built E2E images that the freshness guard judges stale,
// instead of aborting. See assertImagesFresh() for the staleness rule.
const BUILD = args.includes('--build');
// Optional --project=<name> passthrough (e.g. --project=desktop) so CI
// can shard the suite by Playwright project (desktop / tablet) instead
// of running the full matrix in a single job. Forwarded verbatim.
const PROJECT = args.find(a => a.startsWith('--project=')) ?? '';
const SPEC_FILES = args.filter(a => !a.startsWith('-'));

/* ── Which published ports the CALLER named ─────────────────────────────
 * Captured here, before the values below are exported back into process.env
 * for compose and Playwright. That export is what makes this necessary: once
 * E2E_LICENSE_PORT is written into the environment, every port looks
 * caller-supplied, and the busy-default re-guess (pickPublishedPort) would
 * never fire. This set is the only record of intent.
 */
const EXPLICIT_PUBLISHED_PORTS = new Set(
  ['E2E_LICENSE_PORT', 'E2E_CLOUD_PORT', 'E2E_REDIS_PORT'].filter(
    (name) => process.env[name] !== undefined && process.env[name] !== '',
  ),
);

/* ── E2E dev-server port (isolation) ────────────────────────────────────
 * The suite owns its own port so it can never adopt or kill a Vite server
 * that belongs to another session. Port 1420 is the Tauri desktop devUrl
 * contract (apps/desktop-tauri/tauri.conf.json) — the human-facing
 * `npm run dev` — so E2E stays off it by default and only moves when the
 * caller asks (E2E_PORT=...). ui/e2e/playwright.config.ts reads the same
 * variable, so runner, readiness poll and Playwright agree on one port.
 */
const E2E_PORT = Number(process.env.E2E_PORT || 1421);
if (!Number.isInteger(E2E_PORT) || E2E_PORT < 1 || E2E_PORT > 65535) {
  console.error(`E2E_PORT must be a TCP port number (got "${process.env.E2E_PORT}").`);
  process.exit(3);
}
const E2E_BASE_URL = `http://localhost:${E2E_PORT}`;
// Propagated to the Playwright child (execSync inherits process.env) so a
// direct-config run and this runner never disagree about the base URL.
if (!process.env.E2E_BASE_URL) process.env.E2E_BASE_URL = E2E_BASE_URL;
// This runner OWNS the dev server for the runs it starts: it spawns Vite on
// E2E_PORT, tracks the child, and reaps that PID at cleanup. Tell
// ui/e2e/playwright.config.ts to declare no webServer of its own, so there is
// exactly ONE owner. Without this the two sides double-spawned: Playwright
// found our server, adopted it, then tore it down mid-run, and every test
// after the first batch died with `page.goto: Could not connect to server`.
process.env.E2E_SERVER_EXTERNAL = '1';

/* ── E2E license-server HOST port ───────────────────────────────────────
 * docker-compose.e2e.yml publishes the license server on the host at this
 * port and keeps 8080 inside the container, so only the host side is
 * configurable. It exists so an unrelated stack holding 8080 cannot block the
 * suite: measured 2026-11-13, a foreign container listening on
 * 0.0.0.0:8080 made `compose up` fail with "Bind for 0.0.0.0:8080 failed:
 * port is already allocated" and the run exited 3 having executed nothing.
 *
 * 8080 stays the default, so every existing invocation, doc and CI workflow
 * keeps working unchanged. The same value is exported as LICENSE_SERVER_URL
 * for ui/e2e/api.spec.ts (which already reads that variable and otherwise
 * defaults to localhost:8080), so the published port and the URL the specs
 * dial come from ONE source and cannot drift apart.
 */
const E2E_LICENSE_PORT = Number(process.env.E2E_LICENSE_PORT || 8080);
if (!Number.isInteger(E2E_LICENSE_PORT) || E2E_LICENSE_PORT < 1 || E2E_LICENSE_PORT > 65535) {
  console.error(`E2E_LICENSE_PORT must be a TCP port number (got "${process.env.E2E_LICENSE_PORT}").`);
  process.exit(3);
}
// Exported for two children: `docker compose`, which interpolates the
// publishing side, and the Playwright process, whose api.spec.ts reads
// LICENSE_SERVER_URL. execSync/spawn both inherit process.env.
process.env.E2E_LICENSE_PORT = String(E2E_LICENSE_PORT);
// Whether THIS runner derived the URL (rename it if the published port moves);
// a URL the caller supplied is theirs and is never rewritten.
const LICENSE_SERVER_URL_OWNED = !process.env.LICENSE_SERVER_URL;
if (!process.env.LICENSE_SERVER_URL) {
  process.env.LICENSE_SERVER_URL = `http://localhost:${E2E_LICENSE_PORT}`;
}

/* ── E2E cloud-server HOST port ─────────────────────────────────────────
 * Same shape and reason as the license port above. The compose file gained
 * E2E_CLOUD_PORT on 2026-12-08 so a local stack holding 3099 cannot block the
 * suite -- which makes the HOST side movable, which means the URL the specs
 * dial must move WITH it: ui/e2e/api.spec.ts reads CLOUD_SERVER_URL and
 * otherwise defaults to localhost:3099. An override without this derivation
 * leaves the specs talking to whatever foreign stack still holds 3099 -- the
 * adoption defect the port guard below exists to prevent, one layer out.
 */
const E2E_CLOUD_PORT = Number(process.env.E2E_CLOUD_PORT || 3099);
if (!Number.isInteger(E2E_CLOUD_PORT) || E2E_CLOUD_PORT < 1 || E2E_CLOUD_PORT > 65535) {
  console.error(`E2E_CLOUD_PORT must be a TCP port number (got "${process.env.E2E_CLOUD_PORT}").`);
  process.exit(3);
}
process.env.E2E_CLOUD_PORT = String(E2E_CLOUD_PORT);
const CLOUD_SERVER_URL_OWNED = !process.env.CLOUD_SERVER_URL;
if (!process.env.CLOUD_SERVER_URL) {
  process.env.CLOUD_SERVER_URL = `http://localhost:${E2E_CLOUD_PORT}`;
}

/* ── ANSI helpers ───────────────────────────────────────────────────── */
const GREEN  = '\x1b[32m';
const RED    = '\x1b[31m';
const YELLOW = '\x1b[33m';
const CYAN   = '\x1b[36m';
const BOLD   = '\x1b[1m';
const NC     = '\x1b[0m';

/* ── State ──────────────────────────────────────────────────────────── */
let viteProcess = null;
let dockerStarted = false;
let cleanupDone = false;

// DOCKER-06: the E2E Redis image is pinned to an immutable digest in
// docker-compose.e2e.yml. We pre-pull it here with bounded retries so
// `compose up --wait` never stalls on a transient registry rate limit
// (the observed `toomanyrequests` CI failures). Keep in sync with the
// digest in docker-compose.e2e.yml.
const E2E_REDIS_IMAGE =
  'public.ecr.aws/docker/library/redis:7-alpine@sha256:ff02b58f971e7d7d156a1267e283fcbbeee91773b6aa36c49dac28ecfe28eadf';

/** Synchronous cross-platform sleep (Node has no sync sleep built in). */
function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

/** Pull the pinned Redis image, retrying transient failures with backoff. */
function prePullRedis() {
  const attempts = 3;
  for (let i = 1; i <= attempts; i++) {
    log('Docker', `Pre-pulling Redis (attempt ${i}/${attempts})...`);
    try {
      execSync(`docker pull ${E2E_REDIS_IMAGE}`, { stdio: 'pipe', timeout: 120_000 });
      log('Docker', 'Redis pre-pulled.');
      return;
    } catch (err) {
      if (i === attempts) {
        log('Docker', `${RED}Redis pre-pull failed after ${attempts} attempts.${NC}`);
        throw new Error(`Redis pre-pull failed: ${err.message || err}`);
      }
      log('Docker', `Retry ${i}/${attempts} in 15s...`);
      sleepSync(15_000); // bounded backoff
    }
  }
}

function log(label, msg) {
  const ts = new Date().toISOString().slice(11, 19);
  console.log(`  ${CYAN}[${ts}]${NC} ${label} ${msg}`);
}

/**
 * True when something is listening on `port` on EITHER loopback family.
 *
 * Both families must be probed: Vite binds IPv6 loopback ([::1]) in this
 * environment, so a 127.0.0.1-only probe reports "free" while a server is
 * demonstrably answering on the port — which is exactly how an earlier
 * version of this guard let a foreign server be adopted undetected, and why
 * a run then died with `page.goto: Could not connect to server` the moment
 * that foreign server went away.
 */
function portInUse(port) {
  const probe = (host) => new Promise((done) => {
    const socket = net.connect({ port, host });
    const settle = (inUse) => { socket.destroy(); done(inUse); };
    socket.setTimeout(2_000);
    socket.once('connect', () => settle(true));
    socket.once('timeout', () => settle(false));
    socket.once('error', () => settle(false));
  });
  return Promise.all([probe('127.0.0.1'), probe('::1')]).then(r => r.some(Boolean));
}

/**
 * Re-guess a published host port when the DEFAULT collides with a listener.
 *
 * Measured 2026-12-08: a developer host running the product compose stack
 * (`ops/docker/docker-compose.yml`, which publishes 8080 / 3099 / 6379) holds
 * exactly the trio the E2E stack wants, so `npm run e2e` with no variables
 * aborted on a port and executed zero tests. The ports were parameterizable
 * but the defaults were not survivable, which made a documented knob the only
 * way through — and a gate you must remember three variables to run is a gate
 * that quietly stops running.
 *
 * Intent ordering is the whole rule: an explicit E2E_*_PORT is an instruction
 * and a busy explicit port still fails loudly (the caller is told the remedy),
 * while a default is the runner's guess and a colliding guess is simply
 * re-guessed. Returns `requested` unchanged when the caller was explicit or
 * nothing free is found in range, so the existing refusal path still speaks.
 */
async function pickPublishedPort(requested, explicit, probe = portInUse) {
  if (!(await probe(requested))) return requested;
  if (explicit) return requested;
  for (let port = requested + 1; port <= requested + 50 && port < 65535; port++) {
    if (!(await probe(port))) return port;
  }
  return requested;
}

/**
 * Resolve one published port, announcing the move when a default is re-guessed.
 * Returns the port to publish; the caller derives URLs from it.
 */
async function resolvePublishedPort(requested, envName, label) {
  const port = await pickPublishedPort(requested, EXPLICIT_PUBLISHED_PORTS.has(envName));
  if (port !== requested) {
    process.env[envName] = String(port);
    log(
      'Docker',
      `${label} host port ${requested} is busy — publishing on ${port} instead ` +
      `(pin it with ${envName}=${port}).`,
    );
  }
  return port;
}

/**
 * Refuse to run when the E2E port is already taken.
 *
 * Adoption is the defect this whole file was changed for: if some other
 * process already listens on E2E_PORT — a second concurrent E2E run, or a
 * leftover server — starting our own Vite would fail (--strictPort) while
 * the readiness poll silently resolved against the foreign listener, and
 * Playwright would then test someone else's server until that server went
 * away. Failing loudly here is the only outcome that cannot be mistaken for
 * a green run. This is a plain loopback connect, so it needs no netstat/lsof
 * and cannot be fooled by a port that merely lingers in TIME_WAIT (no
 * listener accepts there).
 */
async function assertE2ePortFree() {
  if (await portInUse(E2E_PORT)) {
    throw new Error(
      `Port ${E2E_PORT} is already in use by another process — refusing to adopt ` +
      `a server this run did not start. Stop it, or pick another port: ` +
      `E2E_PORT=1431 npm run e2e:ui`
    );
  }
}

/**
 * Why the last dockerAvailable() call returned false, as docker said it.
 *
 * Kept so the fatal path can quote the daemon's own words instead of a
 * generic "Docker not available": the two shapes seen here ("cannot find the
 * file specified" for a stopped pipe, and a permission error for a daemon
 * the user's shell cannot reach) have different remedies, and the message is
 * the only place a reader can tell them apart.
 */
let dockerUnavailableReason = null;

/** Check whether Docker is available (daemon reachable). */
function dockerAvailable() {
  try {
    execSync('docker info', { stdio: 'pipe', timeout: 10_000 });
    return true;
  } catch (e) {
    const text = String(e.stderr ?? e.stdout ?? e.message ?? '').trim();
    dockerUnavailableReason = text.split(/\r?\n/).map(l => l.trim()).filter(Boolean).pop() ?? null;
    return false;
  }
}

/**
 * What a missing Docker daemon means for THIS run.
 *
 *   'not-requested'        --no-docker: the caller supplies its own servers.
 *   'available'            the daemon answered.
 *   'unavailable-ui-only'  Docker is down and only the UI specs were asked for.
 *                          They run against the Vite dev server + IPC mock, so
 *                          there is no backend to miss.
 *   'unavailable-fatal'    Docker is down and specs that need the backend are
 *                          about to run.
 *
 * The fatal case used to be a soft skip: the runner logged "Not available —
 * skipping." in yellow and started Vite anyway, so the first API spec failed
 * on a connection error and the banner blamed the suite. A run that never
 * reached its backend is a setup failure, not a test failure, and the exit
 * code has to say so.
 */
function dockerPlan({ noDocker, uiOnly, available }) {
  if (noDocker) return 'not-requested';
  if (available) return 'available';
  return uiOnly ? 'unavailable-ui-only' : 'unavailable-fatal';
}

export { dockerPlan, pickPublishedPort };

/* ── E2E image freshness guard ─────────────────────────────────────── */

/**
 * The two E2E services whose images are built from this repository rather
 * than pulled from a registry. `paths` is the set of tracked paths that can
 * actually change each image, mirroring the Dockerfile COPY lines and
 * .dockerignore — deliberately NOT the whole repo, so an unrelated edit
 * (docs, ui/) never demands a multi-minute Rust rebuild.
 */
const LOCAL_BUILD_CONTEXTS = [
  {
    service: 'e2e-license-server',
    image: 'e2e-license-server:latest',
    paths: ['apps/license-server'],
  },
  {
    service: 'e2e-cloud-server',
    image: 'e2e-cloud-server:latest',
    // ops/docker/Dockerfile.server: Compose is given --project-directory, so
    // the context is still the repo root; .dockerignore drops
    // ui/, docs/, apps/desktop-tauri and apps/mobile-tauri, and cargo only
    // builds the kasirmu-cloud package — so apps/license-server and
    // apps/unified cannot change this binary.
    paths: [
      'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml',
      'ops/docker/Dockerfile.server', '.dockerignore',
      'crates', 'foundation', 'platform', 'modules',
      'apps/cloud-server',
      'scripts/docker-entrypoint.sh', 'scripts/updater-compat-check',
    ],
  },
];

/**
 * Effective build time of an image: the newer of Docker's `.Created` and the
 * stamp this runner wrote after its last successful build.
 *
 * Both inputs may be null (no image, no stamp); 0 means "never built", which
 * makes every source newer than the image — the stale verdict the guard wants.
 * Kept exported and pure so the cache-hit rule is testable without Docker.
 */
export function effectiveBuildMs(dockerCreatedMs, stampedMs) {
  return Math.max(dockerCreatedMs ?? 0, stampedMs ?? 0);
}

/** Creation time of a local image in ms, or null when the image is absent. */
function imageCreatedMs(image) {
  try {
    const out = execSync(`docker image inspect ${image} --format "{{.Created}}"`, {
      stdio: 'pipe', timeout: 15_000,
    }).toString().trim();
    const ms = Date.parse(out);
    return Number.isNaN(ms) ? null : ms;
  } catch {
    return null; // no such image locally
  }
}

/** Timestamp of the last commit touching any of `paths`, in ms (0 if unknown). */
function lastCommittedChangeMs(paths) {
  try {
    const quoted = paths.map(p => `"${p}"`).join(' ');
    const out = execSync(`git log -1 --format=%ct -- ${quoted}`, {
      stdio: 'pipe', timeout: 15_000, cwd: ROOT,
    }).toString().trim();
    return out ? Number(out) * 1000 : 0;
  } catch {
    return 0; // shallow clone / no matching history — treat as fresh
  }
}

/** True when `paths` has uncommitted or untracked changes. */
function hasUncommittedChanges(paths) {
  try {
    const quoted = paths.map(p => `"${p}"`).join(' ');
    const out = execSync(`git status --porcelain -- ${quoted}`, {
      stdio: 'pipe', timeout: 15_000, cwd: ROOT,
    }).toString().trim();
    return out.length > 0;
  } catch {
    return false;
  }
}

const iso = ms => new Date(ms).toISOString().slice(0, 19) + 'Z';

/**
 * Local, never-committed record of when THIS runner last built each image.
 *
 * Why it is needed: the image's own `.Created` is not a usable build clock.
 * BuildKit reuses the cached image config when every layer is a cache hit, so a
 * rebuild that produced no new layers exports a config whose `created` is
 * INHERITED from the previous build — measured 2026-12-10: a fully-cached
 * `docker compose build e2e-license-server` (exit 0, every layer CACHED) left
 * `.Created` at 2026-12-08T08:49:46Z, so `--build` did not advance the clock the
 * guard below reads, and the next run refused the very images it had just
 * rebuilt. A cached build still proves the answer: its bytes ARE the current
 * sources, because a cache hit is keyed on them.
 *
 * The stamp is a floor, never an override: the effective build time is
 * max(docker `.Created`, stamp). A stamp ahead of the image means this runner
 * rebuilt it; a stamp behind an externally-built image is ignored.
 */
const BUILD_STAMPS_PATH = resolve(ROOT, '.e2e-image-stamps.json');

function readBuildStamps() {
  try {
    const parsed = JSON.parse(readFileSync(BUILD_STAMPS_PATH, 'utf8'));
    return (parsed && typeof parsed === 'object') ? parsed : {};
  } catch {
    return {};
  }
}

function recordBuildStamp(image) {
  const stamps = readBuildStamps();
  stamps[image] = Date.now();
  try {
    writeFileSync(BUILD_STAMPS_PATH, `${JSON.stringify(stamps, null, 2)}\n`);
  } catch (err) {
    // Advisory only: losing a stamp re-arms the stale verdict, it never
    // produces a false-fresh one, so a read-only checkout still runs E2E.
    log('Docker', `Could not record the build stamp for ${image}: ${err.message}`);
  }
}

/**
 * Classify the locally-built services into `missing` (no image at all) and
 * `stale` (an image that predates its own sources).
 *
 * Why this exists: `compose up --pull=missing` only fetches tags that are
 * missing — it NEVER rebuilds a tag that already exists. A long-lived
 * `e2e-license-server:latest` therefore keeps serving the bytes from whenever
 * it was last built, and a green E2E run silently means "tested an outdated
 * binary". This bit us on 2026-08-31: a local image from 08-03 answered
 * /api/health with PocketBase's built-in envelope while CI (which builds
 * fresh) returned the bindHealthOverride payload, making a correct test look
 * wrong. The guard turns that invisible trap into a loud, actionable stop.
 *
 * `missing` is kept separate because it carries no stale-bytes risk — compose
 * builds an absent image during `up` anyway — so the runner just does that
 * up front instead of adding first-run friction.
 */
function classifyImages() {
  const missing = [];
  const stale = [];
  for (const ctx of LOCAL_BUILD_CONTEXTS) {
    // Effective build time: the newer of Docker's own `.Created` and the
    // local stamp this runner wrote after its last successful build.
    const created = effectiveBuildMs(imageCreatedMs(ctx.image),
      readBuildStamps()[ctx.image]);
    if (created === null) {
      missing.push({ ...ctx, reason: 'image has not been built yet' });
      continue;
    }
    const changed = lastCommittedChangeMs(ctx.paths);
    if (created < changed) {
      stale.push({
        ...ctx,
        reason: `built ${iso(created)} predates the last change to its `
              + `build context (${iso(changed)})`,
      });
      continue;
    }
    if (hasUncommittedChanges(ctx.paths)) {
      stale.push({
        ...ctx,
        reason: `has uncommitted changes in its build context (image built `
              + `${iso(created)})`,
      });
    }
  }
  return { missing, stale };
}

/** Build the named compose services from the E2E compose file. */
function buildServices(services) {
  for (const { service, image, reason } of services) {
    log('Docker', `Building ${service} — ${reason}`);
    execSync(
      `docker compose --project-directory "${ROOT}" -f "${ROOT}/ops/docker/docker-compose.e2e.yml" build ${service}`,
      { stdio: 'inherit', timeout: 2_400_000 },
    );
    // A fully-cached build leaves `.Created` where it was, so stamp it here
    // or the guard refuses these very images on the next run.
    recordBuildStamp(image);
    log('Docker', `Built ${image} (effective build time ${iso(Math.max(imageCreatedMs(image) ?? 0, readBuildStamps()[image] ?? 0))}).`);
  }
}

/**
 * Abort unless every locally-built E2E image is at least as new as its
 * sources. With --build, rebuild the stale ones in place instead.
 *
 * Skipped under CI: both E2E workflows build these images from the exact
 * checkout immediately before running the suite, so the guard is a no-op
 * there — and it must never become a new way to fail a green pipeline.
 */
function assertImagesFresh() {
  // The guard protects against testing stale Docker BINARIES. A --no-docker
  // run starts no containers and consumes none of these images (the UI specs
  // run against the Vite dev server + dev-mock on :1420), so there is nothing
  // to protect and nothing to refuse. Skip it explicitly rather than relying
  // on startDocker() never being called on this path.
  if (NO_DOCKER) {
    log('Docker', 'Freshness guard skipped (--no-docker).');
    return;
  }
  if (process.env.CI) {
    log('Docker', 'CI detected — trusting the images built by the workflow.');
    return;
  }
  const { missing, stale } = classifyImages();
  // Absent images are built unconditionally: there are no stale bytes to
  // test, and this is what `compose up` would have done anyway.
  if (missing.length > 0) buildServices(missing);
  if (stale.length === 0) return;

  if (BUILD) {
    buildServices(stale);
    log('Docker', 'Stale images rebuilt.');
    return;
  }

  log('Docker', `${RED}E2E images are stale — refusing to run tests against `
    + `outdated binaries.${NC}`);
  for (const { image, reason } of stale) {
    console.log(`    ${YELLOW}•${NC} ${image}: ${reason}`);
  }
  console.log('');
  log('Docker', `Rebuild them and re-run:  ${BOLD}npm run e2e -- --build${NC}`);
  log('Docker', `Or build one directly:    docker compose --project-directory . -f ops/docker/docker-compose.e2e.yml build ${stale[0].service}`);
  throw new Error('stale E2E images');
}

/**
 * Ensure OZ_LICENSE_PRIVATE_KEY is set for the license server.
 *
 * If the user has already set OZ_LICENSE_PRIVATE_KEY in their environment,
 * use it as-is (honouring explicit configuration). Otherwise, generate a
 * throwaway RSA-2048 key pair with Node's built-in crypto module so the
 * E2E license server container can boot. The generated key is for testing
 * only — it is not committed, never persisted, and discarded on cleanup.
 *
 * NOTE: The generated key does NOT match the committed public key
 * (crates/kasirmu-core/oz-license.key.pub). Tests that verify real license
 * signatures must provide a real OZ_LICENSE_PRIVATE_KEY instead.
 */
function ensureLicenseKey() {
  if (process.env.OZ_LICENSE_PRIVATE_KEY) {
    log('License', 'Using OZ_LICENSE_PRIVATE_KEY from environment.');
    return;
  }
  log('License', 'Generating throwaway RSA-2048 key for E2E license server...');
  const { privateKey } = generateKeyPairSync('rsa', {
    modulusLength: 2048,
    publicKeyEncoding: { type: 'spki', format: 'der' },
    privateKeyEncoding: { type: 'pkcs8', format: 'pem' },
  });
  // Escape literal newlines to \n so the PEM survives shell/env boundaries
  // intact. The Go license server's normalizePEM() reverses this on receipt.
  process.env.OZ_LICENSE_PRIVATE_KEY = privateKey.replace(/\n/g, '\\n');
  log('License', 'Throwaway key generated (valid for this session only).');
}

/**
 * Dump recent logs from all E2E services for diagnosis.
 * Called on docker compose failure, before cleanup removes containers.
 */
function dumpContainerLogs() {
  try {
    log('Docker', 'Dumping service logs for diagnosis...');
    execSync(
      `docker compose --project-directory "${ROOT}" -f "${ROOT}/ops/docker/docker-compose.e2e.yml" logs --tail 100`,
      { stdio: 'inherit', timeout: 15_000 },
    );
    log('Docker', 'Container status:');
    execSync(
      `docker compose --project-directory "${ROOT}" -f "${ROOT}/ops/docker/docker-compose.e2e.yml" ps -a`,
      { stdio: 'inherit', timeout: 10_000 },
    );
  } catch {
    // Log dumping is best-effort — don't mask the original error.
    log('Docker', '(Could not retrieve container logs — containers may already be gone.)');
  }
}

/** Start Docker E2E services. */
async function startDocker() {
  // Resolve the three published host ports before `compose up`. A busy DEFAULT
  // is re-guessed (resolvePublishedPort) because the product stack holds all
  // three; a busy port the caller NAMED still refuses here, with the remedy,
  // in seconds rather than after a multi-minute image build. --no-docker never
  // reaches this function, so a caller supplying its own servers is unaffected.
  const licensePort = await resolvePublishedPort(E2E_LICENSE_PORT, 'E2E_LICENSE_PORT', 'License-server');
  const cloudPort = await resolvePublishedPort(E2E_CLOUD_PORT, 'E2E_CLOUD_PORT', 'Cloud-server');
  // The specs dial a URL, not a port, so a moved port must move its URL too —
  // unless the caller supplied the URL, which is then theirs to keep.
  if (licensePort !== E2E_LICENSE_PORT && LICENSE_SERVER_URL_OWNED) {
    process.env.LICENSE_SERVER_URL = `http://localhost:${licensePort}`;
  }
  if (cloudPort !== E2E_CLOUD_PORT && CLOUD_SERVER_URL_OWNED) {
    process.env.CLOUD_SERVER_URL = `http://localhost:${cloudPort}`;
  }
  if (await portInUse(licensePort)) {
    throw new Error(
      `License-server host port ${licensePort} is already in use by another ` +
      `process, so the E2E stack cannot be published. Pick a free port: ` +
      `E2E_LICENSE_PORT=${licensePort + 1} npm run e2e`
    );
  }
  if (await portInUse(cloudPort)) {
    throw new Error(
      `Cloud-server host port ${cloudPort} is already in use by another ` +
      `process, so the E2E stack cannot be published. Pick a free port: ` +
      `E2E_CLOUD_PORT=${cloudPort + 1} npm run e2e`
    );
  }
  // Redis completes the trio: all three published ports are movable, so a
  // local stack can never again block the suite the way the memory stack did.
  const requestedRedisPort = Number(process.env.E2E_REDIS_PORT || 6379);
  if (!Number.isInteger(requestedRedisPort) || requestedRedisPort < 1 || requestedRedisPort > 65535) {
    console.error(`E2E_REDIS_PORT must be a TCP port number (got "${process.env.E2E_REDIS_PORT}").`);
    process.exit(3);
  }
  const E2E_REDIS_PORT = await resolvePublishedPort(requestedRedisPort, 'E2E_REDIS_PORT', 'Redis');
  process.env.E2E_REDIS_PORT = String(E2E_REDIS_PORT);
  if (await portInUse(E2E_REDIS_PORT)) {
    throw new Error(
      `Redis host port ${E2E_REDIS_PORT} is already in use by another process, so ` +
      `the E2E stack cannot be published. Pick a free port: E2E_REDIS_PORT=${E2E_REDIS_PORT + 1} npm run e2e`
    );
  }
  log('Docker', 'Starting E2E services...');
  // Pre-flight: compose auto-reads the repo-root .env and dies with a
  // terse "key cannot contain a space" on a poisoned line (2026-08-31
  // outage). Fail here instead, with every offending line numbered.
  const envPath = `${ROOT}/.env`;
  if (existsSync(envPath)) {
    try {
      execSync(`node "${ROOT}/scripts/validate-env.mjs" "${envPath}"`, {
        stdio: 'inherit',
        timeout: 15_000,
      });
    } catch {
      log('Docker', `${RED}.env failed validation — fix the lines above (comment out note lines; a # prefix is always safe).${NC}`);
      process.exit(1);
    }
  }
  // Freshness guard runs BEFORE the compose try/catch: its own message is
  // the actionable one, and must not be relabelled "Failed to start
  // services" with a container-log dump.
  assertImagesFresh();
  try {
    prePullRedis();
    execSync(
      `docker compose --project-directory "${ROOT}" -f "${ROOT}/ops/docker/docker-compose.e2e.yml" up -d --wait --pull=missing`,
      { stdio: 'inherit', timeout: 120_000 },
    );
    dockerStarted = true;
    log('Docker', 'Services ready.');
  } catch (err) {
    dockerStarted = true; // containers may be partially up — let cleanup tear them down
    log('Docker', `${RED}Failed to start services.${NC}`);
    dumpContainerLogs();
    throw new Error(`Docker compose failed: ${err.message || err}`);
  }
}
/** Stop Docker E2E services. */
function stopDocker() {
  if (!dockerStarted) return;
  log('Docker', 'Stopping E2E services...');
  try {
    execSync(
      `docker compose --project-directory "${ROOT}" -f "${ROOT}/ops/docker/docker-compose.e2e.yml" down -v`,
      { stdio: 'pipe', timeout: 60_000 },
    );
    dockerStarted = false;
    log('Docker', 'Stopped.');
  } catch (e) {
    log('Docker', `Cleanup warning: ${e.message.slice(0, 80)}`);
  }
}

/** Start Vite dev server, return when ready. */
function startVite() {
  return new Promise((resolvePromise, reject) => {
    // Always start OUR OWN server. There is deliberately no "is something
    // already listening? then reuse it" probe here: a server we did not
    // spawn cannot be distinguished from a sibling session's `npm run dev`,
    // and adopting one made the whole run fail the moment that foreign
    // server went away (page.goto: net::ERR_CONNECTION_REFUSED). Ownership
    // is tracked by the child PID we hold below, never by the port.
    log('Vite', `Starting dev server on port ${E2E_PORT}...`);
    // --port/--strictPort on the command line rather than a new package.json
    // script: it keeps `npm run dev` (the Tauri devUrl contract on 1420)
    // untouched and makes the port E2E's, not the config's.
    // vite/bin/vite.js is invoked directly so the tracked PID is vite itself
    // (the real listener) instead of the shell wrapper `npx` would leave
    // behind on Windows — which is what makes the SIGTERM below sufficient.
    viteProcess = spawn(
      process.execPath,
      [resolve(UI_DIR, 'node_modules/vite/bin/vite.js'), '--port', String(E2E_PORT), '--strictPort'],
      {
        cwd: UI_DIR,
        stdio: ['ignore', 'pipe', 'pipe'],
        // Own process group on POSIX so stopVite can signal the whole TREE. The
        // dev server spawns a worker that inherits the listening socket, and a
        // pid-only SIGTERM left that worker holding E2E_PORT after a CLEAN run --
        // measured 2026-12-08: the next run refused with "Port 1421 is already
        // in use by another process" until the orphan was killed by hand. Windows
        // keeps the old shape (a detached child gets its own console there), and
        // the kill's fallback covers both.
        detached: process.platform !== 'win32',
        // Hide the dev-mode DevToolbar overlay during E2E — it floats
        // bottom-right at tooltip z-index and would intercept clicks on
        // POS action buttons (App.tsx reads VITE_DEV_TOOLBAR to disable it).
        env: { ...process.env, VITE_DEV_TOOLBAR: '0' },
      },
    );

    let outputBuffer = '';
    let isReady = false;
    // Set when our own child reports it could not take the port. Without this
    // --strictPort's failure is masked by the readiness poll: the poll accepts
    // ANY listener on the port, so a foreign server holding E2E_PORT would be
    // reported as "our server is ready" and the run would test it.
    let failed = false;
    let pollInterval = null;
    const startupTimeout = Number(process.env.VITE_STARTUP_TIMEOUT || '120000');

    const markReady = () => {
      if (isReady || failed) return;
      isReady = true;
      if (pollInterval) clearInterval(pollInterval);
      clearTimeout(timeout);
      log('Vite', 'Ready.');
      resolvePromise();
    };

    const timeout = setTimeout(() => {
      if (pollInterval) clearInterval(pollInterval);
      if (isReady) return;
      const tail = outputBuffer.split('\n').filter(Boolean).slice(-40).join('\n');
      reject(new Error(
        `Vite dev server failed to start within ${startupTimeout / 1000}s.\n` +
        `--- last Vite output (${process.env.VITE_LOG_LEVEL || 'default'}): ---\n${tail || '(no output captured)'}`
      ));
    }, startupTimeout);

    const onData = (data) => {
      outputBuffer += data.toString();
      if (isReady || failed) return;
      // Our OWN child could not bind the port — a hard failure, not something
      // to wait out, and it must beat the poll below.
      if (/is already in use|EADDRINUSE/i.test(outputBuffer)) {
        failed = true;
        if (pollInterval) clearInterval(pollInterval);
        clearTimeout(timeout);
        reject(new Error(
          `Vite could not bind port ${E2E_PORT} (already in use). Refusing to ` +
          `adopt the server holding it — stop that process or set E2E_PORT to a free port.`
        ));
        return;
      }
      if (outputBuffer.includes('Local:') || outputBuffer.includes(`localhost:${E2E_PORT}`) || outputBuffer.includes('ready in')) {
        markReady();
      }
    };

    viteProcess.stdout.on('data', onData);
    viteProcess.stderr.on('data', onData);

    // Active HTTP poll every 250ms so we don't rely solely on stdout chunking in non-TTY CI
    pollInterval = setInterval(() => {
      if (isReady || failed) return;
      const req = http.get(`http://127.0.0.1:${E2E_PORT}`, (res) => {
        req.destroy();
        markReady();
      });
      req.on('error', () => {
        // Not ready yet
      });
    }, 250);

    viteProcess.on('error', (err) => {
      if (pollInterval) clearInterval(pollInterval);
      clearTimeout(timeout);
      failed = true;
      if (!isReady) reject(err);
    });

    viteProcess.on('exit', (code) => {
      if (pollInterval) clearInterval(pollInterval);
      clearTimeout(timeout);
      if (!isReady && code !== 0 && !outputBuffer.includes('ready')) {
        failed = true;
        reject(new Error(`Vite exited with code ${code}`));
      }
    });
  });
}

/**
 * Stop the Vite dev server WE started.
 *
 * Kills exactly the child PID we spawned and nothing else. The previous
 * `killByPort(1420)` fallback terminated whatever held the port — including
 * a sibling session's `npm run dev` that we had adopted at startup. Losing
 * that kill means a crashed runner could in principle leak its own child,
 * which is the deliberate trade: a leaked process we own is recoverable,
 * a colleague's dev server we killed is not.
 */
function stopVite() {
  if (viteProcess) {
    log('Vite', 'Stopping dev server...');
    try {
      if (process.platform !== 'win32') {
        // The process GROUP (negative pid): the spawned node plus the dev-server
        // worker that actually holds the listening socket. A leak here blocks the
        // NEXT run at assertE2ePortFree() -- see the spawn comment.
        process.kill(-viteProcess.pid, 'SIGTERM');
      } else {
        viteProcess.kill('SIGTERM');
      }
    } catch {
      // No group (already gone, or a platform without it): the direct signal.
      try {
        viteProcess.kill('SIGTERM');
      } catch {
        /* the child is already down */
      }
    }
    viteProcess = null;
  }
}

/**
 * Get the list of E2E spec files changed relative to the default branch.
 * Returns an empty array if git detection fails or there's no diff.
 */
function getChangedSpecs() {
  try {
    // Try origin/main first, then origin/master, then main
    const refs = ['origin/main', 'origin/master', 'main'];
    let mergeBase;
    for (const ref of refs) {
      try {
        mergeBase = execSync(
          `git merge-base HEAD "${ref}"`,
          { stdio: 'pipe', timeout: 10_000, cwd: ROOT },
        ).toString().trim();
        if (mergeBase) break;
      } catch {}
    }
    if (!mergeBase) return [];

    // git diff --name-only outputs paths relative to repo root,
    // so we run from ROOT with pattern ui/e2e/** to get
    // results like "ui/e2e/auth.spec.ts", then strip ui/ prefix.
    // AUDIT-27 CI-02: widened from `ui/e2e/*.spec.ts` (top-level only)
    // to `ui/e2e/**` so spec files in nested directories are found and
    // the skip path is not silently hit for valid spec locations.
    const changed = execSync(
      `git diff --name-only "${mergeBase}" -- 'ui/e2e/**'`,
      { stdio: 'pipe', timeout: 10_000, cwd: ROOT },
    ).toString().trim().split('\n').filter(Boolean);

    return changed.map(f => {
      let cleaned = f.replace(/^ui\//, '');
      if (cleaned.startsWith('e2e/e2e/')) cleaned = cleaned.replace(/^e2e\/e2e\//, 'e2e/');
      return cleaned;
    });
  } catch {
    return [];
  }
}

/**
 * Every UI spec on disk, as repo-relative `e2e/<name>.spec.ts` paths.
 *
 * The run's population must come from the directory, not a hand-kept list: the
 * old `--ui-only` array named 10 paths while 29 specs existed, so 17 of them —
 * including tablet-viewport and kds — were never executed by the documented
 * command, and a green run reported nothing about the gap. A new spec is now
 * picked up by existing.
 */
function collectSpecFiles() {
  try {
    return readdirSync(resolve(UI_DIR, 'e2e'))
      .filter((f) => f.endsWith('.spec.ts'))
      .sort()
      .map((f) => `e2e/${f}`);
  } catch {
    return [];
  }
}

/** Run Playwright tests. */
function runPlaywright() {
  let cmd = `npx playwright test --config e2e/playwright.config.ts`;

  if (PROJECT) cmd += ` ${PROJECT}`;
  if (HEADED) cmd += ' --headed';

  // Determine which spec files to run
  let specs = SPEC_FILES;

  // --changed-only overrides explicit spec files when none given
  if (specs.length === 0 && CHANGED_ONLY) {
    const changed = getChangedSpecs();
    if (changed.length > 0) {
      log('Playwright', `Changed-only: ${changed.length} spec(s) modified`);
      specs = changed;
    } else {
      // AUDIT-27 CI-02: zero executed tests must NOT report as a full
      // pass. Return a distinct `skipped` status that main() turns into
      // a distinct exit code + banner instead of "All E2E tests passed".
      log('Playwright', `Changed-only: no E2E specs changed — SKIPPED (0 tests executed).`);
      return 'skipped';
    }
  }

  if (specs.length === 0) {
    if (API_ONLY) {
      specs = ['e2e/api.spec.ts'];
    } else if (UI_ONLY) {
      // `--ui-only` documents itself as "All UI E2E tests (excl. API)"
      // (ui/README.md). It used to be a hand-maintained list of 10 paths, which
      // silently stopped running 17 of the 29 specs on disk — a new spec was
      // simply never executed, and a green run said nothing about it. Derive
      // the population from the directory instead, so adding a spec is enough
      // to make it run.
      specs = collectSpecFiles().filter((f) => !f.endsWith('api.spec.ts'));
    }
  }

  if (specs.length > 0) {
    cmd += ' ' + specs.map(f => {
      let p = f.replace(/^ui\//, '');
      if (p.startsWith('e2e/e2e/')) p = p.replace(/^e2e\/e2e\//, 'e2e/');
      return p.startsWith('e2e/') ? p : `e2e/${p}`;
    }).join(' ');
  }

  log('Playwright', `Running: ${cmd}`);

  try {
    // Internal cap: 25 min. The GitHub job timeout-minutes (30 min in
    // e2e-pr.yml) is the real governor — this cap only needs to stay
    // comfortably above the longest realistic test phase so it never
    // fires first (the old 600s could be tight for a many-spec PR shard
    // with CI's 2 retries).
    execSync(cmd, { cwd: UI_DIR, stdio: 'inherit', timeout: 1_500_000 });
    log('Playwright', `${GREEN}All tests passed${NC}`);
    return 'pass';
  } catch {
    log('Playwright', `${RED}Some tests failed${NC}`);
    return 'fail';
  }
}

/** Cleanup everything. */
function cleanup() {
  if (cleanupDone) return;
  cleanupDone = true;
  console.log();

  stopVite();

  if (!NO_DOCKER) {
    stopDocker();
  }

  log('Cleanup', 'Done.');
}

/* ── Main ───────────────────────────────────────────────────────────── */
async function main() {
  // Register cleanup for Ctrl+C and normal exit
  process.on('SIGINT', () => { cleanup(); process.exit(1); });
  process.on('SIGTERM', () => { cleanup(); process.exit(1); });

  let status = 'fail';

  try {
    console.log(`\n${BOLD}${CYAN}═══════════════════════════════════════${NC}`);
    console.log(`${BOLD}${CYAN}  kasir.mu — E2E Test Suite${NC}`);
    console.log(`${BOLD}${CYAN}═══════════════════════════════════════${NC}\n`);

    // ── Step 1: Start Docker backend ──────────────────────────────
    if (!NO_DOCKER) {
      const plan = dockerPlan({ noDocker: NO_DOCKER, uiOnly: UI_ONLY, available: dockerAvailable() });
      if (plan === 'available') {
        ensureLicenseKey();
        await startDocker();
      } else if (plan === 'unavailable-ui-only') {
        log('Docker', `${YELLOW}Not running — continuing because --ui-only needs no backend.${NC}`);
      } else {
        // Throw, do not exit here: the catch below already owns the
        // "0 tests executed" banner and exit code 3, and a second exit path
        // is one more thing that can disagree with it.
        log('Docker', `${RED}Docker daemon is not reachable.${NC}`);
        if (dockerUnavailableReason) console.log(`    ${YELLOW}•${NC} ${dockerUnavailableReason}`);
        console.log('');
        log('Docker', `Start it (Docker Desktop → "docker info" answers), or pass ${BOLD}--no-docker${NC} `
          + `if you already have the E2E servers up, or ${BOLD}--ui-only${NC} for the specs that need no backend.`);
        throw new Error('Docker is required for this run but its daemon is not reachable');
      }
    } else {
      // (a) --no-docker consumes no Docker binaries, so the image freshness
      // guard is not applicable and must not abort the run.
      log('Docker', 'Freshness guard skipped (--no-docker).');
    }

    // ── Step 2: Start Vite dev server ─────────────────────────────
    await assertE2ePortFree();
    await startVite();

    // ── Step 3: Run Playwright tests ──────────────────────────────
    status = runPlaywright();

  } catch (err) {
    console.error(`\n${RED}${BOLD}✘ Error:${NC} ${err.message || err}`);
    // Setup failed before Playwright ran — distinct from a test failure so
    // the banner never claims "some tests failed" when zero tests executed.
    status = 'error';
  } finally {
    cleanup();
  }

  console.log(`\n${BOLD}${CYAN}═══════════════════════════════════════${NC}`);
  if (status === 'pass') {
    console.log(`${GREEN}${BOLD}✔ All E2E tests passed${NC}`);
    process.exit(0);
  } else if (status === 'skipped') {
    // AUDIT-27 CI-02: distinct result for zero executed tests.
    console.log(`${YELLOW}${BOLD}✖ SKIPPED-NO-SPEC: no E2E specs changed — 0 tests executed (distinct from all-pass)${NC}`);
    process.exit(2);
  } else if (status === 'error') {
    console.log(`${RED}${BOLD}✘ E2E SETUP FAILED — 0 tests executed (backend/Vite never came up; not a test failure)${NC}`);
    process.exit(3);
  } else {
    console.log(`${RED}${BOLD}✘ Some E2E tests failed — check output above${NC}`);
    process.exit(1);
  }
}

// Only run when executed, not when imported: the unit tests import this
// module for dockerPlan(). Before this guard they had to re-implement each
// function in a closure to test it, which is how one of them ended up
// asserting `typeof boolean === 'boolean'` and passing even if the function
// under test were deleted.
// realpath on both sides: import.meta.url resolves a symlinked invocation to the real
// path while process.argv[1] keeps the name the caller typed, so the raw compare made
// this file exit 0 having started NO test when invoked through a symlink -- the worst
// direction for a runner: a green E2E that ran nothing.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) main();
