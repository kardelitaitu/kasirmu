/**
 * The outstanding-balance figure a pay-later receipt may print.
 *
 * A receipt prints ONE Money, so a total the app cannot justify must not be
 * printed at all. This module owns that judgement because the arithmetic is
 * trivial and the SILENCE is not: with no receivables summary the previous call
 * site printed just this sale (understating the debt), and across a
 * multi-currency charge it added rupiah minor units to a dollar charge and
 * stamped the sum with the charge currency.
 */
import type { Money } from '@/types/domain';

/** The slice of the receivables summary this module needs. */
export interface ReceivablesSummary {
  outstandingTotal: Money;
}

/** The balance to print, or `null` when it cannot be stated honestly. */
export interface PrintedBalance {
  minorUnits: number;
  currency: string;
}

/**
 * Sum the customer's prior debt and this sale — or return `null`.
 *
 * `null` means "do not print a balance": either no summary was read (so the
 * prior figure is unknown, and printing the sale alone would claim the debt is
 * smaller than it is), or the two amounts are in different currencies (so any
 * sum would be arithmetic on unlike units).
 */
export function outstandingAfterSale(
  summary: ReceivablesSummary | null | undefined,
  saleTotal: Money,
): PrintedBalance | null {
  if (!summary) return null;
  const prior = summary.outstandingTotal;
  if (prior.currency !== saleTotal.currency) return null;
  return {
    minorUnits: prior.minor_units + saleTotal.minor_units,
    currency: prior.currency,
  };
}
