/**
 * Session token access for the account portal (R1 — httpOnly cookie
 * migration). The Worker owns the session cookie on the marketing host
 * (kasir.mu); the browser reads it back same-origin from /__oz/session,
 * so the token never needs to live in XSS-readable sessionStorage in
 * production.
 *
 * Local dev (astro dev, no Worker) has no /__oz/session, so we fall back
 * to the sessionStorage token AuthForm still writes (the v1 mechanism).
 * The Worker-served production path is cookie-first.
 */

/**
 * The sessionStorage key for the session token — the ONLY place this string is
 * spelled in production code.
 *
 * Every read and every write (the three auth flows in AuthForm, SignupForm's
 * verification, logout cleanup) imports it from here. Before that it was
 * declared twice and written as a literal at eight sites, so a reader and a
 * writer could disagree about where the token lives — and one of those eight
 * lived in a module an island no longer imported at all. `lib/__tests__/
 * session.test.ts` bans a second spelling reappearing.
 *
 * The value is unchanged (`oz_session`): the retired v1 clients that still read
 * it in a no-Worker dev session must keep finding it in the same place.
 */
import { licenseApiUrl } from './runtime-config';
import { timedFetch } from './timed-fetch';

export const SESSION_STORAGE_KEY = 'oz_session';

/**
 * Resolve the current session token: prefer the httpOnly cookie via the
 * Worker's /__oz/session endpoint, falling back to sessionStorage when the
 * endpoint is absent (no-Worker dev) or returns no token.
 *
 * This is the SINGLE owner of session state. Every call site that needs to
 * know whether a user is signed in — the checkout CTA gate, the header nav,
 * the Midtrans path, the account portal — must go through this (or
 * `hasSession` below) rather than reading sessionStorage directly, so a
 * cookie-only session (sessionStorage cleared, a new tab, another tab) is
 * recognized everywhere. Reading sessionStorage alone was the regression this
 * module exists to prevent.
 */
/** The in-flight session probe, shared so concurrent callers issue ONE request. */
let inflightProbe: Promise<string | null> | null = null;

export async function getSessionToken(): Promise<string | null> {
  // The header resolves the session on load and again on astro:page-load, and
  // the checkout CTA also asks — without this, a single page view fired two or
  // three identical /__oz/session requests. Collapse them into one.
  if (!inflightProbe) {
    inflightProbe = probeSessionToken().finally(() => {
      inflightProbe = null;
    });
  }
  return inflightProbe;
}

async function probeSessionToken(): Promise<string | null> {
  try {
    const res = await timedFetch('/__oz/session', {}, 5_000);
    if (res.ok) {
      // Validate, never cast: the body is the Worker's, and a shape change
      // there must degrade to the storage fallback, not hand callers a
      // non-string "token" to send as a credential.
      const body: unknown = await res.json();
      if (body !== null && typeof body === 'object') {
        const token = (body as { token?: unknown }).token;
        if (typeof token === 'string' && token.trim()) return token;
      }
    }
  } catch {
    // No Worker / network error — fall through to sessionStorage.
  }
  try {
    // A blank stored value (another script, a half-finished logout) is not
    // a session; returning it would make hasSession() lie.
    const stored = window.sessionStorage.getItem(SESSION_STORAGE_KEY);
    return stored && stored.trim() ? stored : null;
  } catch {
    return null;
  }
}

/**
 * The last signed-in state `hasSession()` resolved to, or `null` before the
 * first resolve completes.
 *
 * Module scope is deliberate: a client-router navigation keeps the same JS
 * realm, so this survives the swap that replaces the header DOM. The header
 * reads it through `getCachedHasSession()` to paint the signed-in label in the
 * SAME frame the new page swaps in, instead of waiting out a second
 * `/__oz/session` round trip (measured on the live site 2026-10-11: the
 * swapped-in header showed "Masuk" for 156-169ms before correcting itself).
 *
 * It is a paint hint, never an answer: every navigation still revalidates
 * through `hasSession()`, so a stale value self-corrects one round trip later.
 * A wrong hint costs one frame of the previous label — the same thing that
 * happened on every navigation before this cache existed.
 */
let cachedHasSession: boolean | null = null;

/**
 * The last resolved signed-in state, or `null` if none has resolved yet.
 * Synchronous by design, so a caller inside an `astro:after-swap` handler can
 * update the DOM before the browser paints.
 */
export function getCachedHasSession(): boolean | null {
  return cachedHasSession;
}

/**
 * Whether the user is signed in, cookie-first. Async because the httpOnly
 * cookie is not readable from JS — the Worker's /__oz/session endpoint is the
 * only way to see it. Callers must not substitute a synchronous
 * sessionStorage read: that treats a new tab with a valid cookie as signed
 * out (the bug this fixes).
 */
export async function hasSession(): Promise<boolean> {
  // Boolean(), not `!== null`: an empty-string sessionStorage token is not a
  // session (matches the old synchronous `Boolean(sessionStorage.get(...))`).
  const value = Boolean(await getSessionToken());
  cachedHasSession = value;
  return value;
}

/**
 * Forget the cached signed-in state, so the next `getCachedHasSession()` is
 * `null` and the next `hasSession()` is guaranteed to re-probe.
 *
 * Call this when something changes the session out from under us — sign-in,
 * sign-out — so the paint hint cannot contradict the new state for even one
 * navigation. Only exported for that; nothing in the render path calls it.
 */
export function invalidateSessionCache(): void {
  cachedHasSession = null;
}

/**
 * The sessionStorage key for the cached signed-in email (checkout prefill) —
 * like the token above, the ONLY place `oz_email` is spelled.
 *
 * Every site that touches it imports this: the three post-auth caches in
 * AuthForm, SignupForm's verification, and paddle (the prefill read, the /me
 * cache write, and the logout cleanup that must take the email with the token
 * so the next account on the browser is not prefilled with the previous user's
 * address). Before that it was declared twice — here and as `paddle.EMAIL_KEY`
 * — and written as a literal at four more sites, so a writer and the reader
 * could name different keys. `lib/__tests__/session.test.ts` bans a second
 * spelling reappearing.
 */
export const EMAIL_STORAGE_KEY = 'oz_email';

/**
 * Clear the full local session: the token AND the cached email. The
 * email cache must die with the token — otherwise the next account on
 * the same browser would get the previous user's email prefilled in
 * checkout, attaching the subscription to the wrong tenant (the
 * webhook reads custom_data.email). Moved from components/paddle.ts so
 * session cleanup does not pull the checkout wrapper into an island's
 * initial closure; paddle.ts re-exports it.
 */
export function clearSession(): void {
  try {
    window.sessionStorage.removeItem(SESSION_STORAGE_KEY);
    window.sessionStorage.removeItem(EMAIL_STORAGE_KEY);
  } catch {
    // Storage unavailable (private mode) — nothing to clear.
  }
}

/**
 * The signed-in user's email: cached in sessionStorage (set by AuthForm
 * after verify), else fetched from /me. Returns null when not signed in
 * or the API is unreachable.
 *
 * R1: the token is resolved cookie-first via getSessionToken (the Worker's
 * /__oz/session httpOnly cookie, falling back to sessionStorage for
 * no-Worker dev), so a cookie-signed-in session — where sessionStorage may
 * have been cleared — still resolves the email for checkout prefill.
 * Moved from components/paddle.ts (see clearSession); paddle.ts re-exports.
 */
export async function getSessionEmail(): Promise<string | null> {
  try {
    const cached = window.sessionStorage.getItem(EMAIL_STORAGE_KEY);
    const token = await getSessionToken();
    // Cached email is bound to the stored token that produced it. A cookie
    // identity differing from storage (e.g. Google sign-in as B over A's
    // tab) must re-resolve from /me, never prefill A's email for B.
    if (cached && token && token === window.sessionStorage.getItem(SESSION_STORAGE_KEY)) return cached;
    // Resolved per call, NOT at module scope: `licenseApiUrl()` reads
    // window.__OZ_CONFIG__, which /__oz/runtime-config.js can assign after this
    // module is evaluated (the script is deferred). A module-scope capture would
    // freeze the pre-config undefined and silently skip the fetch, prefilling
    // checkout with no email — the same late-config failure midtrans.ts had.
    const api = licenseApiUrl();
    if (!token || !api) return null;
    const res = await timedFetch(`${api}/api/v1/web/me`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    if (!res.ok) return null;
    const data: unknown = await res.json();
    const tenant = data !== null && typeof data === 'object'
      ? (data as { tenant?: unknown }).tenant
      : undefined;
    const rawEmail = tenant !== null && typeof tenant === 'object'
      ? (tenant as { email?: unknown }).email
      : undefined;
    const email = typeof rawEmail === 'string' && rawEmail ? rawEmail : null;
    // Cache only when no DIFFERENT stored identity owns the cache (the
    // cookie-only path, storage empty, still caches for prefill).
    // Caching divergent cookie B's email over stored A's cache poisons
    // the fallback: cookie expires, storage token A resolves again, and
    // the cached B email would be returned for A.
    const storedToken = window.sessionStorage.getItem(SESSION_STORAGE_KEY);
    if (email && (!storedToken || token === storedToken)) {
      window.sessionStorage.setItem(EMAIL_STORAGE_KEY, email);
    }
    return email;
  } catch {
    return null;
  }
}
