import { test } from 'playwright/test';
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
