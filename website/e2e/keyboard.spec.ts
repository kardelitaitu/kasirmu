import { expect, test, type Page } from 'playwright/test';
import { seedStorage } from './helpers';

/**
 * Keyboard-only funnel walk (H3): the path a visitor without a mouse
 * actually travels — skip link, header, pricing toggles, signup/login/
 * contact forms, docs search, guide TOC. Axe cannot see any of this:
 * focus order, visible focus at every stop, Esc closing overlays and
 * returning focus, and the listbox arrow pattern are behaviour, not
 * markup. The signup region listbox failed this walk when written
 * (arrows dead; Tab blurred the trigger, the blur-close unmounted the
 * options, focus fell to <body>) — the spec pins the repair.
 *
 * Focus visibility is asserted from computed style: the global
 * :focus-visible rule in global.css is the single owner, so every
 * stop must compute a solid outline (or shadow) — a component that
 * suppresses it fails here even if it looks fine to a mouse.
 */
async function blockExternal(page: Page): Promise<void> {
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url());
    if (url.hostname === '127.0.0.1' || url.hostname === 'localhost') {
      return route.continue();
    }
    return route.abort();
  });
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

async function expectVisibleFocus(page: Page, label: string): Promise<void> {
  const info = await page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null;
    if (!el || el === document.body) return { ok: false, why: 'focus on body' };
    const cs = getComputedStyle(el);
    const outline =
      cs.outlineStyle !== 'none' && parseFloat(cs.outlineWidth) >= 2;
    return {
      ok: outline || cs.boxShadow !== 'none',
      why: `${el.tagName} outline=${cs.outlineWidth} ${cs.outlineStyle} shadow=${cs.boxShadow}`,
    };
  });
  expect(info.ok, `${label}: visible focus (${info.why})`).toBe(true);
}

/** Tab until `predicate` matches the focused element; fail if never. */
async function tabUntil(
  page: Page,
  predicate: string,
  label: string,
  max = 40,
): Promise<void> {
  for (let i = 0; i < max; i++) {
    await page.keyboard.press('Tab');
    const hit = await page.evaluate(
      (src: string) => {
        const el = document.activeElement as HTMLElement | null;
        if (!el || el === document.body) return false;
        return new Function('el', `return (${src});`)(el) as boolean;
      },
      predicate,
    );
    if (hit) {
      await expectVisibleFocus(page, label);
      return;
    }
  }
  throw new Error(`tabUntil: never reached ${label} within ${max} tabs`);
}

test.beforeEach(async ({ page }) => {
  await blockExternal(page);
});

test.describe('keyboard funnel', () => {
  test('skip link lands in main; header menu Esc returns focus; locale switch by keyboard', async ({
    page,
  }) => {
    await page.goto('/en/');
    await page.keyboard.press('Tab');
    await expect(page.locator('a[href="#main"]')).toBeFocused();
    await expectVisibleFocus(page, 'skip link');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/#main$/);
    // Next Tab is inside main content, not back in the header.
    await page.keyboard.press('Tab');
    const inMain = await page.evaluate(
      () => !!document.activeElement?.closest('main'),
    );
    expect(inMain, 'tab after skip link is in main').toBe(true);

    // Solutions menu: open by keyboard, walk items, Esc returns focus.
    await page.goto('/en/');
    const solutions = page.getByRole('button', { name: 'Solutions' });
    await tabUntil(page, `el.textContent.trim() === 'Solutions'`, 'solutions');
    await page.keyboard.press('Enter');
    await expect(solutions).toHaveAttribute('aria-expanded', 'true');
    await expect(page.locator('#solutions-panel')).toBeVisible();
    await page.keyboard.press('Tab');
    await expectVisibleFocus(page, 'first solutions item');
    const menuHref = await page.evaluate(
      () => document.activeElement?.getAttribute('href'),
    );
    expect(menuHref).toBe('/en/restaurant/');
    await page.keyboard.press('Escape');
    await expect(solutions).toBeFocused();
    await expect(solutions).toHaveAttribute('aria-expanded', 'false');

    // Locale switcher by keyboard.
    await tabUntil(
      page,
      `el.getAttribute('href') === '/id/' && el.textContent.trim() === 'ID'`,
      'locale ID',
    );
    await page.keyboard.press('Enter');
    await page.waitForURL(/\/id\/$/);
  });

  test('pricing toggles and checkout CTA by keyboard', async ({ page }) => {
    await seedStorage(page, { oz_region: 'id' });
    await page.goto('/id/pricing/');
    await page.waitForLoadState('networkidle');

    const monthly = page.getByRole('button', { name: /^Bulanan/ });
    const yearly = page.getByRole('button', { name: /^Tahunan/ });
    await tabUntil(page, `el.textContent.trim().startsWith('Bulanan')`, 'billing');
    await page.keyboard.press('Enter');
    await expect(monthly).toHaveAttribute('aria-pressed', 'true');
    await page.keyboard.press('Tab');
    await expect(yearly).toBeFocused();
    await page.keyboard.press('Space');
    await expect(yearly).toHaveAttribute('aria-pressed', 'true');

    const bundle = page
      .locator('button[aria-pressed]')
      .filter({ hasText: 'Restaurant Starter' })
      .first();
    await bundle.focus();
    await page.keyboard.press('Space');
    await expect(bundle).toHaveAttribute('aria-pressed', 'true');
    await expectVisibleFocus(page, 'bundle toggle');

    const cta = page.locator('[data-checkout-tier="plus"] button');
    await cta.focus();
    await page.keyboard.press('Enter');
    await page.waitForURL(/\/id\/login\/?\?/);
    const url = new URL(page.url());
    expect(url.searchParams.get('tier')).toBe('plus');
  });

  test('signup region listbox arrows select; Esc returns focus; fields in order', async ({
    page,
  }) => {
    await page.goto('/en/signup/');
    await page.waitForLoadState('networkidle');
    const region = page.getByRole('button', { name: /Global|Indonesia/ }).first();
    await tabUntil(
      page,
      `el.getAttribute('aria-haspopup') === 'listbox'`,
      'region trigger',
    );
    const before = (await region.innerText()).trim();
    await page.keyboard.press('ArrowDown');
    await expect(region).toHaveAttribute('aria-expanded', 'true');
    // Focus is on an option, not lost to body.
    await expect
      .poll(
        () =>
          page.evaluate(
            () => document.activeElement?.getAttribute('role') === 'option',
          ),
        { message: 'arrow opens listbox onto an option' },
      )
      .toBe(true);
    await expectVisibleFocus(page, 'region option');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(region).toHaveAttribute('aria-expanded', 'false');
    await expect(region).toBeFocused();
    const after = (await region.innerText()).trim();
    expect(after, 'arrow + Enter changed the region').not.toBe(before);

    // Reopen and Esc: closes, focus back on trigger.
    await page.keyboard.press('Enter');
    await expect(region).toHaveAttribute('aria-expanded', 'true');
    await page.keyboard.press('Escape');
    await expect(region).toHaveAttribute('aria-expanded', 'false');
    await expect(region).toBeFocused();

    // Fields follow in order and accept keyboard input.
    await page.keyboard.press('Tab');
    await expect(page.locator('input[type="email"]')).toBeFocused();
    await page.keyboard.type('owner@example.com');
    await page.keyboard.press('Tab');
    await expect(page.locator('#signup-password')).toBeFocused();
    await expectVisibleFocus(page, 'password field');
  });

  test('login tabs arrow between panels; contact fields reachable', async ({
    page,
  }) => {
    await page.goto('/en/login/');
    await page.locator('#login-tab-otp').focus();
    await page.keyboard.press('ArrowRight');
    const activeTab = await page.evaluate(
      () => document.activeElement?.getAttribute('role'),
    );
    expect(activeTab).toBe('tab');
    await expectVisibleFocus(page, 'login tab');
    await page.keyboard.press('Tab');
    await expect(page.locator('input[type="email"]')).toBeFocused();

    await page.goto('/en/contact/');
    await tabUntil(page, `el.tagName === 'INPUT'`, 'contact name');
    await page.keyboard.type('Test Owner');
    await page.keyboard.press('Tab');
    await expect(page.locator('input[type="email"]')).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(page.locator('textarea')).toBeFocused();
    await expectVisibleFocus(page, 'contact message');
  });

  test('docs search Cmd-K, arrows, Enter navigates; Esc returns focus', async ({
    page,
  }) => {
    await page.goto('/en/docs/');
    const trigger = page.locator('[data-search-trigger]');
    await trigger.focus();
    await page.keyboard.press('ControlOrMeta+k');
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();
    await expect(dialog.locator('input')).toBeFocused();
    await page.keyboard.type('cloud sync');
    await expect(dialog.locator('a[role="option"]').first()).toContainText(
      /cloud sync/i,
    );
    await page.keyboard.press('ArrowDown');
    const descendant = await page.evaluate(
      () => document.activeElement?.getAttribute('aria-activedescendant'),
    );
    expect(descendant, 'arrow moves active descendant').toBeTruthy();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(trigger).toBeFocused();

    // Reopen and Enter on a result navigates.
    await page.keyboard.press('ControlOrMeta+k');
    await expect(dialog).toBeVisible();
    await expect(dialog.locator('input')).toBeFocused();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('inventory');
    await expect(dialog.locator('a[role="option"]').first()).toContainText(
      /inventory/i,
    );
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.waitForURL(
      (url) => url.pathname !== '/en/docs/',
    );
  });

  test('guide TOC summary toggles and links are tabbable', async ({ page }) => {
    await page.goto('/en/guides/cafe-menu-costing-food-cost/');
    const toc = page.locator('[data-guide-toc]');
    const summary = toc.locator('summary');
    await summary.focus();
    await expectVisibleFocus(page, 'toc summary');
    const wasOpen = await toc.evaluate((el: HTMLDetailsElement) => el.open);
    await page.keyboard.press('Enter');
    await expect
      .poll(() => toc.evaluate((el: HTMLDetailsElement) => el.open))
      .toBe(!wasOpen);
    if (!wasOpen) {
      await page.keyboard.press('Tab');
      const href = await page.evaluate(
        () => document.activeElement?.getAttribute('href'),
      );
      expect(href).toMatch(/^#/);
    }
  });
});
