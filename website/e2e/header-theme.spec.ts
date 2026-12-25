import { expect, test } from 'playwright/test';
import { expectNoHorizontalOverflow, seedStorage } from './helpers';

/**
 * Header breakpoints and theme resolution. The desktop nav appears
 * at lg (1024px); below it the details/summary menu owns navigation.
 * At 768px the old md breakpoint clipped the locale/theme/login
 * cluster offscreen — pinned here.
 */
test.describe('header', () => {
  test('768px: no overflow, menu reachable, desktop nav hidden', async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 1024 });
    await page.goto('/en/');

    await expectNoHorizontalOverflow(page);
    await expect(
      page.locator('header nav[aria-label="Main navigation"]'),
    ).toBeHidden();

    const summary = page.locator('header details > summary');
    await expect(summary).toBeVisible();
    await summary.click();
    await expect(
      page.locator('header details nav a[href="/en/pricing/"]'),
    ).toBeVisible();
  });

  test('1024px: desktop nav visible, menu button hidden', async ({ page }) => {
    await page.setViewportSize({ width: 1024, height: 800 });
    await page.goto('/en/');

    await expect(
      page.locator('header nav[aria-label="Main navigation"]'),
    ).toBeVisible();
    await expect(page.locator('header details > summary')).toBeHidden();
  });

  test('390px: menu opens to the pricing link', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto('/en/');

    await page.locator('header details > summary').click();
    await expect(
      page.locator('header details nav a[href="/en/pricing/"]'),
    ).toBeVisible();
  });
});

test.describe('theme', () => {
  test('dark system with no stored choice renders dark', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/');
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  });

  test('stored light wins over a dark system', async ({ page }) => {
    await seedStorage(page, { kasirmu_theme: 'light' });
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/');
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  });

  test('stored dark wins over a light system', async ({ page }) => {
    await seedStorage(page, { kasirmu_theme: 'dark' });
    await page.emulateMedia({ colorScheme: 'light' });
    await page.goto('/');
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  });
});

test.describe('footer', () => {
  test('guides hub href follows the locale segment', async ({ page }) => {
    await page.goto('/id/');
    await expect(page.locator('footer a[href="/id/panduan/"]')).toHaveCount(1);
    await expect(page.locator('footer a[href="/en/guides/"]')).toHaveCount(0);

    await page.goto('/en/');
    await expect(page.locator('footer a[href="/en/guides/"]')).toHaveCount(1);
    await expect(page.locator('footer a[href="/id/panduan/"]')).toHaveCount(0);
  });
});
