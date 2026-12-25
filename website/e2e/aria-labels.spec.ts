import { expect, test } from 'playwright/test';

/**
 * Screen-reader label pins (H3 lane B): defects an axe scan cannot see —
 * aria-label on a generic element (ignored), decorative mockup text
 * flooding the tree, silent price swaps, visual-only platform emphasis.
 */
test.describe('aria labels', () => {
  test('carousel slide is a named group, mockup text stays out of the tree', async ({ page }) => {
    await page.goto('/en/');
    const snapshot = await page.locator('[data-carousel]').ariaSnapshot();
    expect(snapshot).toContain('group "1 / 5 —');
    expect(snapshot).not.toContain('Kopi Tubruk');
    expect(snapshot).not.toContain('Pesanan Baru');
  });

  test('pricing billing + bundle swaps announce via live region', async ({ page }) => {
    await page.goto('/en/pricing/');
    const status = page.locator('p[role="status"].sr-only');
    await expect(status).toHaveText('');
    await page.getByRole('button', { name: /^Monthly/ }).click();
    await expect(status).toContainText('Monthly');
    await page.getByRole('button', { name: /Restaurant Starter bundle/ }).click();
    await expect(status).toContainText('Restaurant Starter');
    await expect(status).toContainText(/\$|Rp/);
  });

  test('download detected platform is first in DOM order, not just visually', async ({ page }) => {
    await page.goto('/en/download/');
    const first = page.locator('#platform-grid [data-platform]').first();
    const detected = page.locator('[data-detected-platform="true"]');
    if ((await detected.count()) > 0) {
      await expect(first).toHaveAttribute('data-detected-platform', 'true');
    }
  });

  test('locale switcher links carry full language names', async ({ page }) => {
    await page.goto('/en/');
    await expect(page.getByRole('link', { name: 'EN — English' })).toBeVisible();
    await expect(page.getByRole('link', { name: 'ID — Bahasa Indonesia' })).toBeVisible();
  });
});
