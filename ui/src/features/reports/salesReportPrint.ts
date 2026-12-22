//! Print payload for the sales report: ONE sheet per currency.
//!
//! The printed report used to sum every revenue row into a single `totalMinor`
//! and stamp it with `revenueTotals[0].currency`. On a period spanning two
//! currencies that prints a number that is true in NEITHER: IDR 100 000 + USD
//! 5 000 came out as "Rp 105.000" on paper. A receipt body carries one currency
//! per money field, so the shape that can be honoured is a sheet per currency —
//! each one internally consistent, and nothing fabricated to bridge them.
//!
//! This module holds only that decision, so it is testable without rendering the
//! screen or a printer.

import type { TopProductRow } from '@/api/reports';
import type { CurrencyTotal } from './revenueTotals';

/** One printable sheet: a single currency, its subtotal, and its own products. */
export interface SalesReportPrintSheet {
  /** ISO-4217 code every money field on this sheet is denominated in. */
  currency: string;
  /** The period's revenue in `currency`, in minor units. */
  subtotalMinor: number;
  /** Top products attributed to `currency`, in minor units, largest first as given. */
  items: ReadonlyArray<{ name: string; quantity: number; totalMinor: number }>;
}

/**
 * Build one sheet per currency present in the period.
 *
 * Items are filtered to their OWN currency rather than shared across sheets: a
 * product row is per (product, currency) (REP-06), and printing a USD product
 * line under an IDR subtotal is the same class of falsehood as summing the
 * subtotals. Order follows `revenueTotals` (first-seen), so a single-currency
 * period yields exactly one sheet and the printed output is unchanged.
 */
export function buildSalesReportPrintSheets(
  revenueTotals: ReadonlyArray<CurrencyTotal>,
  topProducts: ReadonlyArray<TopProductRow>,
): SalesReportPrintSheet[] {
  return revenueTotals.map((total) => ({
    currency: total.currency,
    subtotalMinor: total.total_minor,
    items: topProducts
      .filter((p) => p.currency === total.currency)
      .map((p) => ({ name: p.name, quantity: p.total_qty, totalMinor: p.total_minor })),
  }));
}
