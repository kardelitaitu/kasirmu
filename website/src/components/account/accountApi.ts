import { clearSession, getSessionToken, SESSION_STORAGE_KEY } from '../../lib/session';
import { authFetch, expireDeadSession } from '../../lib/auth-flow';
import type { Device } from './AccountDevices';
import type { SignInMethod } from './AccountSignInMethods';

/**
 * Account API client for the dashboard island: the /me payload type, the
 * boundary parsers for the account endpoints, the session-authenticated
 * fetchers, and sign-out. Extracted from AccountView.tsx, which keeps the
 * state + render composition; these are plain functions (no React state),
 * so callers thread the current API URL in and own every state update.
 *
 * Statically imported by AccountView, exactly like accountShared.ts: this
 * code was already in the island's initial closure, and the deferred
 * sections in this folder are the ones split out by astro.config.mjs.
 */

export interface MeResponse {
  tenant?: {
    email: string;
    emailVerified: boolean;
    status: string;
  };
  license?: {
    key: string;
    tierKey: string;
    status: string;
    expiresAt?: string;
  };
  subscription?: {
    tierKey: string;
    status: string;
    startsAt?: string;
    expiresAt?: string;
    graceUntil?: string;
    /** Pause window (RFC3339) while paused, null/absent otherwise. */
    pausedAt?: string;
    pausedUntil?: string;
    /** Vertical-bundle id (C3.2) this subscription was purchased with. */
    bundleId?: string;
  };
}


/**
 * Boundary validation for the account API payloads. These bodies used to be
 * cast straight to their interfaces, so a server-side shape change rendered
 * `undefined` fields or threw inside a section. The parsers keep only the
 * fields the dashboard reads, with the types it reads them as: a malformed
 * section is dropped (the section simply does not render), malformed rows
 * are filtered, and a non-object /me body is an error, not a dashboard.
 * Unknown extra fields are ignored, so additive server changes stay safe.
 */
function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function stringField(record: Record<string, unknown>, key: string): string | undefined {
  const value = record[key];
  return typeof value === 'string' && value ? value : undefined;
}

function parseMeResponse(body: unknown): MeResponse {
  if (!isRecord(body)) throw new Error('me failed');
  const me: MeResponse = {};
  if (isRecord(body.tenant)) {
    const email = stringField(body.tenant, 'email');
    const status = stringField(body.tenant, 'status');
    if (email && status) {
      me.tenant = { email, emailVerified: body.tenant.emailVerified === true, status };
    }
  }
  if (isRecord(body.license)) {
    const key = stringField(body.license, 'key');
    const tierKey = stringField(body.license, 'tierKey');
    const status = stringField(body.license, 'status');
    if (key && tierKey && status) {
      me.license = { key, tierKey, status, expiresAt: stringField(body.license, 'expiresAt') };
    }
  }
  if (isRecord(body.subscription)) {
    const tierKey = stringField(body.subscription, 'tierKey');
    const status = stringField(body.subscription, 'status');
    if (tierKey && status) {
      me.subscription = {
        tierKey,
        status,
        startsAt: stringField(body.subscription, 'startsAt'),
        expiresAt: stringField(body.subscription, 'expiresAt'),
        graceUntil: stringField(body.subscription, 'graceUntil'),
        pausedAt: stringField(body.subscription, 'pausedAt') ?? stringField(body.subscription, 'paused_at'),
        pausedUntil: stringField(body.subscription, 'pausedUntil') ?? stringField(body.subscription, 'paused_until'),
        bundleId: stringField(body.subscription, 'bundleId'),
      };
    }
  }
  return me;
}

function parseDevices(body: unknown): Device[] {
  if (!isRecord(body) || !Array.isArray(body.devices)) return [];
  return body.devices.flatMap((row): Device[] => {
    if (!isRecord(row)) return [];
    const machineId = stringField(row, 'machine_id');
    if (!machineId) return [];
    return [{
      id: stringField(row, 'id'),
      machine_id: machineId,
      created: stringField(row, 'created'),
      revoked_at: typeof row.revoked_at === 'string' ? row.revoked_at : null,
      status: stringField(row, 'status'),
    }];
  });
}

function parseIdentities(body: unknown): SignInMethod[] {
  if (!isRecord(body) || !Array.isArray(body.identities)) return [];
  return body.identities.flatMap((row): SignInMethod[] => {
    if (!isRecord(row)) return [];
    const id = stringField(row, 'id');
    const provider = stringField(row, 'provider');
    if (!id || !provider) return [];
    return [{ id, provider, email: stringField(row, 'email'), lastLogin: stringField(row, 'lastLogin') }];
  });
}

/**
 * Fetch /me once; returns the payload, or null when signed out (token cleared).
 *
 * `api` is threaded in rather than closed over. `API` comes from
 * `licenseApiUrl()`, which returns whatever is known at call time, and the
 * three callers do not all run under the same render: the mount effect and
 * `pollAfterCheckout` run in the render that produced them, while the revoke
 * and unlink handlers run later. Passing the URL makes each caller use the
 * value of the render it is actually running in, rather than one captured at
 * mount.
 */
export async function fetchMe(api: string | undefined): Promise<MeResponse | null> {
  const token = await getSessionToken();
  if (!token || !api) return null;
  const res = await authFetch(`${api}/api/v1/web/me`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  if (res.status === 401) {
    // Expired/revoked session — clear storage AND expire the cookie, or
    // the dead cookie identity resurrects on the next probe; caller anon.
    await expireDeadSession();
    return null;
  }
  if (!res.ok) throw new Error('me failed');
  return parseMeResponse(await res.json());
}

/** Fetch the tenant's registered devices (best-effort; null on any error). */
export async function fetchDevices(api: string | undefined): Promise<Device[] | null> {
  const token = await getSessionToken();
  if (!token || !api) return null;
  try {
    const res = await authFetch(`${api}/api/v1/web/devices`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    if (!res.ok) return null;
    return parseDevices(await res.json());
  } catch {
    return null;
  }
}

/** Fetch the tenant's linked sign-in methods (best-effort; null on any error). */
export async function fetchIdentities(api: string | undefined): Promise<SignInMethod[] | null> {
  const token = await getSessionToken();
  if (!token || !api) return null;
  try {
    const res = await authFetch(`${api}/api/v1/web/identities`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    if (!res.ok) return null;
    return parseIdentities(await res.json());
  } catch {
    return null;
  }
}

/** Sign out: clear locally first; remote/cookie logout is bounded best-effort. */
export async function signOut(api: string | undefined, locale: string): Promise<void> {
  // Capture the stored token synchronously; only a cookie-only session
  // needs the probe, and that probe is raced at 250ms — the 5s session
  // probe must never gate local clearing or redirect (parked major).
  let stored: string | null = null;
  try { stored = window.sessionStorage.getItem(SESSION_STORAGE_KEY); } catch { /* private mode */ }
  clearSession();
  const token = stored?.trim() ? stored : await Promise.race([
    getSessionToken().catch(() => null),
    new Promise<null>((resolve) => setTimeout(() => resolve(null), 250)),
  ]);
  const attempts: Promise<unknown>[] = [
    authFetch('/__oz/logout', { method: 'POST', redirect: 'manual' }, 1_000).catch(() => undefined),
  ];
  if (api && token) {
    attempts.push(authFetch(`${api}/api/v1/web/logout`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${token}` },
    }, 1_000).catch(() => undefined));
  }
  await Promise.allSettled(attempts);
  window.location.href = `/${locale}`;
}
