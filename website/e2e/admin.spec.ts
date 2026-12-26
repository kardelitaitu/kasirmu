import { expect, test, type Page } from 'playwright/test';
import { blockExternal } from './helpers';

/**
 * Admin panel e2e: the static public/admin login + SPA against stubbed
 * licence-server and Worker endpoints in their real shapes.
 *
 * The static preview has no Worker, so the Worker seams are stubbed at
 * their HTTP contracts: /__oz/auth/* mint (tokenless body, cookie set
 * server-side), /api/v1/admin/* (Worker injects Bearer; the browser
 * sends none, only X-Oz-Bff), /__oz/logout 302s to the login page.
 * That keeps the spec grading login.js/admin.js wiring — request
 * bodies, no-Authorization, rendered stats/tenants, focus and alerts —
 * without pretending the preview enforces the admin-host auth gate.
 * Everything else external is aborted by blockExternal.
 */

const ADMIN_EMAIL = 'admin@example.com';

const json = (body: unknown, status = 200) => ({
  status,
  contentType: 'application/json',
  body: JSON.stringify(body),
});

/** handleAdminStats shape: twelve arrays + the kpis map (admin_stats.go). */
const STATS = {
  kpis: {
    totalUsers: 12,
    activeUsers: 9,
    totalSubscribers: 5,
    mrrUsd: 49.95,
    mrrByMarket: {},
    marketPriceErrors: [],
    mrrIdr: 799200,
    monthlyGrossUsd: 100,
    monthlyGrossIdr: 1600000,
    monthlyRefundUsd: 0,
    monthlyRefundIdr: 0,
    monthlyPaddleUsd: 37.5,
    monthlyPaddleIdr: 600000,
    monthlyMidtransUsd: 62.5,
    monthlyMidtransIdr: 1000000,
    grossSource: 'provider',
    lifetimeUsd: 250,
    lifetimeIdr: 4000000,
    lifetimeRefundUsd: 0,
    lifetimeRefundIdr: 0,
    lifetimePaddleUsd: 100,
    lifetimePaddleIdr: 1600000,
    lifetimeMidtransUsd: 150,
    lifetimeMidtransIdr: 2400000,
    arpuUsd: 9.99,
    activeDevices: 7,
    trialToPaidRate: 25,
    fxRate: 16000,
    fxLive: true,
    fxUpdatedAt: '2026-12-25T00:00:00Z',
    revenueCachedAt: '2026-12-25T00:00:00Z',
  },
  revenueTrend: [
    {
      month: '2026-12',
      usd: 100,
      idr: 1600000,
      paddleIdr: 600000,
      midtransIdr: 1000000,
      source: 'provider',
    },
  ],
  subscriberGrowth: [{ month: '2026-12', count: 5 }],
  tierDistribution: [
    { tier: 'pro', count: 3 },
    { tier: 'plus', count: 2 },
  ],
  providerSplit: [
    { provider: 'midtrans', count: 3 },
    { provider: 'paddle', count: 2 },
  ],
  signupsPerMonth: [{ month: '2026-12', count: 4 }],
  churnPerMonth: [{ month: '2026-12', churn: 1 }],
  topSubscribers: [
    {
      email: 'owner@example.com',
      tier: 'pro',
      mrrUsd: 9.99,
      renewal: '2027-01-01',
      provider: 'midtrans',
    },
  ],
  recentSignups: [
    {
      email: 'new@example.com',
      created: '2026-12-20',
      verified: true,
      tier: 'plus',
    },
  ],
  expiringSoon: [
    {
      email: 'owner@example.com',
      tier: 'pro',
      expiresAt: '2027-01-01',
      daysLeft: 7,
    },
  ],
  needsAttention: [],
  recentRevenueEvents: [
    {
      email: 'owner@example.com',
      provider: 'midtrans',
      tier: 'pro',
      amountIdr: 99000,
      created: '2026-12-25T00:00:00Z',
    },
  ],
  trialFunnel: [{ month: '2026-12', trials: 4, paid: 1 }],
};

/** handleAdminListTenants row shape, incl. license/subscription summaries. */
const TENANTS = [
  {
    id: 'tenant-owner',
    email: 'owner@example.com',
    status: 'active',
    emailVerified: true,
    license: {
      key: 'OZ-OWNER-KEY',
      tierKey: 'pro',
      status: 'activated',
      expiresAt: '2027-01-01T00:00:00Z',
    },
    subscription: {
      tierKey: 'pro',
      status: 'active',
      startsAt: '2026-12-01T00:00:00Z',
      expiresAt: '2027-01-01T00:00:00Z',
      graceUntil: '',
      pausedAt: null,
      pausedUntil: null,
      paused_at: null,
      paused_until: null,
      bundleId: '',
    },
    health: {
      tenantStatus: 'active',
      licenseStatus: 'activated',
      subscriptionStatus: 'active',
      devices: 2,
      devicesRevoked: 0,
      lastSeenAt: '2026-12-25T00:00:00Z',
      version: '0.0.43',
    },
    created: '2026-12-01T00:00:00Z',
  },
  {
    id: 'tenant-cafe',
    email: 'cafe@example.com',
    status: 'active',
    emailVerified: true,
    license: {
      key: 'OZ-CAFE-KEY',
      tierKey: 'plus',
      status: 'activated',
      expiresAt: '2027-02-01T00:00:00Z',
    },
    subscription: {
      tierKey: 'plus',
      status: 'active',
      startsAt: '2026-12-02T00:00:00Z',
      expiresAt: '2027-02-01T00:00:00Z',
      graceUntil: '',
      pausedAt: null,
      pausedUntil: null,
      paused_at: null,
      paused_until: null,
      bundleId: 'restaurant_starter',
    },
    health: {
      tenantStatus: 'active',
      licenseStatus: 'activated',
      subscriptionStatus: 'active',
      devices: 1,
      devicesRevoked: 0,
      lastSeenAt: '2026-12-24T00:00:00Z',
      version: '0.0.43',
    },
    created: '2026-12-02T00:00:00Z',
  },
];

interface AdminStubOptions {
  /** Status for the admin API reads (401/403 exercise access-denied). */
  adminStatus?: number;
}

/**
 * Stub the Worker session/logout seams plus the admin API reads.
 * Returns captured request facts for assertions. Registered after
 * blockExternal so these specific routes win over its catch-all abort.
 */
async function stubAdmin(page: Page, opts: AdminStubOptions = {}) {
  const state = {
    logoutHits: 0,
    logoutMethods: [] as string[],
    authorizations: [] as Array<string | undefined>,
    bffHeaders: [] as Array<string | undefined>,
    tenantQueries: [] as string[],
  };
  const adminStatus = opts.adminStatus ?? 200;
  const denied = { error: 'account is not an admin' };

  // Logout navigates to '/' (opaqueredirect hides Location); on the
  // admin host that serves login once the cookie is cleared.
  await page.route((url) => url.pathname === '/', (route) =>
    route.fulfill({ status: 302, headers: { Location: '/admin/login.html' } }));
  await page.route('**/__oz/logout', (route) => {
    state.logoutHits += 1;
    state.logoutMethods.push(route.request().method());
    return route.fulfill({
      status: 302,
      headers: { Location: '/admin/login.html', 'Cache-Control': 'no-store' },
    });
  });
  await page.route('**/api/v1/admin/stats**', (route) => {
    state.authorizations.push(route.request().headers().authorization);
    state.bffHeaders.push(route.request().headers()['x-oz-bff']);
    return route.fulfill(json(adminStatus === 200 ? STATS : denied, adminStatus));
  });
  await page.route('**/api/v1/admin/health', (route) => {
    state.authorizations.push(route.request().headers().authorization);
    state.bffHeaders.push(route.request().headers()['x-oz-bff']);
    return route.fulfill(
      json(
        adminStatus === 200
          ? {
              status: 'ok',
              db_ok: true,
              time: '2026-12-25T00:00:00Z',
              version: '0.0.43',
              smtp_host: true,
            }
          : denied,
        adminStatus,
      ),
    );
  });
  await page.route('**/api/v1/admin/tenants**', (route) => {
    state.authorizations.push(route.request().headers().authorization);
    state.bffHeaders.push(route.request().headers()['x-oz-bff']);
    const url = new URL(route.request().url());
    state.tenantQueries.push(url.search);
    if (adminStatus !== 200) return route.fulfill(json(denied, adminStatus));
    const search = (url.searchParams.get('search') ?? '').toLowerCase();
    const tenants = TENANTS.filter((tenant) => tenant.email.includes(search));
    return route.fulfill(
      json({
        tenants,
        page: Number(url.searchParams.get('page') ?? 1),
        perPage: Number(url.searchParams.get('perPage') ?? 25),
        total: tenants.length,
        search,
      }),
    );
  });
  return state;
}

test.describe('admin panel', () => {
  test.beforeEach(async ({ page }) => {
    await blockExternal(page);
  });

  test('email-code login via BFF mint into the dashboard and tenants render', async ({ page }) => {
    const admin = await stubAdmin(page);
    const requests: Array<{ path: string; body: unknown; authorization?: string }> = [];

    await page.route('**/__oz/auth/request-otp', (route) => {
      requests.push({
        path: 'request-otp',
        body: route.request().postDataJSON() as unknown,
      });
      return route.fulfill(json({ ok: true }));
    });
    await page.route('**/__oz/auth/verify-otp', (route) => {
      requests.push({
        path: 'verify-otp',
        body: route.request().postDataJSON() as unknown,
      });
      return route.fulfill(json({ tenant: { email: ADMIN_EMAIL } }));
    });
    // Mint set the cookie server-side; login.js navigates to '/' —
    // fulfil that as the admin gate serving the SPA.
    await page.route(
      (url) => url.pathname === '/',
      (route) =>
        route.fulfill({
          status: 302,
          headers: { Location: '/admin/', 'Cache-Control': 'no-store' },
        }),
    );

    await page.goto('/admin/login.html');
    await expect(page.getByRole('heading', { name: 'Admin Sign in' })).toBeVisible();
    await page.getByLabel('Admin Email').fill(ADMIN_EMAIL);
    await page.getByRole('button', { name: 'Send Verification Code' }).click();

    await expect(page.getByRole('status')).toContainText('Verification code sent');
    const code = page.getByLabel('6-Digit Verification Code');
    await expect(code).toBeVisible();
    await expect(code).toBeFocused();
    await code.fill('123456');
    await page.getByRole('button', { name: 'Verify Code & Sign In' }).click();

    await expect(page).toHaveURL(/\/admin\/$/);
    await expect(page.getByRole('heading', { name: 'Dashboard', exact: true })).toBeVisible();
    await expect(page.locator('.hero-value')).toHaveText('Rp 1.600.000');
    await expect(page.locator('.hero-chip').first()).toContainText('Paddle/Midtrans webhooks');
    await expect(page.locator('.stat-grid')).toContainText('Total Users');
    await expect(page.locator('.stat-grid')).toContainText('12');
    await expect(page.locator('.stat-grid')).toContainText('Total Subscribers');
    await expect(page.locator('.stat-grid')).toContainText('Active Terminals');
    await expect(page.getByRole('cell', { name: 'owner@example.com' }).first()).toBeVisible();

    expect(requests).toEqual([
      { path: 'request-otp', body: { email: ADMIN_EMAIL } },
      { path: 'verify-otp', body: { email: ADMIN_EMAIL, code: '123456' } },
    ]);
    expect(admin.authorizations.length).toBeGreaterThan(0);
    expect(new Set(admin.authorizations)).toEqual(new Set([undefined]));
    expect(new Set(admin.bffHeaders)).toEqual(new Set(['1']));

    await page.getByRole('button', { name: 'Tenants' }).click();
    await expect(page.getByRole('heading', { name: 'Tenants', exact: true })).toBeVisible();
    await expect(page.getByRole('cell', { name: 'owner@example.com' })).toBeVisible();
    await expect(page.getByRole('cell', { name: '[pro] 2027-01-01' })).toBeVisible();
    await expect(page.getByRole('cell', { name: 'cafe@example.com' })).toBeVisible();
    await expect(page.locator('.tenant-total')).toHaveText('Showing 2 of 2');

    await page.getByLabel('Search', { exact: true }).fill('cafe');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('cell', { name: 'cafe@example.com' })).toBeVisible();
    await expect(page.getByRole('cell', { name: 'owner@example.com' })).toHaveCount(0);
    await expect(page.locator('.tenant-total')).toHaveText('Showing 1 of 1');
    expect(admin.tenantQueries.at(-1)).toContain('search=cafe');
  });

  test('password login failure alerts and stays on the login page', async ({ page }) => {
    await stubAdmin(page);
    let loginBody: unknown = null;
    let exchangeHits = 0;
    await page.route('**/__oz/auth/login', (route) => {
      loginBody = route.request().postDataJSON() as unknown;
      return route.fulfill(json({ error: 'Invalid email or password' }, 401));
    });
    await page.route('**/__oz/auth/exchange-issue', (route) => {
      exchangeHits += 1;
      return route.fulfill(json({ code: 'x' }));
    });

    await page.goto('/admin/login.html');
    await page.getByRole('tab', { name: 'Password' }).click();
    await page.getByLabel('Admin Email').fill(ADMIN_EMAIL);
    await page.getByRole('textbox', { name: 'Password', exact: true }).fill('wrong-password');
    await page.getByRole('button', { name: 'Sign In with Password' }).click();

    const alert = page.getByRole('alert');
    await expect(alert).toBeVisible();
    await expect(alert).toHaveText('Invalid email or password');
    await expect(page).toHaveURL(/\/admin\/login\.html$/);
    await expect(page.getByRole('button', { name: 'Sign In with Password' })).toBeEnabled();
    expect(loginBody).toEqual({ email: ADMIN_EMAIL, password: 'wrong-password' });
    expect(exchangeHits).toBe(0);
  });

  test('unauthenticated dashboard shows access denied and sign-in-again redirects to login', async ({
    page,
  }) => {
    const admin = await stubAdmin(page, { adminStatus: 401 });

    await page.goto('/admin/');

    await expect(page.getByRole('heading', { name: 'Access denied' })).toBeVisible();
    await expect(page.locator('#content')).toContainText(
      'Your session is not authorized for the admin panel.',
    );
    const signInAgain = page.getByRole('link', { name: 'sign in again' });
    await expect(signInAgain).toHaveAttribute('href', '/__oz/logout');
    // No Authorization ever leaves the browser; Worker/licence rejects.
    expect(new Set(admin.authorizations)).toEqual(new Set([undefined]));

    await signInAgain.click();
    await expect(page).toHaveURL(/\/admin\/login\.html$/);
    await expect(page.getByRole('heading', { name: 'Admin Sign in' })).toBeVisible();
    expect(admin.logoutHits).toBe(1);
    expect(admin.logoutMethods).toEqual(['POST']);
  });

  test('logout from the dashboard redirects to login', async ({ page }) => {
    const admin = await stubAdmin(page);

    await page.goto('/admin/');
    await expect(page.getByRole('heading', { name: 'Dashboard', exact: true })).toBeVisible();
    await expect(page.locator('.hero-value')).toHaveText('Rp 1.600.000');

    await page.getByRole('button', { name: 'Log out' }).click();

    await expect(page).toHaveURL(/\/admin\/login\.html$/);
    await expect(page.getByRole('heading', { name: 'Admin Sign in' })).toBeVisible();
    await expect(page.getByLabel('Admin Email')).toBeVisible();
    expect(admin.logoutHits).toBe(1);
    expect(admin.logoutMethods).toEqual(['POST']);
  });
});
