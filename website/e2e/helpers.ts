import { expect, type Page } from 'playwright/test';

/**
 * Seed localStorage before any page script runs, so first paint sees
 * the stored region/theme exactly as a returning visitor's would.
 */
export async function seedStorage(
  page: Page,
  entries: Record<string, string>,
): Promise<void> {
  await page.addInitScript((seed: Record<string, string>) => {
    for (const [key, value] of Object.entries(seed)) {
      localStorage.setItem(key, value);
    }
  }, entries);
}

/**
 * The regression class from the 2026-12-25 measurement pass: content
 * wider than the viewport that the root scroller can actually reach
 * (pricing's feature table leaked 200px of horizontal scroll at
 * 390px; the header cluster clipped offscreen at 768px). scrollWidth
 * alone can over-report for clipped/transformed descendants, so the
 * load-bearing assertion is that a horizontal scroll attempt does
 * not move the page.
 */
export async function expectNoHorizontalOverflow(page: Page): Promise<void> {
  const metrics = await page.evaluate(async () => {
    window.scrollTo(500, window.scrollY);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    return {
      scrollX: window.scrollX,
      innerWidth: window.innerWidth,
      documentScrollWidth: document.documentElement.scrollWidth,
      bodyScrollWidth: document.body.scrollWidth,
    };
  });
  expect(metrics.scrollX, 'page must not scroll horizontally').toBe(0);
  expect(metrics.documentScrollWidth).toBeLessThanOrEqual(metrics.innerWidth);
  expect(metrics.bodyScrollWidth).toBeLessThanOrEqual(metrics.innerWidth);
}
