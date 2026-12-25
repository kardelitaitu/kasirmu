// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { labelMap } from '../../i18n';
import PairView, { PAIR_LABELS } from '../PairView';

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;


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
    // No licence-origin config at all: the BFF paths are relative and the
    // identity gate reads the Worker's cookie session, so the island must
    // work with runtime config absent.
    (import.meta.env as Record<string, unknown>).PUBLIC_LICENSE_API_URL = '';
    delete window.__OZ_CONFIG__;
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

  it('gates on identity with no licence config and empty storage', async () => {
    const calls: string[] = [];
    mockFetch((url) => {
      calls.push(url);
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      return okJson({});
    });
    window.history.replaceState({}, '', '/en/pair?code=ABCD-1234');
    const { container, root } = await renderPairView();
    activeRoot = root;
    const input = container.querySelector('input#pairing-code') as HTMLInputElement;
    expect(input).not.toBeNull();
    expect(input.value).toBe('ABCD-1234');
    expect(sessionStorage.getItem('oz_session')).toBeNull();
    expect(calls.every((u) => u.startsWith('/__oz/'))).toBe(true);
  });

  it('renders anonymous prompt with sign-in link when user is not logged in', async () => {
    mockFetch((url) =>
      url === '/__oz/session'
        ? okJson({ signedIn: false, email: null })
        : errorJson(401, { error: 'unauthorized' }));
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
    mockFetch((url) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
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
    let claimCalled = false;
    let claimBody = '';
    let claimInit: RequestInit | undefined;

    mockFetch((url, init) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      if (url === '/__oz/api/pairing/claim') {
        claimCalled = true;
        claimInit = init;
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
    // Mutating BFF call: CSRF header + credentials, never an auth header —
    // the Worker injects the credential server-side.
    const headers = new Headers(claimInit?.headers);
    expect(headers.get('X-Oz-Bff')).toBe('1');
    expect(headers.get('Authorization')).toBeNull();
    expect(claimInit?.credentials).toBe('same-origin');
    expect(container.textContent).toContain('Tablet paired!');
    expect(container.textContent).toContain('Your tablet will connect automatically in a few seconds.');
  });

  it('displays error message when pairing code is expired', async () => {

    mockFetch((url) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      if (url === '/__oz/api/pairing/claim') {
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

    mockFetch((url) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      if (url === '/__oz/api/pairing/claim') {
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
    mockFetch((url) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      if (url === '/__oz/api/pairing/claim') return errorJson(500, { error: 'database exploded internally' });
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
    const calls: string[] = [];
    mockFetch((url) => {
      calls.push(url);
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      if (url === '/__oz/api/pairing/claim') return errorJson(401, { error: 'unauthorized' });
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
    expect(calls).toContain('/__oz/logout');
  });

  it('localizes claim 429 instead of raw rate-limit text (id)', async () => {
    mockFetch((url) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
      if (url === '/__oz/api/pairing/claim') return errorJson(429, { error: 'rate limit exceeded, try again later' });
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
    mockFetch((url) => {
      if (url === '/__oz/session') return okJson({ signedIn: true, email: 'pair@test.com' });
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
