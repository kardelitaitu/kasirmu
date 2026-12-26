import { expect, test, type Page } from 'playwright/test';
import { blockExternal, expectNoHorizontalOverflow } from './helpers';

/**
 * Content flows: contact submit states against a stubbed endpoint,
 * download platform detection across user agents, and an ID-locale
 * sweep. The stub factory (helpers) grades the deployment shape —
 * runtime-config points contact at /api/contact, stubbed here — never
 * a live API.
 */

async function fillContact(page: Page): Promise<void> {
  await page.goto('/en/contact/');
  const message = page.locator('textarea[aria-describedby="support-message-hint"]');
  await message.scrollIntoViewIfNeeded();
  await page.getByLabel(/name/i).first().fill('Test Owner');
  await page.locator('input[type="email"]').fill('Owner@Example.COM');
  await message.fill('Hello, I need help with my register setup.');
}

test.describe('contact form states', () => {
  test.beforeEach(async ({ page }) => {
    await blockExternal(page);
  });

  test('success posts normalized payload and focuses confirmation', async ({ page }) => {
    let payload: Record<string, string> | null = null;
    await page.route('**/api/contact', async (route) => {
      payload = route.request().postDataJSON() as Record<string, string>;
      await route.fulfill({ status: 200, contentType: 'application/json', body: '{"ok":true}' });
    });

    await fillContact(page);
    await page.getByRole('button', { name: /send message/i }).click();

    const success = page.getByText(/your message is on its way/i);
    await expect(success).toBeVisible();
    await expect(success).toBeFocused();
    expect(payload).toEqual({
      name: 'Test Owner',
      email: 'owner@example.com',
      message: 'Hello, I need help with my register setup.',
    });
    await expect(page.getByRole('button', { name: /send another/i })).toBeVisible();
  });

  test('server error keeps fields, alerts with mailto fallback, refocuses submit', async ({ page }) => {
    await page.route('**/api/contact', (route) =>
      route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' }),
    );

    await fillContact(page);
    const submit = page.getByRole('button', { name: /send message/i });
    await submit.click();

    const alert = page.getByRole('alert');
    await expect(alert).toBeVisible();
    await expect(alert).toContainText(/couldn't send your message/i);
    await expect(alert.getByRole('link', { name: 'support@kasir.mu' })).toHaveAttribute(
      'href',
      /^mailto:support@kasir\.mu\?/,
    );
    // Work is not thrown away on failure, and focus returns to the retry.
    await expect(page.locator('textarea')).toHaveValue(/register setup/);
    await expect(submit).toBeFocused();
    await expect(submit).toBeEnabled();
  });

  test('validation blocks submit before any request', async ({ page }) => {
    let hits = 0;
    await page.route('**/api/contact', async (route) => {
      hits += 1;
      await route.fulfill({ status: 200, body: '{"ok":true}' });
    });

    await page.goto('/en/contact/');
    const message = page.locator('textarea[aria-describedby="support-message-hint"]');
    await message.scrollIntoViewIfNeeded();
    await page.getByLabel(/name/i).first().fill('Test Owner');
    await page.locator('input[type="email"]').fill('not-an-email');
    await message.fill('short');
    await page.getByRole('button', { name: /send message/i }).click();

    await expect(page).toHaveURL(/\/en\/contact\/?$/);
    const validity = await message.evaluate((el: HTMLTextAreaElement) => ({
      valid: el.validity.valid,
      tooShort: el.validity.tooShort,
    }));
    expect(validity).toEqual({ valid: false, tooShort: true });
    expect(hits).toBe(0);
  });
});

const UA_MATRIX: { platform: string; userAgent: string; ready: boolean }[] = [
  {
    platform: 'windows',
    userAgent:
      'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36',
    ready: false,
  },
  {
    platform: 'macos',
    userAgent:
      'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36',
    ready: true,
  },
  {
    platform: 'android',
    // Android UA also contains "Linux" — detection must check it first.
    userAgent:
      'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Mobile Safari/537.36',
    ready: false,
  },
  {
    platform: 'linux',
    userAgent:
      'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36',
    ready: false,
  },
];

test.describe('download platform detection', () => {
  for (const { platform, userAgent, ready } of UA_MATRIX) {
    test(`${platform} UA puts its card first and highlighted`, async ({ browser }, testInfo) => {
      const context = await browser.newContext({
        userAgent,
        baseURL: testInfo.project.use.baseURL as string,
        viewport: { width: 1280, height: 800 },
        reducedMotion: 'reduce',
      });
      try {
        const page = await context.newPage();
        // userAgentData.platform comes from the host OS, not the UA
        // string — a real Linux Chrome reports Linux there, so align
        // the hints with the emulated UA or detection grades the host.
        const hint = { windows: 'Windows', macos: 'macOS', android: 'Android', linux: 'Linux' }[platform];
        await page.addInitScript((platformHint: string) => {
          Object.defineProperty(navigator, 'userAgentData', {
            value: { platform: platformHint },
            configurable: true,
          });
          Object.defineProperty(navigator, 'platform', {
            value: platformHint,
            configurable: true,
          });
        }, hint);
        await blockExternal(page);
        await page.goto('/en/download/');

        const first = page.locator('#platform-grid .platform-card').first();
        await expect(first).toHaveAttribute('data-platform', platform);
        await expect(first).toHaveAttribute('data-detected-platform', 'true');
        await expect(first).toHaveClass(/ring-2/);
        // Exactly one card is ever detected.
        await expect(page.locator('[data-detected-platform="true"]')).toHaveCount(1);

        if (ready) {
          // Only the macOS arm64 asset is downloadable today, linked
          // directly (not the releases list).
          await expect(first.getByRole('link', { name: /download/i })).toHaveAttribute(
            'href',
            /github\.com\/kardelitaitu\/kasirmu\/releases\/download\/v[\d.]+\/kasir\.mu_[\d.]+_aarch64\.dmg$/,
          );
        } else {
          // Coming-soon: notify-me lands on contact prefilled for the platform.
          await first.getByRole('link', { name: /coming soon/i }).click();
          await page.waitForURL(new RegExp(`/en/contact/\\?platform=${platform}`));
          const label = { windows: 'Windows', android: 'Android', linux: 'Linux' }[platform];
          await expect(page.getByText(`Interested in ${label}`)).toBeVisible();
          await expect(page.locator('textarea')).toHaveValue(
            new RegExp(`interested in kasir\\.mu for ${label}`),
          );
        }
      } finally {
        await context.close();
      }
    });
  }
});

const ID_ROUTES: { path: string; h1: RegExp; enLeak: RegExp }[] = [
  { path: '/id/', h1: /Aplikasi Kasir yang Ringan/, enLeak: /Lightweight, Easy/ },
  { path: '/id/pricing/', h1: /^Harga$/, enLeak: /^Pricing$/ },
  { path: '/id/download/', h1: /Unduh kasir\.mu/, enLeak: /Download kasir\.mu/ },
  { path: '/id/signup/', h1: /Buat akun Anda/, enLeak: /Create your account/ },
  { path: '/id/docs/', h1: /^Dokumentasi$/, enLeak: /^Documentation$/ },
  {
    path: '/id/panduan/cara-membuat-laporan-laba-rugi-sederhana/',
    h1: /Cara Membuat Laporan Laba Rugi/,
    enLeak: /Simple Profit and Loss/,
  },
];

test.describe('ID locale sweep', () => {
  test.beforeEach(async ({ page }) => {
    await blockExternal(page);
    await page.setViewportSize({ width: 390, height: 844 });
  });

  for (const { path, h1, enLeak } of ID_ROUTES) {
    test(`${path} renders ID copy, no EN leakage, no overflow at 390`, async ({ page }) => {
      await page.goto(path);
      await expect(page.locator('html')).toHaveAttribute('lang', /id/);
      await expect(page.locator('h1').first()).toHaveText(h1);
      await expect(page.locator('h1').first()).not.toHaveText(enLeak);
      await expectNoHorizontalOverflow(page);
    });
  }
});
