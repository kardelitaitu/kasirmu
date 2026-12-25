import { defineConfig, devices } from 'playwright/test';

/**
 * Website E2E smoke gate (2026-12-25).
 *
 * Runs against the BUILT site in dist/ — building is the caller's job
 * (CI's Build step, or `npm run build` / `build:fast` + postbuild
 * locally), so this suite grades exactly the artefact that ships,
 * hydration included. That is the surface the vitest suite cannot see:
 * it renders components in jsdom, never a real browser at a real
 * viewport. The ad-hoc measurement pass that preceded this suite
 * caught a 390px horizontal scroll on pricing and a clipped header
 * cluster at 768px; those checks now live here permanently.
 *
 * Chromium runs the full suite; WebKit runs only the critical-route
 * smoke spec (e2e/webkit-smoke.spec.ts) — Safari is real user share,
 * a full cross-browser matrix is waste. CI installs both browsers.
 */
const PORT = 4319;
const BASE_URL = `http://127.0.0.1:${PORT}`;

export default defineConfig({
  testDir: './e2e',
  // Timing budget: ~21s wall locally at 116 tests (2026-12-25);
  // `npm run test:e2e:timing` reports slowest tests against a 60s
  // local wall budget (warn-only — no wall-clock gate in CI).
  // The whole suite is page loads against a local static server;
  // a test needing longer than this is hung, not slow.
  timeout: 30_000,
  expect: { timeout: 5_000 },
  fullyParallel: true,
  // CI runners are 2-core; more workers than that buys contention,
  // not speed, and contention is where layout-test flakes come from.
  workers: process.env.CI ? 2 : undefined,
  // One CI retry absorbs runner contention; a pass-on-retry is a flake
  // signal in the github reporter annotations, not a green to ignore —
  // root-cause it (guide CLS 0.0544 was a real post-paint TOC open,
  // fixed in CSS, not by this retry). Locally 0 so flakes reproduce.
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['github']] : 'list',
  // Keep failure artefacts out of the shared checkout's working tree.
  outputDir: '/tmp/kasirmu-website-e2e-results',
  use: {
    baseURL: BASE_URL,
    viewport: { width: 1280, height: 800 },
    // Deterministic layout: no carousel auto-advance or reveal
    // animation racing an overflow/axe measurement.
    reducedMotion: 'reduce',
    // Artefacts: trace on first retry (DOM + network + console, the
    // superset) and a screenshot on final failure for the annotation.
    // Video stays off — it duplicates the trace at real CPU cost on
    // 2-core runners, and CPU contention is the flake source.
    trace: 'on-first-retry',
    screenshot: 'only-on-failure',
    video: 'off',
  },
  projects: [
    {
      name: 'chromium',
      testIgnore: /webkit-smoke\.spec\.ts/,
      use: { ...devices['Desktop Chrome'], viewport: { width: 1280, height: 800 } },
    },
    {
      name: 'webkit',
      testMatch: /webkit-smoke\.spec\.ts/,
      use: { ...devices['Desktop Safari'], viewport: { width: 1280, height: 800 } },
    },
  ],
  webServer: {
    // Fail with the actual problem instead of a connection timeout
    // when dist/ was never built.
    command:
      `test -f dist/index.html || { echo 'dist/ missing — run npm run build first' >&2; exit 1; }; ` +
      `npx astro preview --host 127.0.0.1 --port ${PORT}`,
    url: `${BASE_URL}/`,
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
  },
});
