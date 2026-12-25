/**
 * PAPER-DATE-NOT-STORE-DAY-01 (round 97).
 *
 * The date line on printed paper is one field of `PrintSalesReceiptArgs`, and the
 * HAL prints it VERBATIM: `crates/kasirmu-hal/src/drivers/receipt.rs:674` puts
 * `left_text = &r.date` on the same line as `#<receipt number>` for every
 * SalesReceipt-shaped document (sale receipt, statutory invoice, pre-checkout bill,
 * kitchen chit). So whatever the UI puts in that field is what the guest reads.
 *
 * The three builders in ui/src/features/sales/payment/completedSale.ts each invented
 * their own answer instead:
 *   - completed sale: `new Date().toLocaleDateString('en-US', ...)` -- a hardcoded
 *     locale (an Indonesian store printed an English month) read on the DEVICE's
 *     calendar, so a till whose clock zone differs from the store's printed the
 *     wrong day, exactly the class rounds 95/96 fixed on screen;
 *   - pre-checkout bill and kitchen chit: `new Date().toISOString()`, a raw UTC
 *     instant ('2026-07-05T10:00:00.000Z') printed where a date belongs -- 24
 *     characters of ISO that on a 32-column line consults no room for the receipt
 *     number beside it.
 *
 * These cases pin the two rules the fix has to satisfy: the day is the STORE's
 * trading day, and the shape is a human date in the operator's locale.
 */
import { describe, expect, it } from 'vitest';
import {
  buildCompletedSaleReceipt,
  buildKitchenChitReceipt,
  buildPreCheckoutBillReceipt,
} from '@/features/sales/payment/completedSale';
import type { CartLine, Money } from '@/types/domain';
import type { SaleDetail } from '@/api/sales';

const money = (minorUnits: number, currency = 'IDR'): Money => ({ minor_units: minorUnits, currency });

const cartLine = {
  id: 'l1',
  sku: 'SKU-1',
  name: 'Nasi Goreng',
  qty: 2,
  unit_price: money(25_000),
} as unknown as CartLine;

/**
 * 2026-07-07T17:30:00Z is 2026-07-08 00:30 for a +07:00 store and still 2026-07-07
 * in UTC: the instant where the store calendar and the UTC calendar disagree, which
 * is the only hour this defect is visible. Passed explicitly so the cases do not
 * depend on when they run.
 */
const AT = new Date('2026-07-07T17:30:00Z');

function completedReceipt(overrides: Record<string, unknown> = {}) {
  return buildCompletedSaleReceipt({
    saleId: 'sale-1',
    saleTotal: money(50_000),
    completedSale: { subtotal: money(50_000), taxTotal: money(0), lines: [] } as unknown as SaleDetail,
    cartLines: [cartLine],
    cartCurrency: 'IDR',
    fallbackTotalMinor: 50_000,
    payments: [{ method: 'CASH', amount: { minorUnits: 50_000, currency: 'IDR' }, change: null }],
    ...overrides,
  });
}

const ISO_INSTANT = /\d{4}-\d{2}-\d{2}T/;

describe('the date line on printed paper', () => {
  it('dates the receipt by the store trading day, not the UTC day', () => {
    const args = completedReceipt({ now: AT, storeTz: '+07:00', locale: 'en-US' });
    expect(args.date).toBe('Jul 8, 2026');
  });

  it('dates the pre-checkout bill by the store trading day', () => {
    const args = buildPreCheckoutBillReceipt({
      cartLines: [cartLine],
      cartCurrency: 'IDR',
      subtotal: money(50_000),
      total: money(55_000),
      now: AT,
      storeTz: '+07:00',
      locale: 'en-US',
    });
    expect(args.date).toBe('Jul 8, 2026');
  });

  it('dates the kitchen chit by the store trading day', () => {
    const args = buildKitchenChitReceipt({
      cartLines: [cartLine],
      cartCurrency: 'IDR',
      now: AT,
      storeTz: '+07:00',
      locale: 'en-US',
    });
    expect(args.date).toBe('Jul 8, 2026');
  });

  it('never sends the printer a raw ISO instant', () => {
    for (const args of [
      completedReceipt({ now: AT, storeTz: '+07:00', locale: 'en-US' }),
      buildPreCheckoutBillReceipt({
        cartLines: [cartLine],
        cartCurrency: 'IDR',
        subtotal: money(50_000),
        total: money(55_000),
        storeTz: '+07:00',
        locale: 'en-US',
      }),
      buildKitchenChitReceipt({
        cartLines: [cartLine],
        cartCurrency: 'IDR',
        storeTz: '+07:00',
        locale: 'en-US',
      }),
    ]) {
      expect(args.date).not.toMatch(ISO_INSTANT);
      expect(args.date).not.toContain('T00:');
    }
  });

  it('prints the date in the operator locale', () => {
    const args = completedReceipt({ now: AT, storeTz: '+07:00', locale: 'id-ID' });
    expect(args.date).toBe('8 Jul 2026');
  });

  it('falls back to UTC -- never the device zone -- when the store zone is unknown', () => {
    const args = completedReceipt({ now: AT, locale: 'en-US' });
    expect(args.date).toBe('Jul 7, 2026');
  });
});
