// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { clearSession, hasSession, isPlaceholderPriceId } from '../paddle';
import { invalidateSessionCache } from '../../lib/session';

/**
 * Session helpers as re-exported by paddle. BFF contract: identity comes
 * from the Worker's /__oz/session (the cookie holds the token; page JS
 * never does), clearSession scrubs legacy storage keys and POSTs
 * /__oz/logout so the Worker expires the cookie. A stored legacy token
 * must never read as signed-in.
 */
describe('session helpers', () => {
  beforeEach(() => {
    sessionStorage.clear();
    invalidateSessionCache();
    // Deterministic no-Worker default: the relative endpoint rejects.
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('no worker')));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('clearSession scrubs legacy keys and POSTs /__oz/logout with X-Oz-Bff', async () => {
    sessionStorage.setItem('oz_session', 'tok');
    sessionStorage.setItem('oz_email', 'alice@example.com');
    const fetchSpy = vi.fn().mockResolvedValue({ ok: false, status: 302, json: async () => ({}) });
    vi.stubGlobal('fetch', fetchSpy);

    await clearSession();

    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(sessionStorage.getItem('oz_email')).toBeNull();
    const [url, init] = fetchSpy.mock.calls[0] as [string, RequestInit];
    expect(url).toBe('/__oz/logout');
    expect(init.method).toBe('POST');
    expect(new Headers(init.headers).get('x-oz-bff')).toBe('1');
  });

  it('clearSession never throws when storage is empty and Worker absent', async () => {
    await expect(clearSession()).resolves.toBeUndefined();
  });

  it('hasSession ignores a legacy stored token (scrubbed, not read)', async () => {
    sessionStorage.setItem('oz_session', 'tok');
    expect(await hasSession()).toBe(false);
    expect(sessionStorage.getItem('oz_session')).toBeNull();
  });

  it('hasSession is identity-backed: signed in from the cookie', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({
      ok: true,
      status: 200,
      json: async () => ({ signedIn: true, email: null }),
    }));
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(await hasSession()).toBe(true);
  });

  it('isPlaceholderPriceId detects only placeholder ids', () => {
    expect(isPlaceholderPriceId('pri_placeholder_x')).toBe(true);
    expect(isPlaceholderPriceId('pri_01m05gdnqp30xze6db73qcracp')).toBe(false);
    expect(isPlaceholderPriceId(undefined)).toBe(false);
  });
});
