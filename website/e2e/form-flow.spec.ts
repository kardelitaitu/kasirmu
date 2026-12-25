import { expect, test, type Page } from 'playwright/test';
import { seedStorage } from './helpers';

/**
 * Form-flow smoke: the client behaviour a visitor hits before any
 * network round-trip — signup's invalid-email hint, the signed-out
 * pricing CTA's login redirect, contact's native validation, and the
 * locale switcher. Everything external is aborted so the suite grades
 * the built artefact only, never a live API: session checks resolve
 * signed-out against the static preview, exactly as a first-time
 * visitor's browser would see them before login.
 */
async function blockExternal(page: Page): Promise<void> {
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url());
    if (url.hostname === '127.0.0.1' || url.hostname === 'localhost') {
      return route.continue();
    }
    return route.abort();
  });
  // The static preview has no Worker, so /__oz/runtime-config.js 404s
  // and the auth islands render their not-configured fallback instead
  // of the form. Serve the same shape the Worker emits, pointing at a
  // reserved-invalid API host the external block above aborts anyway.
  await page.route('**/__oz/runtime-config.js', (route) =>
    route.fulfill({
      contentType: 'text/javascript',
      body:
        "window.__OZ_CONFIG__ = { licenseApiUrl: 'https://api.example.invalid', " +
        "contactEndpoint: '/api/contact' };" +
        "window.dispatchEvent(new Event('oz:runtime-config'));",
    }),
  );
}

test.beforeEach(async ({ page }) => {
  await blockExternal(page);
});

test.describe('form flows', () => {
  test('signup hydrates and shows the invalid-email hint, then clears it', async ({ page }) => {
    await page.goto('/en/signup/');

    const email = page.locator('input[type="email"]');
    await expect(email).toBeVisible();
    await email.fill('not-an-email');
    await email.blur();

    // The hint is React state, so its appearance also proves the
    // island hydrated — SSR alone never renders it.
    const hint = page.locator('#signup-email-hint');
    await expect(hint).toBeVisible();
    await expect(hint).toHaveText(/valid email/i);
    await expect(email).toHaveAttribute('aria-invalid', 'true');
    await expect(email).toHaveAttribute('aria-describedby', 'signup-email-hint');
    await expect(page.getByRole('button', { name: /create account/i })).toBeDisabled();

    await email.fill('owner@example.com');
    await expect(hint).toBeHidden();
    await expect(email).toHaveAttribute('aria-invalid', 'false');
  });

  test('signed-out pricing CTA redirects to login preserving next and tier', async ({ page }) => {
    // Midtrans route (stored region id): the CTA is live, unlike the
    // upfront-unavailable Paddle route the pricing spec pins.
    await seedStorage(page, { oz_region: 'id' });
    await page.goto('/id/pricing/');

    const cta = page.locator('[data-checkout-tier="plus"] button');
    await expect(cta).toBeEnabled();
    await cta.click();

    await page.waitForURL(/\/id\/login\?/);
    const url = new URL(page.url());
    expect(url.pathname).toBe('/id/login');
    expect(url.searchParams.get('next')).toBe('/id/pricing');
    expect(url.searchParams.get('tier')).toBe('plus');
  });

  test('contact form blocks a too-short message with its hint visible', async ({ page }) => {
    await page.goto('/en/contact/');

    const message = page.locator('textarea[aria-describedby="support-message-hint"]');
    await message.scrollIntoViewIfNeeded();
    await expect(page.locator('#support-message-hint')).toBeVisible();

    await page.getByLabel(/name/i).first().fill('Test Owner');
    await page.locator('input[type="email"]').fill('owner@example.com');
    await message.fill('short');
    await page.getByRole('button', { name: /send message/i }).click();

    // Native minLength validation stops the submit client-side: no
    // navigation, and the textarea reports itself invalid.
    await expect(page).toHaveURL(/\/en\/contact\/?$/);
    const validity = await message.evaluate((el: HTMLTextAreaElement) => ({
      valid: el.validity.valid,
      tooShort: el.validity.tooShort,
    }));
    expect(validity).toEqual({ valid: false, tooShort: true });
  });

  test('locale switcher navigates to the counterpart page', async ({ page }) => {
    await page.goto('/en/pricing/');

    const switcher = page.locator('.lang-switcher');
    await expect(switcher).toBeVisible();
    await switcher.getByRole('link', { name: 'ID' }).click();

    await page.waitForURL(/\/id\/pricing\/?$/);
    await expect(page.locator('html')).toHaveAttribute('lang', /id/);
    await expect(
      page.locator('.lang-switcher a[aria-current="page"]'),
    ).toHaveText('ID');
  });
});
