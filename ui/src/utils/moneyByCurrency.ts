/**
 * Grouping and formatting helpers for rows that are denominated in their own
 * currency.
 *
 * The backend emits many report and summary rows per `(bucket, currency)`, and
 * a UI that reduces them into one number stamps it with one code — a total that
 * is true in no currency (measured: IDR 100 000 + USD 5 000 printed as
 * "Rp 105.000"). These helpers keep the rows apart: `sumRowsByCurrency` groups
 * against the row's own code and `joinPerCurrency` renders one label per group.
 *
 * Pure and dependency-free on purpose: the formatting function comes from the
 * caller, so the same helpers serve money formatting and short/compact labels.
 */

/** A row that carries an amount and the currency that amount is denominated in. */
export interface CurrencyAmountRow {
  total_minor: number;
  currency: string;
}

/**
 * Group rows by the currency they are denominated in, preserving row order
 * within each group and first-seen order across groups.
 *
 * `fallbackCurrency` is used only for a row whose `currency` is blank: the
 * amount is real money and must land somewhere, and the caller is the layer
 * that knows the workspace default. Passing `undefined` drops such rows instead
 * (the strict rule the report readers use).
 */
export function groupRowsByCurrency<T extends CurrencyAmountRow>(
  rows: ReadonlyArray<T>,
  fallbackCurrency?: string,
): Array<{ currency: string; rows: T[] }> {
  const groups = new Map<string, T[]>();
  for (const row of rows) {
    const code = (row.currency || '').trim() || fallbackCurrency;
    if (!code) continue;
    const existing = groups.get(code);
    if (existing) existing.push(row);
    else groups.set(code, [row]);
  }
  return [...groups.entries()].map(([currency, group]) => ({ currency, rows: group }));
}

/** One currency's total, in the order the rows first mentioned that currency. */
export interface CurrencySum {
  currency: string;
  total_minor: number;
}

/**
 * Sum rows per currency, preserving first-seen order.
 *
 * A row whose `currency` is blank is skipped rather than blamed on the first
 * currency seen: an unattributed amount must not inherit a denomination.
 */
export function sumRowsByCurrency(rows: ReadonlyArray<CurrencyAmountRow>): CurrencySum[] {
  const totals = new Map<string, number>();
  for (const row of rows) {
    const code = row.currency?.trim();
    if (!code) continue;
    totals.set(code, (totals.get(code) ?? 0) + row.total_minor);
  }
  return [...totals.entries()].map(([currency, total_minor]) => ({ currency, total_minor }));
}

/**
 * Render one label per currency, e.g. `Rp 100.000 · $50.00`.
 *
 * `separator` is a parameter so a caller can match the surrounding copy's
 * typography (the reports screens use " · ", the receipt paths print one line
 * per currency instead).
 */
export function joinPerCurrency(
  sums: ReadonlyArray<CurrencySum>,
  format: (minorUnits: number, currency: string) => string,
  separator = ' \u00b7 ',
): string {
  return sums.map((s) => format(s.total_minor, s.currency)).join(separator);
}

/**
 * A category's share of its OWN currency's total, as a percentage.
 *
 * Dividing a USD category by a total that also held IDR produced a percentage of
 * a sum that exists in no denomination (the dashboard reported 24.7 % where the
 * truth was 25 %). Returns `null` when the category is absent or its currency
 * total is zero, so the caller renders nothing rather than 0 % or NaN.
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
