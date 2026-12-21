/**
 * What this device has learned about a PIN's length, per username.
 *
 * A pad that auto-submits has to know when the PIN is finished, and there are
 * exactly three places that knowledge could come from:
 *
 * 1. The server. Closed: `checkUsername` deliberately returns a uniform
 *    `{ proceed: true }` so the pre-check cannot be used to enumerate accounts
 *    (STAFF-06), and returning a per-user PIN length would reopen exactly that
 *    oracle. The session lock does not call the server at all.
 * 2. The user, every time — the explicit submit button. Correct, but it costs a
 *    tap on every operator switch and every price override, all day on a POS.
 * 3. A previous success on this device. That is this module.
 *
 * A remembered length is only ever a hint about WHEN to auto-submit. It is
 * never a substitute for verification, it grants nothing, and it lives in
 * localStorage next to the other per-device conveniences. A wrong hint costs
 * one rejected attempt and a tap — never a lockout, because every surface
 * falls back to its button.
 *
 * Matches the spirit of `link-error.ts`: the value is device-local state, and
 * a storage failure must degrade to "ask the user" rather than throw.
 */

import { PIN_MAX_LENGTH, PIN_MIN_LENGTH } from './pin-length';

/**
 * localStorage key. Declared as a const literal so `storageKeyPins.test.ts`
 * pins it: a silent rename would drop every remembered length on every device.
 */
export const PIN_LENGTHS_KEY = 'kasirmu-pin-lengths';

/** How many usernames to keep. A terminal is shared, but not by thousands. */
const MAX_REMEMBERED = 12;

/** Keys are usernames, so normalise the same way the login path does. */
function normalise(username: string): string {
  return username.trim().toLowerCase();
}

function readAll(): Record<string, number> {
  try {
    const raw = localStorage.getItem(PIN_LENGTHS_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== 'object' || parsed === null) return {};
    const out: Record<string, number> = {};
    for (const [user, len] of Object.entries(parsed as Record<string, unknown>)) {
      // Validate on the way IN: this key outlives the code that wrote it, and a
      // hand-edited or half-migrated value must not steer a pad.
      if (typeof len === 'number' && Number.isInteger(len) && len >= PIN_MIN_LENGTH && len <= PIN_MAX_LENGTH) {
        out[user] = len;
      }
    }
    return out;
  } catch {
    return {};
  }
}

/**
 * The PIN length this device last saw succeed for `username`, if any.
 *
 * Returns `null` for an unknown user, a malformed store, or a blocked
 * localStorage — all three mean the same thing to the caller: do not guess.
 */
export function rememberedPinLength(username: string): number | null {
  const key = normalise(username);
  if (!key) return null;
  const all = readAll();
  return Object.prototype.hasOwnProperty.call(all, key) ? all[key] ?? null : null;
}

/**
 * Record that `username` just signed in with a PIN of `length` digits.
 *
 * Called only after the credentials were VERIFIED — never on a failed attempt,
 * which would teach the device the length of a typo. Storage failures are
 * swallowed: losing the memo costs one tap, never a sign-in.
 */
export function rememberPinLength(username: string, length: number): void {
  const key = normalise(username);
  if (!key) return;
  if (!Number.isInteger(length) || length < PIN_MIN_LENGTH || length > PIN_MAX_LENGTH) return;
  try {
    const all = readAll();
    // Re-insert rather than assign, so a returning user moves to the end and the
    // trim below evicts the least recently used name instead of the oldest one.
    delete all[key];
    all[key] = length;
    const keys = Object.keys(all);
    for (const stale of keys.slice(0, Math.max(0, keys.length - MAX_REMEMBERED))) {
      delete all[stale];
    }
    localStorage.setItem(PIN_LENGTHS_KEY, JSON.stringify(all));
  } catch { /* quota or disabled storage: the memo is optional by design */ }
}
