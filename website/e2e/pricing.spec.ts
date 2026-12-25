import { expect, test } from 'playwright/test';
import { seedStorage } from './helpers';

/**
 * Pricing funnel behaviour that only exists after hydration in a real
 * browser: charged-region money, the Restaurant Starter bundle
 * toggle/deep link, and the upfront Paddle-unavailable state.
 * Yearly is the default billing period, so prices below are yearly.
 */
test.describe('pricing', () => {
  test('EN page with stored region id settles on Rp prices', async ({ page }) => {
    await seedStorage(page, { oz_region: 'id' });
    await page.goto('/en/pricing/');

    // Display follows the charged region, not the page locale: the
    // visible money is IDR and the USD money is not shown.
    await expect(page.locator('#plus').getByText('Rp 490.000')).toBeVisible();
    await expect(page.locator('#plus').getByText('$49.90')).toBeHidden();
    await expect(page.locator('#pro').getByText('Rp 990.000')).toBeVisible();

    // The comparison table follows the charged region too — it used to
    // keep locale money, advertising USD under Rp cards.
    const table = page.locator('table');
    await expect(table.getByText('Rp 490.000 /year')).toBeVisible();
    await expect(table.getByText('$49.90 /year')).toBeHidden();
    await expect(table.getByText('Rp 49.000')).toBeVisible();
  });

  test('bundle toggle swaps the Plus price and checkout bundle', async ({ page }) => {
    await page.goto('/en/pricing/');
    const plus = page.locator('#plus');
    const toggle = plus.locator('button[aria-pressed]');

    await expect(plus.getByText('$49.90')).toBeVisible();
    await expect(toggle).toHaveAttribute('aria-pressed', 'false');

    await toggle.click();

    await expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await expect(plus.getByText('$79.90')).toBeVisible();
    await expect(plus.locator('[data-bundle="restaurant_starter"]')).toHaveCount(1);
  });

  test('?bundle=restaurant_starter preselects the bundle', async ({ page }) => {
    await page.goto('/en/pricing/?bundle=restaurant_starter');
    const plus = page.locator('#plus');

    await expect(plus.locator('button[aria-pressed]')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(plus.getByText('$79.90')).toBeVisible();
  });

  test('Paddle route shows unavailable upfront, no sign-in CTA', async ({ page }) => {
    // Global region (no stored region on the EN page) routes to
    // Paddle, whose price ids are placeholders until enablement: paid
    // tiers must say so before any sign-in, with a disabled CTA, the
    // unavailable note, and a contact link.
    await page.goto('/en/pricing/');

    for (const tier of ['plus', 'pro', 'premium']) {
      const checkout = page.locator(`[data-checkout-tier="${tier}"]`);
      await expect(checkout.locator('button')).toBeDisabled();
      await expect(
        checkout.getByText(/isn't available to purchase online yet/),
      ).toBeVisible();
      await expect(checkout.locator('a[href^="mailto:"]')).toBeVisible();
    }
  });

  test('region switcher flips currency/provider and persists', async ({ page }) => {
    await page.goto('/en/pricing/');
    const group = page.getByRole('group', { name: 'Region' });
    await group.getByRole('button', { name: 'Indonesia' }).click();
    await expect(page.locator('#plus').getByText('Rp 490.000')).toBeVisible();
    await expect(page.getByText('Prices in rupiah (Rp), paid via Midtrans.')).toBeVisible();
    expect(await page.evaluate(() => localStorage.getItem('oz_region'))).toBe('id');
    expect(await page.evaluate(() => document.documentElement.dataset.region)).toBe('id');
    await page.reload();
    await expect(page.locator('#plus').getByText('Rp 490.000')).toBeVisible();
    await group.getByRole('button', { name: 'Global' }).click();
    await expect(page.locator('#plus').getByText('$49.90')).toBeVisible();
  });
});
