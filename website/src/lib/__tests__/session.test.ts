// @vitest-environment jsdom
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  bffFetch,
  clearSession,
  getCachedHasSession,
  getSessionEmail,
  getSessionIdentity,
  hasSession,
  invalidateSessionCache,
} from '../session';

/**
 * BFF identity client: the Worker holds the session token in the httpOnly
 * cookie; page JS only ever learns identity from /__oz/session and talks to
 * /__oz/auth/* + /__oz/api/* through bffFetch. No token in JS memory or
 * storage — legacy oz_session/oz_email keys are scrubbed, never read.
 */

const okJson = (data: unknown) => ({ ok: true, status: 200, json: async () => data });

beforeEach(() => {
  vi.unstubAllGlobals();
  sessionStorage.clear();
  invalidateSessionCache();
});

describe('bffFetch — shared BFF wrapper', () => {
  it('adds X-Oz-Bff and same-origin credentials, preserving caller headers', async () => {
    const fetchSpy = vi.fn().mockResolvedValue(okJson({}));
    vi.stubGlobal('fetch', fetchSpy);

    await bffFetch('/__oz/auth/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{}',
    });

    const [url, init] = fetchSpy.mock.calls[0] as [string, RequestInit];
    expect(url).toBe('/__oz/auth/login');
    expect(init.credentials).toBe('same-origin');
    const headers = new Headers(init.headers);
    expect(headers.get('x-oz-bff')).toBe('1');
    expect(headers.get('content-type')).toBe('application/json');
    expect(headers.get('authorization')).toBeNull();
    expect(init.signal).toBeInstanceOf(AbortSignal);
  });

  it('accepts Headers instances and overrides a caller X-Oz-Bff', async () => {
    const fetchSpy = vi.fn().mockResolvedValue(okJson({}));
    vi.stubGlobal('fetch', fetchSpy);

    await bffFetch('/__oz/api/web/me', { headers: new Headers({ 'X-Oz-Bff': '0' }) });

    const headers = new Headers((fetchSpy.mock.calls[0][1] as RequestInit).headers);
    expect(headers.get('x-oz-bff')).toBe('1');
  });
});

describe('getSessionIdentity — identity only, never a token', () => {
  it('returns signed-in identity from /__oz/session', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(
      okJson({ signedIn: true, email: 'alice@example.com' }),
    ));
    expect(await getSessionIdentity()).toEqual({ signedIn: true, email: 'alice@example.com' });
    expect(fetch).toHaveBeenCalledWith('/__oz/session', expect.objectContaining({
      credentials: 'same-origin',
      signal: expect.any(AbortSignal),
    }));
  });

  it('ignores the legacy token field entirely (deploy-A body)', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(
      okJson({ signedIn: false, email: null, token: 'legacy.token' }),
    ));
    expect(await getSessionIdentity()).toEqual({ signedIn: false, email: null });
    expect(await hasSession()).toBe(false);
  });

  it('scrubs legacy oz_session/oz_email storage keys and never reads them', async () => {
    sessionStorage.setItem('oz_session', 'stored.token');
    sessionStorage.setItem('oz_email', 'stored@example.com');
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('no worker')));

    expect(await getSessionIdentity()).toEqual({ signedIn: false, email: null });
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(sessionStorage.getItem('oz_email')).toBeNull();
  });

  it('degrades malformed bodies to signed-out, non-string email to null', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(okJson({ signedIn: 'yes', email: 'a@b.c' })));
    expect(await getSessionIdentity()).toEqual({ signedIn: false, email: null });

    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(okJson({ signedIn: true, email: 12345 })));
    expect(await getSessionIdentity()).toEqual({ signedIn: true, email: null });

    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(okJson('not-an-object')));
    expect(await getSessionIdentity()).toEqual({ signedIn: false, email: null });
  });

  it('collapses concurrent callers into a single probe', async () => {
    const fetchSpy = vi.fn().mockResolvedValue(okJson({ signedIn: true, email: null }));
    vi.stubGlobal('fetch', fetchSpy);

    const [a, b] = await Promise.all([getSessionIdentity(), hasSession()]);
    expect(a.signedIn).toBe(true);
    expect(b).toBe(true);
    expect(fetchSpy).toHaveBeenCalledTimes(1);
  });
});

describe('hasSession — cached paint hint', () => {
  it('is null before resolve, tracks resolve, drops on invalidate', async () => {
    expect(getCachedHasSession()).toBeNull();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(okJson({ signedIn: true, email: null })));
    expect(await hasSession()).toBe(true);
    expect(getCachedHasSession()).toBe(true);

    invalidateSessionCache();
    expect(getCachedHasSession()).toBeNull();

    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(okJson({ signedIn: false, email: null })));
    expect(await hasSession()).toBe(false);
    expect(getCachedHasSession()).toBe(false);
  });
});

describe('getSessionEmail — identity, else /__oz/api/web/me', () => {
  it('uses the identity email without a /me call', async () => {
    const fetchSpy = vi.fn().mockResolvedValue(
      okJson({ signedIn: true, email: 'alice@example.com' }),
    );
    vi.stubGlobal('fetch', fetchSpy);
    expect(await getSessionEmail()).toBe('alice@example.com');
    expect(fetchSpy).toHaveBeenCalledTimes(1);
  });

  it('falls back to the BFF /me route when identity carries no email', async () => {
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string) => {
      calls.push(url);
      return url.includes('/__oz/session')
        ? okJson({ signedIn: true, email: null })
        : okJson({ tenant: { email: 'b@example.com' } });
    }));
    expect(await getSessionEmail()).toBe('b@example.com');
    expect(calls).toEqual(['/__oz/session', '/__oz/api/web/me']);
    // No email cache is written back to storage.
    expect(sessionStorage.getItem('oz_email')).toBeNull();
  });

  it('returns null signed-out without calling /me, and rejects non-string /me email', async () => {
    const fetchSpy = vi.fn().mockResolvedValue(okJson({ signedIn: false, email: null }));
    vi.stubGlobal('fetch', fetchSpy);
    expect(await getSessionEmail()).toBeNull();
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string) =>
      url.includes('/__oz/session')
        ? okJson({ signedIn: true, email: null })
        : okJson({ tenant: { email: 12345 } })));
    expect(await getSessionEmail()).toBeNull();
  });
});

describe('clearSession — hints plus Worker logout', () => {
  it('scrubs legacy keys, drops the hint, POSTs /__oz/logout with X-Oz-Bff', async () => {
    sessionStorage.setItem('oz_session', 'tok');
    sessionStorage.setItem('oz_email', 'alice@example.com');
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(okJson({ signedIn: true, email: null })));
    await hasSession();
    expect(getCachedHasSession()).toBe(true);

    const fetchSpy = vi.fn().mockResolvedValue({ ok: false, status: 302, json: async () => ({}) });
    vi.stubGlobal('fetch', fetchSpy);
    await clearSession();

    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(sessionStorage.getItem('oz_email')).toBeNull();
    expect(getCachedHasSession()).toBe(false);
    const [url, init] = fetchSpy.mock.calls[0] as [string, RequestInit];
    expect(url).toBe('/__oz/logout');
    expect(init.method).toBe('POST');
    expect(init.redirect).toBe('manual');
    expect(init.credentials).toBe('same-origin');
    expect(new Headers(init.headers).get('x-oz-bff')).toBe('1');
  });

  it('never throws when the Worker is unreachable', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('no worker')));
    await expect(clearSession()).resolves.toBeUndefined();
  });
});

/**
 * Red-first grep pins for the customer auth lane: the token must not exist
 * in these files in any form — no Bearer construction, no storage token
 * read/write, no deleted exports, no direct licence web routes in forms.
 */
describe('BFF pins — no token surface in the auth lane', () => {
  const SRC = join(import.meta.dirname, '..', '..');
  const LANE = [
    'lib/session.ts',
    'lib/auth-flow.ts',
    'components/AuthForm.tsx',
    'components/SignupForm.tsx',
    'components/PasswordResetForm.tsx',
  ];
  const read = (file: string) => readFileSync(join(SRC, file), 'utf-8');

  it('no Bearer, token exports, or fresh-session exchange plumbing', () => {
    for (const file of LANE) {
      const source = read(file);
      expect(source, file).not.toMatch(/Bearer/);
      expect(source, file).not.toMatch(/getSessionToken|SESSION_STORAGE_KEY|EMAIL_STORAGE_KEY/);
      expect(source, file).not.toMatch(/freshSessionTarget|clearStaleSessionCookie/);
    }
  });

  it('only session.ts touches storage, and only to scrub legacy keys', () => {
    for (const file of LANE.filter((f) => f !== 'lib/session.ts')) {
      expect(read(file), file).not.toMatch(/sessionStorage/);
    }
    const owner = read('lib/session.ts');
    expect(owner).not.toMatch(/sessionStorage\.(get|set)Item/);
    expect(owner).toMatch(/sessionStorage\.removeItem/);
  });

  it('forms post to BFF auth routes, never direct licence web routes', () => {
    for (const file of LANE.filter((f) => f.startsWith('components/'))) {
      expect(read(file), file).not.toContain('/api/v1/web/');
    }
    expect(read('components/AuthForm.tsx')).toContain('/__oz/auth/login');
    expect(read('components/AuthForm.tsx')).toContain('/__oz/auth/exchange-issue');
    expect(read('components/SignupForm.tsx')).toContain('/__oz/auth/register');
    expect(read('components/SignupForm.tsx')).toContain('/__oz/api/web/set-password');
    expect(read('components/PasswordResetForm.tsx')).toContain('/__oz/auth/reset-password');
  });
});
