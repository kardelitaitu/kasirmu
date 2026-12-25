import { t, type Labels } from '../i18n/labels';
import { sameOriginPath } from './safe-next';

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
  'login.errorCors',
  'login.errorInvalidEmail',
  'login.errorLogin',
  'login.errorRateLimit',
  'login.errorSmtp',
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
  if (status === 503) return t(labels, 'login.errorSmtp');
  const known = serverError ? SERVER_ERROR_KEYS[serverError] : undefined;
  if (known) return t(labels, known);
  // Login lockout carries a variable wait: "too many failed attempts — …".
  if (serverError?.startsWith('too many failed attempts')) {
    return t(labels, 'login.errorRateLimit');
  }
  if (serverError) console.warn(`auth request failed (${status}): ${serverError}`);
  return t(labels, fallbackKey);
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
