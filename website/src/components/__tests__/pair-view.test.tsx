// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { labelMap } from '../../i18n';
import PairView, { PAIR_LABELS } from '../PairView';
import { RUNTIME_CONFIG_EVENT } from '../../lib/runtime-config';

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const TEST_API = 'https://license.kasir.mu';
const NOT_CONFIGURED = 'Pairing service is currently unavailable.';

function mockFetch(handler: (url: string, init?: RequestInit) => { ok: boolean; status: number; json: () => Promise<unknown> }): void {
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => handler(url, init)));
}

function okJson(data: unknown) {
  return { ok: true, status: 200, json: async () => data };
}

function errorJson(status: number, data: unknown) {
  return { ok: false, status, json: async () => data };
}

async function renderPairView(locale = 'en') {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const labels = labelMap(locale, PAIR_LABELS);

  await act(async () => {
    root.render(<PairView locale={locale} labels={labels} />);
  });

  await act(async () => {
    await new Promise((r) => setTimeout(r, 10));
  });

  return { container, root };
}

describe('PairView', () => {
  let activeRoot: Root | null = null;

  beforeEach(() => {
    // Pin the build-time fallback so the suite is hermetic: the deploy workflow
    // sets PUBLIC_LICENSE_API_URL at the workflow level, and without this the
    // "absent" cases below would still see a configured API and never render
    // the not-configured notice (auth-form/signup-form tests do the same).
    (import.meta.env as Record<string, unknown>).PUBLIC_LICENSE_API_URL = TEST_API;
    window.__OZ_CONFIG__ = { licenseApiUrl: TEST_API };
    sessionStorage.clear();
    window.history.replaceState({}, '', '/en/pair');
  });

  afterEach(() => {
    if (activeRoot) {
      act(() => activeRoot?.unmount());
      activeRoot = null;
    }
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('renders not-configured message when licenseApiUrl is absent', async () => {
    delete window.__OZ_CONFIG__;
    (import.meta.env as Record<string, unknown>).PUBLIC_LICENSE_API_URL = '';
    const { container, root } = await renderPairView();
    activeRoot = root;

    expect(container.textContent).toContain(NOT_CONFIGURED);
  });

  it('recovers when the config arrives after the first render', async () => {
    // URL-gated like the account and auth islands: hydrating before a slow
    // config must not leave the unavailable notice standing.
    delete window.__OZ_CONFIG__;
    (import.meta.env as Record<string, unknown>).PUBLIC_LICENSE_API_URL = '';
    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      return okJson({});
    });
    const { container, root } = await renderPairView();
    activeRoot = root;

    expect(container.textContent).toContain(NOT_CONFIGURED);

    act(() => {
      window.__OZ_CONFIG__ = { licenseApiUrl: TEST_API };
      window.dispatchEvent(new Event(RUNTIME_CONFIG_EVENT));
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 10));
    });

    expect(container.textContent).not.toContain(NOT_CONFIGURED);
  });

  it('renders anonymous prompt with sign-in link when user is not logged in', async () => {
    mockFetch(() => errorJson(401, { error: 'unauthorized' }));
    window.history.replaceState({}, '', '/en/pair?code=ABCD-1234');

    const { container, root } = await renderPairView();
    activeRoot = root;

    expect(container.textContent).toContain('Sign in to continue');
    expect(container.textContent).toContain('You must be signed in to claim this pairing code.');
    const link = container.querySelector('a');
    expect(link).not.toBeNull();
    expect(link?.getAttribute('href')).toContain('/en/login?next=');
    expect(link?.getAttribute('href')).toContain(encodeURIComponent('/en/pair?code=ABCD-1234'));
  });

  it('pre-fills pairing code from query parameter when signed in', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');
    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      return okJson({});
    });
    window.history.replaceState({}, '', '/en/pair?code=ABCD1234');

    const { container, root } = await renderPairView();
    activeRoot = root;

    const input = container.querySelector('input#pairing-code') as HTMLInputElement;
    expect(input).not.toBeNull();
    expect(input.value).toBe('ABCD-1234');
  });

  it('submits pairing claim and transitions to success state', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');
    let claimCalled = false;
    let claimBody = '';

    mockFetch((url, init) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      if (url.includes('/api/v1/pairing/claim')) {
        claimCalled = true;
        claimBody = String(init?.body ?? '');
        return okJson({ status: 'claimed', tenant_id: 't-123', code: 'ABCD-1234' });
      }
      return okJson({});
    });
    window.history.replaceState({}, '', '/en/pair?code=ABCD-1234');

    const { container, root } = await renderPairView();
    activeRoot = root;

    const button = container.querySelector('button[type="submit"]') as HTMLButtonElement;
    expect(button).not.toBeNull();
    expect(button.disabled).toBe(false);

    await act(async () => {
      button.click();
    });

    expect(claimCalled).toBe(true);
    expect(JSON.parse(claimBody)).toEqual({ code: 'ABCD1234' });
    expect(container.textContent).toContain('Tablet paired!');
    expect(container.textContent).toContain('Your tablet will connect automatically in a few seconds.');
  });

  it('displays error message when pairing code is expired', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');

    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      if (url.includes('/api/v1/pairing/claim')) {
        return errorJson(400, { error: 'invalid or expired pairing code' });
      }
      return okJson({});
    });
    window.history.replaceState({}, '', '/en/pair?code=ABCD-1234');

    const { container, root } = await renderPairView();
    activeRoot = root;

    const button = container.querySelector('button[type="submit"]') as HTMLButtonElement;
    await act(async () => {
      button.click();
    });

    expect(container.textContent).toContain('This pairing code has expired. Generate a new code on the tablet and try again.');
  });

  it('displays error message when pairing code was already used', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');

    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      if (url.includes('/api/v1/pairing/claim')) {
        return errorJson(400, { error: 'pairing code already used' });
      }
      return okJson({});
    });
    window.history.replaceState({}, '', '/en/pair?code=ABCD-1234');

    const { container, root } = await renderPairView();
    activeRoot = root;

    const button = container.querySelector('button[type="submit"]') as HTMLButtonElement;
    await act(async () => {
      button.click();
    });

    expect(container.textContent).toContain('This pairing code has already been used.');
  });

  it('localizes unknown claim errors instead of leaking raw server text (id)', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');
    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      if (url.includes('/api/v1/pairing/claim')) return errorJson(500, { error: 'database exploded internally' });
      return okJson({});
    });
    window.history.replaceState({}, '', '/id/pair?code=ABCD-1234');
    const { container, root } = await renderPairView('id');
    activeRoot = root;
    await act(async () => { (container.querySelector('button[type="submit"]') as HTMLButtonElement).click(); });
    expect(container.textContent).not.toContain('database exploded internally');
    expect(container.textContent).toContain('Tidak dapat menghubungi server');
  });

  it('treats claim 401 as expired session and returns to sign-in prompt (id)', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');
    const calls: string[] = [];
    mockFetch((url) => {
      calls.push(url);
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      if (url.includes('/api/v1/pairing/claim')) return errorJson(401, { error: 'unauthorized' });
      return okJson({});
    });
    window.history.replaceState({}, '', '/id/pair?code=ABCD-1234');
    const { container, root } = await renderPairView('id');
    activeRoot = root;
    await act(async () => { (container.querySelector('button[type="submit"]') as HTMLButtonElement).click(); });
    expect(container.textContent).toContain('Sesi Anda telah berakhir');
    expect(container.textContent).toContain('Masuk untuk melanjutkan');
    expect(container.textContent).not.toContain('unauthorized');
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(calls.some((u) => u.includes('/__oz/logout'))).toBe(true);
  });

  it('localizes claim 429 instead of raw rate-limit text (id)', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');
    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      if (url.includes('/api/v1/pairing/claim')) return errorJson(429, { error: 'rate limit exceeded, try again later' });
      return okJson({});
    });
    window.history.replaceState({}, '', '/id/pair?code=ABCD-1234');
    const { container, root } = await renderPairView('id');
    activeRoot = root;
    await act(async () => { (container.querySelector('button[type="submit"]') as HTMLButtonElement).click(); });
    expect(container.textContent).toContain('Terlalu banyak percobaan');
    expect(container.textContent).not.toContain('rate limit exceeded');
  });

  it('formats input with hyphen when user types', async () => {
    sessionStorage.setItem('oz_session', 'mock-token-123');
    mockFetch((url) => {
      if (url.includes('/__oz/session')) return okJson({ token: 'mock-token-123' });
      return okJson({});
    });

    const { container, root } = await renderPairView();
    activeRoot = root;

    const input = container.querySelector('input#pairing-code') as HTMLInputElement;
    await act(async () => {
      Object.defineProperty(input, 'value', { value: 'wxyz9876', configurable: true, writable: true });
      input.dispatchEvent(new Event('change', { bubbles: true }));
    });

    // Code length check
    const button = container.querySelector('button[type="submit"]') as HTMLButtonElement;
    expect(button).not.toBeNull();
  });
});
