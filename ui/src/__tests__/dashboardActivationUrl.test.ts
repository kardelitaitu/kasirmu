// ── The dashboard link must land on a page that can actually activate ──────
//
// The boot badge used to name an action ("No license found. Please activate.")
// with no way to take it. The repair makes it a control that opens the merchant
// web dashboard, and this file pins the TARGET rather than the click, because
// the click is one line and the URL is where the mistakes live:
//
//   (1) NOT the licence server. `license.kasir.mu` is the JSON API
//       (`POST /api/v1/license/activate`, apps/license-server/main.go:331);
//       a browser sent there reads an API error, not an "activate" screen.
//   (2) NOT the bare origin. The site is path-prefixed only (/en/…, /id/…), so
//       `https://ozpos.my.id/login` is a 404.
//   (3) NOT /account directly. A browser that has never signed in gets the
//       account page's anonymous placeholder (AccountView's 'anon' branch),
//       so the click would end on a "Sign in" link — the same dead end the
//       badge was. It targets /login with ?next=, which AuthForm honours after
//       a successful sign-in (website/src/components/AuthForm.tsx).
//   (4) Never a /undefined/ path. The locale arrives from a context that test
//       helpers and early boot can both leave unmounted.

import { describe, expect, it } from 'vitest';
import { dashboardActivationUrl, WEBSITE_ORIGIN } from '@/api/browser';

describe('dashboardActivationUrl', () => {
  it('sends an English reader to the login page and back to the account page', () => {
    expect(dashboardActivationUrl('en')).toBe(
      `${WEBSITE_ORIGIN}/en/login?next=/en/account`,
    );
  });

  it('keeps an Indonesian reader in Indonesian', () => {
    // The site has no server-side locale negotiation for these paths; the
    // prefix in the URL is the whole locale decision.
    expect(dashboardActivationUrl('id')).toBe(
      `${WEBSITE_ORIGIN}/id/login?next=/id/account`,
    );
  });

  it('falls back to English for an absent locale instead of building "/undefined/"', () => {
    for (const locale of [null, undefined, '']) {
      expect(dashboardActivationUrl(locale)).toBe(
        `${WEBSITE_ORIGIN}/en/login?next=/en/account`,
      );
    }
  });

  it('falls back for a locale the site does not serve', () => {
    // LocaleCode is 'en' | 'id' today, but a widened tuple must not silently
    // produce a path the Worker has no route for.
    expect(dashboardActivationUrl('fr')).toBe(
      `${WEBSITE_ORIGIN}/en/login?next=/en/account`,
    );
  });

  it('honours the caller-supplied fallback locale', () => {
    expect(dashboardActivationUrl(null, 'id')).toBe(
      `${WEBSITE_ORIGIN}/id/login?next=/id/account`,
    );
  });

  it('never points at the licence API host', () => {
    // Guard against a future "simplification" that swaps the origin: the JSON
    // API cannot serve a page, so this would regress the feature while every
    // other assertion here still passed.
    expect(dashboardActivationUrl('en')).not.toContain('license.');
    expect(dashboardActivationUrl('en')).not.toContain('/api/');
  });
});
