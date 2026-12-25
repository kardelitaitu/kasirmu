import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'playwright/test';
import { seedStorage } from './helpers';

/**
 * Visual regression snapshots (2026-12-25): hero, pricing, download —
 * light+dark at 390px and 1280px, viewport shots (12 baselines).
 * Catches the class of defect the assertion suites cannot see:
 * spacing/colour/typography drift that keeps every DOM assertion
 * green (the 2026-12-25 measurement pass found several by eye).
 *
 * PLATFORM HONESTY: baselines are per-platform (Playwright names
 * them *-chromium-<platform>.png). Font rendering differs enough
 * between darwin and Linux Chromium on text-heavy pages that a
 * maxDiffPixelRatio loose enough to pass cross-platform would also
 * pass real regressions — a flaky or toothless gate is worse than
 * an honestly scoped one. So this spec runs only where a complete
 * baseline set for the current platform is committed, and SKIPS
 * cleanly where it is not: merging this spec before the Linux
 * baselines land does not redden CI, and once they are committed
 * the same spec starts gating in CI with no code change.
 *
 * Deliberate-update workflow, darwin (after an intended visual
 * change):
 *   npm run build   # snapshots grade dist/, like the rest of e2e
 *   npx playwright test e2e/visual.spec.ts --update-snapshots
 *   git diff --stat e2e/visual.spec.ts-snapshots/  # eyeball the PNGs
 * Commit the changed baselines in the same pathspec commit as the
 * visual change, and say in the body that baselines moved.
 *
 * Linux baselines (first generation, and after an intended visual
 * change — the linux set must move in the same change as darwin):
 *   1. Push the commit whose rendering the baselines should grade.
 *   2. GitHub → Actions → "Website Visual Baselines (Linux)" →
 *      Run workflow, on that branch. (Manual dispatch only; the
 *      job builds the site and uploads *-linux.png as an artefact
 *      named website-visual-baselines-linux-<sha>.)
 *   3. Download the artefact, unzip the 12 PNGs into
 *      website/e2e/visual.spec.ts-snapshots/ beside the darwin set.
 *   4. Eyeball every PNG — generation blesses whatever rendered,
 *      so this look is the actual gate on first generation.
 *   5. Commit them (pathspec commit; body says baselines moved).
 *      From that commit on, dev-ci/website e2e runs this spec on
 *      Linux instead of skipping it.
 * UPDATE_VISUAL_BASELINES=1 is the generation switch: it lifts the
 * baselines-absent skip so --update-snapshots can create the set.
 * The workflow sets it; locally it is only for a Linux checkout.
 */

const PAGES = [
  { name: 'home-hero', path: '/en/' },
  { name: 'pricing', path: '/en/pricing/' },
  { name: 'download', path: '/en/download/' },
] as const;

const VIEWPORTS = [
  { name: '390', width: 390, height: 844 },
  { name: '1280', width: 1280, height: 800 },
] as const;

const THEMES = ['light', 'dark'] as const;

const SNAPSHOT_DIR = join(
  dirname(fileURLToPath(import.meta.url)),
  'visual.spec.ts-snapshots',
);

// Playwright's default snapshot name is
// <arg>-<project>-<platform>.png; the project is chromium (see
// playwright.config.ts). A platform gates only with its full set
// committed — a partial set would fail the missing shots as
// "new snapshot" instead of skipping, reddening CI for a
// half-landed baseline commit.
const BASELINES_PRESENT = PAGES.every(({ name }) =>
  THEMES.every((theme) =>
    VIEWPORTS.every(({ name: vp }) =>
      existsSync(
        join(SNAPSHOT_DIR, `${name}-${theme}-${vp}-chromium-${process.platform}.png`),
      ),
    ),
  ),
);

const GENERATING = process.env.UPDATE_VISUAL_BASELINES === '1';

test.describe('visual regression', () => {
  test.skip(
    !GENERATING && !BASELINES_PRESENT,
    `no ${process.platform} baselines committed — see header for the generation workflow`,
  );

  for (const { name, path } of PAGES) {
    for (const theme of THEMES) {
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
