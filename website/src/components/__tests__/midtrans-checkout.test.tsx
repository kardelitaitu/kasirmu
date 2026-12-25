// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import type { CheckoutTier } from '../../content/pricing/types';
import { labelMap } from '../../i18n';

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/**
 * Midtrans Snap checkout (ADR #39 D1). Covers:
 *  1. openMidtransCheckout: snap token from the license server → snap.pay,
 *     with the completion signal wired to onClose.
 *  2. CheckoutButton routing: the id-locale button opens Midtrans Snap
 *     (and never Paddle); other locales keep the Paddle path.
 */

beforeEach(() => {
  vi.resetModules();
  // No licence-origin config: snap + identity are relative BFF paths.
  const env = import.meta.env as Record<string, unknown>;
  env.PUBLIC_LICENSE_API_URL = '';
  delete window.__OZ_CONFIG__;
  sessionStorage.clear();
  localStorage.clear();
  // Stub the BFF on global fetch: identity probe signed-in, snap mints.
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      const json = (body: unknown, status = 200) =>
        new Response(JSON.stringify(body), {
          status,
          headers: { 'Content-Type': 'application/json' },
        });
      if (url === '/__oz/session') return json({ signedIn: true, email: 'buyer@test.com' });
      return json({ token: 'snap-token-123', redirect_url: '' });
    }),
  );
});

async function renderButton(locale: string, tier: CheckoutTier) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const { default: CheckoutButton, CHECKOUT_LABELS } = await import('../CheckoutButton');
  await act(async () => {
    root.render(<CheckoutButton locale={locale} tier={tier} labels={labelMap(locale, CHECKOUT_LABELS)} />);
  });
  return { container, root };
}

async function clickButton(container: HTMLElement) {
  const button = container.querySelector('button');
  if (!button) throw new Error('checkout button not found');
  await act(async () => {
    button.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  });
}

describe('openMidtransCheckout', () => {
  it('requests a snap token via the BFF and calls snap.pay', async () => {
    const pay = vi.fn((_t: string, opts?: { onClose?: () => void }) => opts?.onClose?.());
    (window as unknown as { snap: unknown }).snap = { pay };

    const { openMidtransCheckout } = await import('../midtrans');
    await openMidtransCheckout('plus', 'yearly');

    const snapCall = (fetch as unknown as { mock: { calls: unknown[][] } }).mock.calls
      .find(([u]) => u === '/__oz/api/midtrans/snap');
    expect(snapCall).toBeDefined();
    const init = snapCall![1] as RequestInit;
    expect(init.method).toBe('POST');
    expect(init.body).toBe(JSON.stringify({ tier_key: 'plus', period: 'yearly' }));
    const headers = new Headers(init.headers);
    expect(headers.get('Content-Type')).toBe('application/json');
    expect(headers.get('X-Oz-Bff')).toBe('1');
    expect(headers.get('Authorization')).toBeNull();
    expect(init.credentials).toBe('same-origin');
    expect(pay).toHaveBeenCalledWith('snap-token-123', expect.any(Object));
    delete (window as unknown as { snap?: unknown }).snap;
  });

  it('reports completion through onClose when onSuccess fired', async () => {
    const onClosed = vi.fn();
    let successCb: (() => void) | undefined;
    let closeCb: (() => void) | undefined;
    (window as unknown as { snap: unknown }).snap = {
      pay: (_token: string, opts?: { onSuccess?: () => void; onClose?: () => void }) => {
        successCb = opts?.onSuccess;
        closeCb = opts?.onClose;
      },
    };

    const { openMidtransCheckout } = await import('../midtrans');
    const pending = openMidtransCheckout('pro', 'monthly', onClosed);
    await vi.waitFor(() => expect(closeCb).toBeDefined());
    successCb?.();
    closeCb?.();
    await pending;
    expect(onClosed).toHaveBeenCalledWith(true, 'success');
    delete (window as unknown as { snap?: unknown }).snap;
  });

  it('throws when the BFF snap request is rejected (dead session 401)', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string) => {
        const json = (body: unknown, status = 200) =>
          new Response(JSON.stringify(body), {
            status,
            headers: { 'Content-Type': 'application/json' },
          });
        if (url === '/__oz/session') return json({ signedIn: false, email: null });
        return json({ error: 'not signed in' }, 401);
      }),
    );
    const pay = vi.fn();
    (window as unknown as { snap: unknown }).snap = { pay };
    const { openMidtransCheckout } = await import('../midtrans');
    await expect(openMidtransCheckout('plus', 'yearly')).rejects.toThrow('snap token request failed');
    expect(pay).not.toHaveBeenCalled();
    delete (window as unknown as { snap?: unknown }).snap;
  });

  it('needs no licence runtime config and no stored credential (cookie session)', async () => {
    // BFF regression pin: the snap request is a relative path authed by
    // the Worker's httpOnly cookie, so empty storage + absent runtime
    // config (both set in beforeEach) must still check out. The old
    // direct-to-licence call threw 'midtrans not configured' here.
    sessionStorage.clear();
    const pay = vi.fn((_t: string, opts?: { onClose?: () => void }) => opts?.onClose?.());
    (window as unknown as { snap: unknown }).snap = { pay };

    const { openMidtransCheckout } = await import('../midtrans');
    await openMidtransCheckout('plus', 'yearly');

    expect(fetch).toHaveBeenCalledWith(
      '/__oz/api/midtrans/snap',
      expect.objectContaining({ method: 'POST', credentials: 'same-origin' }),
    );
    expect(pay).toHaveBeenCalledWith('snap-token-123', expect.any(Object));
    delete (window as unknown as { snap?: unknown }).snap;
  });
});

describe('CheckoutButton market routing', () => {
  it('opens Midtrans Snap for the id locale and never Paddle', async () => {
    vi.doMock('../midtrans', () => ({ openMidtransCheckout: vi.fn().mockResolvedValue(undefined) }));
    vi.doMock('../../lib/region', () => ({ getRegion: () => 'id', getExplicitRegion: () => 'id' , REGION_CHANGE_EVENT: 'oz-region-change', setRegion: () => {} }));
    const { openMidtransCheckout } = await import('../midtrans');
    sessionStorage.setItem('oz_region', 'id');

    const { container, root } = await renderButton('id', {
      tierKey: 'plus',
      name: 'Plus',
      cta: 'Mulai',
      period: 'yearly',
      priceId: 'pri_placeholder_x',
    });
    await clickButton(container);

    // The bundle arg (C3.2) rides positionally after the onClosed callback.
    expect(openMidtransCheckout).toHaveBeenCalledWith('plus', 'yearly', expect.any(Function), undefined);
    await act(async () => root.unmount());
  });

  it('carries the selected bundle into the Midtrans snap request', async () => {
    vi.doMock('../midtrans', () => ({ openMidtransCheckout: vi.fn().mockResolvedValue(undefined) }));
    vi.doMock('../../lib/region', () => ({ getRegion: () => 'id', getExplicitRegion: () => 'id' , REGION_CHANGE_EVENT: 'oz-region-change', setRegion: () => {} }));
    const { openMidtransCheckout } = await import('../midtrans');
    sessionStorage.setItem('oz_region', 'id');

    const { container, root } = await renderButton('id', {
      tierKey: 'plus',
      name: 'Plus',
      cta: 'Mulai',
      period: 'yearly',
      bundle: 'restaurant_starter',
    });
    await clickButton(container);

    expect(openMidtransCheckout).toHaveBeenCalledWith('plus', 'yearly', expect.any(Function), 'restaurant_starter');
    await act(async () => root.unmount());
  });

  it('opens Paddle for the en locale', async () => {
    vi.doMock('../midtrans', () => ({ openMidtransCheckout: vi.fn() }));
    vi.doMock('../../lib/region', () => ({ getRegion: () => 'global', getExplicitRegion: () => 'global' , REGION_CHANGE_EVENT: 'oz-region-change', setRegion: () => {} }));
    vi.doMock('../paddle', () => ({
      hasSession: () => Promise.resolve(true),
      isPaddleConfigured: () => true,
      isPlaceholderPriceId: () => false,
      openPaddleCheckout: vi.fn().mockResolvedValue(undefined),
      getSessionEmail: () => Promise.resolve('a@b.com'),
    }));
    vi.doMock('../../lib/checkout-config', () => ({ isPaddleConfigured: () => true, isPlaceholderPriceId: () => false }));
    vi.doMock('../../lib/session', () => ({ hasSession: () => Promise.resolve(true), getSessionEmail: () => Promise.resolve('a@b.com') }));
    const { openPaddleCheckout } = await import('../paddle');

    const { container, root } = await renderButton('en', {
      tierKey: 'plus',
      name: 'Plus',
      cta: 'Get Plus',
      period: 'yearly',
      priceId: 'pri_01real',
    });
    await clickButton(container);

    expect(openPaddleCheckout).toHaveBeenCalledWith('pri_01real', 'a@b.com', undefined, undefined);
    await act(async () => root.unmount());
  });

  it('carries the selected bundle into the Paddle checkout custom data', async () => {
    vi.doMock('../midtrans', () => ({ openMidtransCheckout: vi.fn() }));
    vi.doMock('../../lib/region', () => ({ getRegion: () => 'global', getExplicitRegion: () => 'global' , REGION_CHANGE_EVENT: 'oz-region-change', setRegion: () => {} }));
    vi.doMock('../paddle', () => ({
      hasSession: () => Promise.resolve(true),
      isPaddleConfigured: () => true,
      isPlaceholderPriceId: () => false,
      openPaddleCheckout: vi.fn().mockResolvedValue(undefined),
      getSessionEmail: () => Promise.resolve('a@b.com'),
    }));
    vi.doMock('../../lib/checkout-config', () => ({ isPaddleConfigured: () => true, isPlaceholderPriceId: () => false }));
    vi.doMock('../../lib/session', () => ({ hasSession: () => Promise.resolve(true), getSessionEmail: () => Promise.resolve('a@b.com') }));
    const { openPaddleCheckout } = await import('../paddle');

    const { container, root } = await renderButton('en', {
      tierKey: 'plus',
      name: 'Plus',
      cta: 'Get Plus',
      period: 'yearly',
      priceId: 'pri_01real',
      bundle: 'restaurant_starter',
    });
    await clickButton(container);

    expect(openPaddleCheckout).toHaveBeenCalledWith('pri_01real', 'a@b.com', undefined, 'restaurant_starter');
    await act(async () => root.unmount());
  });
});

describe('Snap outcome landings (H1 lane A)', () => {
  async function snapCallbacks() {
    vi.doUnmock('../midtrans');
    vi.doUnmock('../../lib/session');
    vi.doUnmock('../../lib/checkout-config');
    vi.resetModules();
    const onClosed = vi.fn();
    let opts: Record<string, (() => void) | undefined> = {};
    (window as unknown as { snap: unknown }).snap = {
      pay: (_t: string, o?: Record<string, () => void>) => { opts = o ?? {}; },
    };
    const { openMidtransCheckout } = await import('../midtrans');
    const pending = openMidtransCheckout('plus', 'yearly', onClosed);
    await vi.waitFor(() => expect(opts.onClose).toBeDefined());
    return { onClosed, opts, pending };
  }
  const cleanup = () => delete (window as unknown as { snap?: unknown }).snap;

  it('pending (unpaid VA) reports pending, not failure', async () => {
    const { onClosed, opts } = await snapCallbacks();
    opts.onPending?.(); opts.onClose?.();
    expect(onClosed).toHaveBeenCalledWith(false, 'pending');
    cleanup();
  });
  it('error reports error; plain close reports closed (not cancelled)', async () => {
    const a = await snapCallbacks(); a.opts.onError?.(); a.opts.onClose?.();
    expect(a.onClosed).toHaveBeenCalledWith(false, 'error'); cleanup();
    vi.resetModules();
    const b = await snapCallbacks(); b.opts.onClose?.();
    expect(b.onClosed).toHaveBeenCalledWith(false, 'closed'); cleanup();
  });
  it('duplicate finish/close callbacks fire onClosed once; success wins over pending and later error', async () => {
    const { onClosed, opts } = await snapCallbacks();
    opts.onPending?.(); opts.onSuccess?.(); opts.onSuccess?.(); opts.onError?.();
    opts.onClose?.(); opts.onClose?.();
    expect(onClosed).toHaveBeenCalledTimes(1);
    expect(onClosed).toHaveBeenCalledWith(true, 'success');
    cleanup();
  });

  async function buttonWithOutcome(outcome: string, completed: boolean) {
    vi.doMock('../midtrans', () => ({
      openMidtransCheckout: vi.fn(async (_t: string, _p: string, onClosed?: (c: boolean, o: string) => void) => {
        onClosed?.(completed, outcome);
      }),
    }));
    vi.doMock('../../lib/region', () => ({ getRegion: () => 'id', getExplicitRegion: () => 'id' , REGION_CHANGE_EVENT: 'oz-region-change', setRegion: () => {} }));
    sessionStorage.setItem('oz_region', 'id');
    const r = await renderButton('id', { tierKey: 'plus', name: 'Plus', cta: 'Mulai', period: 'yearly' });
    await clickButton(r.container);
    return r;
  }

  it('success lands with account link, not silence', async () => {
    const { container, root } = await buttonWithOutcome('success', true);
    const link = container.querySelector('a[href="/id/account"]');
    expect(link).not.toBeNull();
    expect(container.querySelector('[role="status"]')).not.toBeNull();
    await act(async () => root.unmount());
  });
  it('pending lands with status + account link, never the error alert', async () => {
    const { container, root } = await buttonWithOutcome('pending', false);
    expect(container.querySelector('[role="alert"]')).toBeNull();
    expect(container.querySelector('[role="status"]')).not.toBeNull();
    expect(container.querySelector('a[href="/id/account"]')).not.toBeNull();
    await act(async () => root.unmount());
  });
  it('error shows alert; closed shows neither alert nor status and button retries', async () => {
    const e = await buttonWithOutcome('error', false);
    expect(e.container.querySelector('[role="alert"]')).not.toBeNull();
    await act(async () => e.root.unmount());
    vi.resetModules();
    const c = await buttonWithOutcome('closed', false);
    expect(c.container.querySelector('[role="alert"]')).toBeNull();
    expect(c.container.querySelector('[role="status"]')).toBeNull();
    expect(c.container.querySelector('button')?.disabled).toBe(false);
    await act(async () => c.root.unmount());
  });
});
