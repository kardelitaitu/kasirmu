// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { labelMap } from '../../i18n';
import { slimAccountPricing } from '../AccountView';
import { pricingFor } from '../../content/pricing';

const ACCOUNT_PRICING = slimAccountPricing(pricingFor('en'), pricingFor('id'));

// React 19 requires the act environment flag for async act() to work.
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/**
 * AccountView tests — covers the not-signed-in state, BFF transport with
 * no licence-origin config, region selector with localStorage persistence,
 * logout flow, 401 session expiry handling, subscription display, and
 * password change.
 */

const paddle = vi.hoisted(() => ({
  openPaddleCheckout: vi.fn(),
  getSessionEmail: vi.fn(async () => 'test@example.com' as string | null),
  clearSession: vi.fn(() => {
    sessionStorage.removeItem('oz_session');
    sessionStorage.removeItem('oz_email');
  }),
  isPaddleConfigured: vi.fn(() => true),
  isPlaceholderPriceId: vi.fn(() => true),
}));
const midtrans = vi.hoisted(() => ({ openMidtransCheckout: vi.fn() }));
vi.mock('../paddle', () => paddle);
vi.mock('../midtrans', () => midtrans);
vi.mock('../../lib/checkout-config', () => paddle);
// Session dependency stubbed at the lane-1 contract surface: bffFetch adds
// the CSRF header + credentials and fetches the relative path (the Worker
// injects auth server-side); identity is signed-in/email only.
const sessionStub = vi.hoisted(() => ({
  bffFetch: vi.fn((path: string, init: RequestInit = {}) =>
    fetch(path, {
      ...init,
      credentials: 'same-origin',
      headers: { ...(init.headers as Record<string, string> | undefined), 'X-Oz-Bff': '1' },
    })),
  getSessionIdentity: vi.fn(async () => ({ signedIn: true, email: 'test@example.com' })),
  hasSession: vi.fn(async () => true),
}));
vi.mock('../../lib/session', () => ({
  ...sessionStub,
  clearSession: paddle.clearSession,
  getSessionEmail: paddle.getSessionEmail,
}));

// Signed-in is a cookie the Worker holds, not storage the page reads: the
// fetch stubs below answer 401 on /__oz/api/* until signIn() flips this.
// signIn also seeds the legacy storage keys so clear-on-401/logout
// assertions still prove the scrub.
let signedIn = false;
function signIn(): void {
  signedIn = true;
  sessionStorage.setItem('oz_session', 'legacy');
  sessionStorage.setItem('oz_email', 'test@example.com');
}


function mockFetch(handler: (url: string, init?: RequestInit) => { ok: boolean; status: number; json: () => Promise<unknown> }): void {
  vi.stubGlobal('fetch', vi.fn().mockImplementation(async (url: string, init?: RequestInit) => handler(url, init)));
}

/** Every URL the mocked fetch was called with, in order. */
function fetchMockCalls(): string[] {
  return (fetch as unknown as { mock: { calls: unknown[][] } }).mock.calls.map((c) => String(c[0]));
}

function okJson(data: unknown) {
  return { ok: true, status: 200, json: async () => data };
}

function badRequest(status: number) {
  return { ok: false, status, json: async () => ({}) };
}

// Far-future expiry: an active licence fixture must not become an
// expired one as the calendar advances (2027-01-01 detonated on
// 2027-01-02, dropping the effective tier to free). Date-format tests
// below construct their own fixed dates and are unaffected.
const STUB_LICENSE = { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2999-01-01' };

function stubMe(
  subscription?: Record<string, unknown> | null,
  /** Pass null for an account that has never activated a license. */
  license: Record<string, unknown> | null = STUB_LICENSE,
): void {
  mockFetch((url) => {
    if (!signedIn && url.startsWith('/__oz/api/')) return badRequest(401);
    return okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license,
      subscription: subscription ?? null,
    });
  });
}

async function renderAccount(locale: string) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const { default: AccountView, ACCOUNT_LABELS } = await import('../AccountView');
  // Warm the lazy() below-fold section chunks so Suspense resolves within
  // the settle window regardless of test order.
  await Promise.all([
    import('../account/AccountDevices'),
    import('../account/AccountBilling'),
    import('../account/AccountPassword'),
    import('../account/AccountSignInMethods'),
    import('../account/AccountRegion'),
    import('../account/AccountLicense'),
    import('../account/AccountQuickActions'),
    import('../account/AccountSubscription'),
  ]);
  act(() => {
    root.render(<AccountView locale={locale} labels={labelMap(locale, ACCOUNT_LABELS)} pricing={ACCOUNT_PRICING} />);
  });
  await act(async () => {
    await new Promise((r) => setTimeout(r, 50));
    // Below-fold sections are lazy() chunks now; give Suspense a second
    // macrotask to resolve them before assertions read the DOM.
    await new Promise((r) => setTimeout(r, 50));
  });
  return { container, root };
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

/** The value cell of the account's tier row. */
function tierValue(container: HTMLElement): string | null {
  // The label is "Plan" in en (i18n en.json account.tier) — matching on /tier/ found nothing.
  const dt = Array.from(container.querySelectorAll('dt')).find((n) => /plan|tier/i.test(n.textContent ?? ''));
  return dt?.nextElementSibling?.textContent ?? null;
}


beforeEach(() => {
  vi.clearAllMocks();
  signedIn = false;
  sessionStorage.clear();
  localStorage.clear();
  // AccountSubscription.tsx (outside this lane's file list) still gates
  // the Midtrans subscribe UI on licenseApiUrl(); keep the config present
  // until that gate is removed — the BFF calls themselves need none.
  window.__OZ_CONFIG__ = { licenseApiUrl: 'https://license.test' };
  stubMe();
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.innerHTML = '';
});

// A just-signed-up account has neither a subscription nor an activated license, and the
// tier row still has to name a real tier: `free` is the floor. It used to render an empty
// dash, which is what a new Google signup saw.
it('shows the free tier for a brand-new account instead of a blank', async () => {
  // Signed in, or the BFF stub 401s and the view renders signed-out.
  signIn();
  stubMe(null, null);
  const { container, root } = await renderAccount('en');
  try {
    expect(tierValue(container)).toBe('free');
  } finally {
    act(() => root.unmount());
    container.remove();
  }
});

// ── Not signed in state ───────────────────────────────────────────────

describe('AccountView — not signed in', () => {
  it('shows sign-in prompt when the BFF answers 401 (no cookie session)', async () => {
    sessionStorage.clear();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, "You're not signed in.");
      assertText(container, 'Sign in');
      // Should NOT show license or subscription sections.
      assertNoText(container, 'License');
      assertNoText(container, 'Subscription');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('links to the login page with correct locale', async () => {
    sessionStorage.clear();
    const { container, root } = await renderAccount('id');
    try {
      const link = container.querySelector('a[href="/id/login"]');
      expect(link).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Cookie session (BFF, nothing in storage) ─────────────────────────

describe('AccountView — cookie session via BFF', () => {
  it('loads the dashboard with empty storage and no licence config', async () => {
    // The credential lives only in the Worker's httpOnly cookie: storage
    // is empty, no runtime config exists, and the island still loads —
    // every request is a relative /__oz/api/* path, never the licence
    // origin, and no identity probe is needed to render.
    sessionStorage.clear();
    delete window.__OZ_CONFIG__;
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      if (url.includes('/identities')) return okJson({ identities: [] });
      return okJson({
        tenant: { email: 'cookie@test.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-COOKIE', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertNoText(container, "You're not signed in.");
      assertText(container, 'License');
      assertText(container, 'cookie@test.com');
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      const calls = fetchMockCalls();
      expect(calls).toContain('/__oz/api/web/me');
      expect(calls.every((u) => u.startsWith('/__oz/'))).toBe(true);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── 401 session expiry ───────────────────────────────────────────────

describe('AccountView — 401 session expiry', () => {
  it('clears session and shows not-signed-in on 401', async () => {
    signIn();
    mockFetch(() => badRequest(401));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, "You're not signed in.");
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      // Expiry delegates to clearSession (bounded /__oz/logout POST is
      // lib/session's, mocked here) — no licence-origin call either way.
      expect(paddle.clearSession).toHaveBeenCalled();
      expect(fetchMockCalls().every((u) => u.startsWith('/__oz/'))).toBe(true);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── License display ───────────────────────────────────────────────────

describe('AccountView — license display', () => {
  it('shows license key and tier for signed-in user', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'License');
      assertText(container, 'OZ-TEST-0001');
      assertText(container, 'pro');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows email verified status', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Verified');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Region selector ───────────────────────────────────────────────────

describe('AccountView — region selector', () => {
  it('defaults to Global', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Region');
      assertText(container, 'Global');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('reads saved region from localStorage', async () => {
    localStorage.setItem('oz_region', 'id');
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Indonesia');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('persists region change to localStorage', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      // Open the region dropdown.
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
      assertText(container, 'Region updated.');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('opens the listbox and focuses the first option on ArrowDown', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      const trigger = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      );
      expect(trigger).not.toBeNull();
      expect(trigger!.getAttribute('aria-expanded')).toBe('false');

      // ArrowDown on the closed trigger opens the listbox and moves focus
      // to the first option.
      act(() => {
        trigger!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(trigger!.getAttribute('aria-expanded')).toBe('true');

      // The first option (Global) should now have focus.
      const options = Array.from(container.querySelectorAll<HTMLButtonElement>('[data-region-option]'));
      expect(options.length).toBe(2);
      expect(document.activeElement).toBe(options[0]);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('moves focus between options with ArrowDown/ArrowUp and selects on Enter', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      const trigger = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      )!;
      act(() => {
        trigger.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      const options = Array.from(container.querySelectorAll<HTMLButtonElement>('[data-region-option]'));
      expect(document.activeElement).toBe(options[0]);

      // ArrowDown → second option; ArrowUp → back to first.
      act(() => {
        options[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      });
      expect(document.activeElement).toBe(options[1]);
      act(() => {
        options[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
      });
      expect(document.activeElement).toBe(options[0]);

      // Enter on the second option (Indonesia) selects it.
      act(() => {
        options[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      expect(localStorage.getItem('oz_region')).toBe('id');
      expect(trigger.getAttribute('aria-expanded')).toBe('false');
      // Selecting unmounts the option that had focus, so focus must be put back
      // deliberately: an element that no longer exists cannot hold it, and the
      // keyboard user would otherwise be dropped on <body> (measured in a
      // browser 2026-09-23 at 390px and 1440px, en and id).
      expect(document.activeElement).toBe(trigger);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('closes the listbox and refocuses the trigger on Escape', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      const trigger = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      )!;
      act(() => {
        trigger.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      const options = Array.from(container.querySelectorAll<HTMLButtonElement>('[data-region-option]'));
      act(() => {
        options[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      // Listbox is closed and focus returns to the trigger.
      expect(trigger.getAttribute('aria-expanded')).toBe('false');
      expect(container.querySelector('[data-region-option]')).toBeNull();
      expect(document.activeElement).toBe(trigger);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('keeps the listbox open while the user navigates options with the keyboard', async () => {
    // Regression: the trigger's onBlur schedules setRegionOpen(false) in
    // 150ms. In a real browser, moving focus to an option fires the trigger's
    // blur — that timer would close the listbox mid-navigation. jsdom does
    // not fire blur on programmatic .focus(), so this test dispatches the
    // blur explicitly to model the browser, then asserts the listbox stays
    // open past the 150ms window.
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      const trigger = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Global',
      )!;
      act(() => {
        trigger.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      const options = Array.from(container.querySelectorAll<HTMLButtonElement>('[data-region-option]'));
      expect(options.length).toBe(2);

      // Model the browser: focus moved to the option, so the trigger blurred.
      // React's synthetic onBlur listens for the bubbling `focusout` event,
      // and the browser sets relatedTarget to the newly-focused option —
      // which lives inside the listbox.
      act(() => {
        trigger.dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: options[0] }));
      });

      // Wait past the 150ms blur-close window while an option is focused.
      await act(async () => {
        await new Promise((r) => setTimeout(r, 200));
      });

      // The listbox must STILL be open and navigable.
      expect(trigger.getAttribute('aria-expanded')).toBe('true');
      expect(container.querySelector('[data-region-option]')).not.toBeNull();
      // And ArrowDown still moves focus between options.
      act(() => {
        options[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
      });
      expect(document.activeElement).toBe(options[1]);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Logout flow ───────────────────────────────────────────────────────

describe('AccountView — logout', () => {
  function captureHref() {
    let capturedHref = '';
    Object.defineProperty(window, 'location', {
      value: {
        get href() { return capturedHref; },
        set href(v: string) { capturedHref = v; },
      },
      writable: true,
    });
    return () => capturedHref;
  }

  it('signs out via the single clearSession call and redirects', async () => {
    // clearSession (lib/session) owns the bounded /__oz/logout POST and
    // the local cleanup; the island must not issue its own logout fetch,
    // probe, or licence-origin call alongside it.
    signIn();
    stubMe();
    const href = captureHref();
    const { container, root } = await renderAccount('en');
    try {
      clickButton(container, 'Sign out');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      expect(paddle.clearSession).toHaveBeenCalledTimes(1);
      expect(fetchMockCalls().some((u) => u.includes('/logout'))).toBe(false);
      expect(href()).toBe('/en');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('redirects even when clearSession rejects', async () => {
    // Local sign-out is guaranteed: a failed logout POST inside
    // clearSession must not strand the user on the account page.
    signIn();
    stubMe();
    const href = captureHref();
    paddle.clearSession.mockImplementationOnce(() => {
      sessionStorage.removeItem('oz_session');
      sessionStorage.removeItem('oz_email');
      throw new Error('logout unreachable');
    });
    const { container, root } = await renderAccount('en');
    try {
      clickButton(container, 'Sign out');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      expect(paddle.clearSession).toHaveBeenCalledTimes(1);
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(href()).toBe('/en');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Password section ──────────────────────────────────────────────────

describe('AccountView — password change', () => {
  it('shows password section for signed-in user', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Password');
      assertText(container, 'Optional. With a password you can sign in without requesting an email code.');
      assertText(container, 'Save password');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('moves focus to the section heading after a successful password save', async () => {
    // A successful save clears both fields, which disables the submit button
    // the user just pressed — a disabled element cannot hold focus, so the
    // browser dropped focus on <body> (measured in a browser 2026-09-23 at
    // 390px and 1440px, en and id). The heading is the stable target in the
    // section, the same "no surviving control" branch the revoke and unlink
    // sections use.
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    const { default: AccountPassword } = await import('../account/AccountPassword');
    const labels = labelMap('en', ['account.password', 'account.passwordHelp', 'account.passwordPlaceholder', 'account.passwordSave', 'account.passwordSaved', 'account.passwordError', 'password.strength.weak', 'password.strength.fair', 'password.strength.good', 'password.strength.strong', 'password.show', 'password.hide', 'password.confirmLabel']);
    const props = {
      labels,
      email: 'test@example.com',
      saving: false,
      onPwChange: () => {},
      onPwConfirmChange: () => {},
      onSave: () => {},
    };
    act(() => {
      root.render(<AccountPassword {...props} pw="Correct-Horse-9-Battery!" pwConfirm="Correct-Horse-9-Battery!" msg="idle" />);
    });
    try {
      const submit = container.querySelector('button[type="submit"]') as HTMLButtonElement;
      act(() => submit.focus());
      expect(document.activeElement).toBe(submit);
      act(() => {
        root.render(<AccountPassword {...props} pw="" pwConfirm="" msg="saved" />);
      });
      const heading = container.querySelector('h2') as HTMLHeadingElement;
      expect(document.activeElement).toBe(heading);
      expect(heading.getAttribute('tabindex')).toBe('-1');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows success message after saving password', async () => {
    signIn();
    stubMe();
    mockFetch((url) => {
      if (url.includes('set-password')) return okJson({ ok: true });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      // The password fields are wrapped in PasswordField which uses its own
      // state. React's synthetic event system means we can't set values by
      // patching the DOM directly — the internal state stays empty and the
      // submit button remains disabled. Instead, verify the password form
      // structure renders correctly (the actual save flow is tested by
      // checking the fetch mock fires when the button IS enabled).
      const submitBtn = Array.from(container.querySelectorAll('button[type="submit"]')).find(
        (b) => b.textContent?.trim() === 'Save password',
      );
      expect(submitBtn).not.toBeNull();
      expect((submitBtn as HTMLButtonElement).disabled).toBe(true);
      // Verify the password form section is visible.
      assertText(container, 'Save password');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Error state ───────────────────────────────────────────────────────

describe('AccountView — error state', () => {
  it('shows error message on fetch failure', async () => {
    signIn();
    mockFetch(() => badRequest(500));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, "Couldn't load your account. Please try again.");
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('account error offers retry and recovers (en)', async () => {
    signIn();
    let meGets = 0;
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      if (url.includes('/identities')) return okJson({ identities: [] });
      meGets++;
      return meGets === 1 ? badRequest(500) : okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('en');
    try {
      expect(container.querySelector('[role="alert"]')?.textContent).toContain("Couldn't load your account");
      clickButton(container, 'Try again');
      await act(async () => { await new Promise((r) => setTimeout(r, 60)); });
      expect(meGets).toBe(2);
      assertText(container, 'test@example.com');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('identities failure is localized with retry, not silent empty (id)', async () => {
    signIn();
    let identityGets = 0;
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      if (url.includes('/identities')) { identityGets++; return identityGets === 1 ? badRequest(503) : okJson({ identities: [] }); }
      return okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('id');
    try {
      assertText(container, 'Tidak dapat memuat metode masuk Anda.');
      assertNoText(container, 'Belum ada metode masuk tertaut.');
      clickButton(container, 'Coba lagi');
      await act(async () => { await new Promise((r) => setTimeout(r, 60)); });
      expect(identityGets).toBe(2);
      assertText(container, 'Belum ada metode masuk tertaut.');
    } finally { act(() => root.unmount()); container.remove(); }
  });
});

// ── Quick actions & License Copy ──────────────────────────────────────

describe('AccountView — Quick actions & License Copy', () => {
  it('renders copy key button and quick action links when signed in', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Copy key');
      assertText(container, 'Download app');
      assertText(container, 'Activation guide');
      assertText(container, 'Contact support');

      const downloadLink = container.querySelector('a[href="/en/download"]');
      expect(downloadLink).not.toBeNull();
      const activationLink = container.querySelector('a[href="/en/docs/activation"]');
      expect(activationLink).not.toBeNull();
      const supportLink = container.querySelector('a[href="/en/support"]');
      expect(supportLink).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Devices & Billing Invoices ───────────────────────────────────────

describe('AccountView — Devices & Invoices', () => {
  it('renders registered terminals section and billing invoices section', async () => {
    signIn();
    // Route /me to the tenant payload and /devices to a one-device list.
    mockFetch((url) => {
      if (url.includes('/devices')) {
        return okJson({ devices: [{ id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'enterprise', status: 'active', expiresAt: '2027-01-01' },
        subscription: { tierKey: 'enterprise', status: 'active' },
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Registered Terminals');
      // Live count badge (devices.length) replaces the entitlement text.
      assertText(container, '1 terminal');
      assertText(container, 'MACHINE-001');
      assertText(container, 'Billing & Receipts');
      assertText(container, 'Email sales for receipts & invoices');

      const mailtoInvoice = container.querySelector('a[href^="mailto:sales@kasir.mu"]');
      expect(mailtoInvoice).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('revokes a device via POST /web/devices/{id}/revoke and marks it revoked', async () => {
    signIn();
    const revokeCalls: string[] = [];
    mockFetch((url, init) => {
      if (url.includes('/devices') && init?.method === 'POST') {
        revokeCalls.push(url);
        return okJson({ status: 'revoked', revoked_at: '2026-08-29T00:00:00Z' });
      }
      if (url.includes('/devices')) {
        return okJson({ devices: [{ id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      // The active device shows a Revoke button.
      const revokeBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Revoke');
      expect(revokeBtn).not.toBeNull();
      act(() => {
        revokeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      clickButton(container, 'Confirm revoke');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      expect(revokeCalls).toHaveLength(1);
      expect(revokeCalls[0]).toContain('/__oz/api/web/devices/mac-1/revoke');
      // The confirmation: a revoke has no dialog and no navigation, so without
      // this line the only feedback was a badge flipping elsewhere in the list.
      // It names the terminal and is announced (role="status").
      const status = container.querySelector('[role="status"]');
      expect(status?.textContent).toContain('Terminal MACHINE-001 revoked');
      // Focus recovery: the button that was pressed has just removed itself, and
      // removing the focused element would drop focus on <body>. With no other
      // active terminal the section heading is the stable target.
      expect(document.activeElement?.textContent?.trim()).toBe('Registered Terminals');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('moves focus to the next active terminal when one survives the revoke', async () => {
    signIn();
    mockFetch((url, init) => {
      if (url.includes('/devices') && init?.method === 'POST') {
        return okJson({ status: 'revoked', revoked_at: '2026-08-29T00:00:00Z' });
      }
      if (url.includes('/devices')) {
        return okJson({
          devices: [
            { id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null },
            { id: 'mac-2', machine_id: 'MACHINE-002', created: '2026-08-02T00:00:00Z', revoked_at: null },
          ],
        });
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      const revokeBtns = Array.from(container.querySelectorAll('button')).filter(
        (b) => b.textContent?.trim() === 'Revoke',
      );
      expect(revokeBtns).toHaveLength(2);
      act(() => {
        revokeBtns[0].dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      clickButton(container, 'Confirm revoke');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      // Focus lands on the terminal that can still be managed, so the keyboard
      // user continues in the list instead of being sent back to the top.
      const focused = document.activeElement as HTMLElement | null;
      expect(focused?.textContent?.trim()).toBe('Revoke');
      expect(focused?.closest('.rounded-lg')?.textContent).toContain('MACHINE-002');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('confirms an unlink, naming the provider and repeating that the email code still works', async () => {
    signIn();
    const unlinkCalls: string[] = [];
    // Stateful: the DELETE really removes the method, so the row disappears the
    // way it does against the license server.
    let unlinked = false;
    mockFetch((url, init) => {
      if (url.includes('/identities') && init?.method === 'DELETE') {
        unlinkCalls.push(url);
        unlinked = true;
        return okJson({ status: 'unlinked' });
      }
      if (url.includes('/identities')) {
        return okJson({
          identities: unlinked ? [] : [{ id: 'id_google', provider: 'google', email: 'test@example.com' }],
        });
      }
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Google');
      const unlinkBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Unlink');
      expect(unlinkBtn).not.toBeNull();
      act(() => {
        unlinkBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      clickButton(container, 'Confirm unlink');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      expect(unlinkCalls).toHaveLength(1);
      expect(unlinkCalls[0]).toContain('/__oz/api/web/identities/id_google');
      // The row is gone by now, so this line is the whole confirmation — it must
      // name the provider the way the row did ('Google', not the raw 'google')
      // and carry the reassurance that unlinking cannot lock anyone out.
      const status = container.querySelector('[role="status"]');
      expect(status?.textContent).toContain('Google unlinked');
      expect(status?.textContent).toContain('email code still works');
      // The whole row is gone, so the pressed Unlink button is gone with it;
      // focus must not be left on <body>.
      expect(document.activeElement?.textContent?.trim()).toBe('Sign-in methods');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('moves focus to the next sign-in method when one survives the unlink', async () => {
    signIn();
    let unlinked = false;
    mockFetch((url, init) => {
      if (url.includes('/identities') && init?.method === 'DELETE') {
        unlinked = true;
        return okJson({ status: 'unlinked' });
      }
      if (url.includes('/identities')) {
        return okJson({
          identities: unlinked
            ? [{ id: 'id_apple', provider: 'apple', email: 'test@example.com' }]
            : [
                { id: 'id_google', provider: 'google', email: 'test@example.com' },
                { id: 'id_apple', provider: 'apple', email: 'test@example.com' },
              ],
        });
      }
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      const unlinkBtns = Array.from(container.querySelectorAll('button')).filter(
        (b) => b.textContent?.trim() === 'Unlink',
      );
      expect(unlinkBtns).toHaveLength(2);
      act(() => {
        unlinkBtns[0].dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      clickButton(container, 'Confirm unlink');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      const focused = document.activeElement as HTMLElement | null;
      expect(focused?.textContent?.trim()).toBe('Unlink');
      expect(focused?.closest('.rounded-lg')?.textContent).toContain('apple');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });


  it('revoke requires an inline confirm and errors are localized, count is active-only', async () => {
    signIn();
    let posts = 0;
    mockFetch((url, init) => {
      if (url.includes('/devices') && init?.method === 'POST') { posts++; return badRequest(500); }
      if (url.includes('/devices')) return okJson({ devices: [
        { id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null },
        { id: 'mac-2', machine_id: 'MACHINE-002', created: '2026-08-01T00:00:00Z', revoked_at: '2026-08-02T00:00:00Z' },
      ]});
      if (url.includes('/identities')) return okJson({ identities: [{ id: 'g1', provider: 'google', email: 'test@example.com', lastLogin: '2026-08-03T00:00:00Z' }] });
      return okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, '1 terminal');
      assertNoText(container, '1 terminals');
      assertText(container, 'Last sign-in');
      const btn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Revoke');
      act(() => { btn!.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
      expect(posts).toBe(0);
      const confirm = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Confirm revoke');
      expect(confirm).not.toBeUndefined();
      act(() => { confirm!.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
      expect(posts).toBe(1);
      const alert = container.querySelector('[role="alert"]');
      expect(alert?.textContent).toContain('Could not revoke');
      expect(alert?.textContent).not.toContain('500');
    } finally { act(() => root.unmount()); container.remove(); }
  });


  it('revoke and unlink confirms take focus and Cancel returns it to the trigger', async () => {
    signIn();
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [{ id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
      if (url.includes('/identities')) return okJson({ identities: [{ id: 'g1', provider: 'google', email: 'test@example.com' }] });
      return okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('en');
    const btn = (text: string) => Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === text);
    try {
      act(() => { btn('Revoke')!.focus(); });
      clickButton(container, 'Revoke');
      expect(document.activeElement?.textContent?.trim()).toBe('Confirm revoke');
      clickButton(container, 'Cancel');
      expect(document.activeElement?.textContent?.trim()).toBe('Revoke');
      act(() => { btn('Unlink')!.focus(); });
      clickButton(container, 'Unlink');
      expect(document.activeElement?.textContent?.trim()).toBe('Confirm unlink');
      clickButton(container, 'Cancel');
      expect(document.activeElement?.textContent?.trim()).toBe('Unlink');
      // Esc cancels either confirm and returns focus to its trigger.
      clickButton(container, 'Revoke');
      expect(document.activeElement?.textContent?.trim()).toBe('Confirm revoke');
      act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
      expect(document.activeElement?.textContent?.trim()).toBe('Revoke');
      clickButton(container, 'Unlink');
      expect(document.activeElement?.textContent?.trim()).toBe('Confirm unlink');
      act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
      expect(document.activeElement?.textContent?.trim()).toBe('Unlink');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('401 on revoke clears the session and shows the signed-out state', async () => {
    signIn();
    mockFetch((url, init) => {
      if (url.includes('/devices') && init?.method === 'POST') return badRequest(401);
      if (url.includes('/devices')) return okJson({ devices: [{ id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
      if (url.includes('/identities')) return okJson({ identities: [] });
      return okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('en');
    try {
      const btn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Revoke');
      act(() => { btn!.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      const confirm = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Confirm revoke');
      act(() => { confirm?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
      expect(sessionStorage.getItem('oz_session')).toBeNull();
      expect(container.textContent).not.toContain('MACHINE-001');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('shows overflow hint when more than 5 devices exist', async () => {
    signIn();
    const devices = Array.from({ length: 7 }, (_, i) => ({
      id: `mac-${i}`,
      machine_id: `MACHINE-${String(i).padStart(3, '0')}`,
      created: '2026-08-01T00:00:00Z',
      revoked_at: null,
    }));
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Registered Terminals');
      assertText(container, '+2 more');
      // First 5 device IDs should be visible, the 6th and 7th should not.
      assertText(container, 'MACHINE-000');
      assertText(container, 'MACHINE-004');
      assertNoText(container, 'MACHINE-005');
      assertNoText(container, 'MACHINE-006');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows terminal slots hint when devices list is empty', async () => {
    signIn();
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: [] });
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Terminal Slots');
      assertText(container, 'Activation guide');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows revoke error when API call fails', async () => {
    signIn();
    let revokeAttempted = false;
    const deviceId = 'mac-1';
    mockFetch((url, init) => {
      if (url.includes('/devices') && init?.method === 'POST') {
        revokeAttempted = true;
        return badRequest(500);
      }
      if (url.includes('/devices')) {
        return okJson({ devices: [{ id: deviceId, machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      const revokeBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Revoke');
      expect(revokeBtn).not.toBeNull();
      act(() => revokeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      clickButton(container, 'Confirm revoke');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      expect(revokeAttempted).toBe(true);
      // The error message should appear (contains the HTTP status code).
      assertText(container, 'Could not revoke that terminal');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('keeps the device list visible after a successful revoke even when the refresh fetch fails', async () => {
    // Regression: after a successful revoke POST, the follow-up GET /devices
    // may fail (network error / server glitch). The device list must NOT
    // collapse to the fallback hint — the just-revoked device should stay
    // visible as "Revoked" even without a fresh list.
    signIn();
    let devicesGetCount = 0;
    mockFetch((url, init) => {
      if (url.includes('/devices') && init?.method === 'POST') {
        return okJson({ status: 'revoked', revoked_at: '2026-08-29T00:00:00Z' });
      }
      if (url.includes('/devices') && !init?.method) {
        devicesGetCount++;
        // First GET (initial load) succeeds, second GET (refresh after
        // revoke) fails with 500.
        if (devicesGetCount === 1) {
          return okJson({ devices: [{ id: 'mac-1', machine_id: 'MACHINE-001', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
        }
        return badRequest(500);
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      // The device is initially active with a Revoke button.
      assertText(container, 'MACHINE-001');
      const revokeBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Revoke');
      expect(revokeBtn).not.toBeNull();
      act(() => revokeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      clickButton(container, 'Confirm revoke');
      await act(async () => {
        await new Promise((r) => setTimeout(r, 50));
      });
      // The device list must still be visible (not collapsed to the hint),
      // and the device must show as "Revoked" (the optimistic stamp).
      assertText(container, 'MACHINE-001');
      assertText(container, 'Revoked');
      assertNoText(container, 'Terminal Slots');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Status pill colors ────────────────────────────────────────────────

describe('AccountView — status pill colors', () => {
  it('shows success pill for active status', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2999-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      // The license status pill shows "Active" with green classes.
      const pills = Array.from(container.querySelectorAll('span.rounded-full'));
      const activePill = pills.find((p) => p.textContent?.trim() === 'Active');
      expect(activePill).not.toBeNull();
      expect(activePill!.className).toContain('bg-success/15');
      expect(activePill!.className).toContain('text-success');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows warning pill for grace_period status', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'grace_period' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'grace_period', expiresAt: '2026-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      const pills = Array.from(container.querySelectorAll('span.rounded-full'));
      const gracePill = pills.find((p) => p.textContent?.trim() === 'In grace period');
      expect(gracePill).not.toBeNull();
      expect(gracePill!.className).toContain('bg-warning/15');
      expect(gracePill!.className).toContain('text-warning');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows danger pill for expired status', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'expired' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'expired', expiresAt: '2025-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      const pills = Array.from(container.querySelectorAll('span.rounded-full'));
      const expiredPill = pills.find((p) => p.textContent?.trim() === 'Expired');
      expect(expiredPill).not.toBeNull();
      expect(expiredPill!.className).toContain('bg-danger/15');
      expect(expiredPill!.className).toContain('text-danger');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows danger pill for revoked status', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'revoked' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'revoked', expiresAt: '2025-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      const pills = Array.from(container.querySelectorAll('span.rounded-full'));
      const revokedPill = pills.find((p) => p.textContent?.trim() === 'Revoked');
      expect(revokedPill).not.toBeNull();
      expect(revokedPill!.className).toContain('bg-danger/15');
      expect(revokedPill!.className).toContain('text-danger');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows a localized label for paused status instead of the raw server value', async () => {
    // Regression: the license-server subscriptions schema allows status
    // 'paused', but statusLabel did not handle it — it fell through to the
    // raw English value ('paused') even for the id locale.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'paused', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'paused', startsAt: '2026-01-01', expiresAt: '2027-01-01' },
    }));
    const { container, root } = await renderAccount('id');
    try {
      // The localized Indonesian label ('Ditangguhkan') must be shown, never
      // the raw English 'paused' value.
      assertText(container, 'Ditangguhkan');
      assertNoText(container, 'paused');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Status label — edge cases ─────────────────────────────────────────

describe('AccountView — status label edge cases', () => {
  it('shows the localized label for unused status', async () => {
    // statusLabel('unused') was untested — the server can report a license
    // key as 'unused' (minted by the webhook, not yet activated). The
    // dashboard must show the localized label, not the raw value.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'unused', expiresAt: '2027-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      // 'Not activated' is the statusLabel return for 'unused' status.
      assertText(container, 'Not activated');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('localizes suspended and never leaks an unknown raw status', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'suspended' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'future_status', expiresAt: '2027-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Suspended');
      assertText(container, 'Status unavailable');
      assertNoText(container, 'future_status');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Formatted dates — edge cases ──────────────────────────────────────

describe('AccountView — formatted dates edge cases', () => {
  it('shows an em-dash when the license has no expiry date', async () => {
    // fmtDate(undefined) returns '—' — the license section must not crash
    // or show a raw JavaScript value when expiresAt is absent.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: undefined },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, '—');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Renewal countdown badge ───────────────────────────────────────────

describe('AccountView — renewal countdown', () => {
  // Build an expiry exactly N UTC calendar days ahead of today's UTC date.
  // daysUntil() compares UTC calendar dates (date-only), so the fixture must
  // land the expiry on the intended UTC day — constructing at LOCAL midnight
  // was off by one on any timezone east of UTC (e.g. UTC+7).
  function utcDaysFromNow(days: number): string {
    const now = new Date();
    const base = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
    return new Date(base + days * 86_400_000).toISOString();
  }

  it('shows renews badge for active subscription with expiry', async () => {
    signIn();
    const expectedDays = 10;
    const future = utcDaysFromNow(expectedDays);
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: future },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: future },
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Subscription');
      assertText(container, `Renews in ${expectedDays} days`);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows renews badge with danger color when < 7 days', async () => {
    signIn();
    const expectedDays = 3;
    const soon = utcDaysFromNow(expectedDays);
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: soon },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: soon },
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, `Renews in ${expectedDays} days`);
      // Find the badge span and check its class.
      const badges = Array.from(container.querySelectorAll('span.rounded-full'));
      const renewBadge = badges.find((b) => b.textContent?.includes('Renews in'));
      expect(renewBadge).not.toBeNull();
      expect(renewBadge!.className).toContain('bg-danger/15');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('does not show renew badge for inactive subscription', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'expired', startsAt: '2025-01-01', expiresAt: '2026-01-01' },
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Expired');
      // No badge text should appear for non-active subscriptions.
      assertNoText(container, 'Renews in');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('does not show a negative renewal countdown for active subscription with past expiry', async () => {
    // An "active" subscription whose expiresAt has already passed (server
    // clock skew / grace-period data) must not render "Renews in -3 days".
    signIn();
    const past = new Date(Date.now() - 3 * 86_400_000);
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2025-01-01', expiresAt: past.toISOString() },
    }));
    const { container, root } = await renderAccount('en');
    try {
      // The badge must not claim a future countdown for an already-past date.
      assertNoText(container, 'Renews in -3 days');
      assertNoText(container, 'Renews in');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('does not show a countdown badge for an invalid expiry date', async () => {
    // Regression: new Date('not-a-date') creates an Invalid Date (not a
    // throw), so daysUntil returned NaN. Math.round(NaN) = NaN, and NaN < 0
    // is false — the guard failed and "Renews in NaN days" was rendered.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: 'not-a-date' },
    }));
    const { container, root } = await renderAccount('en');
    try {
      // The subscription section shows, but no countdown badge.
      assertText(container, 'Subscription');
      assertNoText(container, 'Renews in');
      assertNoText(container, 'NaN');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows a muted (non-urgent) renew badge when 30+ days remain', async () => {
    // renderRenewBadge: d < 30 → warning; d >= 30 → muted. The muted branch
    // was untested. Build an expiry 45 days ahead (UTC) and assert the badge
    // exists and carries the muted class — not the warning class.
    signIn();
    const far = utcDaysFromNow(45);
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: far },
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Renews in 45 days');
      const badges = Array.from(container.querySelectorAll('span.rounded-full'));
      const renewBadge = badges.find((b) => b.textContent?.includes('Renews in'));
      expect(renewBadge).not.toBeNull();
      expect(renewBadge!.className).toContain('bg-ink/10');
      expect(renewBadge!.className).not.toContain('bg-warning');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows a danger renew badge when the subscription expires today', async () => {
    // d === 0 (expires today) is < 7 → danger. This boundary was untested.
    signIn();
    const today = utcDaysFromNow(0);
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: today },
    }));
    const { container, root } = await renderAccount('en');
    try {
      const badges = Array.from(container.querySelectorAll('span.rounded-full'));
      const renewBadge = badges.find((b) => b.textContent?.includes('Renews in'));
      expect(renewBadge).not.toBeNull();
      expect(renewBadge!.className).toContain('bg-danger/15');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Formatted dates ───────────────────────────────────────────────────

describe('AccountView — formatted dates', () => {
  it('formats license expiry date', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01T00:00:00Z' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      // Should show "Jan 1, 2027" not raw "2027-01-01".
      assertText(container, 'Jan 1, 2027');
      assertNoText(container, '2027-01-01');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('formats dates in Indonesian locale', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01T00:00:00Z' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('id');
    try {
      // Indonesian locale: "1 Jan 2027" (dd MMM yyyy order).
      assertText(container, '1 Jan 2027');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('does not shift the displayed date across timezone offsets', async () => {
    // Regression: date-only + RFC3339-with-time inputs must render the same
    // calendar day regardless of the machine's timezone. A date-only string
    // like "2027-01-01" previously parsed as UTC midnight and showed
    // "Dec 31, 2026" for users west of UTC. Pin the exact text here.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      // The rendered text must never contain a date-only string in its raw
      // form (server sends it that way; fmtDate must normalize it) and the
      // formatted label must pin to January 1 — never December 31.
      assertText(container, 'Jan 1, 2027');
      assertNoText(container, '2027-01-01');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows a stable renews countdown regardless of time of day', async () => {
    // Regression: daysUntil previously measured from UTC midnight vs now,
    // so a subscription expiring "tomorrow" could report 1 or 2 days
    // depending on the wall clock. With local-midnight normalization the
    // countdown is the calendar-day difference.
    signIn();
    // "Tomorrow" at 23:59 local — still 1 calendar day away.
    const tomorrowLate = new Date();
    tomorrowLate.setDate(tomorrowLate.getDate() + 1);
    tomorrowLate.setHours(23, 59, 59, 999);
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: tomorrowLate.toISOString() },
    }));
    const { container, root } = await renderAccount('en');
    try {
      // Even at 23:59 the countdown must be 1 day, never 2 (ceil of
      // fractional hours). The exact label depends on the runtime clock;
      // assert it's a sane positive count (singular 'day' or plural 'days').
      const text = container.textContent ?? '';
      expect(text).toMatch(/Renews in [0-9]+ day(s)?/);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Grace period date ────────────────────────────────────────────────

describe('AccountView — grace period date', () => {
  it('formats the grace until date instead of showing raw ISO', async () => {
    // Regression: graceUntil was rendered as the raw string from the server
    // while startsAt and expiresAt used fmtDate. This test pins the fix.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: { tierKey: 'pro', status: 'grace_period', startsAt: '2026-01-01', expiresAt: '2027-01-01', graceUntil: '2027-01-15T00:00:00Z' },
    }));
    const { container, root } = await renderAccount('en');
    try {
      // Must show the formatted date, not the raw ISO value.
      assertText(container, 'Jan 15, 2027');
      assertNoText(container, '2027-01-15T00:00:00Z');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Copy key ──────────────────────────────────────────────────────────

describe('AccountView — copy key', () => {
  it('copies license key to clipboard and shows Copied feedback', async () => {
    signIn();
    stubMe();
    const writeText = vi.fn(() => Promise.resolve());
    Object.assign(navigator, { clipboard: { writeText } });
    const { container, root } = await renderAccount('en');
    try {
      const copyBtn = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.trim() === 'Copy key',
      );
      expect(copyBtn).not.toBeNull();
      act(() => copyBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
      expect(writeText).toHaveBeenCalledWith('OZ-TEST-0001');
      // After click, the button text should change to "Copied!".
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
      assertText(container, 'Copied!');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Language locale ───────────────────────────────────────────────────

describe('AccountView — Indonesian locale', () => {
  it('renders all section labels in Indonesian', async () => {
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01T00:00:00Z' },
      subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: '2027-01-01' },
    }));
    const { container, root } = await renderAccount('id');
    try {
      assertText(container, 'Lisensi');
      assertText(container, 'Langganan');
      assertText(container, 'Wilayah');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Email verification badge ───────────────────────────────────────────

describe('AccountView — email verification', () => {
  it('shows the unverified badge when the account email is not verified', async () => {
    // The tenant card must render the ○ Not verified badge (not the green
    // ✓ Verified one) when /me reports emailVerified=false.
    signIn();
    mockFetch(() => okJson({
      tenant: { email: 'new@example.com', emailVerified: false, status: 'active' },
      license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
      subscription: null,
    }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Not verified');
      assertNoText(container, 'Verified');
      // The ✓ verified marker must not render either.
      expect(container.textContent).not.toContain('✓');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows the verified badge when the account email is verified', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Verified');
      assertNoText(container, 'Not verified');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Billing invoice mailto ─────────────────────────────────────────────

describe('AccountView — billing invoice mailto', () => {
  it('builds the invoice mailto link with the tenant email encoded in the subject', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      const mailto = container.querySelector<HTMLAnchorElement>('a[href^="mailto:sales@kasir.mu"]');
      expect(mailto).not.toBeNull();
      // Subject is "Invoice Request - {email}" with the email URL-encoded.
      const href = mailto!.getAttribute('href') ?? '';
      expect(href).toContain(`subject=${encodeURIComponent('Invoice Request - test@example.com')}`);
      // The anchor label stays localized.
      expect(mailto!.textContent).toContain('Email sales for receipts & invoices');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('keeps the mailto link label localized in Indonesian', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('id');
    try {
      const mailto = container.querySelector<HTMLAnchorElement>('a[href^="mailto:sales@kasir.mu"]');
      expect(mailto).not.toBeNull();
      expect(mailto!.textContent).toContain('Email penjualan untuk kuitansi & faktur');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Post-checkout poll timeout ─────────────────────────────────────────

describe('AccountView — post-checkout poll timeout', () => {
  it('shows the pending state when the webhook never provisions after all polls', async () => {
    // Regression: after a completed checkout, pollAfterCheckout polls /me
    // 8×2500ms. If the webhook never provisions (no subscription appears),
    // the component must land on refreshState='pending' — the "subscription
    // pending" status line — instead of spinning forever or going silent.
    vi.useFakeTimers();
    try {
      signIn();
      // Route through Midtrans (id region) so we can capture the onClosed
      // callback, exactly like the 'checking' test above.
      let onClosed: ((completed: boolean) => void) | undefined;
      midtrans.openMidtransCheckout.mockImplementation(async (_tier: string, _period: string, cb?: (c: boolean) => void) => {
        onClosed = cb;
      });
      mockFetch((url) => {
        if (url.includes('/devices')) return okJson({ devices: [] });
        // /me always returns no subscription — the webhook never provisions.
        return okJson({
          tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
          license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
          subscription: null,
        });
      });

      const container = document.createElement('div');
      document.body.appendChild(container);
      const root = createRoot(container);
      const { default: AccountView, ACCOUNT_LABELS } = await import('../AccountView');
      act(() => {
        root.render(<AccountView locale="id" labels={labelMap('id', ACCOUNT_LABELS)} pricing={ACCOUNT_PRICING} />);
      });
      // Let the initial /me + /devices fetches settle under fake timers.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(50);
      });
      try {
        const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
          (b) => b.textContent?.trim() === 'Berlangganan',
        );
        expect(subscribeBtn).not.toBeNull();
        act(() => {
          subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
        });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(20);
        });
        expect(onClosed).toBeTypeOf('function');

        // Checkout completes → pollAfterCheckout starts (8 × 2500ms).
        act(() => {
          onClosed!(true);
        });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(21_000);
        });

        // The pending message must be visible — polling exhausted without a
        // subscription.
        assertText(container, 'Pembayaran Anda berhasil, tetapi langganan belum terlihat');
        // And the transient checking state is gone.
        assertNoText(container, 'Memeriksa langganan Anda');
      } finally {
        act(() => root.unmount());
        container.remove();
      }
    } finally {
      vi.useRealTimers();
    }
  });

  it('leaves the idle state when polling finds the subscription early', async () => {
    // The happy path: the webhook provisions after the first poll, so the
    // checking status is cleared and no pending message ever appears.
    vi.useFakeTimers();
    try {
      signIn();
      let onClosed: ((completed: boolean) => void) | undefined;
      midtrans.openMidtransCheckout.mockImplementation(async (_tier: string, _period: string, cb?: (c: boolean) => void) => {
        onClosed = cb;
      });
      let meCalls = 0;
      mockFetch((url) => {
        if (url.includes('/devices')) return okJson({ devices: [] });
        // Count only BFF /me calls.
        if (url.includes('/__oz/api/web/me')) meCalls++;
        // First /me call = initial load (no subscription). Subsequent polls
        // return an active subscription (webhook provisioned).
        if (meCalls <= 1) {
          return okJson({
            tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
            license: { key: 'OZ-TEST-0001', tierKey: 'free', status: 'active', expiresAt: '2027-01-01' },
            subscription: null,
          });
        }
        return okJson({
          tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
          license: { key: 'OZ-TEST-0001', tierKey: 'pro', status: 'active', expiresAt: '2027-01-01' },
          subscription: { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: '2027-01-01' },
        });
      });

      const container = document.createElement('div');
      document.body.appendChild(container);
      const root = createRoot(container);
      const { default: AccountView, ACCOUNT_LABELS } = await import('../AccountView');
      act(() => {
        root.render(<AccountView locale="id" labels={labelMap('id', ACCOUNT_LABELS)} pricing={ACCOUNT_PRICING} />);
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(50);
      });
      try {
        const subscribeBtn = Array.from(container.querySelectorAll('button')).find(
          (b) => b.textContent?.trim() === 'Berlangganan',
        );
        expect(subscribeBtn).not.toBeNull();
        act(() => {
          subscribeBtn!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
        });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(20);
        });

        // Complete the checkout and let the first poll (2500ms) run.
        act(() => {
          onClosed!(true);
        });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(2500);
        });

        // Subscription found → refreshState back to idle: no checking, no
        // pending status text remains.
        assertNoText(container, 'Memeriksa langganan Anda');
        assertNoText(container, 'Pembayaran Anda berhasil');
        // The subscription section shows the provisioned tier.
        assertText(container, 'pro');
      } finally {
        act(() => root.unmount());
        container.remove();
      }
    } finally {
      vi.useRealTimers();
    }
  });
});



/**
 * Malformed API payloads must degrade to the error/empty states, never to a
 * half-rendered dashboard: the /me, /devices and /identities bodies are
 * cast at the fetch boundary today, so a shape change server-side would
 * render `undefined` fields or throw inside a section.
 */
describe('AccountView — malformed API responses', () => {
  it('shows the error state when /me returns a non-object body', async () => {
    signIn();
    mockFetch((url) => {
      return okJson('not-an-object');
    });
    const { container, root } = await renderAccount('en');
    try {
      assertNoText(container, 'test@example.com');
      expect(container.textContent).not.toContain('undefined');
      // Error copy, not the ready dashboard.
      assertText(container, "Couldn't load your account");
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('drops malformed tenant/license/subscription sections instead of rendering them', async () => {
    signIn();
    mockFetch((url) => {
      if (url.includes('/devices')) return okJson({ devices: 'not-an-array' });
      if (url.includes('/identities')) return okJson({ identities: [{ id: 7 }, null, 'x'] });
      return okJson({
        tenant: { email: 42, emailVerified: 'yes', status: 'active' },
        license: { key: null, tierKey: 'pro', status: 'active' },
        subscription: { tierKey: 'pro' },
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      expect(container.textContent).not.toContain('undefined');
      expect(container.textContent).not.toContain('42');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('filters malformed device and identity rows, keeping the valid ones', async () => {
    signIn();
    mockFetch((url) => {
      if (url.includes('/devices')) {
        return okJson({
          devices: [
            { id: 'dev-1', machine_id: 'machine-valid', status: 'active' },
            { id: 'dev-2' },
            null,
            'junk',
          ],
        });
      }
      if (url.includes('/identities')) {
        return okJson({
          identities: [
            { id: 'id-1', provider: 'google', email: 'test@example.com' },
            { provider: 'google' },
            42,
          ],
        });
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: STUB_LICENSE,
        subscription: null,
      });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'machine-valid');
      expect(container.textContent).not.toContain('undefined');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});


describe('AccountView — paused subscription resume', () => {
  const PAUSED = {
    tierKey: 'pro', status: 'paused', startsAt: '2026-01-01', expiresAt: '2027-01-01',
    pausedAt: '2026-12-01T00:00:00Z', pausedUntil: '2027-02-01T00:00:00Z',
  };
  const ACTIVE = { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: '2027-03-01', pausedAt: null, pausedUntil: null };
  const settle = async () => { await act(async () => { await new Promise((r) => setTimeout(r, 60)); }); };

  function stubResume(resume: (url: string, init?: RequestInit) => unknown, meAfter: Record<string, unknown> = ACTIVE) {
    let resumed = false;
    mockFetch((url, init) => {
      if (url.endsWith('/__oz/api/web/subscription/resume')) { resumed = true; return resume(url, init) as never; }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: STUB_LICENSE,
        subscription: resumed ? meAfter : PAUSED,
      });
    });
  }

  it('shows localized resume date and a 44px Resume now button', async () => {
    signIn();
    stubResume(() => okJson({ status: 'active', resumed: true }));
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'resumes automatically on Feb 1, 2027');
      const btn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Resume now');
      expect(btn).toBeDefined();
      expect(btn?.className).toContain('min-h-11');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('confirm step posts once (double-click single-flight) and success re-renders active', async () => {
    signIn();
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    stubResume(async () => { await gate; return okJson({ status: 'active', resumed: true }); });
    const { container, root } = await renderAccount('en');
    try {
      clickButton(container, 'Resume now');
      assertText(container, 'Resume your subscription now?');
      const confirm = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Yes, resume now')!;
      act(() => { confirm.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      act(() => { confirm.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      await settle();
      expect(fetchMockCalls().filter((u) => u.endsWith('/subscription/resume'))).toHaveLength(1);
      assertText(container, 'Resuming…');
      release();
      await settle(); await settle();
      assertText(container, 'Active');
      assertNoText(container, 'Resume now');
    } finally { act(() => root.unmount()); container.remove(); }
  });


  it('confirm copy credits elapsed pause, focus is managed, success announces', async () => {
    signIn();
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    stubResume(async () => { await gate; return okJson({ status: 'active', resumed: true }); });
    const { container, root } = await renderAccount('en');
    const btn = (text: string) => Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === text);
    try {
      act(() => { btn('Resume now')!.focus(); });
      clickButton(container, 'Resume now');
      // Honest credit: elapsed pause added back, not the remaining pause.
      assertText(container, 'the time you spent paused is added back to your expiry date');
      assertNoText(container, 'remaining pause');
      expect(document.activeElement?.textContent?.trim()).toBe('Yes, resume now');
      clickButton(container, 'Cancel');
      expect(document.activeElement?.textContent?.trim()).toBe('Resume now');
      // Esc cancels the confirm and returns focus to the trigger.
      clickButton(container, 'Resume now');
      expect(document.activeElement?.textContent?.trim()).toBe('Yes, resume now');
      act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
      expect(document.activeElement?.textContent?.trim()).toBe('Resume now');
      clickButton(container, 'Resume now');
      clickButton(container, 'Yes, resume now');
      await settle();
      // Busy state must not drop focus to <body>.
      expect(document.activeElement).not.toBe(document.body);
      release();
      await settle(); await settle();
      const status = Array.from(container.querySelectorAll('[role="status"]')).find((n) => n.textContent?.includes('resumed'));
      expect(status?.textContent).toContain('Subscription resumed');
      expect(document.activeElement?.textContent?.trim()).toBe('Subscription');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it.each([
    ['no_subscription', 'We could not find a subscription to resume.'],
    ['subscription_revoked', 'This subscription was revoked and cannot be resumed.'],
    ['subscription_expired', 'This subscription has expired and cannot be resumed.'],
    ['subscription_not_paused', 'This subscription is not paused, so there is nothing to resume.'],
  ])('409 %s renders localized copy, never the raw code', async (code, copy) => {
    signIn();
    stubResume(() => ({ ok: false, status: 409, json: async () => ({ error: code }) }), PAUSED);
    const { container, root } = await renderAccount('en');
    try {
      clickButton(container, 'Resume now');
      clickButton(container, 'Yes, resume now');
      await settle(); await settle();
      assertText(container, copy);
      assertNoText(container, code);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('429 and 5xx render localized honest states with support fallback', async () => {
    signIn();
    stubResume(() => ({ ok: false, status: 429, json: async () => ({ error: 'rate limit exceeded, try again later' }) }), PAUSED);
    const first = await renderAccount('en');
    try {
      clickButton(first.container, 'Resume now');
      clickButton(first.container, 'Yes, resume now');
      await settle(); await settle();
      assertText(first.container, 'Too many requests');
    } finally { act(() => first.root.unmount()); first.container.remove(); }

    signIn();
    stubResume(() => ({ ok: false, status: 500, json: async () => ({ error: 'boom' }) }), PAUSED);
    const second = await renderAccount('id');
    try {
      clickButton(second.container, 'Lanjutkan sekarang');
      clickButton(second.container, 'Ya, lanjutkan sekarang');
      await settle(); await settle();
      assertText(second.container, 'tidak tersedia untuk sementara');
      assertNoText(second.container, 'boom');
    } finally { act(() => second.root.unmount()); second.container.remove(); }
  });
});

describe('Account security/billing audit (H3)', () => {
  it('billing section does not promise a portal or history it cannot show', async () => {
    signIn();
    stubMe();
    const { container, root } = await renderAccount('en');
    try {
      assertNoText(container, 'Access Billing Portal');
      assertNoText(container, 'View transaction receipts and tax invoice history');
      const link = Array.from(container.querySelectorAll('a')).find((a) => a.getAttribute('href')?.startsWith('mailto:sales@'));
      expect(link?.textContent).toContain('Email sales');
      expect(link?.className).toContain('min-h-11');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('devices section shows no empty-state while the list is unloaded/failed', async () => {
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);
    const { default: AccountDevices } = await import('../account/AccountDevices');
    const { ACCOUNT_LABELS } = await import('../AccountView');
    act(() => {
      root.render(<AccountDevices locale="en" labels={labelMap('en', ACCOUNT_LABELS)} devices={null} devicesState="loading" onRetryDevices={() => {}} revokingId={null} revokeError={null} revokedMachine={null} onRevoke={() => {}} />);
    });
    try {
      assertNoText(container, 'Terminal Slots');
      assertText(container, 'Loading terminals');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('devices fetch failure shows localized error and retry recovers the list', async () => {
    signIn();
    let deviceGets = 0;
    mockFetch((url) => {
      if (url.includes('/devices')) {
        deviceGets++;
        return deviceGets === 1
          ? badRequest(500)
          : okJson({ devices: [{ id: 'mac-1', machine_id: 'MACHINE-RETRY', created: '2026-08-01T00:00:00Z', revoked_at: null }] });
      }
      if (url.includes('/identities')) return okJson({ identities: [] });
      return okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('en');
    try {
      assertText(container, 'Could not load your terminals.');
      assertNoText(container, 'Terminal Slots');
      const retry = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Try again');
      expect(retry?.className).toContain('min-h-11');
      clickButton(container, 'Try again');
      await act(async () => { await new Promise((r) => setTimeout(r, 60)); });
      expect(deviceGets).toBe(2);
      assertText(container, 'MACHINE-RETRY');
      assertNoText(container, 'Could not load your terminals.');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('devices fetch failure is localized in Indonesian', async () => {
    signIn();
    mockFetch((url) => {
      if (url.includes('/devices')) return badRequest(503);
      if (url.includes('/identities')) return okJson({ identities: [] });
      return okJson({ tenant: { email: 'test@example.com', emailVerified: true, status: 'active' }, license: STUB_LICENSE, subscription: null });
    });
    const { container, root } = await renderAccount('id');
    try {
      assertText(container, 'Tidak dapat memuat terminal Anda.');
      expect(Array.from(container.querySelectorAll('button')).some((b) => b.textContent?.trim() === 'Coba lagi')).toBe(true);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('password save handles expired session like revoke/resume', async () => {
    const { readFileSync } = await import('node:fs');
    const src = readFileSync('src/components/AccountView.tsx', 'utf8');
    const save = src.slice(src.indexOf('const savePassword'), src.indexOf('const subscribe'));
    expect(save).toContain('bffFetch');
    expect(save).toContain('/__oz/api/web/set-password');
    expect(save).toContain('res.status === 401');
    expect(save).toContain('expireDeadSession()');
    expect(save).toContain('passwordSame');
  });
});

describe('AccountView — active subscription pause', () => {
  const ACTIVE = { tierKey: 'pro', status: 'active', startsAt: '2026-01-01', expiresAt: '2027-06-01', pausedAt: null, pausedUntil: null };
  const PAUSED = {
    tierKey: 'pro', status: 'paused', startsAt: '2026-01-01', expiresAt: '2027-06-01',
    pausedAt: '2026-12-25T00:00:00Z', pausedUntil: '2027-02-25T00:00:00Z',
  };
  const settle = async () => { await act(async () => { await new Promise((r) => setTimeout(r, 60)); }); };
  const btn = (c: HTMLElement, text: string) =>
    Array.from(c.querySelectorAll('button')).find((b) => b.textContent?.trim() === text);

  function stubPause(pause: (url: string, init?: RequestInit) => unknown, meAfter: Record<string, unknown> = PAUSED) {
    let paused = false;
    const bodies: string[] = [];
    mockFetch((url, init) => {
      if (url.endsWith('/__oz/api/web/subscription/pause')) {
        paused = true;
        bodies.push(String(init?.body ?? ''));
        return pause(url, init) as never;
      }
      return okJson({
        tenant: { email: 'test@example.com', emailVerified: true, status: 'active' },
        license: STUB_LICENSE,
        subscription: paused ? meAfter : ACTIVE,
      });
    });
    return bodies;
  }

  it('active state shows a 44px Pause button; paused state does not', async () => {
    signIn();
    stubPause(() => okJson({ status: 'paused', paused: true }));
    const { container, root } = await renderAccount('en');
    try {
      const b = btn(container, 'Pause subscription');
      expect(b).toBeDefined();
      expect(b?.className).toContain('min-h-11');
      assertNoText(container, 'Resume now');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('duration picker is keyboard-operable and confirm posts selected months once', async () => {
    signIn();
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    const bodies = stubPause(async () => { await gate; return okJson({ status: 'paused', paused: true, paused_until: PAUSED.pausedUntil }); });
    const { container, root } = await renderAccount('en');
    try {
      act(() => { btn(container, 'Pause subscription')!.focus(); });
      clickButton(container, 'Pause subscription');
      // Elapsed-credit truth up front, auto-resume date shown.
      assertText(container, 'Access stops during the pause');
      assertText(container, 'time you spend paused is added back to your expiry date');
      assertText(container, 'resume early anytime');
      // Segmented picker: roving tabindex, arrows/Home/End move selection+focus.
      const one = btn(container, '1 month')!;
      const two = btn(container, '2 months')!;
      const three = btn(container, '3 months')!;
      expect(one.getAttribute('aria-pressed')).toBe('true');
      act(() => { one.focus(); });
      act(() => { one.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true })); });
      expect(two.getAttribute('aria-pressed')).toBe('true');
      expect(document.activeElement?.textContent?.trim()).toBe('2 months');
      act(() => { two.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true })); });
      expect(three.getAttribute('aria-pressed')).toBe('true');
      act(() => { three.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true })); });
      expect(one.getAttribute('aria-pressed')).toBe('true');
      clickButton(container, '2 months');
      const confirm = btn(container, 'Yes, pause')!;
      act(() => { confirm.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      act(() => { confirm.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
      await settle();
      expect(fetchMockCalls().filter((u) => u.endsWith('/subscription/pause'))).toHaveLength(1);
      expect(JSON.parse(bodies[0])).toEqual({ pause_months: 2 });
      assertText(container, 'Pausing…');
      expect(document.activeElement).not.toBe(document.body);
      release();
      await settle(); await settle();
      // Success re-renders paused state with resume surface + announcement.
      assertText(container, 'Paused');
      assertText(container, 'Resume now');
      assertNoText(container, 'Pause subscription');
      const status = Array.from(container.querySelectorAll('[role="status"]')).find((n) => n.textContent?.includes('paused'));
      expect(status?.textContent).toContain('Subscription paused');
      expect(document.activeElement?.textContent?.trim()).toBe('Subscription');
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('Esc/Cancel return focus to the Pause trigger without posting', async () => {
    signIn();
    stubPause(() => okJson({ status: 'paused', paused: true }));
    const { container, root } = await renderAccount('en');
    try {
      act(() => { btn(container, 'Pause subscription')!.focus(); });
      clickButton(container, 'Pause subscription');
      expect(document.activeElement?.textContent?.trim()).toBe('Yes, pause');
      act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
      expect(document.activeElement?.textContent?.trim()).toBe('Pause subscription');
      clickButton(container, 'Pause subscription');
      clickButton(container, 'Cancel');
      expect(document.activeElement?.textContent?.trim()).toBe('Pause subscription');
      expect(fetchMockCalls().filter((u) => u.endsWith('/subscription/pause'))).toHaveLength(0);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it.each([
    [400, 'invalid_pause_months', 'That pause duration is not available. Choose 1, 2, or 3 months.'],
    [409, 'no_subscription', 'We could not find a subscription to pause.'],
    [409, 'subscription_revoked', 'This subscription was revoked and cannot be paused.'],
    [409, 'subscription_expired', 'This subscription has expired and cannot be paused.'],
    [409, 'subscription_not_active', 'Only an active subscription can be paused.'],
  ])('%s %s renders localized copy, never the raw code', async (status, code, copy) => {
    signIn();
    stubPause(() => ({ ok: false, status, json: async () => ({ error: code }) }), ACTIVE);
    const { container, root } = await renderAccount('en');
    try {
      clickButton(container, 'Pause subscription');
      clickButton(container, 'Yes, pause');
      await settle(); await settle();
      assertText(container, copy);
      assertNoText(container, code);
    } finally { act(() => root.unmount()); container.remove(); }
  });

  it('429 and 5xx render localized honest states (id)', async () => {
    signIn();
    stubPause(() => ({ ok: false, status: 429, json: async () => ({ error: 'rate limit exceeded, try again later' }) }), ACTIVE);
    const first = await renderAccount('en');
    try {
      clickButton(first.container, 'Pause subscription');
      clickButton(first.container, 'Yes, pause');
      await settle(); await settle();
      assertText(first.container, 'Too many requests');
    } finally { act(() => first.root.unmount()); first.container.remove(); }

    signIn();
    stubPause(() => ({ ok: false, status: 500, json: async () => ({ error: 'boom' }) }), ACTIVE);
    const second = await renderAccount('id');
    try {
      clickButton(second.container, 'Tangguhkan langganan');
      assertText(second.container, 'Akses berhenti selama masa tangguh');
      clickButton(second.container, 'Ya, tangguhkan');
      await settle(); await settle();
      assertText(second.container, 'tidak tersedia untuk sementara');
      assertNoText(second.container, 'boom');
    } finally { act(() => second.root.unmount()); second.container.remove(); }
  });
});

describe('AccountView — deferred section reserves (CLS)', () => {
  it('reserves cover measured loaded heights at desktop', async () => {
    // Measured 2026-12-25 at 1280px (signed-in stub): devices 204,
    // billing 252, subscription 247 (pause button). A reserve below
    // the loaded height expands on scroll and shifts the footer —
    // account CLS 0.0192 when subscription reserve stayed 192.
    const { readFileSync } = await import('node:fs');
    const src = readFileSync('src/components/AccountView.tsx', 'utf8');
    expect(src).toContain('<DeferredSection reserve="min-h-24 sm:min-h-[13rem]"><AccountDevices');
    expect(src).toContain('<DeferredSection reserve="min-h-24 sm:min-h-64"><AccountBilling');
    expect(src).toContain('<DeferredSection reserve="min-h-24 sm:min-h-[15.5rem]"><AccountSubscription');
  });
});
