// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import CheckoutButton, { CHECKOUT_LABELS } from '../CheckoutButton';
import type { CheckoutTier } from '../../content/pricing/types';
import { labelMap } from '../../i18n';
import { readPricingEvents } from '../../lib/ab-test';

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const paddleMock = vi.hoisted(() => ({
  hasSession: vi.fn<() => Promise<boolean>>(async () => true),
  isPaddleConfigured: vi.fn(() => true),
  isPlaceholderPriceId: vi.fn(() => false),
  openPaddleCheckout: vi.fn(),
  getSessionEmail: vi.fn<() => Promise<string | null>>(async () => 'user@example.com'),
}));

const midtransMock = vi.hoisted(() => ({
  openMidtransCheckout: vi.fn(),
}));

vi.mock('../paddle', () => paddleMock);
vi.mock('../../lib/session', () => ({ hasSession: paddleMock.hasSession, getSessionEmail: paddleMock.getSessionEmail }));
vi.mock('../../lib/checkout-config', () => ({ isPaddleConfigured: paddleMock.isPaddleConfigured, isPlaceholderPriceId: paddleMock.isPlaceholderPriceId }));
vi.mock('../midtrans', () => midtransMock);

const sampleTier: CheckoutTier = {
  tierKey: 'pro',
  name: 'Pro',
  cta: 'Get Pro',
  period: 'yearly',
  priceId: 'pri_pro_yearly',
};

describe('CheckoutButton Component', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    const env = import.meta.env as Record<string, unknown>;
    env.PUBLIC_LICENSE_API_URL = 'https://license.test';
    sessionStorage.clear();
    localStorage.clear();
    window.__OZ_CONFIG__ = { licenseApiUrl: 'https://license.test' };
    paddleMock.hasSession.mockResolvedValue(true);
    paddleMock.isPaddleConfigured.mockReturnValue(true);
    paddleMock.isPlaceholderPriceId.mockReturnValue(false);
    paddleMock.getSessionEmail.mockResolvedValue('user@example.com');
  });

  async function renderBtn(tier = sampleTier, locale = 'en') {
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);

    await act(async () => {
      root.render(<CheckoutButton tier={tier} locale={locale} labels={labelMap(locale, CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });

    return {
      container,
      unmount: async () => {
        await act(async () => {
          root.unmount();
        });
        container.remove();
      },
    };
  }

  it('shows unavailable upfront when Paddle is unconfigured, before any sign-in', async () => {
    // Owner decision 2026-12-25: a buyer must not sign in first only to
    // discover checkout cannot open. Signed out, no click: disabled CTA,
    // the unavailable note, and a contact link are already rendered.
    paddleMock.isPaddleConfigured.mockReturnValue(false);
    paddleMock.hasSession.mockResolvedValue(false);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    expect(button?.disabled).toBe(true);
    expect(button?.textContent).not.toContain('Subscribe');
    expect(container.textContent).toContain("isn't available to purchase online");
    const link = container.querySelector('a[href="mailto:support@kasir.mu"]');
    expect(link).not.toBeNull();
    expect(paddleMock.openPaddleCheckout).not.toHaveBeenCalled();
    await unmount();
  });

  it('redirects to login when user has no session', async () => {
    paddleMock.hasSession.mockResolvedValue(false);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    expect(button).not.toBeNull();

    // Mock window.location
    delete (window as { location?: unknown }).location;
    Object.defineProperty(window, 'location', {
      value: { href: '' },
      writable: true,
      configurable: true,
    });

    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(window.location.href).toBe('/en/login?next=/en/pricing&tier=pro');
    await unmount();
  });

  it('opens Paddle checkout when signed in on global locale', async () => {
    paddleMock.hasSession.mockResolvedValue(true);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(paddleMock.openPaddleCheckout).toHaveBeenCalledWith(
      'pri_pro_yearly',
      'user@example.com',
      undefined,
      undefined
    );
    await unmount();
  });

  it('opens Midtrans checkout when on id locale', async () => {
    paddleMock.hasSession.mockResolvedValue(true);
    const { container, unmount } = await renderBtn(sampleTier, 'id');

    const button = container.querySelector('button');
    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(midtransMock.openMidtransCheckout).toHaveBeenCalledWith(
      'pro',
      'yearly',
      expect.any(Function),
      undefined
    );
    await unmount();
  });

  it('opens Midtrans checkout when the saved region is id even on an en-locale button', async () => {
    // Regression: payment routing follows the saved region (getExplicitRegion),
    // not the URL locale. A user on /en/pricing with region=id must get
    // Midtrans — the same bug class we fixed in AccountView.
    localStorage.setItem('oz_region', 'id');
    paddleMock.hasSession.mockResolvedValue(true);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(midtransMock.openMidtransCheckout).toHaveBeenCalled();
    expect(paddleMock.openPaddleCheckout).not.toHaveBeenCalled();
    await unmount();
  });

  it('shows unavailable upfront when the price id is still a placeholder, without a session', async () => {
    // Placeholder price ids must never open a dead Paddle overlay — and
    // since 2026-12-25 they must not hide behind the sign-in CTA either.
    paddleMock.isPlaceholderPriceId.mockReturnValue(true);
    paddleMock.hasSession.mockResolvedValue(false);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    expect(button?.disabled).toBe(true);
    expect(container.textContent).toContain("isn't available to purchase online");
    expect(container.querySelector('a[href="mailto:support@kasir.mu"]')).not.toBeNull();
    expect(paddleMock.openPaddleCheckout).not.toHaveBeenCalled();
    await unmount();
  });

  it('keeps the Midtrans route purchasable even with a placeholder Paddle price id', async () => {
    // The placeholder only blocks the Paddle route; id region bills fixed
    // Rp through Midtrans by tier+period and must stay open.
    paddleMock.isPlaceholderPriceId.mockReturnValue(true);
    paddleMock.isPaddleConfigured.mockReturnValue(false);
    paddleMock.hasSession.mockResolvedValue(true);
    const { container, unmount } = await renderBtn(sampleTier, 'id');

    expect(container.textContent).not.toContain('belum bisa dibeli online');
    const button = container.querySelector('button');
    expect(button?.disabled).toBe(false);
    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(midtransMock.openMidtransCheckout).toHaveBeenCalledWith('pro', 'yearly', expect.any(Function), undefined);
    await unmount();
  });

  it('shows the real CTA and opens checkout for a cookie-only session (sessionStorage empty)', async () => {
    // The regression: hasSession() used to read sessionStorage synchronously,
    // so a user signed in via the httpOnly cookie in a new tab (per-tab
    // sessionStorage empty) saw "Sign in to subscribe" and was bounced to
    // /login. The gate/label now resolve cookie-first.
    sessionStorage.clear();
    paddleMock.hasSession.mockResolvedValue(true);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    expect(button?.textContent).toBe('Get Pro');

    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(paddleMock.openPaddleCheckout).toHaveBeenCalledWith(
      'pri_pro_yearly',
      'user@example.com',
      undefined,
      undefined
    );
    await unmount();
  });

  it('redirects to login when Paddle checkout has no session email', async () => {
    // Regression: a signed-in session whose email cannot be resolved (cache
    // cleared, /me down) must fall back to the login gate, not fail silently.
    paddleMock.hasSession.mockResolvedValue(true);
    paddleMock.getSessionEmail.mockResolvedValue(null);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };

    const button = container.querySelector('button');
    delete (window as { location?: unknown }).location;
    Object.defineProperty(window, 'location', {
      value: { href: '' },
      writable: true,
      configurable: true,
    });

    await act(async () => {
      button?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(window.location.href).toContain('/en/login');
    expect(paddleMock.openPaddleCheckout).not.toHaveBeenCalled();
    await unmount();
  });
});

describe('CheckoutButton — double-submit guard', () => {
  it('ignores a second click while the session check is pending', async () => {
    vi.clearAllMocks();
    localStorage.clear();
    paddleMock.isPaddleConfigured.mockReturnValue(true);
    paddleMock.isPlaceholderPriceId.mockReturnValue(false);
    paddleMock.getSessionEmail.mockResolvedValue('user@example.com');
    let resolveSession: (v: boolean) => void = () => {};
    paddleMock.hasSession.mockImplementation(() => new Promise<boolean>((r) => { resolveSession = r; }));
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };
    const button = container.querySelector('button') as HTMLButtonElement;
    act(() => { button.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    expect(button.disabled).toBe(true);
    expect(button.getAttribute('aria-busy')).toBe('true');
    act(() => { button.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    await act(async () => { resolveSession(true); await new Promise((r) => setTimeout(r, 10)); });
    expect(paddleMock.openPaddleCheckout).toHaveBeenCalledTimes(1);
    await unmount();
  });
});

describe('CheckoutButton — funnel leftovers', () => {
  it('signed-out CTA says sign in to subscribe (en/id)', async () => {
    paddleMock.hasSession.mockResolvedValue(false);
    for (const [locale, text] of [['en', 'Sign in to subscribe'], ['id', 'Masuk untuk berlangganan']] as const) {
      const container = document.createElement('div');
      document.body.appendChild(container);
      const root = createRoot(container);
      await act(async () => {
        root.render(<CheckoutButton tier={sampleTier} locale={locale} labels={labelMap(locale, CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
      });
      expect(container.querySelector('button')?.textContent).toContain(text);
      await act(async () => { root.unmount(); });
      container.remove();
    }
  });

  it('accessible name contains the visible CTA text in every state (WCAG 2.5.3)', async () => {
    // Audit 2026-12-25: signed-out visible text was "Sign in to
    // subscribe" while aria-label said "Subscribe — Plus", so voice
    // control could not target the button by its visible name.
    paddleMock.hasSession.mockResolvedValue(false);
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const button = container.querySelector('button');
    expect(button?.textContent).toContain('Sign in to subscribe');
    expect(button?.getAttribute('aria-label')).toContain('Sign in to subscribe');
    await act(async () => { root.unmount(); });
    container.remove();
  });

  it('loading keeps localized label and aria-busy', async () => {
    paddleMock.hasSession.mockImplementation(() => new Promise<boolean>(() => {}));
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={sampleTier} locale="id" labels={labelMap('id', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const button = container.querySelector('button');
    await act(async () => { button?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    expect(button?.textContent).toContain('Mohon tunggu…');
    expect(button?.getAttribute('aria-busy')).toBe('true');
    await act(async () => { root.unmount(); });
    container.remove();
  });

  it('records a local checkout_click event with tier/provider/variant, no PII', async () => {
    localStorage.clear(); // later describes inherit storage; pin the global route
    localStorage.setItem('oz_ab_pro_price', 'control');
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<CheckoutButton tier={{ ...sampleTier, period: 'monthly' }} locale="en" labels={labelMap('en', CHECKOUT_LABELS)} contactHref="mailto:support@kasir.mu" />);
    });
    const unmount = async () => { await act(async () => { root.unmount(); }); container.remove(); };
    const button = container.querySelector('button');
    await act(async () => { button?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    expect(readPricingEvents()).toEqual([
      expect.objectContaining({ type: 'checkout_click', tier: 'pro', provider: 'paddle', variant: 'control', period: 'monthly' }),
    ]);
    expect(JSON.stringify(readPricingEvents())).not.toContain('user@example.com');
    await unmount();
  });

});
