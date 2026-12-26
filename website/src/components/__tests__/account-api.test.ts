// @vitest-environment jsdom
import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

/**
 * BFF contract for the account/pair/checkout lane: the browser never holds
 * a session credential. Every authed call is a relative /__oz/api/* path
 * through the shared bffFetch wrapper (lib/session, lane 1), which adds
 * the CSRF header + credentials; the Worker injects auth server-side.
 * Sign-out is the single clearSession call (which owns the bounded
 * /__oz/logout POST + local hint/legacy cleanup).
 */

const session = vi.hoisted(() => ({
  bffFetch: vi.fn(),
  clearSession: vi.fn(async () => {}),
}));
const authFlow = vi.hoisted(() => ({ expireDeadSession: vi.fn(async () => {}) }));
vi.mock('../../lib/session', () => session);
vi.mock('../../lib/auth-flow', () => authFlow);

import { fetchDevices, fetchIdentities, fetchMe, signOut } from '../account/accountApi';

function okJson(data: unknown) {
  return { ok: true, status: 200, json: async () => data };
}

function captureHref() {
  let href = '';
  Object.defineProperty(window, 'location', {
    value: { get href() { return href; }, set href(v: string) { href = v; } },
    writable: true,
  });
  return () => href;
}

beforeEach(() => {
  vi.clearAllMocks();
  session.clearSession.mockResolvedValue(undefined);
  authFlow.expireDeadSession.mockResolvedValue(undefined);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('accountApi BFF transport', () => {
  it('fetchMe reads the relative BFF path and parses the payload', async () => {
    session.bffFetch.mockResolvedValue(okJson({
      tenant: { email: 'a@test.com', emailVerified: true, status: 'active' },
      license: null,
      subscription: null,
    }));
    const me = await fetchMe();
    expect(session.bffFetch).toHaveBeenCalledWith('/__oz/api/web/me');
    expect(me?.tenant?.email).toBe('a@test.com');
  });

  it('fetchMe 401 expires the dead session and resolves anon (null)', async () => {
    session.bffFetch.mockResolvedValue({ ok: false, status: 401, json: async () => ({}) });
    await expect(fetchMe()).resolves.toBeNull();
    expect(authFlow.expireDeadSession).toHaveBeenCalledTimes(1);
  });

  it('fetchMe non-401 failure throws (error state, not anon)', async () => {
    session.bffFetch.mockResolvedValue({ ok: false, status: 500, json: async () => ({}) });
    await expect(fetchMe()).rejects.toThrow('me failed');
    expect(authFlow.expireDeadSession).not.toHaveBeenCalled();
  });

  it('fetchDevices / fetchIdentities read their relative BFF paths', async () => {
    session.bffFetch
      .mockResolvedValueOnce(okJson({ devices: [{ machine_id: 'm-1' }] }))
      .mockResolvedValueOnce(okJson({ identities: [{ id: 'id-1', provider: 'google' }] }));
    await expect(fetchDevices()).resolves.toEqual([
      expect.objectContaining({ machine_id: 'm-1' }),
    ]);
    await expect(fetchIdentities()).resolves.toEqual([
      expect.objectContaining({ id: 'id-1', provider: 'google' }),
    ]);
    expect(session.bffFetch.mock.calls.map((c) => c[0])).toEqual([
      '/__oz/api/web/devices',
      '/__oz/api/web/identities',
    ]);
  });

  it('malformed list bodies are errors (null), not false empty states', async () => {
    session.bffFetch
      .mockResolvedValueOnce(okJson({ devices: 'not-an-array' }))
      .mockResolvedValueOnce(okJson({ identities: null }))
      .mockResolvedValueOnce(okJson([]));
    await expect(fetchDevices()).resolves.toBeNull();
    await expect(fetchIdentities()).resolves.toBeNull();
    await expect(fetchDevices()).resolves.toBeNull();
  });

  it('fetchMe requires a tenant section (no subscription-only dashboard)', async () => {
    session.bffFetch.mockResolvedValue(okJson({ tenant: { email: 42 }, license: null, subscription: null }));
    await expect(fetchMe()).rejects.toThrow('me failed');
  });

  it('fetchDevices / fetchIdentities stay best-effort (null on failure)', async () => {
    session.bffFetch.mockRejectedValue(new Error('offline'));
    await expect(fetchDevices()).resolves.toBeNull();
    await expect(fetchIdentities()).resolves.toBeNull();
  });
});

describe('signOut', () => {
  it('is the single clearSession call, then redirects — no probe, no direct fetch', async () => {
    const href = captureHref();
    const fetchSpy = vi.fn();
    vi.stubGlobal('fetch', fetchSpy);
    await signOut('en');
    expect(session.clearSession).toHaveBeenCalledTimes(1);
    expect(session.bffFetch).not.toHaveBeenCalled();
    expect(fetchSpy).not.toHaveBeenCalled();
    expect(href()).toBe('/en');
  });

  it('still redirects when clearSession rejects (local sign-out is guaranteed)', async () => {
    const href = captureHref();
    session.clearSession.mockRejectedValue(new Error('logout unreachable'));
    await signOut('id');
    expect(href()).toBe('/id');
  });
});

describe('BFF source pins (account/pair/checkout lane)', () => {
  // Banned spellings are assembled so this pin file does not itself match
  // the grep it enforces over the lane's production files.
  const banned = [
    'Bear' + 'er',
    'Author' + 'ization',
    'getSession' + 'Token',
    'SESSION_STORAGE' + '_KEY',
    'license' + 'ApiUrl',
    '/api' + '/v1/',
  ];
  const files = [
    '../account/accountApi.ts',
    '../AccountView.tsx',
    '../PairView.tsx',
    '../midtrans.ts',
    '../paddle.ts',
    '../CheckoutButton.tsx',
  ];
  it.each(files)('%s holds no credential, licence-origin call, or config gate', (file) => {
    const source = readFileSync(new URL(file, import.meta.url), 'utf8');
    for (const needle of banned) {
      expect(source, `${file} must not contain ${needle}`).not.toContain(needle);
    }
  });
});
