import { expect, test, type Page, type Route } from 'playwright/test';
import {
  bffRequestHeaders,
  expectBffMutations,
  expectNoSessionTokenStorage,
  stubSessionIdentity,
  type BffRequestHeaders,
} from './helpers';

/**
 * Money-flow e2e: the browser-level paths where a stubbed Worker BFF
 * and a stubbed Midtrans Snap.js meet real hydration — Snap outcome
 * landings on pricing, paused-subscription resume and terminal revoke
 * on the account page, and the signup details -> OTP -> session flow.
 *
 * Unit tests pin these components in jsdom; they cannot prove the
 * built artefact wires the identity probe, runtime config, deferred
 * account sections, focus management, and provider callbacks together
 * in a real browser. Everything external is stubbed or aborted, so
 * the suite grades dist/ only and never touches a live API or a real
 * payment overlay. The session cookie is httpOnly, so specs stub
 * /__oz/session identity and the /__oz/auth/* + /__oz/api/* routes —
 * mint responses carry no token, and no spec seeds sessionStorage.
 * Account read shapes stay local to this file (mutable subscription /
 * device state); identity and the no-token-storage assertion come
 * from helpers.ts.
 */

type SnapOutcome = 'success' | 'pending' | 'error' | 'closed';

const json = (body: unknown, status = 200) => ({
  status,
  contentType: 'application/json',
  body: JSON.stringify(body),
});

/**
 * Abort anything that is not the local preview, then serve the
 * Worker's runtime-config shape (its licence host stays reserved-
 * invalid; BFF endpoints are same-origin and stubbed explicitly)
 * and the signed-out identity shape. Route handlers run in reverse
 * registration order, so the catch-all registered first is the
 * fallback and later, specific stubs win.
 */
async function stubRuntime(page: Page): Promise<void> {
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url());
    if (url.hostname === '127.0.0.1' || url.hostname === 'localhost') {
      return route.continue();
    }
    return route.abort();
  });
  await page.route('**/__oz/runtime-config.js', (route) =>
    route.fulfill({
      contentType: 'text/javascript',
      body:
        "window.__OZ_CONFIG__ = { licenseApiUrl: 'https://api.example.invalid', " +
        "contactEndpoint: '/api/contact' };" +
        "window.dispatchEvent(new Event('oz:runtime-config'));",
    }),
  );
  await stubSessionIdentity(page, { signedIn: false });
}

/**
 * Signed-in identity + Indonesia region. The identity stub is
 * registered after stubRuntime's signed-out default, so it wins;
 * only the region is seeded in storage, as a returning visitor's
 * would be — the session itself lives in the httpOnly cookie.
 */
async function stubSignedInSession(page: Page): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('oz_region', 'id');
  });
  await stubSessionIdentity(page, {
    signedIn: true,
    email: 'owner@example.com',
  });
}

/**
 * Deferred account sections load behind an IntersectionObserver
 * gate; scroll through so every section is in the DOM, as the axe
 * account scan does.
 */
async function scrollThrough(page: Page): Promise<void> {
  await page.evaluate(async () => {
    for (let y = 0; y <= document.body.scrollHeight; y += 500) {
      window.scrollTo(0, y);
      await new Promise((r) => setTimeout(r, 80));
    }
    window.scrollTo(0, 0);
  });
}

function meBody(subscription: Record<string, unknown>) {
  return {
    tenant: { email: 'owner@example.com', emailVerified: true, status: 'active' },
    license: {
      key: 'OZ-E2E-STUB',
      tierKey: 'pro',
      status: 'activated',
      expiresAt: '2027-01-01T00:00:00Z',
    },
    subscription,
  };
}

const ACTIVE_SUBSCRIPTION = {
  tierKey: 'pro',
  status: 'active',
  startsAt: '2026-12-01T00:00:00Z',
  expiresAt: '2027-01-01T00:00:00Z',
};

/** Stub the account page's reads; returns mutable state for assertions. */
async function stubAccount(
  page: Page,
  initial: {
    subscription: Record<string, unknown>;
    devices: Array<Record<string, unknown>>;
  },
) {
  const state = {
    subscription: initial.subscription,
    devices: initial.devices,
    resumePosts: 0,
    revokePosts: [] as string[],
    mutationHeaders: [] as BffRequestHeaders[],
  };
  await page.route('**/__oz/api/web/me', (route) =>
    route.fulfill(json(meBody(state.subscription))),
  );
  await page.route('**/__oz/api/web/devices', (route) =>
    route.fulfill(json({ devices: state.devices })),
  );
  await page.route('**/__oz/api/web/identities', (route) =>
    route.fulfill(json({ identities: [] })),
  );
  await page.route('**/__oz/api/web/subscription/resume', (route) => {
    state.mutationHeaders.push(bffRequestHeaders(route.request().headers()));
    state.resumePosts += 1;
    state.subscription = { ...ACTIVE_SUBSCRIPTION };
    return route.fulfill(
      json({
        status: 'active',
        tier_key: 'pro',
        expires_at: '2027-01-01T00:00:00Z',
        grace_until: null,
        paused_at: null,
        paused_until: null,
        resumed: true,
        paused_duration_seconds: 86400,
      }),
    );
  });
  await page.route(/\/__oz\/api\/web\/devices\/[^/]+\/revoke$/, (route) => {
    state.mutationHeaders.push(bffRequestHeaders(route.request().headers()));
    const id = decodeURIComponent(
      new URL(route.request().url()).pathname.split('/').at(-2) ?? '',
    );
    state.revokePosts.push(id);
    state.devices = state.devices.map((d) =>
      d.id === id ? { ...d, revoked_at: '2026-12-25T00:00:00Z', status: 'revoked' } : d,
    );
    return route.fulfill(json({ ok: true }));
  });
  return state;
}

test.describe('Midtrans Snap landings', () => {
  const cases: Array<{
    outcome: SnapOutcome;
    /** Visible landing copy inside the Plus checkout block, if any. */
    landing: RegExp | null;
    role: 'status' | 'alert' | null;
    accountLink: boolean;
  }> = [
    {
      outcome: 'success',
      landing: /Pembayaran Anda berhasil/,
      role: 'status',
      accountLink: true,
    },
    {
      outcome: 'pending',
      landing: /Pembayaran Anda tertunda/,
      role: 'status',
      accountLink: true,
    },
    {
      outcome: 'error',
      landing: /Pembayaran tidak berhasil/,
      role: 'alert',
      accountLink: false,
    },
    // A plain overlay close claims nothing: closing does not cancel
    // a charge, so neither status nor alert may render.
    { outcome: 'closed', landing: null, role: null, accountLink: false },
  ];

  for (const { outcome, landing, role, accountLink } of cases) {
    test(`snap ${outcome} landing on pricing`, async ({ page }) => {
      await stubRuntime(page);
      await stubSignedInSession(page);

      const snapRequests: Array<{
        body: Record<string, unknown>;
        headers: BffRequestHeaders;
      }> = [];
      await page.route('**/__oz/api/midtrans/snap', (route: Route) => {
        snapRequests.push({
          body: JSON.parse(route.request().postData() ?? '{}') as Record<
            string,
            unknown
          >,
          headers: bffRequestHeaders(route.request().headers()),
        });
        return route.fulfill(json({ token: 'snap-stub-token' }));
      });
      // Stub Snap.js itself: pay() records the token, fires the
      // outcome callback, then closes — the exact callback order
      // midtrans.ts translates into a landing.
      await page.route('**/snap/snap.js', (route) =>
        route.fulfill({
          contentType: 'text/javascript',
          body: `
            window.__snapPayTokens = [];
            window.snap = {
              pay(token, opts) {
                window.__snapPayTokens.push(token);
                const outcome = ${JSON.stringify(outcome)};
                if (outcome === 'success') opts.onSuccess?.({});
                if (outcome === 'pending') opts.onPending?.({});
                if (outcome === 'error') opts.onError?.({});
                opts.onClose?.();
              },
            };`,
        }),
      );

      await page.goto('/id/pricing/');
      const checkout = page.locator('[data-checkout-tier="plus"]');
      const cta = checkout.locator('button');
      // Signed-in label proves the session resolved and the
      // Midtrans (Indonesia region) route is the live one.
      await expect(cta).toHaveText(/Berlangganan/);
      await expect(cta).toBeEnabled();
      await cta.click();

      if (landing && role) {
        const landingEl = checkout.getByRole(role);
        await expect(landingEl).toBeVisible();
        await expect(landingEl).toHaveText(landing);
      } else {
        await expect(checkout.getByRole('status')).toHaveCount(0);
        await expect(checkout.getByRole('alert')).toHaveCount(0);
      }
      if (accountLink) {
        await expect(checkout.getByRole('link', { name: 'Akun' })).toHaveAttribute(
          'href',
          '/id/account',
        );
      }
      // Every outcome leaves the button usable again — a wedged
      // busy state after the overlay closes strands the buyer.
      await expect(cta).toBeEnabled();
      expect(snapRequests).toHaveLength(1);
      expect(snapRequests[0].body).toMatchObject({ tier_key: 'plus' });
      expectBffMutations(snapRequests.map((request) => request.headers));
      await expectNoSessionTokenStorage(page);
      await expect
        .poll(() =>
          page.evaluate(
            () =>
              (window as unknown as { __snapPayTokens?: string[] }).__snapPayTokens,
          ),
        )
        .toEqual(['snap-stub-token']);
    });
  }

  test('snap pending landing is visible at 390px', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await stubRuntime(page);
    await stubSignedInSession(page);
    const snapHeaders: BffRequestHeaders[] = [];
    await page.route('**/__oz/api/midtrans/snap', (route) => {
      snapHeaders.push(bffRequestHeaders(route.request().headers()));
      return route.fulfill(json({ token: 'snap-stub-token' }));
    });
    await page.route('**/snap/snap.js', (route) =>
      route.fulfill({
        contentType: 'text/javascript',
        body: `
          window.snap = {
            pay(_token, opts) {
              opts.onPending?.({});
              opts.onClose?.();
            },
          };`,
      }),
    );

    await page.goto('/id/pricing/');
    const checkout = page.locator('[data-checkout-tier="plus"]');
    const cta = checkout.locator('button');
    await expect(cta).toHaveText(/Berlangganan/);
    await cta.scrollIntoViewIfNeeded();
    await cta.click();

    const status = checkout.getByRole('status');
    await expect(status).toBeVisible();
    await expect(status).toHaveText(/Pembayaran Anda tertunda/);
    await expect(checkout.getByRole('link', { name: 'Akun' })).toBeVisible();
    expectBffMutations(snapHeaders);
    await expectNoSessionTokenStorage(page);
  });
});

test.describe('account money actions', () => {
  test('resume paused subscription: confirm focus, success announcement, heading focus', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await stubRuntime(page);
    await stubSignedInSession(page);
    const state = await stubAccount(page, {
      subscription: {
        tierKey: 'pro',
        status: 'paused',
        startsAt: '2026-12-01T00:00:00Z',
        expiresAt: '2027-01-01T00:00:00Z',
        paused_at: '2026-12-20T00:00:00Z',
        paused_until: '2027-01-20T00:00:00Z',
      },
      devices: [],
    });

    await page.goto('/en/account/');
    await expect(page.getByText('owner@example.com').first()).toBeVisible();
    await scrollThrough(page);

    await expect(page.getByText(/resumes automatically on/)).toBeVisible();
    const trigger = page.getByRole('button', { name: 'Resume now' });
    await trigger.scrollIntoViewIfNeeded();
    await trigger.click();

    // Opening the inline confirm replaces the focused trigger; the
    // confirm button must take focus, not <body>.
    const confirm = page.getByRole('button', { name: 'Yes, resume now' });
    await expect(confirm).toBeVisible();
    await expect(confirm).toBeFocused();
    await expect(
      page.getByText(/time you spent paused is added back/),
    ).toBeVisible();

    await confirm.click();

    const announcement = page.getByRole('status').filter({
      hasText: 'Subscription resumed. Access is active again.',
    });
    await expect(announcement).toBeVisible();
    // Success lands focus on the Subscription heading beside the
    // status line, and the pill re-renders from refetched /me truth.
    await expect(
      page.getByRole('heading', { name: 'Subscription', exact: true }),
    ).toBeFocused();
    await expect(page.getByText('Active', { exact: true }).first()).toBeVisible();
    await expect(page.getByRole('button', { name: 'Resume now' })).toHaveCount(0);
    expect(state.resumePosts).toBe(1);
    expectBffMutations(state.mutationHeaders);
    await expectNoSessionTokenStorage(page);
  });

  test('revoke terminal: Esc cancels with focus return, confirm revokes with announcement', async ({
    page,
  }) => {
    await stubRuntime(page);
    await stubSignedInSession(page);
    const state = await stubAccount(page, {
      subscription: { ...ACTIVE_SUBSCRIPTION },
      devices: [
        {
          id: 'd1',
          machine_id: 'POS-ONE',
          created: '2026-12-01T00:00:00Z',
          revoked_at: null,
          status: 'active',
        },
        {
          id: 'd2',
          machine_id: 'POS-TWO',
          created: '2026-12-02T00:00:00Z',
          revoked_at: null,
          status: 'active',
        },
      ],
    });

    await page.goto('/en/account/');
    await expect(page.getByText('owner@example.com').first()).toBeVisible();
    await scrollThrough(page);
    await expect(page.getByText('POS-ONE')).toBeVisible();

    const revokeButtons = page.getByRole('button', { name: 'Revoke', exact: true });
    await expect(revokeButtons).toHaveCount(2);
    await revokeButtons.first().scrollIntoViewIfNeeded();
    await revokeButtons.first().click();

    const confirm = page.getByRole('button', { name: 'Confirm revoke' });
    await expect(confirm).toBeVisible();
    await expect(confirm).toBeFocused();

    // Esc is the Cancel button by keyboard: confirm closes, no
    // request fires, focus returns to the Revoke trigger.
    await page.keyboard.press('Escape');
    await expect(confirm).toHaveCount(0);
    await expect(revokeButtons.first()).toBeFocused();
    expect(state.revokePosts).toEqual([]);

    await revokeButtons.first().click();
    await expect(confirm).toBeVisible();
    await confirm.click();

    await expect(
      page
        .getByRole('status')
        .filter({ hasText: 'Terminal POS-ONE revoked. It can no longer sign in.' }),
    ).toBeVisible();
    await expect(page.getByText('Revoked', { exact: true })).toBeVisible();
    // Focus recovery: the next terminal still offering Revoke keeps
    // the keyboard where the work is instead of dropping to <body>.
    await expect(
      page.getByRole('button', { name: 'Revoke', exact: true }),
    ).toHaveCount(1);
    await expect(
      page.getByRole('button', { name: 'Revoke', exact: true }),
    ).toBeFocused();
    expect(state.revokePosts).toEqual(['d1']);
    expectBffMutations(state.mutationHeaders);
    await expectNoSessionTokenStorage(page);
  });
});

test.describe('signup OTP flow', () => {
  test('details -> wrong code honest state -> correct code lands on account', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await stubRuntime(page);

    const registerBodies: Array<Record<string, unknown>> = [];
    const verifyCodes: string[] = [];
    const authHeaders: BffRequestHeaders[] = [];
    // Stateful identity: signed out until the verify-otp mint, then
    // signed in — the Worker sets the httpOnly cookie on the mint
    // response, so the probe flips without page JS seeing a token.
    // Registered after stubRuntime's signed-out default, so it wins.
    let identity: { signedIn: boolean; email: string | null } = {
      signedIn: false,
      email: null,
    };
    await page.route('**/__oz/session', (route) =>
      route.fulfill(json(identity)),
    );
    await page.route('**/__oz/auth/register', (route) => {
      authHeaders.push(bffRequestHeaders(route.request().headers()));
      registerBodies.push(
        JSON.parse(route.request().postData() ?? '{}') as Record<string, unknown>,
      );
      return route.fulfill(json({ ok: true }));
    });
    await page.route('**/__oz/auth/verify-otp', (route) => {
      authHeaders.push(bffRequestHeaders(route.request().headers()));
      const body = JSON.parse(route.request().postData() ?? '{}') as {
        code?: string;
      };
      verifyCodes.push(body.code ?? '');
      if (body.code === '123456') {
        identity = { signedIn: true, email: 'owner@example.com' };
        // Mint shape after the Worker strips the token and sets the
        // cookie: the remaining licence body, no token field.
        return route.fulfill(
          json({
            expires_at: '2026-12-27T00:00:00Z',
            tenant: {
              email: 'owner@example.com',
              emailVerified: true,
              status: 'active',
            },
            license: {
              key: 'OZ-E2E-STUB',
              tierKey: 'pro',
              status: 'activated',
              expiresAt: '2027-01-01T00:00:00Z',
            },
            subscription: { ...ACTIVE_SUBSCRIPTION },
          }),
        );
      }
      return route.fulfill(json({ error: 'invalid or expired code' }, 400));
    });
    // Verify success chains into set-password (the mint cookie
    // authed it server-side) before redirecting; stub that authed
    // BFF call or the flow parks on the password-retry step.
    const setPasswordBodies: Array<Record<string, unknown>> = [];
    await page.route('**/__oz/api/web/set-password', (route) => {
      authHeaders.push(bffRequestHeaders(route.request().headers()));
      setPasswordBodies.push(
        JSON.parse(route.request().postData() ?? '{}') as Record<string, unknown>,
      );
      return route.fulfill(json({ ok: true }));
    });
    // The post-verify redirect lands on /en/account/; stub its reads
    // so the landing grades the flow, not an aborted-API error state.
    await stubAccount(page, {
      subscription: { ...ACTIVE_SUBSCRIPTION },
      devices: [],
    });

    await page.goto('/en/signup/');
    // Hydration gate before filling: the inputs are React-controlled
    // with empty initial state, so a fill that lands before the
    // island hydrates is wiped by hydration and the create button
    // stays disabled forever (proven with a delayed SignupForm
    // chunk; under full parallel load the chunk loses the race).
    // The Google link is mounted-gated, so its appearance proves
    // hydration + runtime-config arrival — SSR renders only the
    // CLS reserve placeholder.
    await expect(
      page.getByRole('link', { name: /continue with google/i }),
    ).toBeVisible();
    await page.locator('input[type="email"]').fill('Owner@Example.com');
    await page.locator('#signup-password').fill('Str0ng!pass');
    await page.locator('#signup-password-confirm').fill('Str0ng!pass');

    const create = page.getByRole('button', { name: /create account/i });
    await expect(create).toBeEnabled();
    await create.click();

    // Step two: the code was sent to the normalized email.
    await expect(page.getByText(/verification code to owner@example\.com/)).toBeVisible();
    expect(registerBodies).toHaveLength(1);
    expect(registerBodies[0]).toMatchObject({
      email: 'owner@example.com',
      password_confirm: 'Str0ng!pass',
    });

    const firstDigit = page.locator('#signup-otp-digit-0');
    await firstDigit.fill('000000');
    const verify = page.getByRole('button', { name: /verify and create account/i });
    await expect(verify).toBeEnabled();
    await verify.click();

    // Wrong code: honest localized alert, boxes cleared and focus
    // returned to the first box — never a stranded filled code.
    await expect(page.getByRole('alert')).toHaveText(
      /Invalid or expired code\. Please try again\./,
    );
    await expect(firstDigit).toHaveValue('');
    await expect(firstDigit).toBeFocused();
    await expect(page).toHaveURL(/\/en\/signup\/?$/);

    await firstDigit.fill('123456');
    await expect(verify).toBeEnabled();
    await verify.click();

    // toHaveURL polls the URL itself; waitForURL would also wait for
    // the account page load event, which grades preview speed, not
    // the redirect this flow owns.
    await expect(page).toHaveURL(/\/en\/account\/?$/);
    await expect(page.getByText('owner@example.com').first()).toBeVisible();
    // The mint set a cookie the page cannot read; nothing token-like
    // may land in sessionStorage on the way through.
    await expectNoSessionTokenStorage(page);
    expectBffMutations(authHeaders);
    expect(setPasswordBodies).toEqual([
      { password: 'Str0ng!pass', password_confirm: 'Str0ng!pass' },
    ]);
    expect(verifyCodes).toEqual(['000000', '123456']);
  });
});
