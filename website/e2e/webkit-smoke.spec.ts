import { expect, test } from 'playwright/test';
import { blockExternal, expectNoHorizontalOverflow, seedStorage } from './helpers';

/**
 * WebKit critical-route smoke (2026-12-25): Safari-engine rendering
 * and hydration on the routes a visitor must never find broken —
 * home, pricing, signup, docs, account. Chromium grades behaviour
 * depth; this spec grades that the built artefact loads, hydrates,
 * and does not overflow under WebKit. Gated to the webkit project in
 * playwright.config.ts; the chromium project ignores this file.
 */
test.beforeEach(async ({ page }) => {
  await blockExternal(page);
});

test.describe('webkit critical routes', () => {
  test('home renders hero and does not overflow', async ({ page }) => {
    await page.goto('/en/');
    await expect(page.locator('h1')).toBeVisible();
    await expectNoHorizontalOverflow(page);
  });

  test('pricing shows charged-region money and region switcher', async ({ page }) => {
    await seedStorage(page, { oz_region: 'id' });
    await page.goto('/en/pricing/');
    await expect(page.getByText('Rp 49.000').first()).toBeVisible();
    await expect(
      page.getByRole('button', { name: /indonesia/i }),
    ).toHaveAttribute('aria-pressed', 'true');
    await expectNoHorizontalOverflow(page);
  });

  test('signup hydrates (Google entry mounted-gated)', async ({ page }) => {
    await page.goto('/en/signup/');
    await expect(
      page.getByRole('link', { name: /continue with google/i }),
    ).toBeVisible();
    await expect(page.locator('input[type="email"]')).toBeVisible();
  });

  test('docs hub renders and links articles', async ({ page }) => {
    await page.goto('/en/docs/');
    await expect(page.locator('h1')).toBeVisible();
    await expect(
      page.locator('main a[href^="/en/docs/"]:visible').first(),
    ).toBeVisible();
    await expectNoHorizontalOverflow(page);
  });

  test('account signed-out state renders sign-in path', async ({ page }) => {
    await page.goto('/en/account/');
    await expect(
      page.getByRole('link', { name: /sign in|log in/i }).first(),
    ).toBeVisible();
    await expectNoHorizontalOverflow(page);
  });
});
