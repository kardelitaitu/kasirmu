// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';

/**
 * Checkout idempotency UX (H1 lane B): one buyer intent must not create
 * two checkouts. CheckoutButton's busyRef guards a single button; these
 * pins cover what it cannot — a second tier's button (or the account
 * page) firing while the first snap/Paddle creation is still in flight
 * or its overlay is open, a hung snap-token request, and retry after a
 * genuine failure. Server-side idempotency stays the licence server's.
 */

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

beforeEach(() => {
  vi.resetModules();
  const env = import.meta.env as Record<string, unknown>;
  env.PUBLIC_LICENSE_API_URL = '';
  delete window.__OZ_CONFIG__;
  env.PUBLIC_PADDLE_CLIENT_TOKEN = 'test_token';
  sessionStorage.clear();
  localStorage.clear();
  delete (window as unknown as { snap?: unknown }).snap;
  delete (window as unknown as { Paddle?: unknown }).Paddle;
});

describe('openMidtransCheckout — single flight', () => {
  it('concurrent calls (double-click / second tier) create one snap token, resolve on close', async () => {
    let resolveSnap: (r: Response) => void = () => {};
    const fetchMock = vi.fn((url: string) => {
      if (url === '/__oz/session') return Promise.resolve(json({ signedIn: true, email: 'buyer@test.com' }));
      return new Promise<Response>((r) => { resolveSnap = r; });
    });
    vi.stubGlobal('fetch', fetchMock);
    let closeCb: (() => void) | undefined;
    const pay = vi.fn((_t: string, opts?: { onClose?: () => void }) => { closeCb = opts?.onClose; });
    (window as unknown as { snap: unknown }).snap = { pay };

    const { openMidtransCheckout } = await import('../midtrans');
    const first = openMidtransCheckout('plus', 'yearly');
    const second = openMidtransCheckout('pro', 'yearly');
    let settled = false;
    void first.then(() => { settled = true; });
    await vi.waitFor(() =>
      expect(fetchMock.mock.calls.filter(([u]) => String(u) === '/__oz/api/midtrans/snap')).toHaveLength(1));
    resolveSnap(json({ token: 'snap-1' }));
    await vi.waitFor(() => expect(pay).toHaveBeenCalledTimes(1));
    // Overlay is open: neither caller settles (buttons stay busy/disabled
    // behind the overlay, so Enter cannot re-fire), and no second token.
    await new Promise((r) => setTimeout(r, 10));
    expect(settled).toBe(false);
    expect(fetchMock.mock.calls.filter(([u]) => String(u) === '/__oz/api/midtrans/snap')).toHaveLength(1);

    closeCb?.();
    await Promise.all([first, second]);

    // After close, a fresh intent may create a new checkout (retry path).
    const third = openMidtransCheckout('plus', 'yearly');
    await vi.waitFor(() =>
      expect(fetchMock.mock.calls.filter(([u]) => String(u) === '/__oz/api/midtrans/snap')).toHaveLength(2));
    resolveSnap(json({ token: 'snap-3' }));
    await vi.waitFor(() => expect(pay).toHaveBeenCalledTimes(2));
    closeCb?.();
    await third;
  });

  it('snap token request carries an abort timeout (no spinner forever)', async () => {
    const fetchMock = vi.fn(async (url: string, _init?: RequestInit) =>
      url === '/__oz/session' ? json({ signedIn: true, email: 'buyer@test.com' }) : json({ token: 'snap-1' }));
    vi.stubGlobal('fetch', fetchMock);
    let closeCb: (() => void) | undefined;
    (window as unknown as { snap: unknown }).snap = {
      pay: (_t: string, opts?: { onClose?: () => void }) => { closeCb = opts?.onClose; },
    };
    const { openMidtransCheckout } = await import('../midtrans');
    const pending = openMidtransCheckout('plus', 'yearly');
    await vi.waitFor(() => expect(closeCb).toBeDefined());
    const snapCall = fetchMock.mock.calls.find(([u]) => String(u) === '/__oz/api/midtrans/snap');
    expect((snapCall?.[1] as RequestInit).signal).toBeInstanceOf(AbortSignal);
    closeCb?.();
    await pending;
  });

  it('retry after a failed snap request creates a fresh checkout', async () => {
    let attempt = 0;
    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      if (url === '/__oz/session') return json({ signedIn: true, email: 'buyer@test.com' });
      attempt += 1;
      return attempt === 1 ? json({ error: 'boom' }, 500) : json({ token: 'snap-2' });
    }));
    let closeCb: (() => void) | undefined;
    const pay = vi.fn((_t: string, opts?: { onClose?: () => void }) => { closeCb = opts?.onClose; });
    (window as unknown as { snap: unknown }).snap = { pay };
    const { openMidtransCheckout } = await import('../midtrans');
    await expect(openMidtransCheckout('plus', 'yearly')).rejects.toThrow('snap token request failed');
    const retry = openMidtransCheckout('plus', 'yearly');
    await vi.waitFor(() => expect(pay).toHaveBeenCalledWith('snap-2', expect.any(Object)));
    closeCb?.();
    await retry;
  });
});

describe('openPaddleCheckout — single flight', () => {
  it('concurrent calls open one overlay; reopen after close works', async () => {
    let eventCb: ((e: { name: string }) => void) | undefined;
    const open = vi.fn();
    (window as unknown as { Paddle: unknown }).Paddle = {
      Environment: { set: vi.fn() },
      Initialize: (opts: { eventCallback?: (e: { name: string }) => void }) => { eventCb = opts.eventCallback; },
      Checkout: { open },
    };
    const { openPaddleCheckout } = await import('../paddle');
    const first = openPaddleCheckout('pri_01aaaaaaaaaaaaaaaaaaaaaaaaaa', 'a@b.com');
    const second = openPaddleCheckout('pri_01bbbbbbbbbbbbbbbbbbbbbbbbbb', 'a@b.com');
    await vi.waitFor(() => expect(open).toHaveBeenCalledTimes(1));
    let settled = false;
    void first.then(() => { settled = true; });
    await new Promise((r) => setTimeout(r, 10));
    expect(settled).toBe(false);
    eventCb?.({ name: 'checkout.closed' });
    await Promise.all([first, second]);

    const third = openPaddleCheckout('pri_01aaaaaaaaaaaaaaaaaaaaaaaaaa', 'a@b.com');
    await vi.waitFor(() => expect(open).toHaveBeenCalledTimes(2));
    eventCb?.({ name: 'checkout.closed' });
    await third;
  });
});

describe('PricingGrid — back-button (bfcache) restore', () => {
  it('remounts checkout buttons on persisted pageshow so a busy button is not restored dead', async () => {
    const { act } = await import('react');
    const { createRoot } = await import('react-dom/client');
    (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
    const { default: PricingGrid, PRICING_LABELS } = await import('../PricingGrid');
    const { labelMap } = await import('../../i18n');
    const tiers = [{
      id: 'plus', tierKey: 'plus', name: 'Plus', currency: 'IDR', description: 'd',
      highlight: false, cta: 'Pilih Plus',
      prices: { monthly: { price: 'Rp 49.000', period: '/bulan' }, yearly: { price: 'Rp 490.000', period: '/tahun' } },
      features: [{ label: '2 Terminal', included: true }],
    }] as never[];
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    await act(async () => {
      root.render(<PricingGrid tiers={tiers} locale="id" labels={labelMap('id', PRICING_LABELS)} downloadHref="/id/download" contactHref="/id/contact" />);
    });
    const before = container.querySelector('[data-checkout-tier="plus"] button');
    expect(before).not.toBeNull();
    // Signed-out click sets busy+loading then navigates to /login; Back
    // restores the frozen page from bfcache with that state intact.
    await act(async () => {
      const ev = new Event('pageshow') as PageTransitionEvent;
      Object.defineProperty(ev, 'persisted', { value: true });
      window.dispatchEvent(ev);
    });
    const after = container.querySelector('[data-checkout-tier="plus"] button');
    expect(after).not.toBe(before);
    expect((after as HTMLButtonElement).disabled).toBe(false);
    await act(async () => root.unmount());
    container.remove();
  });
});
