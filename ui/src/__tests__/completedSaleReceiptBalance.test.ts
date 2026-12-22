/**
 * RECEIPT-UNVERIFIED-PAYMENTS-01 - an under-total tender must leave a visible
 * balance on the printed receipt.
 *
 * `buildCompletedSaleReceipt` used to print whatever payments it was handed and
 * never compared their sum to the total, so a caller bug that passed 40 000
 * against a 47 000 bill produced a receipt reading `TOTAL 47 000 / CASH 40 000`
 * with no change line and no unpaid marker - indistinguishable, on paper, from a
 * settled sale. The marker is `balanceDue`, printed by the HAL as `BALANCE DUE:`.
 */
import { describe, expect, it } from 'vitest';

import type { PaymentDto } from '@/api/sales';
import type { CartLine, Money } from '@/types/domain';
import { buildCompletedSaleReceipt } from '@/features/sales/payment/completedSale';

function build(payments: PaymentDto[]) {
  return buildCompletedSaleReceipt({
    saleId: 'sale-short',
    saleTotal: { minor_units: 47_000, currency: 'IDR' } as Money,
    completedSale: null,
    cartLines: [] as CartLine[],
    cartCurrency: 'IDR',
    fallbackTotalMinor: 47_000,
    payments,
  });
}

const cash = (minor: number): PaymentDto => ({
  method: 'CASH',
  amount: { minorUnits: minor, currency: 'IDR' },
  change: null,
});

describe('buildCompletedSaleReceipt - balance due', () => {
  it('marks the shortfall when the tender is under the total', () => {
    const args = build([cash(40_000)]);
    expect(args.total).toEqual({ minorUnits: 47_000, currency: 'IDR' });
    expect(args.balanceDue).toEqual({ minorUnits: 7_000, currency: 'IDR' });
  });

  it('prints no marker when the tender covers the total', () => {
    const args = build([cash(47_000)]);
    expect(args.balanceDue).toBeUndefined();
  });

  it('counts the trade, not the applied amount, when change is returned', () => {
    // 50 000 tendered against 47 000: the payment row carries 50 000 and a
    // 3 000 change, so nothing is owed and no marker may appear.
    const args = build([
      {
        method: 'CASH',
        amount: { minorUnits: 47_000, currency: 'IDR' },
        change: { minorUnits: 3_000, currency: 'IDR' },
      },
    ]);
    expect(args.balanceDue).toBeUndefined();
  });

  it('leaves credit sales to the credit-terms block instead of a second marker', () => {
    const args = build([{ method: 'pay_later', amount: { minorUnits: 0, currency: 'IDR' }, change: null }]);
    expect(args.balanceDue).toBeUndefined();
  });
});
