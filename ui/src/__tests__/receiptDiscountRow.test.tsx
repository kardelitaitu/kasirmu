/**
 * RECEIPT-DISCOUNT-ROW-ABSENT-01 — a discounted sale's receipt did not add up.
 *
 * `Sale.subtotal` is the sum of line totals BEFORE any discount
 * (foundation/src/sales.rs:121-123) while `Sale.total` is the grand total after
 * it. The receipt printed SUBTOTAL / TAX / TOTAL and had no DISCOUNT row at all,
 * so a 100 000 sale with a 10 000 discount printed `SUBTOTAL 100 000` directly
 * above `TOTAL 90 000` — a customer-facing document whose own numbers do not
 * reconcile, and a preview that checked nothing.
 *
 * The fix recovers the discount by SUBTRACTION from figures the receipt already
 * prints (subtotal + tax + tip + service - total), not by re-rounding the
 * percentage: CART-DISCOUNT-ROW-DOES-NOT-RECONCILE-01 (round 59) proved the two
 * independent roundings disagree by a unit whenever the division has a remainder.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import ReceiptPreview from '@/features/sales/ReceiptPreview';
import type { MoneyDto, PaymentDto, PrintSalesReceiptArgs, SaleDetail } from '@/api/sales';
import type { Money } from '@/types/domain';
import { buildCompletedSaleReceipt } from '@/features/sales/payment/completedSale';

const money = (minor: number, currency = 'IDR'): Money => ({ minor_units: minor, currency });
const dto = (minor: number, currency = 'IDR'): MoneyDto => ({ minorUnits: minor, currency });

function readBack(overrides: Partial<SaleDetail> = {}): SaleDetail {
  return {
    id: 'sale-1',
    total: money(90_000),
    subtotal: money(100_000),
    taxTotal: money(0),
    lineCount: 1,
    status: 'completed',
    paymentMethod: 'cash',
    tenderedMinor: null,
    userId: 'u1',
    createdAt: '2026-12-24T00:00:00Z',
    lines: [],
    discountPercent: 10,
    discountLabel: 'Staff 10%',
    tipMinor: 0,
    serviceChargeMinor: 0,
    ...overrides,
  } as SaleDetail;
}

function build(completedSale: SaleDetail | null, saleTotalMinor = 90_000, payments?: PaymentDto[]) {
  return buildCompletedSaleReceipt({
    saleId: 'sale-1',
    saleTotal: money(saleTotalMinor),
    completedSale,
    cartLines: [],
    cartCurrency: 'IDR',
    fallbackTotalMinor: saleTotalMinor,
    payments: payments ?? [{
      method: 'CASH',
      amount: { minorUnits: saleTotalMinor, currency: 'IDR' },
      change: null,
    }],
  });
}

const receiptArgs = (overrides: Partial<PrintSalesReceiptArgs> = {}): PrintSalesReceiptArgs => ({
  date: 'Dec 24, 2026',
  receiptNumber: 'SALE-1',
  items: [],
  subtotal: dto(100_000),
  discount: dto(10_000),
  total: dto(90_000),
  payments: [{ method: 'CASH', amount: dto(90_000), change: null }],
  ...overrides,
});

async function render(args: PrintSalesReceiptArgs) {
  await renderInAct(withFluent(
    <ReceiptPreview receipt={args} onPrint={vi.fn()} onSkip={vi.fn()} />,
    salesFtl,
  ));
}

describe('receipt discount row — the builder', () => {
  it('carries the discount the read-back implies, so SUBTOTAL can reach TOTAL', () => {
    const args = build(readBack());
    expect(args.subtotal).toEqual(dto(100_000));
    expect(args.total).toEqual(dto(90_000));
    expect(args.discount).toEqual(dto(10_000));
  });

  it('subtracts the tip before calling the rest a discount', () => {
    // 100 000 - 10 % = 90 000, plus a 500 tip collected at checkout: the sale is
    // stored at 90 500, and the difference must still read 10 000 — not 9 500 and
    // not 10 500.
    const args = build(readBack({ total: money(90_500), tipMinor: 500 }), 90_500);
    expect(args.discount).toEqual(dto(10_000));
  });

  it('invents no discount row when nothing was taken off', () => {
    const args = build(readBack({ total: money(100_000), subtotal: money(100_000), discountPercent: 0 }), 100_000);
    expect(args.discount).toBeUndefined();
  });

  it('prints no discount when the read-back is absent', () => {
    const args = build(null, 90_000);
    expect(args.discount).toBeUndefined();
  });
});

describe('receipt discount row — the preview', () => {
  it('shows the discount between SUBTOTAL and TOTAL instead of leaving a gap', async () => {
    await render(receiptArgs());
    const totals = document.querySelector('.receipt-preview-totals');
    expect(totals).not.toBeNull();
    const rows = Array.from(totals!.querySelectorAll('.receipt-preview-total-line, .receipt-preview-grand-total'))
      .map((row) => (row.textContent ?? '').replace(/\s+/g, ' ').trim());
    expect(rows).toEqual([
      'SUBTOTAL:Rp 100.000',
      'DISCOUNT:-Rp 10.000',
      'TOTAL:Rp 90.000',
    ]);
    // The printed rows now reconcile: 100 000 - 10 000 = 90 000.
    expect(100_000 - 10_000).toBe(90_000);
  });

  it('renders no discount row on a receipt without one', async () => {
    await render(receiptArgs({ subtotal: dto(90_000), total: dto(90_000), discount: undefined }));
    expect(screen.queryByText('DISCOUNT:')).toBeNull();
  });
});
