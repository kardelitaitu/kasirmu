/**
 * BFF session identity for the customer site. The Worker holds the session
 * token in the httpOnly cookie and injects it server-side on /__oz/auth/*
 * and /__oz/api/*; page JS never possesses the token — it only learns
 * identity ({signedIn, email}) from /__oz/session.
 *
 * This module is the SINGLE owner of session state: the shared BFF fetch
 * wrapper, the identity probe, the header paint hint, and logout. Callers
 * must not read storage for session state — the legacy oz_session/oz_email
 * keys a pre-BFF build wrote are scrubbed here, never read.
 */
import { timedFetch } from './timed-fetch';

/**
 * Fetch a same-origin BFF route (/__oz/auth/*, /__oz/api/*, /__oz/logout).
 * Adds the X-Oz-Bff custom header the Worker requires on mutating calls
 * (a cross-site form/simple request cannot set it — CSRF belt to
 * SameSite=Lax's braces) and same-origin credentials so the httpOnly
 * session cookie rides along. Bounded by timedFetch; the abort lands in
 * the caller's catch as a network fault.
 */
export function bffFetch(path: string, init: RequestInit = {}, timeoutMs = 15_000): Promise<Response> {
  const headers = new Headers(init.headers);
  headers.set('X-Oz-Bff', '1');
  return timedFetch(path, { ...init, headers, credentials: 'same-origin' }, timeoutMs);
}

export interface SessionIdentity {
  signedIn: boolean;
  email: string | null;
}

const SIGNED_OUT: SessionIdentity = { signedIn: false, email: null };

/** Remove pre-BFF storage keys; a token there must not outlive cutover. */
function scrubLegacyStorage(): void {
  try {
    window.sessionStorage.removeItem('oz_session');
    window.sessionStorage.removeItem('oz_email');
  } catch {
    // Storage unavailable (private mode) — nothing to scrub.
  }
}

// Scrub on first load too, not only when something probes identity: a
// page that never asks must not leave a legacy token sitting in storage.
if (typeof window !== 'undefined') scrubLegacyStorage();

/**
 * The last signed-in state resolved, or `null` before the first resolve.
 * Module scope survives client-router swaps (same JS realm), so the header
 * can paint the correct label in the swap's own frame via
 * `getCachedHasSession()` instead of waiting out a probe round trip.
 * A paint hint, never an answer: navigations still revalidate.
 */
let cachedHasSession: boolean | null = null;

/** Last resolved signed-in state, synchronously, for pre-paint use. */
export function getCachedHasSession(): boolean | null {
  return cachedHasSession;
}

/**
 * Forget the cached signed-in state so the next paint hint is `null` and
 * the next probe is guaranteed fresh. Call when the session changes out
 * from under us (sign-in, sign-out).
 */
export function invalidateSessionCache(): void {
  cachedHasSession = null;
}

/** The in-flight identity probe, shared so concurrent callers issue ONE request. */
let inflightProbe: Promise<SessionIdentity> | null = null;

/**
 * Who the cookie says we are. Validates the body shape (never casts): a
 * malformed answer, a non-OK status, or no Worker at all degrades to
 * signed-out. The legacy `token` field a deploy-A Worker still returns is
 * deliberately never read.
 */
export function getSessionIdentity(): Promise<SessionIdentity> {
  scrubLegacyStorage();
  if (!inflightProbe) {
    inflightProbe = probeSessionIdentity().finally(() => {
      inflightProbe = null;
    });
  }
  return inflightProbe;
}

async function probeSessionIdentity(): Promise<SessionIdentity> {
  let identity = SIGNED_OUT;
  try {
    const res = await bffFetch('/__oz/session', {}, 5_000);
    if (res.ok) {
      const body: unknown = await res.json();
      if (body !== null && typeof body === 'object') {
        const { signedIn, email } = body as { signedIn?: unknown; email?: unknown };
        if (typeof signedIn === 'boolean') {
          identity = {
            signedIn,
            email: signedIn && typeof email === 'string' && email ? email : null,
          };
        }
      }
    }
  } catch {
    // No Worker / network error — signed-out is the safe answer.
  }
  cachedHasSession = identity.signedIn;
  return identity;
}

/** Whether the cookie session is signed in (identity probe, deduped). */
export async function hasSession(): Promise<boolean> {
  return (await getSessionIdentity()).signedIn;
}

/**
 * The signed-in user's email for checkout prefill: from identity when the
 * Worker states it, else from the BFF /me route (the cookie authed it
 * server-side). Null when signed out or unreachable. No storage cache —
 * identity comes from the cookie, one source, so one account's email can
 * never prefill another's checkout.
 */
export async function getSessionEmail(): Promise<string | null> {
  try {
    const identity = await getSessionIdentity();
    if (identity.email) return identity.email;
    if (!identity.signedIn) return null;
    const res = await bffFetch('/__oz/api/web/me');
    if (!res.ok) return null;
    const data: unknown = await res.json();
    const tenant = data !== null && typeof data === 'object'
      ? (data as { tenant?: unknown }).tenant
      : undefined;
    const email = tenant !== null && typeof tenant === 'object'
      ? (tenant as { email?: unknown }).email
      : undefined;
    return typeof email === 'string' && email ? email : null;
  } catch {
    return null;
  }
}

/**
 * Sign out locally and at the Worker: scrub legacy storage, drop the paint
 * hint to signed-out, and POST /__oz/logout (X-Oz-Bff via bffFetch) so the
 * Worker expires the httpOnly cookie — page JS cannot delete it itself.
 * The storage/hint half runs synchronously; the POST is bounded
 * best-effort and never throws, so fire-and-forget callers are safe.
 * `redirect: 'manual'` keeps the Worker's 302 from navigating the fetch.
 */
export async function clearSession(timeoutMs = 3_000): Promise<void> {
  scrubLegacyStorage();
  cachedHasSession = false;
  try {
    await bffFetch('/__oz/logout', { method: 'POST', redirect: 'manual' }, timeoutMs);
  } catch {
    // No Worker / network error — local state is already cleared.
  }
}
