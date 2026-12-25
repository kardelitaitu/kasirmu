import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

// Website unit/regression tests. Node environment by default (SSR render
// tests, pure logic); storage/browser-dependent tests opt into jsdom with a
// `// @vitest-environment jsdom` pragma.
//
// These are the regression net for the SSR-flash bug class: tests render the
// auth forms server-side and assert the "not configured" fallback can never
// appear in the first paint HTML (see src/components/__tests__/ssr-flash).
//
// The react() plugin is required because astro/tsconfigs/strict sets
// `jsx: preserve`, which Vite's import analysis refuses to transform on its
// own (same plugin ui/ uses for its .tsx tests).
//
// Thread pool: on the 7950X (32 logical cores) we use up to 24 workers so
// the OS + IDE keep 8 threads headroom. vitest's default is ceil(cpus/2)
// which on 32 cores = 16. Bumping to 24 shaves ~30% off the 623-test run.
//
// `testTimeout` is 20s, not vitest's 5s default, because 24 workers is more
// than this machine can always feed: the heaviest suites (account-view,
// signup-form, password-strength, ssr-flash, account-bundle — each rendering a
// whole island and awaiting its mocked fetches) starve and time out as a GROUP
// when another process is competing for cores. Measured 2026-09-23 on a working
// tree, running the real `npm run prebuild`: two runs in four failed the build
// with "Test timed out in 5000ms" — 70 and 18 failures, whole files at once,
// the same files passing in ~1s when run alone. A genuine hang still fails, just
// slower; raising this is the honest fix while the worker count stays tuned for
// speed. Lower VITEST_MAX_THREADS if the whole-file starvation comes back.
export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'node',
    include: ['src/**/*.test.{ts,tsx}'],
    // Runs for every file, but the setup itself is a no-op outside jsdom:
    // it stubs window.location so a redirect cannot reach jsdom's
    // "Not implemented: navigation" handler and fail the suite.
    setupFiles: ['./src/test-setup-jsdom.ts'],
    pool: 'threads',
    maxThreads: parseInt(process.env.VITEST_MAX_THREADS ?? '24', 10),
    minThreads: parseInt(process.env.VITEST_MIN_THREADS ?? '4', 10),
    testTimeout: 20_000,
    // Coverage ratchet, same policy as Rust/UI: floors sit 1-2 points
    // below the 2026-12-25 re-measurement over the widened scope below
    // (lib + top-level components .tsx/.ts + account components and
    // accountShared + i18n helpers + the script modules already imported
    // by tests: og-images, sitemap-options, sitemap-lastmod): lines
    // 90.28, statements 88.18, functions 89.10, branches 85.50. The other
    // gate scripts (check-budgets, check-file-sizes, audit-i18n,
    // check-seo-*, verify-deploy) stay out of the measured scope: their
    // IO shells and --self-test bodies would swamp the pure verdict
    // logic, which is instead pinned in src/__tests__/script-verdicts
    // plus each script's CI-graded self-test. Enforced by the dev-ci
    // website job's coverage step. Raise by re-measuring; lowering is a
    // deliberate, recorded act. Run: npm run test:coverage
    coverage: {
      provider: 'v8',
      include: [
        'src/lib/**',
        'src/components/*.tsx',
        'src/components/*.ts',
        'src/components/account/*.tsx',
        'src/components/account/*.ts',
        'src/i18n/*.ts',
        'scripts/og-images.mjs',
        'scripts/sitemap-options.mjs',
        'scripts/sitemap-lastmod.mjs',
      ],
      reporter: ['text-summary'],
      thresholds: { lines: 89, statements: 87, functions: 88, branches: 84 },
    },
  },
});
