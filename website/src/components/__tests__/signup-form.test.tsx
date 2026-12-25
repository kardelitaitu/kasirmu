// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { labelMap } from '../../i18n';
import { RUNTIME_CONFIG_EVENT } from '../../lib/runtime-config';

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/** SignupForm: registration, cooldown, region, validation, session. */

function mockFetch(handler: (url: string, init?: RequestInit) => { ok: boolean; status: number; json: () => Promise<unknown> }): void {
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => handler(url, init)));
}

function okJson(data: unknown) {
  return { ok: true, status: 200, json: async () => data };
}

function badRequest(status: number) {
  return { ok: false, status, json: async () => ({}) };
}

async function renderSignupForm(locale: string) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const { default: SignupForm, SIGNUP_FORM_LABELS } = await import('../SignupForm');
  act(() => {
    root.render(<SignupForm locale={locale} labels={labelMap(locale, SIGNUP_FORM_LABELS)} />);
  });
  await act(async () => {
    await new Promise((r) => setTimeout(r, 10));
  });
  return { container, root };
}

function setEmail(container: HTMLElement, value: string): void {
  const el = container.querySelector('input[type="email"]') as HTMLInputElement | null;
  if (!el) throw new Error('email input not found');
  act(() => {
    Object.defineProperty(el, 'value', { value, configurable: true, writable: true });
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

function setPassword(container: HTMLElement, value: string): void {
  const el = container.querySelector('input[type="password"]') as HTMLInputElement | null;
  if (!el) throw new Error('password input not found');
  act(() => {
    Object.defineProperty(el, 'value', { value, configurable: true, writable: true });
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

function setConfirmPassword(container: HTMLElement, value: string): void {
  const el = container.querySelectorAll('input[type="password"]')[1] as HTMLInputElement | undefined;
  if (!el) throw new Error('confirm password input not found');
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
  localStorage.clear();
  window.__OZ_CONFIG__ = { licenseApiUrl: 'https://license.test' };
  mockFetch(() => okJson({ ok: true }));
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.body.innerHTML = '';
});

// ── Registration flow ─

describe('SignupForm — Google entry (ADR #54 §2.4 P2)', () => {
  it('offers Continue with Google, pointing at the licence host start route', async () => {
    // The ADR names sign-UP as the case; this page is a different component from the login
    // form, so the control has to be asserted here and not inferred from that one.
    const { container, root } = await renderSignupForm('en');
    try {
      const link = container.querySelector('a[href*="/api/v1/web/oauth/google/start"]');
      expect(link).not.toBeNull();
      expect(link?.getAttribute('href')).toContain('/api/v1/web/oauth/google/start?next=%2Fen%2Faccount');
      expect(link?.textContent).toContain('Continue with Google');
      // The email path stays visible: Google is an addition, not a replacement (ADR #54 §1.2).
      expect(container.querySelector('input[type="email"]')).not.toBeNull();
      // An anchor, never a cross-origin form: the Worker CSP sets form-action 'self'.
      expect(container.querySelector('form[action]')).toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

describe('SignupForm — registration flow', () => {
  it('sends registration and advances to code step', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'We sent a verification code');
      assertText(container, 'Use a different email');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows "account exists" error on 409 response', async () => {
    mockFetch(() => badRequest(409));
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'existing@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'An account with this email already exists');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('exchanges fresh signup token so stale cookie identity cannot win', async () => {
    sessionStorage.setItem('oz_session', 'tok-stale-a');
    let capturedHref=''; Object.defineProperty(window,'location',{value:{get href(){return capturedHref;},set href(v:string){capturedHref=v;},search:'',pathname:'/en/signup',origin:'https://kasir.mu'},writable:true});
    const authHeaders: string[] = [];
    mockFetch((url, init) => {
      if (url.includes('verify-otp')) return okJson({ token: 'tok-fresh-b' });
      if (url.includes('exchange-issue')) { authHeaders.push(String((init?.headers as Record<string,string>)?.Authorization)); return okJson({ code: 'code-b' }); }
      return okJson({ ok: true });
    });
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'b@example.com'); setPassword(container, 'Str0ngP@ss'); setConfirmPassword(container, 'Str0ngP@ss'); clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456'); clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      expect(authHeaders).toEqual(['Bearer tok-fresh-b']);
      expect(capturedHref).toContain('/en/account?code=code-b');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('stores session after successful verify', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      mockFetch((url) => {
        if (url.includes('verify-otp')) return okJson({ token: 'tok-signup-001' });
        return okJson({ ok: true });
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(sessionStorage.getItem('oz_session')).toBe('tok-signup-001');
      expect(sessionStorage.getItem('oz_email')).toBe('alice@example.com');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Resend OTP cooldown ─

describe('SignupForm — resend OTP cooldown', () => {
  it('shows countdown after OTP is sent', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      const resendBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Resend code',
      );
      expect(resendBtn).not.toBeNull();
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      assertText(container, 'Resend code in');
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
    const { container, root } = await renderSignupForm('id');
    try {
      setEmail(container, 'budi@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      const resendBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Kirim ulang kode',
      );
      expect(resendBtn).not.toBeNull();
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      assertText(container, 'Kirim ulang kode dalam');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('resend button reappears after cooldown expires', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Advance past the full 120s cooldown.
      await act(async () => {
        vi.advanceTimersByTime(121000);
      });
      // Resend button should be visible again.
      const resendBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Resend code',
      );
      expect(resendBtn).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Region selector ─

describe('SignupForm — region selector', () => {
  it('defaults to Global and persists selection to localStorage', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      // Open the dropdown.
      const regionBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      );
      expect(regionBtn).not.toBeNull();
      act(() => {
        regionBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Click Indonesia option.
      const idOption = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Indonesia',
      );
      expect(idOption).not.toBeNull();
      act(() => {
        idOption!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(localStorage.getItem('oz_region')).toBe('id');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('defaults to Indonesia on the id locale when no region is saved', async () => {
    const { container, root } = await renderSignupForm('id');
    try {
      const regionBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Indonesia',
      );
      expect(regionBtn).toBeDefined();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('saved global region wins over the id locale default', async () => {
    localStorage.setItem('oz_region', 'global');
    const { container, root } = await renderSignupForm('id');
    try {
      const regionBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      );
      expect(regionBtn).toBeDefined();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('reads saved region from localStorage on mount', async () => {
    localStorage.setItem('oz_region', 'id');
    const { container, root } = await renderSignupForm('en');
    try {
      assertText(container, 'Indonesia');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('persists region in localStorage after successful registration', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      // Select Indonesia.
      const regionBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      );
      act(() => {
        regionBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      const idOption = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Indonesia',
      );
      act(() => {
        idOption!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Register and verify.
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      mockFetch((url) => {
        if (url.includes('verify-otp')) return okJson({ token: 'tok-region-001' });
        return okJson({ ok: true });
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(localStorage.getItem('oz_region')).toBe('id');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Email validation ─

describe('SignupForm — email validation', () => {
  it('shows checkmark icon for valid email', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'valid@example.com');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      const checkmark = container.querySelector('[aria-label="Valid email"]');
      expect(checkmark).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('does not show checkmark for invalid email', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'not-an-email');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      const checkmark = container.querySelector('[aria-label="Valid email"]');
      expect(checkmark).toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('disables submit button for invalid email', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'bad');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      const btn = container.querySelector('button[type="submit"]') as HTMLButtonElement;
      expect(btn.disabled).toBe(true);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Not-configured state ─

describe('SignupForm — not-configured state', () => {
  it('shows not-configured notice when API URL is absent after mount', async () => {
    const env = import.meta.env as Record<string, unknown>;
    env.PUBLIC_LICENSE_API_URL = '';
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderSignupForm('en');
    try {
      assertText(container, 'This service is temporarily unavailable. Please try again later.');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('reveals the form when the config arrives after hydration', async () => {
    // Same late-arrival contract as the login form: hydrate first, get the URL
    // second, and the notice must yield to the form without a reload.
    const env = import.meta.env as Record<string, unknown>;
    env.PUBLIC_LICENSE_API_URL = '';
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderSignupForm('en');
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
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Back to email step ─

describe('SignupForm — navigation', () => {
  it('returns to form step on "Use a different email" click', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'We sent a verification code');
      clickButton(container, 'Use a different email');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      // Should be back at the form: Create account button visible.
      assertText(container, 'Create account');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Regression: input background colour ─
// Inputs use bg-surface, never brand-blue bg-primary (dda27e89).

describe('SignupForm — input field styling regression', () => {
  it('email input does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      const emailInput = container.querySelector('input[type="email"]') as HTMLInputElement | null;
      expect(emailInput, 'email input should be rendered').not.toBeNull();
      expect(emailInput!.className).not.toContain('bg-primary');
      expect(emailInput!.className).toContain('bg-surface');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('password input does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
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

// ── Open redirect guard ─
// Same-site ?next= only; parser-normalized //evil shapes must not pass.

describe('SignupForm — open redirect guard', () => {
  async function signupWithNext(search: string): Promise<string> {
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({ token: 'tok-next-001' });
      return okJson({ ok: true });
    });
    let capturedHref = '';
    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      value: {
        get href() { return capturedHref; },
        set href(v: string) { capturedHref = v; },
        search,
        pathname: '/en/signup',
        origin: 'https://kasir.mu',
      },
      writable: true,
    });
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      return capturedHref;
    } finally {
      act(() => root.unmount());
      container.remove();
      Object.defineProperty(window, 'location', { value: originalLocation, writable: true });
    }
  }

  it('blocks the backslash shape /\\evil.com and defaults to account page', async () => {
    expect(await signupWithNext('?next=/\\evil.com')).toBe('/en/account');
  });

  it('blocks the tab shape /<tab>/evil.com and defaults to account page', async () => {
    expect(await signupWithNext('?next=/\t/evil.com')).toBe('/en/account');
  });

  it('blocks protocol-relative //evil.com and defaults to account page', async () => {
    expect(await signupWithNext('?next=//evil.com')).toBe('/en/account');
  });

  it('allows same-site paths in ?next=, preserving the query string', async () => {
    expect(await signupWithNext('?next=/en/pricing%3Ftier%3Dpro')).toBe('/en/pricing?tier=pro');
  });
});

describe('SignupForm — funnel friction fixes', () => {
  it('normalizes email, names it on the code step, and uses mobile email attrs', async () => {
    const bodies: string[] = [];
    mockFetch((_url, init) => { bodies.push(String(init?.body ?? '')); return okJson({ ok: true }); });
    const { container, root } = await renderSignupForm('id');
    try {
      const email = container.querySelector('input[type="email"]') as HTMLInputElement;
      expect(email.getAttribute('inputmode')).toBe('email');
      expect(email.getAttribute('autocapitalize')).toBe('none');
      expect(email.className).toContain('text-base');
      setEmail(container, '  Toko@Contoh.COM ');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      expect(JSON.parse(bodies[0]).email).toBe('toko@contoh.com');
      expect(container.textContent).toContain('toko@contoh.com');
      expect(container.textContent).toContain('spam');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('clears a rejected code and refocuses the first box', async () => {
    mockFetch((url) => url.includes('verify-otp') ? badRequest(401) : okJson({ ok: true }));
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'a@b.co'); setPassword(container, 'Str0ngP@ss'); setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      const first = container.querySelector('#signup-otp-digit-0') as HTMLInputElement;
      expect(first.value).toBe('');
      expect(document.activeElement).toBe(first);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('region selector exposes listbox semantics', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      const btn = Array.from(container.querySelectorAll('button')).find((b) => b.getAttribute('aria-haspopup') === 'listbox');
      expect(btn).not.toBeNull();
      expect(btn?.getAttribute('aria-expanded')).toBe('false');
      act(() => { btn?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      expect(btn?.getAttribute('aria-expanded')).toBe('true');
      expect(container.querySelector('[role="listbox"]')).not.toBeNull();
      expect(container.querySelector('[role="option"][aria-selected="true"]')).not.toBeNull();
    } finally { act(() => root.unmount()); container.remove(); }
  });
});

describe('SignupForm — funnel leftovers', () => {
  it('Google entry preserves validated ?next= and bundle', async () => {
    const original = window.location.href;
    Object.defineProperty(window, 'location', {
      value: { href: original, search: '?next=/id/pricing&bundle=restaurant_starter', pathname: '/id/signup', origin: 'https://kasir.mu' },
      writable: true,
    });
    try {
      const { container, root } = await renderSignupForm('id');
      const link = container.querySelector('a[href*="/api/v1/web/oauth/google/start"]');
      const next = new URL(link?.getAttribute('href') ?? '').searchParams.get('next');
      expect(next).toBe('/id/pricing?bundle=restaurant_starter');
      act(() => root.unmount());
      container.remove();
    } finally {
      Object.defineProperty(window, 'location', { value: { href: original, search: '', pathname: '/en/signup' }, writable: true });
    }
  });

  it('invalid email shows the localized hint instead of silent disable', async () => {
    const { container, root } = await renderSignupForm('id');
    setEmail(container, 'bukan-email');
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
    expect(container.textContent).toContain('Masukkan alamat email yang valid.');
    const input = container.querySelector('input[type="email"]');
    expect(input?.getAttribute('aria-invalid')).toBe('true');
    act(() => root.unmount());
    container.remove();
  });

  it('unknown register server error is not appended verbatim', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    mockFetch(() => ({ ok: false, status: 500, json: async () => ({ error: 'tenant store melted qqq' }) }));
    const { container, root } = await renderSignupForm('id');
    setEmail(container, 'alice@example.com');
    setPassword(container, 'Str0ngP@ss');
    setConfirmPassword(container, 'Str0ngP@ss');
    clickSubmit(container);
    await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
    expect(container.textContent).toContain('sedang tidak tersedia');
    expect(container.querySelector('a[href="/id/contact"]')).not.toBeNull();
    expect(container.textContent).not.toContain('tenant store melted qqq');
    expect(warn.mock.calls.flat().join(' ')).toContain('tenant store melted qqq');
    warn.mockRestore();
    act(() => root.unmount());
    container.remove();
  });
});

describe('SignupForm — progress + region explainer', () => {
  it('shows two honest steps, aria-current moves details -> verify', async () => {
    mockFetch(() => okJson({ ok: true }));
    const { container, root } = await renderSignupForm('en');
    try {
      const steps = () => Array.from(container.querySelectorAll('ol[aria-label] > li'));
      expect(steps()).toHaveLength(2);
      expect(steps()[0].textContent).toContain('Account details');
      expect(steps()[0].getAttribute('aria-current')).toBe('step');
      expect(steps()[1].textContent).toContain('Verify email');
      expect(steps()[1].getAttribute('aria-current')).toBeNull();
      setEmail(container, 'a@b.co'); setPassword(container, 'Str0ngP@ss'); setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      expect(steps()).toHaveLength(2);
      expect(steps()[0].getAttribute('aria-current')).toBeNull();
      expect(steps()[1].getAttribute('aria-current')).toBe('step');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('region explainer states currency/provider consequence and updates on change', async () => {
    const { container, root } = await renderSignupForm('en');
    try {
      expect(container.textContent).toContain("Prices in US dollars (USD). Online checkout via Paddle isn't available yet.");
      const btn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Global');
      act(() => { btn!.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      const opt = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Indonesia');
      act(() => { opt!.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      expect(container.textContent).toContain('Prices in rupiah (Rp), paid via Midtrans.');
      expect(container.textContent).not.toContain("isn't available yet");
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('id locale defaults to the rupiah/Midtrans explainer with localized steps', async () => {
    const { container, root } = await renderSignupForm('id');
    try {
      expect(container.textContent).toContain('Harga dalam rupiah (Rp), dibayar via Midtrans.');
      const current = container.querySelector('li[aria-current="step"]');
      expect(current?.textContent).toContain('Detail akun');
    } finally { act(() => root.unmount()); container.remove(); }
  });
});

// ── Pre-hijack contract: first inbox proof clears the registered password,
// so signup must set it again from the verified session or the credential
// the visitor just chose silently stops working at next password login. ──

describe('SignupForm — set-password after verification', () => {
  it('sets the chosen password from the verified session before redirecting', async () => {
    const calls: string[] = [];
    let setPasswordInit: RequestInit | undefined;
    mockFetch((url, init) => {
      calls.push(url);
      if (url.includes('verify-otp')) return okJson({ token: 'tok-verified-001' });
      if (url.includes('set-password')) { setPasswordInit = init; return okJson({ status: 'ok' }); }
      return okJson({ ok: true });
    });
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      const setIdx = calls.findIndex((u) => u.includes('set-password'));
      const exchangeIdx = calls.findIndex((u) => u.includes('exchange-issue'));
      expect(setIdx).toBeGreaterThan(calls.findIndex((u) => u.includes('verify-otp')));
      if (exchangeIdx !== -1) expect(setIdx).toBeLessThan(exchangeIdx);
      expect((setPasswordInit?.headers as Record<string, string>)?.Authorization).toBe('Bearer tok-verified-001');
      expect(JSON.parse(String(setPasswordInit?.body))).toEqual({
        password: 'Str0ngP@ss',
        password_confirm: 'Str0ngP@ss',
      });
      expect(sessionStorage.getItem('oz_session')).toBe('tok-verified-001');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('on set-password failure keeps the verified session and offers retry or skip', async () => {
    let setAttempts = 0;
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({ token: 'tok-verified-002' });
      if (url.includes('set-password')) {
        setAttempts += 1;
        return setAttempts === 1 ? badRequest(500) : okJson({ status: 'ok' });
      }
      return okJson({ ok: true });
    });
    const { container, root } = await renderSignupForm('en');
    try {
      setEmail(container, 'alice@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      // Verified session survives; the password step is explicit, not silent.
      expect(sessionStorage.getItem('oz_session')).toBe('tok-verified-002');
      assertText(container, "Your email is verified, but we couldn't set your password.");
      assertText(container, 'Try again');
      assertText(container, 'Continue without a password');
      clickButton(container, 'Try again');
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      expect(setAttempts).toBe(2);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('set-password failure step is localized in id', async () => {
    mockFetch((url) => {
      if (url.includes('verify-otp')) return okJson({ token: 'tok-verified-003' });
      if (url.includes('set-password')) return badRequest(500);
      return okJson({ ok: true });
    });
    const { container, root } = await renderSignupForm('id');
    try {
      setEmail(container, 'budi@example.com');
      setPassword(container, 'Str0ngP@ss');
      setConfirmPassword(container, 'Str0ngP@ss');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
      setCode(container, '123456');
      clickSubmit(container);
      await act(async () => { await new Promise((r) => setTimeout(r, 30)); });
      assertText(container, 'Email Anda sudah terverifikasi, tetapi kata sandi belum dapat diatur.');
      assertText(container, 'Coba lagi');
      assertText(container, 'Lanjut tanpa kata sandi');
    } finally { act(() => root.unmount()); container.remove(); }
  });
});
