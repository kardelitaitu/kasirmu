//! Per-currency labels for the dashboard's category donut.
//!
//! `CategoryBreakdownRow` carries a `currency` and the API type says so: rows are
//! per (category, currency) and `percentage` normalises WITHIN one currency
//! (REP-06). The donut's centre graphic summed every row into one number and
//! formatted it with the workspace currency, so a period with both IDR and USD
//! categories printed a total that mixed two denominations — the same false sum
//! the sales-report header had, and the fix is the same shape it already uses
//! there: one label per currency, joined.

/** One currency's summed amount, in minor units. */
export interface CurrencySum {
  currency: string;
  totalMinor: number;
}

/**
 * Sum `rows` per currency, preserving first-seen order (REP-02).
 *
 * Rows with a blank currency are skipped rather than folded into the workspace
 * currency: an unlabelled amount cannot be added to a labelled one without
 * inventing a denomination.
 */
export function sumRowsByCurrency(
  rows: ReadonlyArray<{ total_minor: number; currency: string }>,
): CurrencySum[] {
  const totals = new Map<string, number>();
  for (const row of rows) {
    if (!row.currency) continue;
    totals.set(row.currency, (totals.get(row.currency) ?? 0) + row.total_minor);
  }
  return Array.from(totals, ([currency, totalMinor]) => ({ currency, totalMinor }));
}

/**
 * Render each currency's total with the caller's formatter, joined by ` · `.
 *
 * `format` receives the currency so the caller keeps its own locale/compact
 * rules; this module never formats money itself.
 */
export function joinPerCurrency(
  sums: ReadonlyArray<CurrencySum>,
  format: (minor: number, currency: string) => string,
  separator = ' · ',
): string {
  return sums.map((s) => format(s.totalMinor, s.currency)).join(separator);
}

/**
 * A category's share of its OWN currency's category revenue, as a percentage.
 *
 * The dashboard divided a category's amount by a total that summed every
 * currency, so selecting a USD category reported a percentage of a number that
 * exists in no denomination. Returns `null` when the category is absent or its
 * currency total is zero — the caller renders nothing rather than 0% or NaN.
 */
export function shareWithinCurrency(
  rows: ReadonlyArray<{ category_name: string; total_minor: number; currency: string }>,
  categoryName: string,
): number | null {
  const category = rows.find((r) => r.category_name === categoryName);
  if (!category) return null;
  const sameCurrency = rows
    .filter((r) => r.currency === category.currency)
    .reduce((sum, r) => sum + r.total_minor, 0);
  if (sameCurrency <= 0) return null;
  return (category.total_minor / sameCurrency) * 100;
}
