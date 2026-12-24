// ── EOD report row shaping ────────────────────────────────────────────
//
// Pure helpers extracted from `EodReportScreen.tsx` so that module exports
// components only (react-refresh/only-export-components). Nothing here touches
// React: the screen owns rendering, these own how a report's rows are grouped and
// which shifts belong to the store's day.

import type { SalesByHourRow } from '@/api/sales';
import { FALLBACK_STORE_TZ, storeOffsetMs } from '@/features/analytics/analytics-data';
import { requiredLocalized } from '@/components';

/**
 * Format human-readable payment method label, localized when available.
 */
export function formatPaymentMethodLabel(
  method: string,
  l10n?: { getString: (id: string) => string | null },
): string {
  // `l10n` is OPTIONAL here, so the helper keeps its own guard: with no
  // localization object there is nothing to resolve through. When one IS
  // supplied, requiredLocalized decides — it returns the key rather than
  // English if the message is missing, so the two shapes cannot disagree.
  if (method === 'piutang_collection') {
    return l10n
      ? requiredLocalized(l10n, 'eod-payment-piutang-collections')
      : 'eod-payment-piutang-collections';
  }
  if (method === 'pay_later') {
    return l10n ? requiredLocalized(l10n, 'eod-payment-pay-later') : 'eod-payment-pay-later';
  }
  return method.charAt(0).toUpperCase() + method.slice(1).replace(/_/g, ' ');
}

/**
 * The two Fluent keys that label a non-zero cash difference, ONE definition
 * each. They were spelled inline at both render sites below (was line 154 and
 * line 187 at tip b2247947e) — 2 keys x 2 sites = 4 copies, while each key is
 * once per bundle (`eod-tag-over` / `eod-tag-short` in `shared-ui/locales/sales.ftl`
 * and `sales.id.ftl` — anchored by key name, not by line: the numbers here pointed at
 * `void-orders-line-total` and a prose comment). A rename that
 * landed on three of four copies would render a raw id, and Fluent's getString
 * returns null on a miss, which React renders as NOTHING: the tag would simply
 * vanish from a cash-reconciliation figure.
 *
 * Kept as plain string literals, deliberately NOT built from a template: the
 * pre-commit Fluent gates pattern-match on source text —
 * scripts/verify/verify-bundle-parity.py --include-getstring (code -> bundle) and
 * scripts/verify/verify-ftl-orphans.py (bundle -> code, "a reference you delete must
 * not strand a key"). Composing these names at runtime would make
 * eod-tag-over / eod-tag-short orphans on paper and invite a real key deletion.
 * Pinned by __tests__/salesLiteralSingleSource.test.ts.
 *
 * INVERT, DO NOT DELETE: if a third site ever needs one of these tags, point it
 * at this object. If a key genuinely must be spelled twice, say WHY here and
 * turn that test into a known_hazard_ pin recording the duplication as
 * accepted; deleting the red case hides the duplication that caused it.
 */
export const EOD_TAG_KEYS = {
  over: 'eod-tag-over',
  short: 'eod-tag-short',
} as const;

/** One currency's slice of the printed HOURLY BREAKDOWN. */
export interface PrintHourlyGroup {
  currency: string;
  rows: SalesByHourRow[];
  peak: number;
  money: (minor: number) => string;
  showCode: boolean;
}

/**
 * Split hourly rows per currency for the printed sheet.
 *
 * Rows are one per `(hour, currency)` (HOURLY-EXPORT-MIXED-CURRENCY-01); each
 * group keeps its own peak for the bar scale and its own money formatter, so a
 * two-currency day prints two labelled blocks instead of one mixed column.
 * A row with a blank code is dropped — an unattributed amount must not inherit
 * a denomination.
 */
export function printHourlyGroups(
  rows: SalesByHourRow[],
  format: (minor: number, currency: string) => string,
): PrintHourlyGroup[] {
  const groups = new Map<string, SalesByHourRow[]>();
  for (const row of rows) {
    const code = row.currency?.trim();
    if (!code) continue;
    const existing = groups.get(code);
    if (existing) existing.push(row);
    else groups.set(code, [row]);
  }
  const showCode = groups.size > 1;
  return [...groups.entries()].map(([currency, groupRows]) => ({
    currency,
    rows: groupRows,
    peak: Math.max(...groupRows.map((r) => r.total_minor), 1),
    money: (minor: number) => format(minor, currency),
    showCode,
  }));
}

/**
 * The STORE's calendar day for an instant, as `YYYY-MM-DD` (REP-03).
 *
 * The EOD report is a statement about one day, and it named that day three ways:
 * the header and the printed sheet formatted the refresh instant in the DEVICE's
 * zone, the CSV's date row and filename took the UTC day, and the cash section of
 * that same CSV was already anchored here. `now` is a parameter for the same
 * reason `closedShiftsOnStoreDay` takes one: the disagreement only exists during
 * the hours when the store and UTC are on different dates.
 */
export function storeDayOf(instant: number | Date, storeTz?: string | null): string {
  const ms = typeof instant === 'number' ? instant : instant.getTime();
  return new Date(ms + storeOffsetMs(storeTz ?? FALLBACK_STORE_TZ)).toISOString().slice(0, 10);
}

/**
 * A `YYYY-MM-DD` store day rendered as a long localized date ("Thursday,
 * December 24, 2026").
 *
 * Formatted with `timeZone: 'UTC'` on a UTC-midnight instant so the WEEKDAY and
 * month belong to the store day itself: parsing the day and formatting it in the
 * device's zone would shift the label back a day anywhere west of UTC, which is
 * the defect this replaced.
 */
export function formatStoreDay(isoDay: string, locale: string): string {
  return new Date(`${isoDay}T00:00:00Z`).toLocaleDateString(locale, {
    weekday: 'long',
    year: 'numeric',
    month: 'long',
    day: 'numeric',
    timeZone: 'UTC',
  });
}

/**
 * The shifts that closed on the STORE's calendar day (REP-03).
 *
 * `now` is a seam, not a feature: this bug only exists during the hours when
 * the store and UTC disagree about the date, so a test pinned to the wall clock
 * would pass ten hours out of twenty-four and a regression gate that fires only
 * sometimes teaches people to ignore it. Both production call sites leave it
 * alone and get "now".
 */
export function closedShiftsOnStoreDay<T extends { status: string; closedAt: string | null }>(
  shifts: T[],
  storeTz?: string | null,
  now: number = Date.now(),
): T[] {
  const offset = storeOffsetMs(storeTz ?? FALLBACK_STORE_TZ);
  const today = new Date(now + offset).toISOString().slice(0, 10);
  return shifts.filter(
    (s) =>
      s.status === 'closed' &&
      !!s.closedAt &&
      new Date(Date.parse(s.closedAt) + offset).toISOString().slice(0, 10) === today,
  );
}

/**
 * An instant rendered as the STORE's wall clock ("7/7/2026, 5:00:00 PM").
 *
 * The counterpart of `formatStoreDay` for a full timestamp: the sales-history table,
 * its CSV export and the receipt detail each printed `new Date(ts).toLocaleString()`,
 * which reads the DEVICE's zone. Two tills exporting the same sale therefore wrote
 * different cells, and a store at +07:00 exporting from a UTC laptop filed every
 * row seven hours early -- the same device-calendar class as the day RANGE around
 * it (r95). Shapes the instant like `storeDayOf` does (shift by the store offset,
 * then read it on UTC) so the printed wall clock cannot drift from the day it lands
 * on. An unreadable instant renders as an em dash, the same gap the cashier column
 * uses, rather than 'Invalid Date' in an exported file.
 */
export function formatStoreTimestamp(
  instant: string | number | Date,
  storeTz: string | null | undefined,
  locale: string,
  options: Intl.DateTimeFormatOptions = {},
): string {
  const ms = typeof instant === 'number' ? instant : new Date(instant).getTime();
  if (!Number.isFinite(ms)) return '\u2014';
  const offset = storeOffsetMs(storeTz ?? FALLBACK_STORE_TZ);
  // `options` lets a table ask for a date-and-minute shape instead of seconds
  // (the customers history). The zone stays pinned to UTC either way: the shift
  // above is what makes the printed instant the STORE's wall clock.
  return new Date(ms + offset).toLocaleString(locale, { timeZone: 'UTC', ...options });
}

/**
 * A `YYYY-MM-DD` store day as a SHORT localized date ("Dec 24, 2026").
 *
 * The compact sibling of [`formatStoreDay`] for tables: same UTC-midnight trick,
 * so the printed day belongs to the store calendar instead of being re-read in
 * the device's zone.
 */
export function formatStoreDayShort(isoDay: string, locale: string): string {
  const d = new Date(`${isoDay}T00:00:00Z`);
  if (Number.isNaN(d.getTime())) return isoDay;
  return d.toLocaleDateString(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    timeZone: 'UTC',
  });
}

