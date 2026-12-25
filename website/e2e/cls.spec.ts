import { expect, test, type Page } from 'playwright/test';
import { seedStorage } from './helpers';

/**
 * CLS pins (2026-12-25): cumulative layout shift measured the way
 * web-vitals defines it — session windows (shifts grouped while gaps
 * stay under 1s, window capped at 5s), entries with hadRecentInput
 * excluded, worst window is the score. Observer is installed via
 * addInitScript with buffered entries so shifts before hydration
 * count too. Each route is scrolled to the bottom and back so
 * below-fold hydration / lazy sections shift inside the measurement,
 * not after it.
 *
 * Measured 2026-12-25: every route 0.0000 at both viewports/themes
 * after fixing the two proven sources (signup Google-button mount
 * +90px, CLS 0.047 at 390px; pricing pill SSR geometry, 0.0097).
 * Threshold pinned at 0.01 — 10x under the 0.1 "good" bar, with
 * headroom for sub-pixel font-metric noise across platforms. A failure names the route, theme and
 * viewport; the shift sources are logged to the test output.
 */
const PAGES = [
  { name: 'home', path: '/en/', maxCls: 0.01 },
  { name: 'pricing', path: '/en/pricing/', maxCls: 0.01 },
  { name: 'download', path: '/en/download/', maxCls: 0.01 },
  { name: 'signup', path: '/en/signup/', maxCls: 0.01 },
  { name: 'login', path: '/en/login/', maxCls: 0.01 },
  { name: 'docs', path: '/en/docs/', maxCls: 0.01 },
  { name: 'guide', path: '/en/guides/offline-pos-app/', maxCls: 0.01 },
  { name: 'account', path: '/en/account/', maxCls: 0.01, signedIn: true },
] as const;

const VIEWPORTS = [
  { name: '390', width: 390, height: 844 },
  { name: '1280', width: 1280, height: 800 },
] as const;

type Shift = { value: number; startTime: number; sources: string[] };

async function installClsObserver(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const w = window as unknown as { __clsShifts: Shift[] };
    w.__clsShifts = [];
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries() as PerformanceEntry[]) {
        const e = entry as PerformanceEntry & {
          value: number;
          hadRecentInput: boolean;
          sources?: { node?: Node }[];
        };
        if (e.hadRecentInput) continue;
        w.__clsShifts.push({
          value: e.value,
          startTime: e.startTime,
          sources: (e.sources ?? []).map((s) => {
            const n = s.node as Element | undefined;
            if (!n || !('tagName' in n)) return 'text/other';
            const cls = typeof n.className === 'string' ? n.className.slice(0, 60) : '';
            return `${n.tagName.toLowerCase()}${cls ? '.' + cls.replace(/\s+/g, '.') : ''}`;
          }),
        });
      }
    }).observe({ type: 'layout-shift', buffered: true });
  });
}

function sessionWindowCls(shifts: Shift[]): number {
  let worst = 0;
  let windowStart = -Infinity;
  let windowSum = 0;
  let last = -Infinity;
  for (const s of shifts) {
    if (s.startTime - last > 1000 || s.startTime - windowStart > 5000) {
      windowStart = s.startTime;
      windowSum = 0;
    }
    windowSum += s.value;
    last = s.startTime;
    worst = Math.max(worst, windowSum);
  }
  return worst;
}

test.describe('cumulative layout shift', () => {
  for (const { name, path, maxCls, ...rest } of PAGES) {
    const signedIn = 'signedIn' in rest && rest.signedIn;
    for (const theme of ['light', 'dark'] as const) {
      for (const vp of VIEWPORTS) {
        test(`${name} ${theme} ${vp.name}px CLS < ${maxCls}`, async ({ page }) => {
          await page.setViewportSize({ width: vp.width, height: vp.height });
          await seedStorage(page, { kasirmu_theme: theme });
          await page.emulateMedia({ colorScheme: theme });
          await installClsObserver(page);
          // Static preview has no Worker: stub runtime-config in the
          // Worker's shape (as form-flow.spec.ts does), else auth
          // islands collapse to their not-configured fallback and the
          // shift measured is a preview artefact, not the deployment.
          await page.route('**/__oz/runtime-config.js', (route) =>
            route.fulfill({
              contentType: 'text/javascript',
              body:
                "window.__OZ_CONFIG__ = { licenseApiUrl: 'https://api.example.invalid', " +
                "contactEndpoint: '/api/contact' };" +
                "window.dispatchEvent(new Event('oz:runtime-config'));",
            }),
          );
          if (signedIn) {
            // Signed-in account (stub shapes from a11y.spec.ts): the
            // deferred sections + placeholder geometry are the shift
            // risk this route pins.
            await page.addInitScript(() => {
              sessionStorage.setItem('oz_session', 'e2e-stub-token');
              sessionStorage.setItem('oz_email', 'owner@example.com');
            });
            const json = (body: unknown) => ({
              contentType: 'application/json',
              body: JSON.stringify(body),
            });
            await page.route('**/api/v1/web/me', (route) =>
              route.fulfill(json({
                tenant: { email: 'owner@example.com', emailVerified: true, status: 'active' },
                license: { key: 'OZ-E2E-STUB', tierKey: 'pro', status: 'activated', expiresAt: '2027-01-01T00:00:00Z' },
                subscription: { tierKey: 'pro', status: 'active', expiresAt: '2027-01-01T00:00:00Z' },
              })),
            );
            await page.route('**/api/v1/web/devices', (route) =>
              route.fulfill(json({
                devices: [
                  { id: 'd1', machine_id: 'POS-ONE', created: '2026-12-01T00:00:00Z', revoked_at: null, status: 'active' },
                ],
              })),
            );
            await page.route('**/api/v1/web/identities', (route) =>
              route.fulfill(json({ identities: [] })),
            );
          }
          await page.goto(path);
          if (signedIn) {
            await expect(page.getByText('owner@example.com').first()).toBeVisible();
          }
          await page.waitForLoadState('networkidle');
          await page.evaluate(() => document.fonts.ready.then(() => {}));
          // Scroll through the whole page so lazy/below-fold content
          // hydrates inside the measurement window.
          await page.evaluate(async () => {
            const step = Math.floor(window.innerHeight * 0.8);
            for (let y = 0; y < document.body.scrollHeight; y += step) {
              window.scrollTo(0, y);
              await new Promise((r) => setTimeout(r, 120));
            }
            window.scrollTo(0, document.body.scrollHeight);
            await new Promise((r) => setTimeout(r, 400));
            window.scrollTo(0, 0);
            await new Promise((r) => setTimeout(r, 400));
          });
          const shifts = await page.evaluate(
            () => (window as unknown as { __clsShifts: Shift[] }).__clsShifts,
          );
          const cls = sessionWindowCls(shifts);
          const top = [...shifts]
            .sort((a, b) => b.value - a.value)
            .slice(0, 3)
            .map((s) => `${s.value.toFixed(4)} [${s.sources.join(', ')}]`)
            .join(' | ');
          console.log(
            `CLS ${name} ${theme} ${vp.name}px = ${cls.toFixed(4)} (${shifts.length} shifts) ${top}`,
          );
          expect(cls, `${name} ${theme} ${vp.name}px CLS`).toBeLessThan(maxCls);
        });
      }
    }
  }
});
