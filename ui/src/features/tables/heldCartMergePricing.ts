//! Which of a tab's price settings a table merge cannot carry.
//!
//! A held cart stores its money configuration INSIDE `cart_data`
//! (`discountPercent`, `discountLabel`, `tipPercent`, `serviceChargeEnabled`,
//! `serviceChargePercent`), and the resume path re-arms those percentages
//! (`usePosHeldCarts.ts:512-517`). `TableManagementScreen.handleConfirmMergeTable`
//! concatenates the source tab's LINES into the destination's record and keeps the
//! destination's settings, which is the only thing one record can express — but done
//! silently it changes what the source's items cost: a 10 % staff discount on one tab
//! simply disappears, and a service charge the destination does not run is added to
//! the source's lines.
//!
//! There is no representation for two configurations in one tab, so the merge must be
//! REFUSED and the reason named. This module owns that decision so it can be tested
//! without driving the floor plan.

/** The money settings a held cart carries, with a tab's defaults applied. */
export interface HeldCartPriceSettings {
  discountPercent: number;
  tipPercent: number;
  serviceChargeEnabled: boolean;
  serviceChargePercent: number;
  /**
   * The exclusive tax ALREADY inside the tab's stored total, stamped by the writer
   * that parked it (`includedTaxMinor`, 0 when none applied or the stamp predates
   * the key). It is not a rate — it cannot be replayed, only reported — which is
   * why it is absent from `mergePriceConflict`.
   */
  includedTaxMinor: number;
}

/** The setting that makes two tabs unmergeable, in the order they are reported. */
export type MergePriceConflict = 'currency' | 'discount' | 'service' | 'tip';

/** One side of a proposed merge: the tab's currency plus its stored cart record. */
export interface HeldCartPriceInput {
  currency: string;
  cartData: string;
}

/**
 * Read a held cart's price settings.
 *
 * Tolerant on purpose: `cart_data` is a JSON string written by more than one
 * screen over several releases, so an unparsable or partial record is treated as
 * 'no charges configured' rather than throwing inside a merge. That matches what
 * the resume path does with the same record.
 */
export function readHeldCartPriceSettings(cartData: string): HeldCartPriceSettings {
  let parsed: Record<string, unknown> = {};
  try {
    const value: unknown = JSON.parse(cartData);
    if (value !== null && typeof value === 'object') parsed = value as Record<string, unknown>;
  } catch {
    parsed = {};
  }
  const num = (key: string): number => {
    const v = parsed[key];
    return typeof v === 'number' && Number.isFinite(v) ? v : 0;
  };
  // The tax stamp is an amount in minor units, not a rate: every writer
  // stamps only a positive integer, so a negative or fractional value is a
  // malformed/other-writer record. Read it as no stamp rather than passing
  // it to the merge sum (fractional minor units) or the printed bill
  // (added to the derived total, omitted as a row) -- and never round it,
  // which would invent money no writer charged. Rates above stay as
  // stored: the resume setters clamp/round them, mergePriceConflict
  // compares them as charged.
  const taxStamp = num('includedTaxMinor');
  return {
    discountPercent: num('discountPercent'),
    tipPercent: num('tipPercent'),
    serviceChargeEnabled: parsed['serviceChargeEnabled'] === true,
    serviceChargePercent: num('serviceChargePercent'),
    includedTaxMinor: Number.isInteger(taxStamp) && taxStamp > 0 ? taxStamp : 0,
  };
}

/**
 * The setting that stops these two tabs from becoming one, or `null` when they
 * price identically and a merge preserves both bills.
 *
 * Currency is checked first: adding minor units across two currencies produces a
 * total that is true in neither.
 */
export function mergePriceConflict(
  dest: HeldCartPriceInput,
  src: HeldCartPriceInput,
  storeCurrency = '',
): MergePriceConflict | null {
  // A blank tab currency is not a currency of its own: every other reader
  // in TableManagementScreen (bill print, move, seat, the combined record
  // below the merge) reads it as the store currency
  // (`full.currency || storeCurrency`), so a legacy/other-writer tab with
  // no code prices in the store code. Comparing the raw strings refused
  // blank-vs-store merges that change no bill, and reported the same
  // refusal for blank-vs-foreign without knowing which side was foreign.
  // Case/whitespace spellings of one code are likewise one currency.
  const effective = (code: string): string =>
    code.trim().toUpperCase() || storeCurrency.trim().toUpperCase();
  if (effective(dest.currency) !== effective(src.currency)) return 'currency';
  const d = readHeldCartPriceSettings(dest.cartData);
  const s = readHeldCartPriceSettings(src.cartData);
  // Compare the rate actually CHARGED, not the stored value. Resuming a tab
  // re-arms every rate through the cart setters (`usePosState.setDiscount` /
  // `setTipPercent` / `setServiceCharge`), and each setter applies
  // Math.max(0, Math.min(100, Math.round(percent))) -- so a legacy or
  // other-writer record carrying a negative, fractional, or above-100 rate
  // prices exactly like the clamped integer it resumes as, and the stored
  // difference must not refuse the merge. Service has the second
  // stored-but-uncharged shape: a POS-held tab stores the percent (cart
  // default 10) even with service off, while a reservation or legacy tab
  // stores neither key and reads as 0.
  const charged = (percent: number): number =>
    Math.max(0, Math.min(100, Math.round(percent)));
  if (charged(d.discountPercent) !== charged(s.discountPercent)) return 'discount';
  const chargedService = (t: HeldCartPriceSettings): number =>
    t.serviceChargeEnabled ? charged(t.serviceChargePercent) : 0;
  if (chargedService(d) !== chargedService(s)) return 'service';
  if (charged(d.tipPercent) !== charged(s.tipPercent)) return 'tip';
  return null;
}

/** Fluent id for each refusal, so the screen cannot ship a reason with no message. */
export const MERGE_PRICE_CONFLICT_IDS: Record<MergePriceConflict, string> = {
  currency: 'tables-toast-merge-refused-currency',
  discount: 'tables-toast-merge-refused-discount',
  service: 'tables-toast-merge-refused-service',
  tip: 'tables-toast-merge-refused-tip',
};