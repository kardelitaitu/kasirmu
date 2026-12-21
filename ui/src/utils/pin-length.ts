/**
 * The one place that says how long a staff PIN may be.
 *
 * Two surfaces used to disagree about that number: the Create-PIN form accepted
 * 4-8 digits (maxLength 8, rejecting anything shorter than 4) while every
 * surface that ASKS for a PIN capped the pad at four and auto-submitted there.
 * A 6-digit owner could therefore not sign in at all — the pad stopped at four,
 * the auto-submit sent the first four digits, and each of those attempts spent
 * one against the lockout.
 *
 * The bridge enforces only the minimum (`crates/kasirmu-bridge/src/auth.rs`:
 * `if args.pin.len() < 4`), so the maximum is a UI decision. Keeping both
 * numbers here, instead of copy-pasting 4 into four components, is what stops
 * the setter and the checker from drifting apart again.
 */

/** Shortest accepted PIN — mirrors the bridge's refusal boundary. */
export const PIN_MIN_LENGTH = 4;

/** Longest accepted PIN — matches the create form's `maxLength`. */
export const PIN_MAX_LENGTH = 8;

/**
 * Should the pad submit itself, given what it knows about this user's PIN?
 *
 * Only when the PIN is known to be finished: `expected` is the length this
 * device last saw succeed for THIS username. An unknown length never
 * auto-submits, because guessing costs a rejected attempt (and, at the pad's
 * rate limiter, a lockout) — the explicit button is the answer there.
 */
export function shouldAutoSubmit(entered: number, expected: number | null): boolean {
  return expected !== null && entered === expected;
}

/**
 * How many dots the pad should draw, and how many the label should promise.
 *
 * Three states, one formula: a remembered length is the dot count until the user
 * types past it; an unknown length grows a dot per digit from the minimum; and
 * once the entry outgrows the hint, the entry itself is the only truthful count.
 * Getting this wrong is what showed a six-digit owner a four-dot pad that said
 * "4 of 4" while they typed the fifth digit.
 */
export function pinDotCount(entered: number, expected: number | null): number {
  if (expected !== null) return Math.max(expected, entered);
  return Math.max(PIN_MIN_LENGTH, entered);
}

/**
 * Did the typed PIN outgrow the remembered length?
 *
 * True means the hint is stale rather than the typing wrong: the user is
 * entering a PIN longer than the one that last worked here, so the remembered
 * length no longer describes it. Surfaces use this to stop a wrong-length
 * attempt instead of submitting four digits of a six-digit PIN.
 */
export function pinOutgrewExpectation(entered: number, expected: number | null): boolean {
  return expected !== null && entered > expected;
}
