// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

/**
 * Unit coverage for paddle.ts pure helpers. The checkout overlay (loadPaddle,
 * openPaddleCheckout) requires a full Paddle SDK mock and is covered by the
 * CheckoutButton integration tests. These pin the placeholder logic and the
 * identity surface paddle re-exports from lib/session (BFF: signed-in/email
 * only, the credential never reaches the browser).
 */

// Dynamic import after mocks are hoisted so the module-level API resolves correctly.
let paddle: typeof import('../paddle');

beforeEach(async () => {
  vi.resetModules();
  paddle = await import('../paddle');
  sessionStorage.clear();
  // Default: Worker identity says signed out. Individual tests override.
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string) =>
    url === '/__oz/session'
      ? { ok: true, status: 200, json: async () => ({ signedIn: false, email: null }) }
      : { ok: false, status: 401, json: async () => ({}) }));
});

function stubIdentity(signedIn: boolean, email: string | null, meEmail?: string) {
  const calls: string[] = [];
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string) => {
    calls.push(url);
    if (url === '/__oz/session') {
      return { ok: true, status: 200, json: async () => ({ signedIn, email }) };
    }
    if (url === '/__oz/api/web/me' && meEmail) {
      return { ok: true, status: 200, json: async () => ({ tenant: { email: meEmail } }) };
    }
    if (url === '/__oz/logout') return { ok: true, status: 200, json: async () => ({}) };
    return { ok: false, status: 401, json: async () => ({}) };
  }));
  return calls;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('isPlaceholderPriceId', () => {
  it('returns true for pri_placeholder_ prefixed ids', () => {
    expect(paddle.isPlaceholderPriceId('pri_placeholder_pro_monthly')).toBe(true);
    expect(paddle.isPlaceholderPriceId('pri_placeholder_')).toBe(true);
  });

  it('returns false for real Paddle price ids', () => {
    expect(paddle.isPlaceholderPriceId('pri_01gsz8z1q1n00f12qt82y31smh')).toBe(false);
  });

  it('returns true for product ids and made-up ids', () => {
    // pro_… is a product id, not a price id — checkout would reject it.
    expect(paddle.isPlaceholderPriceId('pro_01m1amcb41qkbr7zzd1kxa3qnd')).toBe(true);
    expect(paddle.isPlaceholderPriceId('pri_pro_monthly_usd_variant_799')).toBe(true);
  });

  it('returns false for undefined', () => {
    expect(paddle.isPlaceholderPriceId(undefined)).toBe(false);
  });

  it('returns false for empty string', () => {
    expect(paddle.isPlaceholderPriceId('')).toBe(false);
  });
});

describe('hasSession (identity re-export)', () => {
  it('returns false when the Worker identity is signed out', async () => {
    expect(await paddle.hasSession()).toBe(false);
  });

  it('returns true when the Worker identity is signed in, storage empty', async () => {
    stubIdentity(true, 'user@test.com');
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(await paddle.hasSession()).toBe(true);
  });

  it('ignores a legacy stored credential — storage is never read for session state', async () => {
    sessionStorage.setItem('oz_session', 'legacy-token');
    expect(await paddle.hasSession()).toBe(false);
    // And the legacy key is scrubbed, not honoured.
    expect(sessionStorage.getItem('oz_session')).toBeNull();
  });

  it('returns false when the identity probe is unreachable', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('no worker')));
    expect(await paddle.hasSession()).toBe(false);
  });
});

describe('clearSession (identity re-export)', () => {
  it('scrubs legacy storage keys and posts the Worker logout', async () => {
    sessionStorage.setItem('oz_session', 'legacy-token');
    sessionStorage.setItem('oz_email', 'user@test.com');
    const calls = stubIdentity(true, 'user@test.com');
    await paddle.clearSession();
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(sessionStorage.getItem('oz_email')).toBeNull();
    expect(calls).toContain('/__oz/logout');
  });

  it('does not throw when storage is empty or logout is unreachable', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('no worker')));
    await expect(paddle.clearSession()).resolves.toBeUndefined();
  });
});

describe('getSessionEmail (identity re-export)', () => {
  it('returns the identity email without a /me call or storage cache', async () => {
    const calls = stubIdentity(true, 'identity@test.com');
    expect(await paddle.getSessionEmail()).toBe('identity@test.com');
    expect(calls).not.toContain('/__oz/api/web/me');
    expect(sessionStorage.getItem('oz_email')).toBeNull();
  });

  it('falls back to the BFF /me route when identity carries no email', async () => {
    const calls = stubIdentity(true, null, 'me@test.com');
    expect(await paddle.getSessionEmail()).toBe('me@test.com');
    expect(calls).toContain('/__oz/api/web/me');
    // No email cache in storage: one account can never prefill another's.
    expect(sessionStorage.getItem('oz_email')).toBeNull();
  });

  it('returns null when signed out, without calling /me', async () => {
    const calls = stubIdentity(false, null, 'me@test.com');
    expect(await paddle.getSessionEmail()).toBeNull();
    expect(calls).not.toContain('/__oz/api/web/me');
  });

  it('returns null when /me fails or fetch throws', async () => {
    stubIdentity(true, null);
    expect(await paddle.getSessionEmail()).toBeNull();
    vi.resetModules();
    const fresh = await import('../paddle');
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('network')));
    expect(await fresh.getSessionEmail()).toBeNull();
  });
});

describe('isPaddleConfigured', () => {
  it('is false when no client token is configured at build time', () => {
    // Paddle is parked (design phase): no PUBLIC_PADDLE_CLIENT_TOKEN in
    // the test env, so checkout must report unconfigured and pricing
    // shows the upfront-unavailable state instead of opening an overlay.
    expect(paddle.isPaddleConfigured()).toBe(false);
  });
});
