/**
 * MONEY-26 — the outstanding balance printed on a pay-later receipt.
 *
 * The receipt prints ONE Money, so the figure must be a sum the app can actually
 * justify. The modal did `(summary?.outstandingTotal.minor_units ?? 0) +
 * total.minor_units` and stamped it with `cartCurrency`: across a multi-currency
 * charge that adds rupiah minor units to a USD charge and labels the sum USD, and
 * with no summary at all it prints only this sale — telling the customer their
 * debt is smaller than it is.
 *
 * The rules this helper encodes:
 *   - no summary        -> nothing to state (null), never a guess
 *   - currency mismatch -> cannot sum across currencies (null)
 *   - otherwise         -> prior debt + this sale, in the debt's own currency
 */
import { describe, expect, it } from 'vitest';
import { outstandingAfterSale, type ReceivablesSummary } from '@/features/sales/payment/outstanding';

const idr = (minorUnits: number) => ({ minor_units: minorUnits, currency: 'IDR' });
const usd = (minorUnits: number) => ({ minor_units: minorUnits, currency: 'USD' });

const summary = (outstanding: { minor_units: number; currency: string }): ReceivablesSummary => ({
  outstandingTotal: outstanding,
});

describe('outstandingAfterSale', () => {
  it('adds the sale to the debt when both are in the debt currency', () => {
    expect(outstandingAfterSale(summary(idr(500_000)), idr(200_000))).toEqual({
      minorUnits: 700_000,
      currency: 'IDR',
    });
  });

  it('states nothing when the summary is missing — a guess would understate the debt', () => {
    expect(outstandingAfterSale(null, idr(200_000))).toBeNull();
    expect(outstandingAfterSale(undefined, idr(200_000))).toBeNull();
  });

  it('refuses to add across currencies instead of labelling a rupiah integer as dollars', () => {
    // The defect: prior kasbon IDR 500,000 + a USD-charged cart printed "$7,000.00".
    expect(outstandingAfterSale(summary(idr(500_000)), usd(1_000))).toBeNull();
  });

  it('keeps the debt currency as the unit of the result', () => {
    expect(outstandingAfterSale(summary(idr(0)), idr(200_000))?.currency).toBe('IDR');
  });
});
