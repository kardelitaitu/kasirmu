// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { signOut } from '../account/accountApi';

describe('signOut session probe bound', () => {
  afterEach(() => { vi.restoreAllMocks(); sessionStorage.clear(); });
  function captureHref() {
    let href = '';
    Object.defineProperty(window, 'location', { value: { get href() { return href; }, set href(v: string) { href = v; } }, writable: true });
    return () => href;
  }
  it('does not wait on the 5s session probe when a stored token exists', async () => {
    sessionStorage.setItem('oz_session', 'stored-token');
    const href = captureHref();
    const calls: string[] = [];
    vi.stubGlobal('fetch', vi.fn().mockImplementation((url: string) => {
      calls.push(url);
      if (url.includes('/__oz/session')) return new Promise(() => {});
      return Promise.resolve({ ok: true, status: 200, json: async () => ({}) });
    }));
    const started = Date.now();
    await signOut('https://license.kasir.mu', 'en');
    expect(Date.now() - started).toBeLessThan(1000);
    expect(calls.some((u) => u.includes('/__oz/session'))).toBe(false);
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(href()).toBe('/en');
  });
  it('bounds a hanging cookie-only session probe before redirect', async () => {
    const href = captureHref();
    vi.stubGlobal('fetch', vi.fn().mockImplementation((url: string) => {
      if (url.includes('/__oz/session')) return new Promise(() => {});
      return Promise.resolve({ ok: true, status: 200, json: async () => ({}) });
    }));
    const started = Date.now();
    await signOut('https://license.kasir.mu', 'id');
    expect(Date.now() - started).toBeLessThan(1500);
    expect(href()).toBe('/id');
  });
});
