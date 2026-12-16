/** Parsed subscription payload from the license server's signed JSON. */
export interface LicensePayload {
  tenant_id: string;
  tier_key: string;
  status: string;
  max_stores: number;
  max_pos_instances: number;
  allowed_types: string[];
  starts_at: string;
  expires_at: string;
  grace_until: string;
  issued_at: string;
}

/**
 * Format an RFC 3339 date string for display in the active locale.
 *
 * A Free/local licence carries NO expiry, and `new Date(null)` is an Invalid
 * Date — `toLocaleDateString` then renders the literal string "Invalid Date"
 * instead of throwing, so the old `try/catch` never fired. Measured on the
 * tablet 2026-10-09: the licence screen read "Expires: Invalid Date" and
 * "Grace Period Until: Invalid Date". Absent or unparsable input now renders
 * an em dash, which is what the screen already uses for "no value".
 */
export function formatDate(
  rfc3339: string | null | undefined,
  locale: string,
): string {
  if (!rfc3339) return '\u2014';
  const d = new Date(rfc3339);
  if (Number.isNaN(d.getTime())) return '\u2014';
  try {
    return d.toLocaleDateString(locale, {
      year: 'numeric',
      month: 'long',
      day: 'numeric',
    });
  } catch {
    return rfc3339;
  }
}

/** Polling interval for server status checks.
 *
 * 5 minutes, not 30 seconds: the licence server meters a shared credential lane
 * (~5 requests/hour) and licence state simply does not change that fast, so a
 * 30-second poll spent ~120 requests/hour to learn nothing. This is a server-load
 * and battery trade-off — use the Refresh button for an immediate check. */
export const POLL_INTERVAL_MS = 300_000;

/** The ADR #58 §2.3 re-authentication window: 3 days before `expires_at`. */
export const REAUTH_WINDOW_MS = 3 * 24 * 60 * 60 * 1000;

/**
 * Whether the licence poll may run for this payload (ADR #58 §2.3 / §4a Q-B
 * option B).
 *
 * The rule from §2.3, arm for arm:
 *
 * - **Free tier** → never poll. There is no expiry to approach and nothing to
 *   revoke; the tier is the floor.
 * - **No/unparseable `expires_at`** → never poll. §2.3's `NULL` arm: a
 *   perpetual or lifetime licence has no window for the 3 days to precede, and
 *   a malformed timestamp must fail open rather than manufacture an obligation.
 * - **Outside the last 3 days** → never poll. The device operates on its
 *   locally stored signed subscription.
 * - **Inside the last 3 days** → poll. Re-authentication is owed.
 *
 * **Why gate at all.** The poll is the only live revocation path for a
 * connected device until the daemon ride-along shipped
 * (`platform/sync/src/daemon_tick.rs` `run_license_ride_along`), so the
 * daemon now carries that duty on its own 60–120s cadence for every
 * configured terminal — including one whose Settings screen is closed. Gating
 * this in-screen poll then costs no revocation latency while removing load
 * that scaled with *screens left open* rather than with tenants near renewal.
 *
 * Exported for the unit test; not part of the component's public API.
 */
export function shouldPollLicense(
  payload: Pick<LicensePayload, 'tier_key' | 'expires_at'> | null,
  nowMs: number,
): boolean {
  if (!payload) return false;
  if (payload.tier_key === 'free') return false;
  const expiresAt = Date.parse(payload.expires_at);
  if (Number.isNaN(expiresAt)) return false;
  return nowMs >= expiresAt - REAUTH_WINDOW_MS;
}
