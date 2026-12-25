// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { labelMap } from '../../i18n';
import { AUTH_FLOW_LABELS, authQuerySuffix, authReturnTarget, dashboardRedirectUrl, expireDeadSession, freshSessionTarget, googleStartHref, isServiceFaultStatus, localizedNetworkError, localizedServerError } from '../auth-flow';

const id = labelMap('id', [...AUTH_FLOW_LABELS, 'login.errorSend', 'signup.errorRegister']);

describe('localizedServerError', () => {
  it('maps known licence-server messages to localized copy', () => {
    expect(localizedServerError(id, 400, 'invalid or expired code', 'login.errorSend')).toBe(
      'Kode tidak valid atau kedaluwarsa. Silakan coba lagi.',
    );
    expect(localizedServerError(id, 409, 'an account with this email already exists', 'signup.errorRegister')).toContain('sudah terdaftar');
    expect(localizedServerError(id, 423, 'too many failed attempts — try again in 30 seconds', 'login.errorSend')).toContain('Demi keamanan');
  });

  it('status classes win, unknown text falls back and logs detail', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    expect(localizedServerError(id, 429, 'whatever', 'login.errorSend')).toContain('Demi keamanan');
    // A 5xx is our fault, never the visitor's input: the fallback sentence
    // (which can blame the code/credentials) must not stand in for it.
    expect(localizedServerError(id, 500, 'internal melted', 'login.errorSend')).toContain(
      'sedang tidak tersedia',
    );
    expect(warn.mock.calls.flat().join(' ')).toContain('internal melted');
    warn.mockRestore();
  });
});

describe('service-fault classification', () => {
  it('5xx is unavailable, except the known SMTP 503 sentence', () => {
    expect(localizedServerError(id, 502, undefined, 'login.errorLogin')).toContain('sedang tidak tersedia');
    expect(localizedServerError(id, 503, undefined, 'login.errorLogin')).toContain('sedang tidak tersedia');
    expect(localizedServerError(id, 503, 'email delivery is not configured', 'login.errorSend')).toContain('Pengiriman email');
    expect(isServiceFaultStatus(500)).toBe(true);
    expect(isServiceFaultStatus(401)).toBe(false);
  });

  it('network failure distinguishes offline from unreachable service', () => {
    const onLine = Object.getOwnPropertyDescriptor(Navigator.prototype, 'onLine');
    Object.defineProperty(navigator, 'onLine', { value: false, configurable: true });
    expect(localizedNetworkError(id)).toContain('offline');
    Object.defineProperty(navigator, 'onLine', { value: true, configurable: true });
    expect(localizedNetworkError(id)).toContain('sedang tidak tersedia');
    if (onLine) Object.defineProperty(Navigator.prototype, 'onLine', onLine);
  });
});

describe('dashboard redirect', () => {
  it('only https dashboard/admin hosts may receive an exchange code', () => {
    expect(dashboardRedirectUrl('https://admin.kasir.mu/settings')?.hostname).toBe('admin.kasir.mu');
    expect(dashboardRedirectUrl('http://admin.kasir.mu/settings')).toBeNull();
    expect(dashboardRedirectUrl('https://admin.kasir.mu:8443/settings')).toBeNull();
    expect(dashboardRedirectUrl('https://evil.example/settings')).toBeNull();
  });
});

describe('auth return target', () => {
  it('preserves next plus tier/bundle hints', () => {
    expect(authReturnTarget('id', '?next=/id/pricing&tier=pro&bundle=restaurant_starter')).toBe(
      '/id/pricing?tier=pro&bundle=restaurant_starter',
    );
  });

  it('rejects external next and malformed hints', () => {
    expect(authReturnTarget('en', '?next=https://evil.com&tier=pro;drop')).toBe('/en/account');
    expect(authReturnTarget('en', '?next=//evil.com')).toBe('/en/account');
  });

  it('google href encodes the target; cross-link suffix drops invalid next', () => {
    const href = googleStartHref('https://license.test', 'id', '?next=/id/pricing&tier=pro');
    expect(new URL(href).searchParams.get('next')).toBe('/id/pricing?tier=pro');
    expect(authQuerySuffix('?next=/id/pricing&tier=pro')).toBe('?next=%2Fid%2Fpricing&tier=pro');
    expect(authQuerySuffix('?next=https://evil.com&tier=pro')).toBe('?tier=pro');
  });
});

describe('fresh identity establishment', () => {
  it('a malformed exchange code does not skip stale-cookie expiry', async () => {
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => {
      calls.push(`${init?.method ?? 'GET'} ${url}`);
      return { ok: true, status: 200, json: async () => ({ code: { nested: true } }) };
    }));
    try {
      expect(await freshSessionTarget('https://license.test', 'tok-b', '/en/account')).toBe('/en/account');
      expect(calls).toContain('POST /__oz/logout');
    } finally { vi.unstubAllGlobals(); }
  });

  it('expireDeadSession clears storage AND expires the cookie identity', async () => {
    sessionStorage.setItem('oz_session', 'tok-dead');
    sessionStorage.setItem('oz_email', 'dead@example.com');
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => {
      calls.push(`${init?.method ?? 'GET'} ${url}`);
      return { ok: true, status: 200, json: async () => ({}) };
    }));
    try {
      await expireDeadSession();
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(sessionStorage.getItem('oz_email')).toBeNull();
      // Without this the dead cookie token resurrects on the next
      // hasSession() probe: header says signed-in, account says anon.
      expect(calls).toEqual(['POST /__oz/logout']);
    } finally { vi.unstubAllGlobals(); }
  });
});
