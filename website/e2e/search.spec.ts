import { expect, test } from 'playwright/test';

/**
 * Lazy quick search: the header trigger is plain HTML and React +
 * SearchModal load only on first intent. Before this, every docs page
 * shipped the React runtime (~75 KB JS gzip) for the search button.
 */
test.describe('quick search', () => {
  test('docs page loads no React/search chunk before intent; click opens and searches', async ({
    page,
  }) => {
    const heavy: string[] = [];
    page.on('request', (req) => {
      if (/search-mount|client\._/.test(req.url())) heavy.push(req.url());
    });
    await page.goto('/en/docs/');
    await page.waitForLoadState('networkidle');
    expect(heavy, 'no React/search chunk before intent').toEqual([]);

    await page.locator('[data-search-trigger]').click();
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();
    expect(heavy.length, 'search chunk loads on intent').toBeGreaterThan(0);

    await dialog.locator('input').fill('cloud sync');
    await expect(dialog.locator('a[role="option"]').first()).toContainText(/cloud sync/i);

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  });

  test('Cmd/Ctrl-K toggles, and search survives SPA navigation', async ({ page }) => {
    await page.goto('/en/docs/');
    await page.keyboard.press('ControlOrMeta+k');
    await expect(page.locator('[role="dialog"]')).toBeVisible();
    await page.keyboard.press('ControlOrMeta+k');
    await expect(page.locator('[role="dialog"]')).toBeHidden();

    // SPA-navigate to another docs page, then search again: the
    // delegated handler must read the new document's payload.
    await page.evaluate(() => {
      const link = [...document.querySelectorAll<HTMLAnchorElement>('a[href="/en/docs/inventory/"]')].find(
        (a) => a.offsetWidth || a.offsetHeight,
      );
      link?.click();
    });
    await expect(page).toHaveURL(/\/en\/docs\/inventory\//);
    await page.keyboard.press('ControlOrMeta+k');
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();
    await dialog.locator('input').fill('inventory');
    await expect(dialog.locator('a[role="option"]').first()).toContainText(/inventory/i);
  });

  test('double Cmd/Ctrl-K during chunk load is a single toggle intent', async ({ page }) => {
    // Hold the lazy chunk so both presses land while it is loading:
    // each used to queue its own toggle, netting closed — the visitor
    // pressed "open" twice and got nothing.
    await page.route(/search-mount/, async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 800));
      await route.continue();
    });
    await page.goto('/en/docs/');
    await page.keyboard.press('ControlOrMeta+k');
    await page.keyboard.press('ControlOrMeta+k');
    const dialog = page.locator('[role="dialog"]');
    await expect(dialog).toBeVisible();
    // Once loaded, toggling works normally again.
    await page.keyboard.press('ControlOrMeta+k');
    await expect(dialog).toBeHidden();
  });
});
