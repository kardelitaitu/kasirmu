/**
 * @file mdrPercent.ts
 * @description The one grammar for the merchant's QRIS MDR percentage.
 *
 * The "MDR Fee (%)" field on the restaurant payments screen stores a rate into the
 * qris rail's parameters bag. Nothing in this repository applies that rate yet (the
 * QRIS charge path sends the payable amount with no fee), so the value is recorded
 * for the merchant's own reconciliation rather than used in money math. It must still
 * be readable by the engine that WILL apply it: `calculate_percentage_fee` in
 * `crates/qris-core/src/amount.rs` accepts a non-negative decimal string with at most
 * four fractional digits and rejects signs, exponents and multi-dot text. A control
 * that stores 'abc' or '-0.5' would hand that engine an input it is documented to
 * refuse, and nothing would ever report the mismatch.
 *
 * `parseMdrPercent` is that grammar, deliberately kept as text: the fee engine parses
 * the string itself (never a float), so normalising through Number here would
 * reintroduce the float the currency rules forbid.
 */

/** The grammar `crates/qris-core/src/amount.rs` accepts: digits, an optional dot, up to
 *  four fractional digits. A trailing dot is legal there ('1.' == 1), so it is legal
 *  here. */
export const MDR_PERCENT_RE = /^\d+(?:\.\d{0,4})?$/;

/** Trim and validate a typed MDR percentage. Returns the trimmed string the engine can
 *  read, or null when the text is not a representable rate. An empty string is NOT a
 *  rate — callers treat 'no value' before they narrow the type. */
export function parseMdrPercent(raw: string): string | null {
  const text = raw.trim();
  return MDR_PERCENT_RE.test(text) ? text : null;
}
