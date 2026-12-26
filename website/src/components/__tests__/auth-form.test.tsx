// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { labelMap } from '../../i18n';
import { RUNTIME_CONFIG_EVENT } from '../../lib/runtime-config';

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/** AuthForm tests: OTP/password/reset, redirect guard, session handling. */

function mockFetch(handler: (url: string, init?: RequestInit) => { ok: boolean; status: number; json: () => Promise<unknown> }): void {
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => handler(url, init)));
}

function okJson(data: unknown) {
  return { ok: true, status: 200, json: async () => data };
}

function badRequest(status: number) {
  return { ok: false, status, json: async () => ({}) };
}

async function renderAuthForm(locale: string, oauthReason?: string) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const { default: AuthForm, AUTH_FORM_LABELS } = await import('../AuthForm');
  act(() => {
    root.render(<AuthForm locale={locale} labels={labelMap(locale, AUTH_FORM_LABELS)} oauthReason={oauthReason} />);
  });
  await act(async () => {
    await new Promise((r) => setTimeout(r, 10));
  });
  return { container, root };
}

/** jsdom location stub (its href setter is inert); returns the live holder. */
function stubLocation(search = '', href = '', origin?: string, pathname = '/en/login') {
  const loc: { href: string; search: string; pathname: string; origin?: string } =
    { href, search, pathname };
  if (origin) loc.origin = origin;
  Object.defineProperty(window, 'location', { value: loc, writable: true });
  return loc;
}

function setText(container: HTMLElement, testId: string, value: string): void {
  const el = container.querySelector(`[data-testid="${testId}"]`) as HTMLInputElement | null;
  if (!el) throw new Error(`[data-testid="${testId}"] not found`);
  act(() => {
    Object.defineProperty(el, 'value', { value, configurable: true, writable: true });
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

function setEmail(container: HTMLElement, value: string): void {
  const el = container.querySelector('input[type="email"]') as HTMLInputElement | null;
  if (!el) throw new Error('email input not found');
  act(() => {
    Object.defineProperty(el, 'value', { value, configurable: true, writable: true });
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

function setPassword(container: HTMLElement, value: string): void {
  const inputs = container.querySelectorAll('input[type="password"]');
  const el = inputs[0] as HTMLInputElement | undefined;
  if (!el) throw new Error('password input not found');
  act(() => {
    Object.defineProperty(el, 'value', { value, configurable: true, writable: true });
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

function setCode(container: HTMLElement, value: string): void {
  const el = container.querySelector('input[inputmode="numeric"]') as HTMLInputElement | null;
  if (!el) throw new Error('code input not found');
  act(() => {
    Object.defineProperty(el, 'value', { value, configurable: true, writable: true });
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

function clickSubmit(container: HTMLElement): void {
  const btn = container.querySelector('button[type="submit"]') as HTMLButtonElement | null;
  if (!btn) throw new Error('submit button not found');
  act(() => {
    btn.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  });
}

function clickButton(container: HTMLElement, text: string): void {
  const buttons = Array.from(container.querySelectorAll('button'));
  const btn = buttons.find((b) => b.textContent?.trim() === text);
  if (!btn) throw new Error(`button with text "${text}" not found`);
  act(() => {
    btn.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  });
}

function assertText(container: HTMLElement, text: string): void {
  expect(container.textContent).toContain(text);
}

function assertNoText(container: HTMLElement, text: string): void {
  expect(container.textContent).not.toContain(text);
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const env = import.meta.env as Record<string, unknown>;
  env.PUBLIC_LICENSE_API_URL = 'https://license.test';
  sessionStorage.clear();
  // Simulate hydration: window.__OZ_CONFIG__ is available.
  window.__OZ_CONFIG__ = { licenseApiUrl: 'https://license.test' };
  // Default: successful request-otp.
  mockFetch(() => okJson({ ok: true }));
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.body.innerHTML = '';
});

// ── OTP login flow ─

describe('AuthForm — OTP login flow', () => {
  it('shows OAuth failure reason from the URL, not a build-time prop', async () => {
    stubLocation('?oauth=state');
    const { container, root } = await renderAuthForm('en');
    try { expect(container.querySelector('[role="alert"]')?.textContent).toBeTruthy(); }
    finally { act(() => root.unmount()); container.remove(); stubLocation(); }
  });

  it('sends OTP on email submit and advances to code step', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      // Title is in aria-label, not textContent — check visible tab labels instead.
      assertText(container, 'Email code');
      assertText(container, 'Password');
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Code step: verify input and back button visible.
      assertText(container, 'Verification code');
      assertText(container, 'Use a different email');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('verifies via BFF mint and stores nothing after OTP verify', async () => {
    const calls: Array<[string, RequestInit | undefined]> = [];
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Mint response carries no token — the Worker set the cookie.
      mockFetch((url, init) => {
        calls.push([url, init]);
        return okJson({});
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(calls.map(([u]) => u)).toEqual(['/__oz/auth/verify-otp']);
      expect(new Headers(calls[0][1]?.headers).get('x-oz-bff')).toBe('1');
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(sessionStorage.getItem('oz_email')).toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows error on OTP request failure', async () => {
    mockFetch(() => badRequest(500));
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'Our sign-in service is temporarily unavailable.');
      expect(container.querySelector('a[href="/en/contact"]')).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows error on OTP verify failure', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      mockFetch(() => badRequest(401));
      setCode(container, '999999');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'Invalid or expired code. Please try again.');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('clears the rejected code and returns focus to the first box after a failed verify', async () => {
    // The boxes carry disabled={loading}, so the box the user was typing in
    // became disabled mid-request and the browser moved focus to <body>; the
    // rejected code also stayed in the boxes, so typing there did nothing
    // (measured in a browser 2026-09-23 at 390px and 1440px, en and id).
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      mockFetch(() => badRequest(401));
      setCode(container, '999999');
      const boxes = container.querySelectorAll<HTMLInputElement>('input[inputmode="numeric"]');
      // Where a keyboard user actually is when the code is complete: last box.
      act(() => boxes[boxes.length - 1].focus());
      expect(document.activeElement).toBe(boxes[boxes.length - 1]);

      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });

      const first = container.querySelector<HTMLInputElement>('#login-otp-digit-0');
      expect(document.activeElement).toBe(first);
      // Cleared, so the box accepts a digit again instead of silently
      // swallowing every keystroke on a filled maxLength-limited field.
      expect(first?.value).toBe('');
      expect(boxes[boxes.length - 1].value).toBe('');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Resend OTP cooldown ─

describe('AuthForm — resend OTP cooldown', () => {
  it('shows countdown after OTP is sent and hides resend button', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Resend button is visible immediately (cooldown = 0).
      const resendBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Resend code',
      );
      expect(resendBtn).not.toBeNull();
      // After OTP was sent, the cooldown starts. Advance 1 second.
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      // Countdown text appears, resend button disappears.
      assertText(container, 'Resend code in');
      assertText(container, 's');
      const resendBtnAfter = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Resend code',
      );
      expect(resendBtnAfter).toBeUndefined();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('uses i18n keys for countdown text and resend button', async () => {
    const { container, root } = await renderAuthForm('id');
    try {
      setEmail(container, 'budi@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Indonesian "Resend code" key.
      const resendBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Kirim ulang kode',
      );
      expect(resendBtn).not.toBeNull();
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      // Indonesian countdown key.
      assertText(container, 'Kirim ulang kode dalam');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('countdown decreases each second', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      await act(async () => {
        vi.advanceTimersByTime(2000);
      });
      assertText(container, 'Resend code in');
      // Should display ~118 seconds remaining.
      expect(container.textContent).toContain('118s');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Password login ─

describe('AuthForm — password login', () => {
  it('logs in via password tab through the BFF mint', async () => {
    const calls: string[] = [];
    mockFetch((url) => {
      calls.push(url);
      return okJson({});
    });
    const { container, root } = await renderAuthForm('en');
    try {
      // Switch to password tab.
      clickButton(container, 'Password');
      setEmail(container, 'bob@example.com');
      setPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(calls).toEqual(['/__oz/auth/login']);
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(sessionStorage.getItem('oz_email')).toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows error on password login failure', async () => {
    mockFetch(() => badRequest(401));
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      setEmail(container, 'bob@example.com');
      setPassword(container, 'wrongpassword');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'Invalid email or password.');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  // Pre-hijack contract: password login is refused while unverified with a
  // generic 401. Even if a server string ever named the unverified state,
  // the UI must not leak it — same generic sentence as a wrong password.
  it('never leaks unverified state on password login failure', async () => {
    mockFetch(() => ({ ok: false, status: 401, json: async () => ({ error: 'email not verified' }) }));
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      setEmail(container, 'bob@example.com');
      setPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'Invalid email or password.');
      expect(container.textContent?.toLowerCase()).not.toContain('not verified');
      expect(container.textContent?.toLowerCase()).not.toContain('unverified');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Forgot password flow ─

describe('AuthForm — forgot password flow', () => {
  it('opens reset view on forgot password click', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      clickButton(container, 'Forgot password?');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // 'Reset password' is in aria-label, not textContent — check visible button.
      assertText(container, 'Send reset code');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('sends reset code and advances to code step', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      clickButton(container, 'Forgot password?');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setEmail(container, 'reset@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'We sent a reset code to your email');
      assertText(container, 'New password');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('submits reset password through the BFF mint', async () => {
    const calls: string[] = [];
    mockFetch((url) => {
      calls.push(url);
      return okJson({});
    });
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      clickButton(container, 'Forgot password?');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setEmail(container, 'reset@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '654321');
      setPassword(container, 'N3wP@ssword');
      // Fill confirm field.
      const confirmInput = container.querySelectorAll('input[type="password"]')[1] as HTMLInputElement;
      if (confirmInput) {
        act(() => {
          Object.defineProperty(confirmInput, 'value', { value: 'N3wP@ssword', configurable: true });
          confirmInput.dispatchEvent(new Event('input', { bubbles: true }));
        });
      }
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(calls).toEqual(['/__oz/auth/request-password-reset', '/__oz/auth/reset-password']);
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(sessionStorage.getItem('oz_email')).toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Open redirect guard ─

describe('AuthForm — Google failure reasons', () => {
  it('shows the sentence that matches the reason the server sent', async () => {
    // A Google failure is a navigation, so the login page is where the user learns what
    // happened; an unknown token must still get the generic sentence rather than a blank.
    const { container } = await renderAuthForm('en', 'state');
    expect(container.textContent).toContain('expired or was already used');
  });

  it('shows the refusal sentence for a refused address and nothing when there is no reason', async () => {
    const refused = await renderAuthForm('en', 'unverified');
    expect(refused.container.textContent).toContain('cannot be used for this account');

    const plain = await renderAuthForm('en');
    expect(plain.container.querySelector('[role="alert"]')).toBeNull();

    // An unknown token must still say something: ADR #54's note claims it renders `failed`
    // rather than a blank, so the claim gets a test instead of a reader's trust.
    const unknown = await renderAuthForm('en', 'something-new-from-the-server');
    expect(unknown.container.textContent).toContain('could not be completed');
  });
});

describe('AuthForm — Google sign-in entry', () => {
  it('offers Continue with Google, pointing at the licence host start route', async () => {
    // The button is the visible half of ADR #54's web flow: it must reach the
    // SERVER route, which is what mints state and PKCE before touching Google.
    const { container } = await renderAuthForm('en');
    const link = container.querySelector('a[href*="/api/v1/web/oauth/google/start"]');
    expect(link).not.toBeNull();
    expect(link?.getAttribute('href')).toBe(
      'https://license.test/api/v1/web/oauth/google/start?next=%2Fen%2Faccount',
    );
    expect(link?.textContent).toContain('Continue with Google');
    // An anchor, never a cross-origin form: the Worker CSP sets form-action 'self'.
    expect(container.querySelector('form[action]')).toBeNull();
  });

});

describe('AuthForm — open redirect guard', () => {
  it('blocks external URLs in ?next= and defaults to account page', async () => {
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({});
      return okJson({ ok: true });
    });
    const originalHref = window.location.href;
    const loc = stubLocation('?next=https://evil.com/steal', originalHref);
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Should redirect to /en/account, not the external URL.
      expect(loc.href).toBe('/en/account');
    } finally {
      act(() => root.unmount());
      container.remove();
      stubLocation('', originalHref);
    }
  });

  it('allows same-site paths in ?next=', async () => {
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({});
      return okJson({ ok: true });
    });
    const loc = stubLocation('?next=/en/pricing');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(loc.href).toBe('/en/pricing');
    } finally {
      act(() => root.unmount());
      container.remove();
      stubLocation();
    }
  });

  it('exchanges the session for a one-time code on ?redirect= to the dashboard', async () => {
    // Hardening F1 dashboard gate: after auth, ?redirect=https://dashboard…
    // must exchange the JWT for a short-lived code via /exchange-issue and
    // redirect with ?code= — the real token never appears in the URL.
    let exchangeInit: RequestInit | undefined;
    mockFetch((url, init) => {
      if (url === '/__oz/auth/exchange-issue') {
        exchangeInit = init;
        return okJson({ code: 'one-time-code-123' });
      }
      return okJson({});
    });
    const loc = stubLocation('?redirect=https://dashboard.kasir.mu/settings');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 30));
      });
      expect(exchangeInit?.method).toBe('POST');
      expect(new Headers(exchangeInit?.headers).get('x-oz-bff')).toBe('1');
      expect(new Headers(exchangeInit?.headers).get('authorization')).toBeNull();
      expect(loc.href).toContain('https://dashboard.kasir.mu/settings');
      expect(loc.href).toContain('code=one-time-code-123');
      expect(loc.href).not.toContain('token=');
    } finally {
      act(() => root.unmount());
      container.remove();
      stubLocation();
    }
  });

  it('dashboard handoff exchanges the fresh cookie identity, no token in JS', async () => {
    // BFF mint overwrote the cookie with the just-authenticated identity,
    // so exchange-issue needs no credential from page JS at all.
    const calls: Array<[string, RequestInit | undefined]> = [];
    mockFetch((url, init) => {
      calls.push([url, init]);
      if (url === '/__oz/auth/exchange-issue') return okJson({ code: 'code-fresh' });
      return okJson({});
    });
    const loc = stubLocation('?redirect=https://dashboard.kasir.mu/settings');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 30));
      });
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(calls.map(([u]) => u)).toEqual([
        '/__oz/auth/request-otp', '/__oz/auth/verify-otp', '/__oz/auth/exchange-issue',
      ]);
      for (const [, init] of calls) {
        expect(new Headers(init?.headers).get('authorization')).toBeNull();
      }
      expect(loc.href).toContain('code=code-fresh');
    } finally {
      act(() => root.unmount());
      container.remove();
      stubLocation();
    }
  });

  it('same-origin target redirects plainly — no exchange, no logout', async () => {
    // Mint overwrote any stale cookie; exchanging or expiring it here
    // would undo the sign-in that just happened.
    const calls: string[] = [];
    mockFetch((url, init) => {
      calls.push(`${init?.method ?? 'GET'} ${url}`);
      return okJson({});
    });
    const loc = stubLocation('', '', 'https://kasir.mu');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'b@example.com'); clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456'); clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      expect(calls).toEqual(['POST /__oz/auth/request-otp', 'POST /__oz/auth/verify-otp']);
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(loc.href).toBe('/en/account');
    } finally { act(() => root.unmount()); container.remove(); stubLocation(); }
  });

  it('keeps the form disabled while the dashboard exchange is pending', async () => {
    // redirectAfterAuth awaits the bounded exchange-issue call. If loading
    // cleared first, the form re-enabled mid-exchange and a second submit
    // could race a different identity against the first handoff.
    let releaseExchange: (() => void) | undefined;
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({});
      if (url.includes('exchange-issue')) {
        return new Promise((resolve) => {
          releaseExchange = () => resolve(okJson({ code: 'code-b' }));
        }) as never;
      }
      return okJson({ ok: true });
    });
    const loc = stubLocation('?redirect=https://dashboard.kasir.mu/settings', '', 'https://kasir.mu');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'b@example.com'); clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456'); clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      const submit = container.querySelector('button[type="submit"]') as HTMLButtonElement;
      expect(submit.disabled).toBe(true);
      await act(async () => { releaseExchange?.(); await new Promise((r) => setTimeout(r, 10)); });
      expect(loc.href).toContain('https://dashboard.kasir.mu/settings?code=code-b');
    } finally { act(() => root.unmount()); container.remove(); stubLocation(); }
  });

  it('lands on the clean dashboard URL when the exchange fails (no token in URL)', async () => {
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({});
      if (url.includes('exchange-issue')) return badRequest(500);
      return okJson({ ok: true });
    });
    const loc = stubLocation('?redirect=https://dashboard.kasir.mu/');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 30));
      });
      expect(loc.href).toContain('https://dashboard.kasir.mu/');
      expect(loc.href).not.toContain('token=');
      expect(loc.href).not.toContain('code=');
    } finally {
      act(() => root.unmount());
      container.remove();
      stubLocation();
    }
  });

  it('blocks ?redirect= to a non-dashboard host (host allowlist)', async () => {
    let exchangeCalled = false;
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({});
      if (url.includes('exchange-issue')) { exchangeCalled = true; return okJson({ code: 'x' }); }
      return okJson({ ok: true });
    });
    const loc = stubLocation('?redirect=https://evil.example.com/steal');
    const { container, root } = await renderAuthForm('en');
    try {
      setEmail(container, 'alice@example.com');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 30));
      });
      // The open-redirect guard holds: never redirected to the evil host.
      expect(loc.href).not.toContain('evil.example.com');
      expect(loc.href.startsWith('/')).toBe(true);
      // The mint already set the cookie; an invalid redirect target gets
      // the plain same-origin landing and no exchange call at all.
      expect(exchangeCalled).toBe(false);
    } finally {
      act(() => root.unmount());
      container.remove();
      stubLocation();
    }
  });
});

// ── Not-configured state ─

describe('AuthForm — service-fault resilience', () => {
  it('network failure on password login never blames the credentials', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')));
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      setEmail(container, 'alice@example.com');
      setPassword(container, 'whatever1');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      expect(container.textContent).toContain('temporarily unavailable');
      expect(container.textContent).not.toContain('Invalid email or password');
      expect(container.querySelector('a[href="/en/contact"]')).not.toBeNull();
      const btn = container.querySelector('button[type="submit"]') as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('reset request 5xx shows unavailable, never a raw status code', async () => {
    mockFetch(() => badRequest(500));
    const { container, root } = await renderAuthForm('en');
    try {
      clickButton(container, 'Password');
      clickButton(container, 'Forgot password?');
      setEmail(container, 'reset@example.com');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      expect(container.textContent).toContain('temporarily unavailable');
      expect(container.textContent).not.toContain('Code 500');
      expect(container.querySelector('a[href="/en/contact"]')).not.toBeNull();
    } finally { act(() => root.unmount()); container.remove(); }
  });
});

describe('AuthForm — not-configured state', () => {
  it('shows not-configured notice when API URL is absent after mount', async () => {
    const env = import.meta.env as Record<string, unknown>;
    env.PUBLIC_LICENSE_API_URL = '';
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderAuthForm('en');
    try {
      assertText(container, 'This service is temporarily unavailable. Please try again later.');
      // The Google entry is hidden with it: it navigates to the licence host, so
      // offering it without an API URL would only produce a 404 for the user.
      expect(container.querySelector('a[href*="/api/v1/web/oauth/google/start"]')).toBeNull();
      expect(container.querySelector('a[href="/en/contact"]')).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('reveals the form when the config arrives after hydration', async () => {
    // A slow /__oz/runtime-config.js hydrates the island first: the notice must
    // give way to the real form without a reload once the config announces the
    // URL, and the form must be the usable one (an email field plus the Google
    // entry the notice withholds).
    const env = import.meta.env as Record<string, unknown>;
    env.PUBLIC_LICENSE_API_URL = '';
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderAuthForm('en');
    try {
      assertText(container, 'This service is temporarily unavailable. Please try again later.');

      act(() => {
        window.__OZ_CONFIG__ = { licenseApiUrl: 'https://late.example' };
        window.dispatchEvent(new Event(RUNTIME_CONFIG_EVENT));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });

      assertNoText(container, 'This service is temporarily unavailable. Please try again later.');
      expect(container.querySelector('input[type="email"]')).not.toBeNull();
      expect(container.querySelector('a[href*="/api/v1/web/oauth/google/start"]')).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Regression: input background colour ─
// Ensures inputs never use bg-primary (brand blue) as their background.
// Root cause: AuthForm.tsx inputClass had bg-primary instead of bg-surface,
// turning every text input into a solid blue box (fixed in dda27e89).

describe('AuthForm — input field styling regression', () => {
  it('email input does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      const emailInput = container.querySelector('input[type="email"]') as HTMLInputElement | null;
      expect(emailInput, 'email input should be rendered').not.toBeNull();
      // The className must NOT contain bg-primary (the brand-blue token).
      expect(emailInput!.className).not.toContain('bg-primary');
      // And it MUST use bg-surface (white in light mode, dark card in dark).
      expect(emailInput!.className).toContain('bg-surface');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('password input does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderAuthForm('en');
    try {
      // Switch to password tab so the password input is rendered.
      clickButton(container, 'Password');
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      const passwordInput = container.querySelector('input[type="password"]') as HTMLInputElement | null;
      expect(passwordInput, 'password input should be rendered').not.toBeNull();
      expect(passwordInput!.className).not.toContain('bg-primary');
      expect(passwordInput!.className).toContain('bg-surface');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

describe('AuthForm — funnel leftovers (server errors, Google next, loading)', () => {
  it('Google entry preserves validated ?next= and tier', async () => {
    const original = window.location.href;
    stubLocation('?next=/id/pricing&tier=pro&bundle=restaurant_starter', original, 'https://kasir.mu', '/id/login');
    try {
      const { container, root } = await renderAuthForm('id');
      const link = container.querySelector('a[href*="/api/v1/web/oauth/google/start"]');
      const href = link?.getAttribute('href') ?? '';
      const next = new URL(href).searchParams.get('next');
      expect(next).toBe('/id/pricing?tier=pro&bundle=restaurant_starter');
      act(() => root.unmount());
      container.remove();
    } finally {
      stubLocation('', original);
    }
  });

  it('unknown server error text is not appended verbatim; detail goes to console', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    mockFetch(() => ({ ok: false, status: 500, json: async () => ({ error: 'database exploded xyz' }) }));
    const { container, root } = await renderAuthForm('id');
    setEmail(container, 'alice@example.com');
    clickSubmit(container);
    await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
    expect(container.textContent).toContain('sedang tidak tersedia');
    expect(container.textContent).not.toContain('database exploded xyz');
    expect(warn.mock.calls.flat().join(' ')).toContain('database exploded xyz');
    warn.mockRestore();
    act(() => root.unmount());
    container.remove();
  });

  it('known server error maps to localized copy', async () => {
    mockFetch(() => ({ ok: false, status: 400, json: async () => ({ error: 'email must be a valid address' }) }));
    const { container, root } = await renderAuthForm('id');
    setEmail(container, 'alice@example.com');
    clickSubmit(container);
    await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
    expect(container.textContent).toContain('Masukkan alamat email yang valid.');
    expect(container.textContent).not.toContain('email must be a valid address');
    act(() => root.unmount());
    container.remove();
  });

  it('loading submit keeps a localized accessible name and aria-busy', async () => {
    let resolveFetch: (v: unknown) => void = () => {};
    vi.stubGlobal('fetch', vi.fn().mockImplementation(() => new Promise((r) => { resolveFetch = r; })));
    const { container, root } = await renderAuthForm('id');
    setEmail(container, 'alice@example.com');
    clickSubmit(container);
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    const btn = container.querySelector('button[type="submit"]');
    expect(btn?.textContent).toContain('Mohon tunggu…');
    expect(btn?.getAttribute('aria-busy')).toBe('true');
    await act(async () => { resolveFetch(okJson({ ok: true })); await new Promise((r) => setTimeout(r, 10)); });
    act(() => root.unmount());
    container.remove();
  });
});
