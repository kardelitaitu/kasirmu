/**
 * RECEIPT-TIP-SERVICE-ROW-ABSENT-01 — a tipped sale's receipt printed a TOTAL
 * larger than its own SUBTOTAL + TAX with nothing explaining the increase.
 *
 * `Sale.total` is the grand total: checkout adds the tip and the service charge
 * on top of the discounted, taxed amount (`crates/kasirmu-core/src/db/sales_crud.rs:92`,
 * `compute_sale_tax_for_location`: `total + tip + service`). `Sale.subtotal` is the
 * sum of line totals and contains neither. The receipt printed SUBTOTAL / TAX /
 * TOTAL only, so a 100 000 bill with a 5 000 tip and a 10 000 service charge read
 * `SUBTOTAL 100 000` / `TOTAL 115 000` — a document that looks like an
 * overcharge, one round after RECEIPT-DISCOUNT-ROW-ABSENT-01 fixed the mirror
 * case (a total SMALLER than the subtotal).
 *
 * Both amounts are stored fields (`tip_minor`, `service_charge_minor`), so unlike
 * the discount they are printed as read, with no arithmetic to get wrong.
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
    total: money(115_000),
    subtotal: money(100_000),
    taxTotal: money(0),
    lineCount: 1,
    status: 'completed',
    paymentMethod: 'cash',
    tenderedMinor: null,
    userId: 'u1',
    createdAt: '2026-12-24T00:00:00Z',
    lines: [],
    discountPercent: 0,
    tipMinor: 5_000,
    serviceChargeMinor: 10_000,
    ...overrides,
  } as SaleDetail;
}

function build(completedSale: SaleDetail | null, saleTotalMinor = 115_000, payments?: PaymentDto[]) {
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
  tip: dto(5_000),
  serviceCharge: dto(10_000),
  total: dto(115_000),
  payments: [{ method: 'CASH', amount: dto(115_000), change: null }],
  ...overrides,
});

async function render(args: PrintSalesReceiptArgs) {
  await renderInAct(withFluent(
    <ReceiptPreview receipt={args} onPrint={vi.fn()} onSkip={vi.fn()} />,
    salesFtl,
  ));
}

describe('receipt tip and service rows — the builder', () => {
  it('carries the tip the read-back recorded', () => {
    const args = build(readBack());
    expect(args.subtotal).toEqual(dto(100_000));
    expect(args.tip).toEqual(dto(5_000));
    expect(args.total).toEqual(dto(115_000));
  });

  it('carries the service charge the read-back recorded', () => {
    const args = build(readBack());
    expect(args.serviceCharge).toEqual(dto(10_000));
  });

  it('keeps the tip out of the discount, so a discounted tipped sale still reconciles', () => {
    // 100 000 - 10 % = 90 000, plus 5 000 tip and 10 000 service = 105 000.
    const args = build(readBack({ total: money(105_000), discountPercent: 10 }), 105_000);
    expect(args.discount).toEqual(dto(10_000));
    expect(args.tip).toEqual(dto(5_000));
    expect(args.serviceCharge).toEqual(dto(10_000));
  });

  it('invents neither row when the read-back recorded neither', () => {
    const args = build(readBack({ total: money(100_000), tipMinor: 0, serviceChargeMinor: 0 }), 100_000);
    expect(args.tip).toBeUndefined();
    expect(args.serviceCharge).toBeUndefined();
  });

  it('prints neither row when the read-back is absent', () => {
    const args = build(null, 115_000);
    expect(args.tip).toBeUndefined();
    expect(args.serviceCharge).toBeUndefined();
  });
});

describe('receipt tip and service rows — the preview', () => {
  it('shows the tip and the service charge so SUBTOTAL can reach TOTAL', async () => {
    await render(receiptArgs());
    const totals = document.querySelector('.receipt-preview-totals');
    expect(totals).not.toBeNull();
    const rows = Array.from(totals!.querySelectorAll('.receipt-preview-total-line, .receipt-preview-grand-total'))
      .map((row) => (row.textContent ?? '').replace(/\s+/g, ' ').trim());
    expect(rows).toEqual([
      'SUBTOTAL:Rp 100.000',
      'TIP:Rp 5.000',
      'SERVICE CHARGE:Rp 10.000',
      'TOTAL:Rp 115.000',
    ]);
    // The printed rows now reconcile: 100 000 + 5 000 + 10 000 = 115 000.
    expect(100_000 + 5_000 + 10_000).toBe(115_000);
  });

  it('renders no charge rows on a receipt without them', async () => {
    await render(receiptArgs({ subtotal: dto(100_000), total: dto(100_000), tip: undefined, serviceCharge: undefined }));
    expect(screen.queryByText('TIP:')).toBeNull();
    expect(screen.queryByText('SERVICE CHARGE:')).toBeNull();
  });
});
