import { expect, test } from 'playwright/test';
import { seedStorage } from './helpers';

/**
 * Visual regression snapshots (2026-12-25): hero, pricing, download —
 * light+dark at 390px and 1280px, viewport shots (12 baselines).
 * Catches the class of defect the assertion suites cannot see:
 * spacing/colour/typography drift that keeps every DOM assertion
 * green (the 2026-12-25 measurement pass found several by eye).
 *
 * PLATFORM HONESTY: baselines are generated on macOS (darwin) and
 * this spec SKIPS in CI / off-darwin until Linux baselines exist.
 * Font rendering differs enough between darwin and Linux Chromium
 * on text-heavy pages that a maxDiffPixelRatio loose enough to pass
 * cross-platform would also pass real regressions — a flaky or
 * toothless gate is worse than an honestly local one. The local
 * gate still runs in every `npm run test:e2e` on the dev Mac.
 *
 * Deliberate-update workflow (after an intended visual change):
 *   npm run build   # snapshots grade dist/, like the rest of e2e
 *   npx playwright test e2e/visual.spec.ts --update-snapshots
 *   git diff --stat e2e/visual.spec.ts-snapshots/  # eyeball the PNGs
 * Commit the changed baselines in the same pathspec commit as the
 * visual change, and say in the body that baselines moved.
 *
 * To promote to CI: generate Linux baselines once (Playwright docker
 * image or a CI job uploading *-linux.png artefacts), commit them
 * beside the darwin ones, then drop the platform skip below.
 */
const LOCAL_ONLY = process.platform !== 'darwin' || !!process.env.CI;

const PAGES = [
  { name: 'home-hero', path: '/en/' },
  { name: 'pricing', path: '/en/pricing/' },
  { name: 'download', path: '/en/download/' },
] as const;

const VIEWPORTS = [
  { name: '390', width: 390, height: 844 },
  { name: '1280', width: 1280, height: 800 },
] as const;

test.describe('visual regression', () => {
  test.skip(
    LOCAL_ONLY,
    'darwin baselines only — see header for the Linux-baseline path to CI',
  );

  for (const { name, path } of PAGES) {
    for (const theme of ['light', 'dark'] as const) {
      for (const vp of VIEWPORTS) {
        test(`${name} ${theme} ${vp.name}px`, async ({ page }) => {
          await page.setViewportSize({ width: vp.width, height: vp.height });
          // Stored theme wins over system, so first paint is already
          // the target theme — no flash frame to race the shot.
          await seedStorage(page, { kasirmu_theme: theme });
          await page.emulateMedia({ colorScheme: theme });
          await page.goto(path);
          await expect(page.locator('html')).toHaveAttribute(
            'data-theme',
            theme,
          );
          // Fonts settled and network quiet before the shot; the
          // config's reducedMotion already freezes carousel
          // auto-advance and reveal animations.
          await page.waitForLoadState('networkidle');
          await page.evaluate(() => document.fonts.ready.then(() => {}));
          await expect(page).toHaveScreenshot(
            `${name}-${theme}-${vp.name}.png`,
            { animations: 'disabled', caret: 'hide' },
          );
        });
      }
    }
  }
});
