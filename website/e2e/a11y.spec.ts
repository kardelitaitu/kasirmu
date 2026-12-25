import AxeBuilder from '@axe-core/playwright';
import { expect, test } from 'playwright/test';

/**
 * Axe scan of the key surfaces: zero serious/critical WCAG 2.x A/AA
 * violations. Moderate/minor findings are reported by axe but do not
 * gate — the ratchet can tighten once the serious/critical floor is
 * proven stable in CI.
 *
 * BASELINE is the explicit escape hatch for a real violation that
 * cannot be fixed in the same change. Entries are node-scoped
 * (rule + target substring), never rule-wide: the same rule still
 * gates every other node on the page. The stale-baseline assertion
 * fails once a baselined violation is fixed, so an entry cannot
 * quietly become a permanent blind spot.
 */
interface BaselineEntry {
  rule: string;
  /** Substring of the axe node target selector this entry covers. */
  target: string;
  why: string;
}

const BASELINE: Record<string, BaselineEntry[]> = {};

const ROUTES = ['/', '/en/pricing/', '/en/download/', '/id/panduan/'];

for (const route of ROUTES) {
  test(`axe: ${route} has no serious/critical violations`, async ({ page }) => {
    await page.goto(route);
    await page.waitForLoadState('load');
    if (route === '/en/pricing/') {
      // Grade the hydrated island in its settled state, not the SSR
      // shell mid-animation: the billing pill slides under the
      // selected button over 280ms, and axe sampling mid-slide
      // reports transient contrast failures on both buttons.
      await expect(page.locator('#plus button[aria-pressed]')).toBeVisible();
      await page.waitForFunction(() => {
        const pill = document.querySelector('.billing-toggle > div[aria-hidden="true"]');
        const selected = document.querySelector(
          '.billing-toggle > button[aria-pressed="true"]',
        );
        if (!pill || !selected) return false;
        const p = pill.getBoundingClientRect();
        const s = selected.getBoundingClientRect();
        return Math.abs(p.left - s.left) <= 4 && Math.abs(p.width - s.width) <= 8;
      });
    }

    const results = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze();

    const gating = results.violations.filter(
      (v) => v.impact === 'serious' || v.impact === 'critical',
    );
    const baselined = BASELINE[route] ?? [];
    const isBaselined = (rule: string, target: string) =>
      baselined.some((b) => b.rule === rule && target.includes(b.target));

    // A baseline entry whose violation no longer occurs is stale:
    // remove it so the node gates again.
    for (const entry of baselined) {
      const stillOccurs = gating.some(
        (v) =>
          v.id === entry.rule &&
          v.nodes.some((n) => n.target.join(' ').includes(entry.target)),
      );
      expect(
        stillOccurs,
        `stale axe baseline ${entry.rule} @ ${entry.target} on ${route} (${entry.why}) — violation fixed, remove the entry`,
      ).toBe(true);
    }

    const unbaselined = gating.flatMap((v) =>
      v.nodes
        .filter((n) => !isBaselined(v.id, n.target.join(' ')))
        .map((n) => `${v.id} (${v.impact}): ${v.help} — ${n.target.join(' ')}`),
    );
    expect(unbaselined).toEqual([]);
  });
}
