import { describe, expect, it } from 'vitest';

import { receiptUnitPriceMinor } from '../receiptLinePrice';

describe('receiptUnitPriceMinor', () => {
  it('leaves an ordinary line alone', () => {
    expect(
      receiptUnitPriceMinor({ qty: 2, unit_price_minor: 1000, total_minor: 2000 }),
    ).toBe(1000);
  });

  it('prints what was actually charged when the line was overridden', () => {
    expect(
      receiptUnitPriceMinor({ qty: 1, unit_price_minor: 1000, total_minor: 100 }),
    ).toBe(100);
  });

  it('derives the per-unit figure for an overridden multi-quantity line', () => {
    expect(
      receiptUnitPriceMinor({ qty: 3, unit_price_minor: 500, total_minor: 900 }),
    ).toBe(300);
  });
});
