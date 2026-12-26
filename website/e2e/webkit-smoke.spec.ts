import { expect, test } from 'playwright/test';
import { blockExternal, expectNoHorizontalOverflow, seedStorage } from './helpers';

/**
 * WebKit critical-route smoke (2026-12-25, expanded H9): Safari-
 * engine rendering and hydration on the routes a visitor must never
 * find broken — home, pricing, signup, docs, account — plus the
 * interactions Safari users actually perform there: region switch,
 * bundle toggle, Cmd-K search, download platform detection, guide
 * TOC. Chromium grades behaviour depth; this spec grades that the
 * built artefact loads, hydrates, and responds under WebKit, whose
 * details/::details-content, localStorage, and keyboard-event
 * semantics differ enough to break silently. Gated to the webkit
 * project in playwright.config.ts; chromium ignores this file.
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

test.describe('webkit interactions', () => {
  test('pricing region switch flips money and persists across reload', async ({
    page,
  }) => {
    await page.goto('/en/pricing/');
    const group = page.getByRole('group', { name: 'Region' });
    await group.getByRole('button', { name: 'Indonesia' }).click();
    await expect(page.locator('#plus').getByText('Rp 490.000')).toBeVisible();
    expect(await page.evaluate(() => localStorage.getItem('oz_region'))).toBe('id');
    await page.reload();
    await expect(page.locator('#plus').getByText('Rp 490.000')).toBeVisible();
    await expect(
      group.getByRole('button', { name: 'Indonesia' }),
    ).toHaveAttribute('aria-pressed', 'true');
    await group.getByRole('button', { name: 'Global' }).click();
    await expect(page.locator('#plus').getByText('$49.90')).toBeVisible();
  });

  test('pricing bundle toggle and deep-link preselect', async ({ page }) => {
    await page.goto('/en/pricing/');
    const plus = page.locator('#plus');
    const toggle = plus.locator('button[aria-pressed]');
    await expect(plus.getByText('$49.90')).toBeVisible();
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await expect(plus.getByText('$79.90')).toBeVisible();
    await expect(plus.locator('[data-bundle="restaurant_starter"]')).toHaveCount(1);
    await toggle.click();
    await expect(plus.getByText('$49.90')).toBeVisible();

    await page.goto('/en/pricing/?bundle=restaurant_starter');
    await expect(plus.locator('button[aria-pressed]')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(plus.getByText('$79.90')).toBeVisible();
  });

  test('search keyboard: Cmd-K opens, arrows + Enter navigate, Esc closes', async ({
    page,
  }) => {
    await page.goto('/en/docs/');
    await page.keyboard.press('ControlOrMeta+k');
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();
    await expect(dialog.locator('input')).toBeFocused();
    await dialog.locator('input').fill('printer');
    await expect(dialog.locator('a[role="option"]').first()).toContainText(
      /printer/i,
    );
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.waitForURL((url) => url.pathname !== '/en/docs/');
    await expect(page.locator('h1')).toBeVisible();

    // Quick search is a docs-surface feature: the payload (and so the
    // Cmd-K handler) only ships on docs pages, and the top 'printer'
    // hit is now a guide, where Cmd-K is a deliberate no-op. Reopen
    // from the docs hub to grade Esc-closes, instead of assuming the
    // search result lands back on a docs page.
    await page.goto('/en/docs/');
    await page.keyboard.press('ControlOrMeta+k');
    await expect(dialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  });

  test('account signed-out CTA reaches the login form', async ({ page }) => {
    await page.goto('/en/account/');
    const signIn = page.getByRole('link', { name: /sign in/i }).first();
    await expect(signIn).toHaveAttribute('href', /\/en\/login/);
    await signIn.click();
    await page.waitForURL(/\/en\/login/);
    await expect(page.locator('input[type="email"]')).toBeVisible();
  });

  test('download detects the Safari/macOS platform card first', async ({
    page,
  }) => {
    // The webkit project emulates Desktop Safari: its UA/platform
    // must detect macos, move that card first, and highlight exactly
    // one card — detection is progressive enhancement, so the grid
    // must also stay complete and overflow-free either way.
    await page.goto('/en/download/');
    const first = page.locator('#platform-grid .platform-card').first();
    await expect(first).toHaveAttribute('data-platform', 'macos');
    await expect(first).toHaveAttribute('data-detected-platform', 'true');
    await expect(page.locator('[data-detected-platform="true"]')).toHaveCount(1);
    await expect(page.locator('#platform-grid .platform-card')).toHaveCount(4);
    await expectNoHorizontalOverflow(page);
  });

  test('guide TOC toggles and anchor links jump', async ({ page }) => {
    await page.goto('/en/guides/cafe-menu-costing-food-cost/');
    const toc = page.locator('[data-guide-toc]');
    await expect(toc).toBeVisible();
    const summary = toc.locator('summary');
    const wasOpen = await toc.evaluate((el: HTMLDetailsElement) => el.open);
    await summary.click();
    await expect
      .poll(() => toc.evaluate((el: HTMLDetailsElement) => el.open))
      .toBe(!wasOpen);
    // Re-open for the anchor click whichever way the toggle landed
    // (desktop auto-open means the first click may have closed it).
    if (!(await toc.evaluate((el: HTMLDetailsElement) => el.open))) {
      await summary.click();
      await expect
        .poll(() => toc.evaluate((el: HTMLDetailsElement) => el.open))
        .toBe(true);
    }
    const link = toc.locator('nav a[href^="#"]').first();
    const href = await link.getAttribute('href');
    await link.click();
    await expect
      .poll(() => page.evaluate(() => location.hash))
      .toBe(href);
    await expectNoHorizontalOverflow(page);
  });
});
