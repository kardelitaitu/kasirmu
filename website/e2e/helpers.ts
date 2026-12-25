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

/**
 * Stub factory (2026-12-25): the Worker runtime-config and licence
 * API stubs were hand-rolled, byte-identical, in a11y/cls/form-flow/
 * keyboard specs. Shapes here are the single copy, matching what the
 * Worker's /__oz/runtime-config.js emits and what AccountView's /me
 * parser accepts (tenant/license/subscription, snake_case device
 * rows). Overrides merge per section so a spec can vary one field
 * (e.g. a paused subscription) without restating the whole shape —
 * a shape drift then fails in one place, loudly, instead of four
 * specs silently grading different deployments.
 */
export interface RuntimeConfigOverrides {
  licenseApiUrl?: string;
  contactEndpoint?: string;
}

export async function stubRuntimeConfig(
  page: Page,
  overrides: RuntimeConfigOverrides = {},
): Promise<void> {
  const config = {
    licenseApiUrl: 'https://api.example.invalid',
    contactEndpoint: '/api/contact',
    ...overrides,
  };
  // Static preview has no Worker: serve the same shape the Worker
  // emits, else auth islands render their not-configured fallback
  // and the spec grades a preview artefact, not the deployment.
  await page.route('**/__oz/runtime-config.js', (route) =>
    route.fulfill({
      contentType: 'text/javascript',
      body:
        `window.__OZ_CONFIG__ = { licenseApiUrl: '${config.licenseApiUrl}', ` +
        `contactEndpoint: '${config.contactEndpoint}' };` +
        "window.dispatchEvent(new Event('oz:runtime-config'));",
    }),
  );
}

/**
 * Abort every non-local request so the suite grades the built
 * artefact only, never a live API, then stub runtime-config pointing
 * at a reserved-invalid API host the block aborts anyway. Route
 * order matters: Playwright matches the last registered route first,
 * so the runtime-config stub wins over the catch-all abort.
 */
export async function blockExternal(
  page: Page,
  runtime: RuntimeConfigOverrides = {},
): Promise<void> {
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url());
    if (url.hostname === '127.0.0.1' || url.hostname === 'localhost') {
      return route.continue();
    }
    return route.abort();
  });
  await stubRuntimeConfig(page, runtime);
}

function jsonRoute(body: unknown) {
  return {
    contentType: 'application/json',
    body: JSON.stringify(body),
  };
}

export interface MeOverrides {
  tenant?: Record<string, unknown>;
  license?: Record<string, unknown> | null;
  subscription?: Record<string, unknown> | null;
}

export async function stubMe(
  page: Page,
  overrides: MeOverrides = {},
): Promise<void> {
  const body = {
    tenant: {
      email: 'owner@example.com',
      emailVerified: true,
      status: 'active',
      ...overrides.tenant,
    },
    license:
      overrides.license === null
        ? null
        : {
            key: 'OZ-E2E-STUB',
            tierKey: 'pro',
            status: 'activated',
            expiresAt: '2027-01-01T00:00:00Z',
            ...overrides.license,
          },
    subscription:
      overrides.subscription === null
        ? null
        : {
            tierKey: 'pro',
            status: 'active',
            expiresAt: '2027-01-01T00:00:00Z',
            ...overrides.subscription,
          },
  };
  await page.route('**/api/v1/web/me', (route) =>
    route.fulfill(jsonRoute(body)),
  );
}

export async function stubDevices(
  page: Page,
  devices: Record<string, unknown>[] = [
    {
      id: 'd1',
      machine_id: 'POS-ONE',
      created: '2026-12-01T00:00:00Z',
      revoked_at: null,
      status: 'active',
    },
  ],
): Promise<void> {
  await page.route('**/api/v1/web/devices', (route) =>
    route.fulfill(jsonRoute({ devices })),
  );
}

export async function stubIdentities(
  page: Page,
  identities: Record<string, unknown>[] = [],
): Promise<void> {
  await page.route('**/api/v1/web/identities', (route) =>
    route.fulfill(jsonRoute({ identities })),
  );
}

export interface SignedInOptions {
  email?: string;
  token?: string;
  /** false when the spec already stubbed runtime-config itself. */
  runtime?: RuntimeConfigOverrides | false;
  me?: MeOverrides;
  devices?: Record<string, unknown>[];
  identities?: Record<string, unknown>[];
}

/**
 * Signed-in account in one call: session seed plus runtime-config
 * and the /me + devices + identities stubs, in their real shapes.
 */
export async function signedIn(
  page: Page,
  opts: SignedInOptions = {},
): Promise<void> {
  const email = opts.email ?? 'owner@example.com';
  await page.addInitScript(
    ({ token, email: seededEmail }) => {
      sessionStorage.setItem('oz_session', token);
      sessionStorage.setItem('oz_email', seededEmail);
    },
    { token: opts.token ?? 'e2e-stub-token', email },
  );
  if (opts.runtime !== false) {
    await stubRuntimeConfig(page, opts.runtime);
  }
  await stubMe(page, {
    ...opts.me,
    tenant: { email, ...opts.me?.tenant },
  });
  await stubDevices(page, opts.devices);
  await stubIdentities(page, opts.identities);
}
