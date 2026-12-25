// ── cartTotals.ts: the one definition of the cart's money arithmetic ──
//
// Extracted so the POS footer, the Save Tab record and the retail hold cannot
// disagree about what the cart costs (OPEN-BILL-TOTAL-PRE-DISCOUNT-01). The values
// here pin the ROUNDING rules the footer prints and the writers park: floor on
// integer minor units, and the discount derived once (subtotal - discounted).
import { describe, expect, it } from 'vitest';
import { cartChargeAmounts, cartTotal, discountedTotal, payableTotalMinor } from '@/features/sales/cartTotals';
import type { Money } from '@/types/domain';

const money = (minor_units: number, currency = 'IDR'): Money => ({ minor_units, currency });

describe('cartTotals — discountedTotal', () => {
  it('returns the subtotal unchanged when there is no discount', () => {
    expect(discountedTotal(money(1005), 0)).toEqual(money(1005));
    expect(discountedTotal(money(1005), -5)).toEqual(money(1005));
  });

  it('floors the discounted total, which is the case the footer has to reconcile', () => {
    // The round-9 case: 33% off 1005 leaves 673 (not 674), and the footer prints the
    // discount as 1005 - 673 = 332 so the rows add up.
    expect(discountedTotal(money(1005), 33).minor_units).toBe(673);
    expect(discountedTotal(money(400), 10).minor_units).toBe(360);
    expect(discountedTotal(money(100000), 100).minor_units).toBe(0);
  });
});

describe('cartTotals — cartTotal', () => {
  it('adds the service charge and tip as floors of the DISCOUNTED total', () => {
    const discounted = discountedTotal(money(100000), 10); // 90000
    const total = cartTotal(discounted, {
      serviceChargeEnabled: true,
      serviceChargePercent: 10,
      tipPercent: 5,
    });
    expect(total.minor_units).toBe(103500); // 90000 + 9000 + 4500
  });

  it('ignores a service charge that is configured but disabled, and zero rates', () => {
    const discounted = money(50000);
    expect(cartTotal(discounted, { serviceChargeEnabled: false, serviceChargePercent: 10 }).minor_units).toBe(50000);
    expect(cartTotal(discounted, { serviceChargeEnabled: true, serviceChargePercent: 0 }).minor_units).toBe(50000);
    expect(cartTotal(discounted, { tipPercent: 0 }).minor_units).toBe(50000);
  });
});

describe('cartTotals — cartChargeAmounts', () => {
  it('reports the service charge and tip as separate addends', () => {
    const discounted = money(90000);
    expect(cartChargeAmounts(discounted, { serviceChargeEnabled: true, serviceChargePercent: 10, tipPercent: 5 }))
      .toEqual({ serviceChargeMinor: 9000, tipMinor: 4500 });
  });

  it('sums with cartTotal to the same figure it folds', () => {
    const discounted = money(33333);
    const config = { serviceChargeEnabled: true, serviceChargePercent: 7, tipPercent: 3 };
    const charges = cartChargeAmounts(discounted, config);
    const folded = cartTotal(discounted, config);
    expect(discounted.minor_units + charges.serviceChargeMinor + charges.tipMinor).toBe(folded.minor_units);
  });

  it('reports zeros for a disabled charge or a zero rate', () => {
    expect(cartChargeAmounts(money(50000), { serviceChargeEnabled: false, serviceChargePercent: 10 }))
      .toEqual({ serviceChargeMinor: 0, tipMinor: 0 });
    expect(cartChargeAmounts(money(50000), { serviceChargeEnabled: true, serviceChargePercent: 0 }))
      .toEqual({ serviceChargeMinor: 0, tipMinor: 0 });
  });
});

describe('cartTotals — payableTotalMinor', () => {
  it('is the figure the POS footer shows for a discounted cart with exclusive tax', () => {
    // 10% off 400.00 = 360.00, plus 10.00 of exclusive tax
    expect(payableTotalMinor(money(400, 'USD'), 10, {}, 1000).minor_units).toBe(1360);
  });

  it('leaves the tax out when the caller passes zero (an unfresh estimate)', () => {
    expect(payableTotalMinor(money(400, 'USD'), 10, {}, 0)).toEqual(money(360, 'USD'));
  });

  it('keeps the currency of the subtotal', () => {
    expect(payableTotalMinor(money(1000, 'USD'), 0).currency).toBe('USD');
  });
});
