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
 * Stub factory (2026-12-25): the Worker runtime-config and BFF API
 * stubs were hand-rolled, byte-identical, in a11y/cls/form-flow/
 * keyboard specs. Shapes here are the single copy, matching what the
 * Worker's /__oz/runtime-config.js emits and what AccountView's
 * /__oz/api/web/me parser accepts (tenant/license/subscription,
 * snake_case device rows). Overrides merge per section so a spec can vary one field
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
  // The identity probe gets the signed-out shape by default for the
  // same reason; signed-in specs register their identity stub after
  // this one, and Playwright's last-registered route wins.
  await stubSessionIdentity(page, { signedIn: false });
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

export interface SessionIdentity {
  signedIn: boolean;
  email: string | null;
}

/**
 * Stub the Worker's identity probe. The BFF session cookie is
 * httpOnly and invisible to page JS, so /__oz/session answers
 * identity only — { signedIn, email }, never a token. Specs that
 * mint a session mid-flow (signup, admin login) register their own
 * stateful route after this one and flip it on the mint response,
 * as the Worker setting the cookie would.
 */
export async function stubSessionIdentity(
  page: Page,
  identity: Partial<SessionIdentity> = {},
): Promise<void> {
  const signedIn = identity.signedIn ?? false;
  const body: SessionIdentity = {
    signedIn,
    email:
      identity.email === undefined
        ? signedIn
          ? 'owner@example.com'
          : null
        : identity.email,
  };
  await page.route('**/__oz/session', (route) =>
    route.fulfill(jsonRoute(body)),
  );
}

/**
 * The BFF invariant in storage form: neither the legacy session
 * token key nor its cached-email companion is ever written (the
 * client scrubs both on load). Call after the page under test has
 * settled; polls because the scrub/identity probe are async.
 */
export async function expectNoSessionTokenStorage(page: Page): Promise<void> {
  await expect
    .poll(() =>
      page.evaluate(() => ({
        oz_session: sessionStorage.getItem('oz_session'),
        oz_email: sessionStorage.getItem('oz_email'),
      })),
    )
    .toEqual({ oz_session: null, oz_email: null });
}

export interface BffRequestHeaders {
  bff?: string;
  authorization?: string;
}

/** Capture the two headers that grade a mutating BFF call. */
export function bffRequestHeaders(
  headers: Record<string, string>,
): BffRequestHeaders {
  return {
    bff: headers['x-oz-bff'],
    authorization: headers.authorization,
  };
}

/**
 * Every mutating BFF call carries the custom X-Oz-Bff header (the
 * CSRF belt a cross-site form cannot set) and no Authorization —
 * the Worker injects the bearer server-side from the cookie.
 */
export function expectBffMutations(requests: BffRequestHeaders[]): void {
  expect(requests.length).toBeGreaterThan(0);
  for (const request of requests) {
    expect(request.bff, 'mutating BFF call must send X-Oz-Bff: 1').toBe('1');
    expect(
      request.authorization,
      'page JS must not send Authorization to the BFF',
    ).toBeUndefined();
  }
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
  await page.route('**/__oz/api/web/me', (route) =>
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
  await page.route('**/__oz/api/web/devices', (route) =>
    route.fulfill(jsonRoute({ devices })),
  );
}

export async function stubIdentities(
  page: Page,
  identities: Record<string, unknown>[] = [],
): Promise<void> {
  await page.route('**/__oz/api/web/identities', (route) =>
    route.fulfill(jsonRoute({ identities })),
  );
}

export interface SignedInOptions {
  email?: string;
  /** false when the spec already stubbed runtime-config itself. */
  runtime?: RuntimeConfigOverrides | false;
  me?: MeOverrides;
  devices?: Record<string, unknown>[];
  identities?: Record<string, unknown>[];
}

/**
 * Signed-in account in one call: identity stub plus runtime-config
 * and the BFF /me + devices + identities stubs, in their real
 * shapes. No sessionStorage seed — the cookie the Worker would set
 * is httpOnly, so identity is all the page can observe. Registered
 * after runtime-config so this identity wins over its signed-out
 * default.
 */
export async function signedIn(
  page: Page,
  opts: SignedInOptions = {},
): Promise<void> {
  const email = opts.email ?? 'owner@example.com';
  if (opts.runtime !== false) {
    await stubRuntimeConfig(page, opts.runtime);
  }
  await stubSessionIdentity(page, { signedIn: true, email });
  await stubMe(page, {
    ...opts.me,
    tenant: { email, ...opts.me?.tenant },
  });
  await stubDevices(page, opts.devices);
  await stubIdentities(page, opts.identities);
}
