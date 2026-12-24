/**
 * BILL-DISCOUNT-SERVICE-ROW-ABSENT-01 — the POS bill's total already contains the
 * discount, the service charge and the tip (usePosState derives `total` from the
 * discounted subtotal plus both charges), so `handlePrintBill` must hand those
 * three amounts to `buildPreCheckoutBillReceipt`. The builder is unit-tested; this
 * guard pins the CALL SITE, which is where the rows were missing: a later edit that
 * drops one of the three arguments would silently restore a bill whose lines cannot
 * reach its total, and no render test covers that screen's callback.
 */
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');

describe('POS bill call site', () => {
  const source = readFileSync(resolve(ROOT, 'src/features/sales/PosScreen.tsx'), 'utf8');

  /** The `handlePrintBill` callback body, anchored by its declaration. */
  function billCallback(): string {
    const start = source.indexOf('const handlePrintBill = useCallback');
    expect(start).toBeGreaterThan(-1);
    return source.slice(start, source.indexOf('}, [', start));
  }

  it('hands the bill the discount its total subtracted', () => {
    expect(billCallback()).toMatch(/discount: discountAmount/);
  });

  it('hands the bill the service charge its total added', () => {
    expect(billCallback()).toMatch(/serviceCharge: serviceChargeAmount/);
  });

  it('hands the bill the tip its total added', () => {
    expect(billCallback()).toMatch(/tip: tipAmount/);
  });
});
