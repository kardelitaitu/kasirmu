import { t, type Labels } from '../i18n/labels';
import { sameOriginPath } from './safe-next';
import { timedFetch } from './timed-fetch';
import { clearSession } from './session';

/**
 * Shared funnel plumbing for the auth islands: localized server errors and
 * return-target preservation.
 *
 * Server errors: the licence server answers English message strings, not
 * codes (apps/license-server/web_password.go, web_otp.go). Appending that
 * text verbatim to a localized sentence leaked English — and internal
 * detail — into the id UI. Known messages map to dictionary keys; anything
 * unknown falls back to the caller's localized sentence and the raw detail
 * goes to the console for support/debugging, never the page.
 */
const SERVER_ERROR_KEYS: Record<string, string> = {
  'rate limit exceeded, try again later': 'login.errorRateLimit',
  'origin not allowed': 'login.errorCors',
  'email delivery is not configured': 'login.errorSmtp',
  'email is required': 'login.errorInvalidEmail',
  'email must be a valid address': 'login.errorInvalidEmail',
  'invalid email or password': 'login.errorLogin',
  'invalid or expired code': 'login.errorVerify',
  'email and 6-digit code are required': 'login.errorVerify',
  'an account with this email already exists': 'signup.errorExists',
  'password must be at least 8 characters with at least 3 of: lowercase, uppercase, number, symbol':
    'signup.errorPasswordPolicy',
  'passwords do not match': 'password.mismatch',
};

/** Every dictionary key `localizedServerError` can return, for label lists. */
export const AUTH_FLOW_LABELS = [
  'login.contactSupport',
  'login.errorCors',
  'login.errorInvalidEmail',
  'login.errorLogin',
  'login.errorRateLimit',
  'login.errorOffline',
  'login.errorSmtp',
  'login.errorUnavailable',
  'login.errorVerify',
  'password.mismatch',
  'signup.errorExists',
  'signup.errorPasswordPolicy',
] as const;

export function localizedServerError(
  labels: Labels,
  status: number,
  serverError: string | undefined,
  fallbackKey: string,
): string {
  // Status classes keep their established sentences (429/403/503 meant the
  // same thing at every call site before this helper existed).
  if (status === 429) return t(labels, 'login.errorRateLimit');
  if (status === 403) return t(labels, 'login.errorCors');
  const known = serverError ? SERVER_ERROR_KEYS[serverError] : undefined;
  if (known) return t(labels, known);
  // Any other 5xx is our fault: the caller's fallback can blame the code or
  // credentials ("invalid or expired code"), which must never stand in for
  // a server outage. The known SMTP 503 sentence above is the one exception.
  if (isServiceFaultStatus(status)) {
    if (serverError) console.warn(`auth request failed (${status}): ${serverError}`);
    return t(labels, 'login.errorUnavailable');
  }
  // Login lockout carries a variable wait: "too many failed attempts — …".
  if (serverError?.startsWith('too many failed attempts')) {
    return t(labels, 'login.errorRateLimit');
  }
  if (serverError) console.warn(`auth request failed (${status}): ${serverError}`);
  return t(labels, fallbackKey);
}

/** True when the failure is ours (5xx), so the UI offers contact, not blame. */
export function isServiceFaultStatus(status: number): boolean {
  return status >= 500;
}

/**
 * A thrown fetch (unreachable API, DNS, abort) is also our-side from the
 * visitor's seat — except when the browser itself reports offline, which
 * is theirs to fix and worth saying plainly.
 */
export function localizedNetworkError(labels: Labels): string {
  return typeof navigator !== 'undefined' && navigator.onLine === false
    ? t(labels, 'login.errorOffline')
    : t(labels, 'login.errorUnavailable');
}

/**
 * Auth requests time out instead of spinning forever on a hung connection;
 * the abort lands in the caller's catch as a service fault. 15s is generous
 * for an OTP round-trip on a slow mobile link.
 */
export function authFetch(url: string, init: RequestInit, timeoutMs = 15_000): Promise<Response> {
  return timedFetch(url, init, timeoutMs);
}

/**
 * Establish the just-authenticated identity as the cookie identity.
 *
 * Cookie-first session resolution means a stale cookie for account A would
 * otherwise shadow fresh sessionStorage for account B after signup, or after
 * login when exchange issuance fails. Exchange B into the cookie; if that
 * cannot be done, expire A's cookie so B's stored token is the fallback.
 */
export async function freshSessionTarget(
  api: string | undefined,
  token: string | null,
  target: string,
): Promise<string> {
  if (api && token) {
    try {
      const res = await authFetch(`${api}/api/v1/web/exchange-issue`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` },
      });
      if (res.ok) {
        const body = await res.json() as { code?: unknown };
        // Validate, never cast: a truthy non-string code would navigate
        // with code=[object Object], skip stale-cookie expiry, and let
        // the previous cookie identity win over the fresh token.
        if (typeof body.code === 'string' && body.code) {
          const u = new URL(target, window.location.origin);
          u.searchParams.set('code', body.code);
          return u.pathname + u.search + u.hash;
        }
      }
    } catch { /* fall through to stale-cookie expiry */ }
  }
  await clearStaleSessionCookie();
  return target;
}

/** Expire any prior cookie identity without touching fresh sessionStorage. */
export async function clearStaleSessionCookie(timeoutMs = 3_000): Promise<void> {
  try {
    await authFetch('/__oz/logout', { method: 'POST', redirect: 'manual' }, timeoutMs);
  } catch { /* no Worker: storage fallback already owns identity */ }
}

/**
 * A server-confirmed dead session (401): clear storage AND expire the
 * cookie. Clearing storage alone left the dead cookie token to resurrect
 * on the next cookie-first probe — header/checkout said signed-in while
 * the account page said anon, looping through the same 401. Storage
 * clears synchronously; cookie expiry is bounded best-effort.
 */
export async function expireDeadSession(): Promise<void> {
  clearSession();
  await clearStaleSessionCookie(1_000);
}

/** Tier/bundle hints the pricing gate carries; shape-checked, never trusted raw. */
const HINT_RE = /^[a-z][a-z0-9_]*$/;

function hintParams(params: URLSearchParams): [string, string][] {
  const out: [string, string][] = [];
  for (const key of ['tier', 'bundle']) {
    const value = params.get(key);
    if (value && HINT_RE.test(value)) out.push([key, value]);
  }
  return out;
}

/**
 * Where auth should land: validated `?next=` (sameOriginPath) with the
 * pricing gate's tier/bundle hints re-attached, so checkout intent survives
 * the round-trip. The server re-validates `next` on the Google path
 * (oauthNextPath); this is the client half of the same guard.
 */
export function authReturnTarget(locale: string, search: string): string {
  const params = new URLSearchParams(search);
  const target = sameOriginPath(params.get('next'), `/${locale}/account`);
  const hints = hintParams(params).filter(
    ([key]) => !new URLSearchParams(target.split('?')[1] ?? '').has(key),
  );
  if (!hints.length) return target;
  const sep = target.includes('?') ? '&' : '?';
  return target + sep + hints.map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&');
}

/**
 * Dashboard-gate ?redirect= target: https on the two auth subdomains
 * only. Hostname alone would let http://admin... carry the one-time
 * exchange code over plaintext (canonical redirect preserves query).
 */
export function dashboardRedirectUrl(raw: string | null): URL | null {
  if (!raw) return null;
  try {
    const u = new URL(raw);
    const hostOk = u.hostname === 'dashboard.kasir.mu' || u.hostname === 'admin.kasir.mu';
    return u.protocol === 'https:' && !u.port && hostOk ? u : null;
  } catch { return null; }
}

/** Google start URL carrying the return target through the OAuth round-trip. */
export function googleStartHref(api: string, locale: string, search: string): string {
  return `${api}/api/v1/web/oauth/google/start?next=${encodeURIComponent(authReturnTarget(locale, search))}`;
}

/**
 * Query suffix for login↔signup cross-links, so switching forms mid-funnel
 * does not drop the return target or pricing hints. Invalid `next` is
 * dropped rather than propagated.
 */
export function authQuerySuffix(search: string): string {
  const params = new URLSearchParams(search);
  const parts: string[] = [];
  const next = params.get('next');
  if (next && sameOriginPath(next, '') === next) {
    parts.push(`next=${encodeURIComponent(next)}`);
  }
  for (const [k, v] of hintParams(params)) parts.push(`${k}=${encodeURIComponent(v)}`);
  return parts.length ? `?${parts.join('&')}` : '';
}
