// ── A refund claims what the customer PAID for those units ────────────────
//
// Round 74. `RefundModal` derived its amount from the sale's GROSS line totals:
//
//   totalRefund = Σ lineShare(line.total_minor, line.qty, selectedQty)
//   payload     = { saleId, reason, note, lines: [{ …, lineTotalMinor }] }
//
// and `process_refund` takes NO total — the bridge sums the line claims
// (crates/kasirmu-bridge/src/refunds.rs:143-158), while the core bounds that sum by
// `sales.total_minor`, the amount the customer actually paid
// (crates/kasirmu-core/src/db/refunds.rs:119-142). Gross line totals are NOT that
// amount: `Sale.subtotal` is documented 'Subtotal before discount (sum of line totals)'
// (foundation/src/sales.rs:121-123) and `compute_sale_tax_for_location` builds the paid
// total as subtotal − discount + exclusive tax + tip + service
// (crates/kasirmu-core/src/db/sales_tax.rs:300-315). So on a discounted sale the claims
// sum to MORE than was paid and the server refuses the refund; on a taxed/tipped sale
// they sum to LESS and the customer is short-changed.

import { describe, expect, it, vi } from 'vitest';
import { screen, fireEvent, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';

vi.mock('@/api/sales', () => ({ processRefundScoped: vi.fn() }));

const { mockUseAuth } = vi.hoisted(() => ({ mockUseAuth: vi.fn() }));
vi.mock('@/contexts/AuthContext', () => ({ useAuth: () => mockUseAuth() }));

mockUseAuth.mockReturnValue({
  session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' },
});

import RefundModal from '@/features/sales/RefundModal';
import { processRefundScoped, type SaleDetail } from '@/api/sales';

const mockProcessRefund = processRefundScoped as ReturnType<typeof vi.fn>;

const refundFtl = `
refund-title = Process Refund
refund-close-aria = Cancel refund
    .aria-label = Cancel refund
refund-sale-id = Sale: { $id }…
refund-sale-total = Total: { $amount }
refund-sale-date = Date: { $date }
refund-items-title = Select Items to Refund
refund-reason-label = Reason *
refund-reason-placeholder = Enter reason…
refund-reason-aria = Refund reason
refund-note-label = Note (internal)
refund-note-placeholder = Internal notes
refund-note-aria = Refund note
refund-total-label = Refund Total
refund-cancel = Cancel
refund-submit = Process Refund
refund-done-title = Refund Processed
refund-done = Done
refund-error = Refund failed
refund-item-aria = Refund { $sku }
    .aria-label = Refund { $sku }
refund-qty-decrease-aria = Decrease refund quantity
    .aria-label = Decrease refund quantity
refund-qty-increase-aria = Increase refund quantity
    .aria-label = Increase refund quantity
refund-dialog-aria = Process refund
    .aria-label = Process refund
refund-done-amount = Refunded: { $amount }
refund-charges-not-included = { $amount } of tax and charges is not refunded here.
`;

/** One discounted sale: 2 × 500 gross = subtotal 1 000, 10% off → the customer paid 900. */
const discountedSale = {
  id: 'sale-discount-0001',
  total: { minor_units: 900, currency: 'IDR' },
  subtotal: { minor_units: 1000, currency: 'IDR' },
  taxTotal: { minor_units: 0, currency: 'IDR' },
  lineCount: 1,
  discountPercent: 10,
  discountLabel: 'Staff',
  tipMinor: 0,
  serviceChargeMinor: 0,
  displayCode: null,
  taxEstimateNote: null,
  fakturPajak: null,
  statutoryNumber: null,
  refundedQtyByLine: {},
  status: 'completed',
  paymentMethod: 'CASH',
  tenderedMinor: 1000,
  userId: 'user-1',
  createdAt: '2026-07-05T10:00:00.000Z',
  lines: [
    {
      id: 'line-1',
      sale_id: 'sale-discount-0001',
      sku: 'SKU-001',
      qty: 2,
      unit_price: { minor_units: 500, currency: 'IDR' },
      line_total: { minor_units: 1000, currency: 'IDR' },
      line_position: 1,
      tax_amount: { minor_units: 0, currency: 'IDR' },
      tax_rate_id: null,
      tax_breakdown_json: null,
      serial_number: null,
      course: null,
      modifiers_json: null,
    },
  ],
};

/** One flat sale: the paid total IS the line sum — the claims must not move. */
const flatSale = {
  ...discountedSale,
  id: 'sale-flat-0001',
  total: { minor_units: 1000, currency: 'IDR' },
  discountPercent: 0,
  discountLabel: null,
};

/** One exclusive-tax sale: the customer paid 550 for lines that sum to 500. */
const taxedSale = {
  ...discountedSale,
  id: 'sale-tax-0001',
  total: { minor_units: 550, currency: 'IDR' },
  subtotal: { minor_units: 500, currency: 'IDR' },
  taxTotal: { minor_units: 50, currency: 'IDR' },
  discountPercent: 0,
  lineCount: 1,
  lines: [
    {
      id: 'line-1',
      sale_id: 'sale-tax-0001',
      sku: 'SKU-001',
      qty: 1,
      unit_price: { minor_units: 500, currency: 'IDR' },
      line_total: { minor_units: 500, currency: 'IDR' },
      line_position: 1,
      tax_amount: { minor_units: 50, currency: 'IDR' },
      tax_rate_id: 'rate-vat-10',
      tax_breakdown_json: null,
      serial_number: null,
      course: null,
      modifiers_json: null,
    },
  ],
};

function prepare(sale: SaleDetail, decreaseTaps = 0) {
  renderWithFluentSync(<RefundModal open sale={sale} onClose={vi.fn()} onRefunded={vi.fn()} />, salesFtl, refundFtl);
  // The checkbox selects the FULL refundable quantity; the stepper walks it back,
  // so a decrease tap is how a partial selection is expressed.
  fireEvent.click(screen.getAllByRole('checkbox')[0]!);
  for (let i = 0; i < decreaseTaps; i++) {
    fireEvent.click(screen.getByRole('button', { name: /decrease refund quantity/i }));
  }
  fireEvent.change(screen.getByLabelText(/^reason/i), { target: { value: 'Customer changed their mind' } });
}

function submit(sale: SaleDetail, decreaseTaps = 0) {
  prepare(sale, decreaseTaps);
  const buttons = screen.getAllByRole('button', { name: /process refund/i });
  fireEvent.click(buttons[buttons.length - 1]!);
}

describe('RefundModal — the claim is the paid share, not the gross line sum', () => {
  it('refunds what the customer paid on a discounted sale, not the pre-discount line sum', async () => {
    mockProcessRefund.mockResolvedValue({ refundId: 'refund-1', totalMinor: 900 });
    submit(discountedSale);
    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalledTimes(1));
    const args = mockProcessRefund.mock.calls[0]![1] as { lines: Array<{ lineTotalMinor: number }> };
    const claimed = args.lines.reduce((s, l) => s + l.lineTotalMinor, 0);
    expect(
      claimed,
      'the refund claimed the pre-discount line sum, which exceeds sales.total_minor — the core refuses that refund, so a discounted sale cannot be refunded in full',
    ).toBe(900);
  });

  it('refunds the paid share of a partial selection', async () => {
    mockProcessRefund.mockResolvedValue({ refundId: 'refund-2', totalMinor: 450 });
    submit(discountedSale, 1); // 1 of 2 units → gross 500, paid 450
    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalledTimes(1));
    const args = mockProcessRefund.mock.calls[0]![1] as { lines: Array<{ lineTotalMinor: number }> };
    expect(
      args.lines[0]!.lineTotalMinor,
      'one of two discounted units claimed its gross half, over-refunding by the discount',
    ).toBe(450);
  });

  it('leaves a sale whose paid total is its line sum untouched', async () => {
    mockProcessRefund.mockResolvedValue({ refundId: 'refund-3', totalMinor: 1000 });
    submit(flatSale);
    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalledTimes(1));
    const args = mockProcessRefund.mock.calls[0]![1] as { lines: Array<{ lineTotalMinor: number }> };
    expect(args.lines[0]!.lineTotalMinor).toBe(1000);
  });

  it('says so when the paid total carries charges this refund cannot include', async () => {
    mockProcessRefund.mockResolvedValue({ refundId: 'refund-4', totalMinor: 500 });
    prepare(taxedSale);
    // Disclosed BEFORE the operator commits, which is the only moment it can change a decision.
    const note = screen.getByTestId('refund-charges-not-included');
    expect(note.textContent).toMatch(/tax and charges/);
    expect(note.textContent).toMatch(/50/);
    const buttons = screen.getAllByRole('button', { name: /process refund/i });
    fireEvent.click(buttons[buttons.length - 1]!);
    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalledTimes(1));
    // The line claim stays at the line total: the per-line ceiling refuses anything above
    // it, so the 50 of exclusive tax cannot travel through this command at all.
    const args = mockProcessRefund.mock.calls[0]![1] as { lines: Array<{ lineTotalMinor: number }> };
    expect(args.lines[0]!.lineTotalMinor).toBe(500);
  });
});
