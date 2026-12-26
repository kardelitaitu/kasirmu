import { bffFetch, clearSession } from '../../lib/session';
import { expireDeadSession } from '../../lib/auth-flow';
import type { Device } from './AccountDevices';
import type { SignInMethod } from './AccountSignInMethods';

/**
 * Account API client for the dashboard island: the /me payload type, the
 * boundary parsers for the account endpoints, the session-authenticated
 * fetchers, and sign-out. Extracted from AccountView.tsx, which keeps the
 * state + render composition; these are plain functions (no React state),
 * and callers own every state update.
 *
 * BFF transport: every call is a relative /__oz/api/* path through
 * bffFetch (lib/session), which adds the CSRF header + credentials. The
 * Worker holds the session cookie and injects auth server-side, so this
 * module never sees a credential and needs no licence-origin URL — the
 * authed surface is not gated on runtime config.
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
 * section is dropped, malformed rows are filtered, and a non-object /me
 * body — or one without a valid tenant, which the server always sends —
 * is an error, not a subscription-only dashboard. A malformed list body
 * is likewise an error (null), never a false empty state.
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
  if (!me.tenant) throw new Error('me failed');
  return me;
}

function parseDevices(body: unknown): Device[] | null {
  if (!isRecord(body) || !Array.isArray(body.devices)) return null;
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

function parseIdentities(body: unknown): SignInMethod[] | null {
  if (!isRecord(body) || !Array.isArray(body.identities)) return null;
  return body.identities.flatMap((row): SignInMethod[] => {
    if (!isRecord(row)) return [];
    const id = stringField(row, 'id');
    const provider = stringField(row, 'provider');
    if (!id || !provider) return [];
    return [{ id, provider, email: stringField(row, 'email'), lastLogin: stringField(row, 'lastLogin') }];
  });
}

/**
 * Fetch /me once; returns the payload, or null when signed out.
 *
 * A 401 is a dead/absent cookie session: expireDeadSession clears the
 * local hints and the cookie so the dead identity cannot resurrect on
 * the next probe, and the caller renders anon. Any other failure throws
 * so the caller shows its error state instead of a false sign-out.
 */
export async function fetchMe(): Promise<MeResponse | null> {
  const res = await bffFetch('/__oz/api/web/me');
  if (res.status === 401) {
    await expireDeadSession();
    return null;
  }
  if (!res.ok) throw new Error('me failed');
  return parseMeResponse(await res.json());
}

/** Fetch the tenant's registered devices (best-effort; null on any error). */
export async function fetchDevices(): Promise<Device[] | null> {
  try {
    const res = await bffFetch('/__oz/api/web/devices');
    if (!res.ok) return null;
    return parseDevices(await res.json());
  } catch {
    return null;
  }
}

/** Fetch the tenant's linked sign-in methods (best-effort; null on any error). */
export async function fetchIdentities(): Promise<SignInMethod[] | null> {
  try {
    const res = await bffFetch('/__oz/api/web/identities');
    if (!res.ok) return null;
    return parseIdentities(await res.json());
  } catch {
    return null;
  }
}

/**
 * Sign out: the single clearSession call owns the bounded /__oz/logout
 * POST (Worker revokes + expires the cookie) and the local hint/legacy
 * cleanup. The redirect happens even if that call rejects — local
 * sign-out is guaranteed, never gated on the network.
 */
export async function signOut(locale: string): Promise<void> {
  try {
    await clearSession();
  } catch {
    // Bounded best-effort in clearSession; redirect regardless.
  }
  window.location.href = `/${locale}`;
}
