import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from 'playwright/test';
import { expectNoSessionTokenStorage, seedStorage, signedIn } from './helpers';

/**
 * Axe scan of the key surfaces: zero violations at ANY impact
 * (critical/serious/moderate/minor) across WCAG 2.x A/AA and axe
 * best-practice rules (landmarks, heading order). The gate started
 * serious/critical-only; a 2026-12-25 all-impact probe found every
 * route below already clean at moderate/minor and best-practice, so
 * the ratchet tightened to the full set rather than leaving the
 * lower impacts as a blind spot. Routes cover each layout family:
 * marketing (/), pricing island, download, guides hub (/id/panduan/),
 * docs hub (/en/docs/, DocsLayout), and a guide article (TOC +
 * breadcrumb chrome).
 *
 * BASELINE is the explicit escape hatch for a real violation that
 * cannot be fixed in the same change. Entries are node-scoped
 * (rule + target substring), never rule-wide: the same rule still
 * gates every other node on the page. The stale-baseline assertion
 * fails once a baselined violation is fixed, so an entry cannot
 * quietly become a permanent blind spot.
 */
interface BaselineEntry {
  rule: string;
  /** Substring of the axe node target selector this entry covers. */
  target: string;
  why: string;
}

const BASELINE: Record<string, BaselineEntry[]> = {
};

const ROUTES = [
  '/',
  '/en/pricing/',
  '/en/download/',
  '/id/panduan/',
  '/en/docs/',
  '/en/guides/offline-pos-app/',
  '/en/docs/welcome/',
];

for (const route of ROUTES) {
  test(`axe: ${route} has no violations at any impact`, async ({ page }) => {
    await page.goto(route);
    await page.waitForLoadState('load');
    if (route === '/en/pricing/') {
      // Grade the hydrated island in its settled state, not the SSR
      // shell mid-animation: the billing pill slides under the
      // selected button over 280ms, and axe sampling mid-slide
      // reports transient contrast failures on both buttons.
      await expect(page.locator('#plus button[aria-pressed]')).toBeVisible();
      await page.waitForFunction(() => {
        const pill = document.querySelector('.billing-toggle > div[aria-hidden="true"]');
        const selected = document.querySelector(
          '.billing-toggle > button[aria-pressed="true"]',
        );
        if (!pill || !selected) return false;
        const p = pill.getBoundingClientRect();
        const s = selected.getBoundingClientRect();
        return Math.abs(p.left - s.left) <= 4 && Math.abs(p.width - s.width) <= 8;
      });
    }

    await expectNoAxeViolations(page, route);
  });
}

async function expectNoAxeViolations(page: Page, key: string): Promise<void> {
  const results = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'best-practice'])
    .analyze();

  // Every impact gates: moderate/minor and best-practice findings
  // were measured clean on all routes when this tightened, so a
  // new one is a regression, not background noise.
  const gating = results.violations;
  const baselined = BASELINE[key] ?? [];
  const isBaselined = (rule: string, target: string) =>
    baselined.some((b) => b.rule === rule && target.includes(b.target));

  // A baseline entry whose violation no longer occurs is stale:
  // remove it so the node gates again.
  for (const entry of baselined) {
    const stillOccurs = gating.some(
      (v) =>
        v.id === entry.rule &&
        v.nodes.some((n) => n.target.join(' ').includes(entry.target)),
    );
    expect(
      stillOccurs,
      `stale axe baseline ${entry.rule} @ ${entry.target} on ${key} (${entry.why}) — violation fixed, remove the entry`,
    ).toBe(true);
  }

  const unbaselined = gating.flatMap((v) =>
    v.nodes
      .filter((n) => !isBaselined(v.id, n.target.join(' ')))
      .map((n) => `${v.id} (${v.impact}): ${v.help} — ${n.target.join(' ')}`),
  );
  expect(unbaselined).toEqual([]);
}

// The 2026-12-25 audit found the pricing CTA's accessible name did not
// contain its visible text in the Indonesia region state (WCAG 2.5.3,
// axe label-content-name-mismatch) — a state the route scan above
// never reaches, since it grades the default region only.
test('axe: /en/pricing/ in Indonesia region has no violations at any impact', async ({ page }) => {
  await page.goto('/en/pricing/');
  await page.waitForLoadState('load');
  await expect(page.locator('#plus button[aria-pressed]')).toBeVisible();
  await page.getByRole('button', { name: 'Indonesia', exact: true }).click();
  await expect(page.getByRole('button', { name: /Sign in to subscribe/ }).first()).toBeVisible();
  await expectNoAxeViolations(page, '/en/pricing/ (id region)');
});

// Signed-in account renders sections (devices badge, subscription)
// the signed-out route never shows; signedIn() stubs the Worker
// runtime-config, identity probe, and BFF API in their real shapes.
test('axe: /en/account/ signed in has no violations at any impact', async ({ page }) => {
  await signedIn(page);
  await page.goto('/en/account/');
  await expect(page.getByText('owner@example.com').first()).toBeVisible();
  // Deferred sections load behind an IntersectionObserver gate:
  // scroll through so every section is in the DOM before scanning.
  await page.evaluate(async () => {
    for (let y = 0; y <= document.body.scrollHeight; y += 600) {
      window.scrollTo(0, y);
      await new Promise((r) => setTimeout(r, 120));
    }
    window.scrollTo(0, 0);
  });
  await expect(page.getByText('POS-ONE')).toBeVisible();
  await expectNoSessionTokenStorage(page);
  await expectNoAxeViolations(page, '/en/account/ (signed in)');
});

// Mobile + dark: the route scan above grades desktop light only. Contrast
// and target-size failures live in the other two quadrants (dark tokens,
// 390px chrome), so a representative subset grades there too — same
// all-impact bar, baseline stays empty.
const MOBILE_ROUTES = ['/', '/en/pricing/', '/en/download/', '/en/guides/offline-pos-app/'];
for (const route of MOBILE_ROUTES) {
  test(`axe mobile: ${route} has no violations at any impact`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(route);
    await page.waitForLoadState('load');
    await expectNoAxeViolations(page, `${route} (mobile)`);
  });
}

const DARK_ROUTES = ['/', '/en/pricing/', '/en/docs/', '/id/panduan/'];
for (const route of DARK_ROUTES) {
  test(`axe dark: ${route} has no violations at any impact`, async ({ page }) => {
    await seedStorage(page, { kasirmu_theme: 'dark' });
    await page.goto(route);
    await page.waitForLoadState('load');
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
    await expectNoAxeViolations(page, `${route} (dark)`);
  });
}

// Authenticated in the two ungraded quadrants: signed-in account at
// mobile width and in dark — deferred sections included, as above.
for (const variant of ['mobile', 'dark'] as const) {
  test(`axe: /en/account/ signed in (${variant}) has no violations`, async ({ page }) => {
    if (variant === 'mobile') await page.setViewportSize({ width: 390, height: 844 });
    else await seedStorage(page, { kasirmu_theme: 'dark' });
    await signedIn(page);
    await page.goto('/en/account/');
    await expect(page.getByText('owner@example.com').first()).toBeVisible();
    await page.evaluate(async () => {
      for (let y = 0; y <= document.body.scrollHeight; y += 600) {
        window.scrollTo(0, y);
        await new Promise((r) => setTimeout(r, 120));
      }
      window.scrollTo(0, 0);
    });
    await expect(page.getByText('POS-ONE')).toBeVisible();
    await expectNoAxeViolations(page, `/en/account/ (signed in, ${variant})`);
  });
}
