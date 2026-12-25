import { expect, test } from 'playwright/test';
import { expectNoHorizontalOverflow } from './helpers';

/**
 * No horizontal scrolling on the key landing surfaces at phone and
 * tablet widths — the exact failure the measurement pass found on
 * pricing (390px) and the header (768px).
 */
const ROUTES = ['/', '/en/pricing/', '/id/panduan/', '/en/download/'];
const WIDTHS = [
  { width: 390, height: 844 },
  { width: 768, height: 1024 },
];

for (const route of ROUTES) {
  for (const viewport of WIDTHS) {
    test(`${route} does not overflow at ${viewport.width}px`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await page.goto(route);
      await page.waitForLoadState('load');
      await expectNoHorizontalOverflow(page);
    });
  }
}

test('hero mockups are not clipped inside their slide at 390px', async ({ page }) => {
  // The mockups are fixed-px app UIs: at phone width they used to render
  // at desktop density inside a 358px stage and the window clipped the
  // right third of every slide (order panel, prices, badges cut off).
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/en/');
  await page.waitForLoadState('load');
  const pills = page.locator('[data-carousel-pill]');
  for (let i = 0; i < (await pills.count()); i++) {
    await pills.nth(i).click();
    await page.waitForTimeout(600);
    const clipped = await page.evaluate(() => {
      const active = document.querySelector('[data-slide-id][aria-hidden="false"]')!;
      const ar = active.getBoundingClientRect();
      return [...active.querySelectorAll('*')]
        .filter((el) => {
          const r = el.getBoundingClientRect();
          return r.width > 0 && (r.right > ar.right + 2 || r.left < ar.left - 2);
        })
        .map((el) => el.textContent?.trim().slice(0, 24));
    });
    expect(clipped, `slide ${i} clipped content`).toEqual([]);
  }
});
