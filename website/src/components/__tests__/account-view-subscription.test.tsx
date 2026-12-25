// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { labelMap } from '../../i18n';
import { slimAccountPricing } from '../AccountView';
import { pricingFor } from '../../content/pricing';

const ACCOUNT_PRICING = slimAccountPricing(pricingFor('en'), pricingFor('id'));

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/**
 * AccountView subscription tests, split from account-view.test.tsx
 * (file-size ratchet): subscription display + subscription edge-state
 * matrix. Setup and fixtures duplicated from the original file.
 */

const paddle = vi.hoisted(() => ({
  openPaddleCheckout: vi.fn(),
  getSessionEmail: vi.fn(async () => 'test@example.com' as string | null),
  clearSession: vi.fn(() => {
    sessionStorage.removeItem('oz_session');
    sessionStorage.removeItem('oz_email');
  }),
  isPaddleConfigured: vi.fn(() => true),
  isPlaceholderPriceId: vi.fn(() => true),
}));
const midtrans = vi.hoisted(() => ({ openMidtransCheckout: vi.fn() }));
vi.mock('../paddle', () => paddle);
vi.mock('../midtrans', () => midtrans);
vi.mock('../../lib/checkout-config', () => paddle);
// Session dependency stubbed at the lane-1 contract surface: bffFetch adds
// the CSRF header + credentials and fetches the relative path (the Worker
// injects auth server-side); identity is signed-in/email only.
const sessionStub = vi.hoisted(() => ({
  bffFetch: vi.fn((path: string, init: RequestInit = {}) =>
    fetch(path, {
      ...init,
      credentials: 'same-origin',
      headers: { ...(init.headers as Record<string, string> | undefined), 'X-Oz-Bff': '1' },
    })),
  getSessionIdentity: vi.fn(async () => ({ signedIn: true, email: 'test@example.com' })),
  hasSession: vi.fn(async () => true),
}));
vi.mock('../../lib/session', () => ({
  ...sessionStub,
  clearSession: paddle.clearSession,
  getSessionEmail: paddle.getSessionEmail,
}));

// Signed-in is a cookie the Worker holds, not storage the page reads: the
// fetch stubs below answer 401 on /__oz/api/* until signIn() flips this.
// signIn also seeds the legacy storage keys so clear-on-401/logout
// assertions still prove the scrub.
let signedIn = false;
function signIn(): void {
  signedIn = true;
  sessionStorage.setItem('oz_session', 'legacy');
  sessionStorage.setItem('oz_email', 'test@example.com');
}

function mockFetch(handler: (url: string, init?: RequestInit) => { ok: boolean; status: number; json: () => Promise<unknown> }): void {
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => handler(url, init)));
}

function okJson(data: unknown) {
  return { ok: true, status: 200, json: async () => data };
}

function badRequest(status: number) {
  return { ok: false, status, json: async () => ({}) };
}

const STUB_LICENSE = { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' };

function stubMe(
  subscription?: Record<string, unknown> | null,
  /** Pass null for an account that has never activated a license. */
  license: Record<string, unknown> | null = STUB_LICENSE,
): void {
  mockFetch((url) => {
    if (!signedIn && url.startsWith('/__oz/api/')) return badRequest(401);
    return okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license,
      subscription: subscription ?? null,
    });
  });
}

async function renderAccount(locale: string) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const { default: AccountView, ACCOUNT_LABELS } = await import('../AccountView');
  // Warm the lazy() below-fold section chunks so Suspense resolves within
  // the settle window regardless of test order.
  await Promise.all([
    import('../account/AccountDevices'),
    import('../account/AccountBilling'),
    import('../account/AccountPassword'),
    import('../account/AccountSignInMethods'),
    import('../account/AccountRegion'),
    import('../account/AccountLicense'),
    import('../account/AccountQuickActions'),
    import('../account/AccountSubscription'),
  ]);
  act(() => {
    root.render(<AccountView locale={locale} labels={labelMap(locale, ACCOUNT_LABELS)} pricing={ACCOUNT_PRICING} />);
  });
  await act(async () => {
    await new Promise((r) => setTimeout(r, 50));
    // Below-fold sections are lazy() chunks now; give Suspense a second
    // macrotask to resolve them before assertions read the DOM.
    await new Promise((r) => setTimeout(r, 50));
  });
  return { container, root };
}

function assertText(container: HTMLElement, text: string): void {
  expect(container.textContent).toContain(text);
}

function assertNoText(container: HTMLElement, text: string): void {
  expect(container.textContent).not.toContain(text);
}

/** The value cell of the account's tier row. */
function tierValue(container: HTMLElement): string | null {
  // The label is "Plan" in en (i18n en.json account.tier) — matching on /tier/ found nothing.
  const dt = Array.from(container.querySelectorAll('dt')).find((n) => /plan|tier/i.test(n.textContent ?? ''));
  return dt?.nextElementSibling?.textContent ?? null;
}

beforeEach(() => {
  vi.clearAllMocks();
  signedIn = false;
  sessionStorage.clear();
  localStorage.clear();
  // AccountSubscription.tsx (outside this lane's file list) still gates
  // the Midtrans subscribe UI on licenseApiUrl(); keep the config present
  // until that gate is removed — the BFF calls themselves need none.
  window.__OZ_CONFIG__ = { licenseApiUrl: 'https://license.test' };
  stubMe();
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.innerHTML = '';
});

// ── Subscription display ──────────────────────────────────────────────

describe('AccountView — subscription display', () => {
  it('shows subscription details for active subscription', async () => {
    signIn();
    stubMe({
      tierKey: 'pro',
      status: 'active',
      startsAt: '2026-01-01',
      expiresAt: '2027-01-01',
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Subscription');
      assertText(container, 'pro');
      assertText(container, 'Active');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows renew hint for inactive subscription', async () => {
    signIn();
    stubMe({
      tierKey: 'pro',
      status: 'expired',
      startsAt: '2025-01-01',
      expiresAt: '2026-01-01',
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Subscription');
      assertText(container, 'Expired');
      assertText(container, 'Your subscription is no longer active.');
      assertText(container, 'Renew on the pricing page');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows subscribe section when no subscription exists', async () => {
    signIn();
    stubMe(null);
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, "You don't have an active subscription yet");
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('routes subscribe through Paddle with the plan price id once real prices land', async () => {
    // Regression: when the Paddle catalog lands (non-placeholder price ids),
    // the dashboard subscribe button must open the Paddle overlay with the
    // plan's price id + the account email, and route /me refresh on close.
    signIn();
    paddle.isPlaceholderPriceId.mockReturnValue(false); // real catalog
    paddle.openPaddleCheckout.mockResolvedValue(undefined);
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      // With real price ids, the subscribe buttons render for the 3 paid tiers.
      const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Subscribe',
      );
      expect(subscribeBtn).not.toBeNull();
      act(() => subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(paddle.openPaddleCheckout).toHaveBeenCalled();
      // The first call opens the yearly price of the first subscribable tier.
      const call = paddle.openPaddleCheckout.mock.calls[0];
      expect(call[1]).toBe('test@example.com');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows the checkout error when Paddle subscribe fails due to missing session email', async () => {
    // Regression: when the loaded /me payload has no tenant email AND
    // getSessionEmail() returns null, the Paddle subscribe path must surface
    // the localized checkout.error message, not fail silently. P5 reuses
    // me.tenant.email first, so this mock omits the tenant to force the
    // getSessionEmail() fallback path.
    signIn();
    paddle.isPlaceholderPriceId.mockReturnValue(false);
    paddle.getSessionEmail.mockResolvedValue(null); // no email available
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        // No tenant.email on purpose — forces the getSessionEmail() fallback.
        tenant: undefined,
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Subscribe',
      );
      expect(subscribeBtn).not.toBeNull();
      act(() => subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      await act(async () => {
        await new Promise((r) => setTimeout(r, 30));
      });
      // The error message must appear — Paddle was not called.
      expect(paddle.openPaddleCheckout).not.toHaveBeenCalled();
      const alert = container.querySelector('[role="alert"]');
      expect(alert).not.toBeNull();
      expect(alert!.textContent).toContain("Couldn't start the checkout. Please try again.");
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('routes subscribe through Midtrans Snap for the id locale', async () => {
    signIn();
    midtrans.openMidtransCheckout.mockResolvedValue(undefined);
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('id');
    try {
      const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Berlangganan',
      );
      expect(subscribeBtn).not.toBeNull();
      act(() => subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(midtrans.openMidtransCheckout).toHaveBeenCalled();
      expect(paddle.openPaddleCheckout).not.toHaveBeenCalled();
      const call = midtrans.openMidtransCheckout.mock.calls[0];
      expect(call[1]).toBe('yearly');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('uses the saved region (id) to route an en-locale subscribe through Midtrans', async () => {
    // Regression for the region-routing fix: a user on /en/account who saved
    // the Indonesia region preference must get Midtrans, not Paddle — the
    // payment provider follows getExplicitRegion(), not the URL locale.
    localStorage.setItem('oz_region', 'id');
    signIn();
    midtrans.openMidtransCheckout.mockResolvedValue(undefined);
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      // The subscribe button label is the en string even though the region
      // is id — the label comes from locale, the provider from region.
      const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Subscribe',
      );
      expect(subscribeBtn).not.toBeNull();
      act(() => subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(midtrans.openMidtransCheckout).toHaveBeenCalled();
      expect(paddle.openPaddleCheckout).not.toHaveBeenCalled();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows IDR prices when the saved region is Indonesia even on the en-locale page', async () => {
    // Regression: on /en/account with region=id the checkout routes through
    // Midtrans (IDR), so the displayed plan prices must be the IDR ones —
    // not the en-locale USD prices. The currency shown and the currency
    // billed must match.
    localStorage.setItem('oz_region', 'id');
    signIn();
    midtrans.openMidtransCheckout.mockResolvedValue(undefined);
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      // IDR yearly Plus price from pricing/id.ts.
      assertText(container, 'Rp 490.000');
      // Period suffix stays in the page locale, money follows provider.
      assertText(container, '/year');
      assertNoText(container, '/tahun');
      assertNoText(container, '$4.99');
      assertNoText(container, '$49.90');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows USD prices when the saved region is global even on the id-locale page', async () => {
    // Mirror direction: id locale + stored global region routes through
    // Paddle (USD), so displayed money must be USD with the id period
    // suffix — never Rp the buyer will not be charged.
    localStorage.setItem('oz_region', 'global');
    signIn();
    paddle.isPlaceholderPriceId.mockReturnValue(false); // real catalog
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('id');
    try {
      assertText(container, '$49.90');
      assertText(container, '/tahun');
      assertNoText(container, 'Rp 490.000');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows the checkout error message when the Midtrans checkout fails', async () => {
    // Regression: when openMidtransCheckout throws (e.g. snap token request
    // fails or the SDK is unavailable), the subscribe click must surface the
    // localized checkout.error message, not fail silently.
    signIn();
    localStorage.setItem('oz_region', 'id');
    midtrans.openMidtransCheckout.mockRejectedValue(new Error('snap unavailable'));
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Subscribe',
      );
      expect(subscribeBtn).not.toBeNull();
      act(() => subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      await act(async () => {
        await new Promise((r) => setTimeout(r, 30));
      });
      // The localized error message is rendered with role="alert".
      const alert = container.querySelector('[role="alert"]');
      expect(alert).not.toBeNull();
      expect(alert!.textContent).toContain("Couldn't start the checkout. Please try again.");
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows the checking-subscription status when a checkout completes', async () => {
    // Regression: after a completed checkout, the onClosed callback fires
    // pollAfterCheckout which sets refreshState='checking' and shows the
    // "Checking your subscription…" status line. This branch was untested.
    signIn();
    localStorage.setItem('oz_region', 'id');
    // Capture the onClosed callback the component passes to Midtrans.
    let onClosed: ((completed: boolean) => void) | undefined;
    midtrans.openMidtransCheckout.mockImplementation(async (_tier: string, _period: string, cb?: (c: boolean) => void) => {
      onClosed = cb;
    });
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Subscribe',
      )!;
      act(() => subscribeBtn.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(onClosed).toBeTypeOf('function');
      // Simulate the checkout completing → pollAfterCheckout runs.
      act(() => {
        onClosed!(true);
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      // The status line must be visible.
      assertText(container, 'Checking your subscription…');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

describe('AccountView — subscription edge-state matrix', () => {
  it('explains a missing licence key on the free plan instead of implying an active licence', async () => {
    signIn();
    stubMe(null, null);
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'No licence key yet — the Free plan does not need one.');
      expect(tierValue(container)).toBe('free');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it.each([
    ['grace_period', 'In grace period', 'Your access continues until Jan 15, 2027. Renew before then to avoid interruption.', true],
    ['canceled', 'Cancelled', 'Your access continues until Jan 15, 2027. Renew before then to avoid interruption.', true],
    ['paused', 'Paused', 'will resume automatically when the pause ends', false],
    ['revoked', 'Revoked', 'This subscription was revoked. Need help?', false],
    ['past_due', 'Payment past due', 'no saved card to update', false],
    ['pending', 'Payment pending', 'Your purchase is confirmed, but the subscription isn\'t visible yet', false],
    ['future_status', 'Status unavailable', "We couldn't confirm this subscription status. Reload to check again, or get help if it doesn't clear.", false],
  ])('renders %s honestly with the correct CTA', async (status, label, hint, renew) => {
    signIn();
    stubMe(
      { tierKey: 'pro', status, startsAt: '2026-01-01', expiresAt: '2027-01-01', graceUntil: '2027-01-15' },
      null,
    );
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, label);
      assertText(container, hint);
      assertNoText(container, 'Your subscription is no longer active.');
      if (renew) assertText(container, 'Renew on the pricing page');
      else assertNoText(container, 'Renew on the pricing page');
      if (status === 'future_status') assertNoText(container, 'future_status');
      // Only access-bearing states keep the paid tier as the effective plan.
      expect(tierValue(container)).toBe(renew ? 'pro' : 'free');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('treats an active subscription whose expiry has passed as expired', async () => {
    signIn();
    stubMe(
      { tierKey: 'pro', status: 'active', startsAt: '2025-01-01', expiresAt: '2026-01-01' },
      null,
    );
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Expired');
      assertText(container, 'Your subscription is no longer active.');
      assertText(container, 'Renew on the pricing page');
      expect(tierValue(container)).toBe('free');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});
