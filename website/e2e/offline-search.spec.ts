import { expect, test, type Page } from 'playwright/test';
import { blockExternal } from './helpers';

/**
 * Offline docs reading (public/sw.js) and quick-search keyboard flow.
 *
 * The worker runtime-caches docs/guide navigations stale-while-
 * revalidate, so a page is offline-readable only after a navigation
 * the worker actually handled: first visit registers it (deferred to
 * idle), a second online load is the one that lands in the cache.
 * These tests wait for the controller and the cache entry itself
 * instead of sleeping — the two states that make the offline reload
 * deterministic rather than a race against idle registration.
 */

const ARTICLE = '/en/docs/inventory/';
const UNVISITED = '/en/docs/cloud-sync/';

async function waitForController(page: Page): Promise<void> {
  await page.waitForFunction(() => !!navigator.serviceWorker?.controller, null, {
    timeout: 15_000,
  });
}

async function waitForCached(page: Page, path: string): Promise<void> {
  await page.waitForFunction(
    async (p: string) => {
      for (const name of await caches.keys()) {
        const cache = await caches.open(name);
        if (await cache.match(p)) return true;
      }
      return false;
    },
    path,
    { timeout: 15_000 },
  );
}

test.describe('offline docs', () => {
  test('visited docs article renders offline; unvisited page gets the offline notice', async ({
    page,
    context,
  }) => {
    await page.goto(ARTICLE);
    await expect(page.locator('h1')).toContainText('Inventory');
    // Registration is idle-deferred; clients.claim() makes this page
    // controlled without a reload, but the first navigation itself
    // was not worker-handled, so it is not cached yet.
    await waitForController(page);

    // Second online load goes through the worker and is cached (SWR).
    await page.reload();
    await expect(page.locator('h1')).toContainText('Inventory');
    await waitForCached(page, ARTICLE);

    await context.setOffline(true);
    try {
      await page.reload();
      await expect(page.locator('h1')).toContainText('Inventory');
      // Body copy, not just the shell: the cached document is whole.
      await expect(page.locator('main')).toContainText(/stock/i);

      // Never visited: no precache by design, so the worker answers
      // its honest 503 offline page instead of a browser error.
      const response = await page.goto(UNVISITED);
      expect(response?.status()).toBe(503);
      await expect(page.locator('h1')).toContainText(/offline/i);
      await expect(page.locator('body')).toContainText(/not been visited yet/i);
    } finally {
      await context.setOffline(false);
    }
  });

  test('update prompt renders localized and dismisses without reload', async ({ page }) => {
    // A real second-version install cannot be driven from Playwright:
    // measured 2026-12-25, neither page.route nor CDP Fetch on the
    // page session intercepts the browser-initiated /sw.js script
    // fetch, so the byte-different worker a redeploy ships cannot be
    // served. Stub the container seam instead — fake registration,
    // existing controller, updatefound -> installed — which still
    // grades the prompt DOM, strings, and dismiss behaviour in a
    // real browser. Real install/activate/claim is covered by the
    // offline test above; the updatefound wiring is source-pinned in
    // service-worker.test.ts.
    await page.addInitScript(() => {
      const worker = new EventTarget() as EventTarget & { state: string };
      worker.state = 'installing';
      const registration = new EventTarget() as EventTarget & {
        waiting: unknown;
        installing: unknown;
        active: unknown;
        scope: string;
      };
      registration.waiting = null;
      registration.installing = null;
      registration.active = { state: 'activated' };
      registration.scope = `${location.origin}/`;
      Object.defineProperty(navigator, 'serviceWorker', {
        configurable: true,
        value: {
          controller: { state: 'activated' },
          register: async () => { (window as unknown as { __swRegistered: boolean }).__swRegistered = true; return registration; },
          getRegistration: async () => registration,
          addEventListener: () => {},
        },
      });
      (window as unknown as { __fireSwUpdate: () => void }).__fireSwUpdate = () => {
        registration.installing = worker;
        registration.dispatchEvent(new Event('updatefound'));
        worker.state = 'installed';
        worker.dispatchEvent(new Event('statechange'));
      };
    });

    await page.goto(ARTICLE);
    // Registration is idle-deferred; give watchForUpdate its tick,
    // then confirm first-install silence before firing the update.
    await page.waitForFunction(
      () => (window as unknown as { __swRegistered?: boolean }).__swRegistered === true,
    );
    await expect(page.locator('#sw-update-prompt')).toHaveCount(0);

    await page.evaluate(() =>
      (window as unknown as { __fireSwUpdate: () => void }).__fireSwUpdate(),
    );

    const prompt = page.locator('#sw-update-prompt');
    await expect(prompt).toBeVisible();
    await expect(prompt).toContainText(/new version/i);
    await expect(prompt.getByRole('button', { name: /reload/i })).toBeVisible();
    // Dismissible, never auto-reloads.
    await prompt.getByRole('button', { name: /dismiss/i }).click();
    await expect(prompt).toHaveCount(0);
    await expect(page).toHaveURL(new RegExp(`${ARTICLE}$`));
  });
});

test.describe('quick search keyboard flow', () => {
  test('ID query: Cmd/Ctrl-K opens, arrows move selection, Enter lands on the guide', async ({
    page,
  }) => {
    await blockExternal(page);
    await page.goto('/id/docs/');
    await page.keyboard.press('ControlOrMeta+k');
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();

    const input = dialog.locator('input');
    await expect(input).toBeFocused();
    await input.fill('stok');

    const options = dialog.locator('a[role="option"]');
    await expect(options.first()).toBeVisible();
    await expect(options.first()).toHaveAttribute('aria-selected', 'true');
    await expect(input).toHaveAttribute('aria-activedescendant', 'search-option-0');

    await page.keyboard.press('ArrowDown');
    await expect(options.nth(1)).toHaveAttribute('aria-selected', 'true');
    await expect(input).toHaveAttribute('aria-activedescendant', 'search-option-1');
    // Focus stays in the field while the highlight moves.
    await expect(input).toBeFocused();

    await page.keyboard.press('ArrowUp');
    await expect(options.first()).toHaveAttribute('aria-selected', 'true');

    const href = await options.first().getAttribute('href');
    expect(href, 'top stok result links somewhere in the ID corpus').toMatch(/^\/id\//);
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(new RegExp(`${href!.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`));
  });

  test('EN query finds printer setup; no-results state; Esc returns focus to trigger', async ({
    page,
  }) => {
    await blockExternal(page);
    await page.goto('/en/docs/');

    const trigger = page.locator('[data-search-trigger]').first();
    await trigger.focus();
    await page.keyboard.press('ControlOrMeta+k');
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();

    const input = dialog.locator('input');
    await input.fill('printer');
    await expect(dialog.locator('a[role="option"]').first()).toHaveAttribute(
      'href',
      '/en/docs/printer-setup',
    );

    await input.fill('xyznonexistentterm');
    await expect(dialog).toContainText('No matching results found for');
    await expect(dialog).toContainText('xyznonexistentterm');
    await expect(dialog.locator('a[role="option"]')).toHaveCount(0);

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(trigger).toBeFocused();
  });
});
