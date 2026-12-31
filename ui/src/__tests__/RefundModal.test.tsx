import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, fireEvent } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';

// Mock the sales API.
vi.mock('@/api/sales', () => ({
  processRefundScoped: vi.fn(),
}));

// The modal dates the sale with the STORE's calendar (useStoreTimezone), so the
// primary-location read has to be observable here too: unmocked it rejects into
// the UTC fallback and every zone assertion below would pass for the wrong reason.
const mockGetPrimaryLocationScoped = vi.fn();
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

// ── Auth mock ────────────────────────────────────────────────────
const { mockUseAuth } = vi.hoisted(() => ({
  mockUseAuth: vi.fn(),
}));

// Mock AuthContext.
vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => mockUseAuth(),
}));

mockUseAuth.mockReturnValue({
  session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' },
});

import RefundModal from '@/features/sales/RefundModal';
import { processRefundScoped } from '@/api/sales';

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
`;



const mockSale = {
  id: 'sale-abc123456789',
  total: { minor_units: 35000, currency: 'IDR' },
  subtotal: { minor_units: 35000, currency: 'IDR' },
  taxTotal: { minor_units: 0, currency: 'IDR' },
  lineCount: 2,
  // Always on the wire; see completedSale.test.ts for why the type is now required.
  discountPercent: 0,
  discountLabel: null,
  tipMinor: 0,
  serviceChargeMinor: 0,
  displayCode: null,
  taxEstimateNote: null,
  fakturPajak: null,
  statutoryNumber: null,
  refundedQtyByLine: {},
  status: 'completed',
  paymentMethod: 'CASH',
  tenderedMinor: 50000,
  userId: 'user-1',
  createdAt: '2026-07-05T10:00:00.000Z',
  lines: [
    { id: 'line-1', sale_id: 'sale-abc123456789', sku: 'SKU-001', qty: 2, unit_price: { minor_units: 3500, currency: 'IDR' }, line_total: { minor_units: 7000, currency: 'IDR' }, line_position: 1, tax_amount: { minor_units: 0, currency: 'IDR' }, tax_rate_id: null, tax_breakdown_json: null, serial_number: null, course: null, modifiers_json: null },
    { id: 'line-2', sale_id: 'sale-abc123456789', sku: 'SKU-002', qty: 1, unit_price: { minor_units: 5000, currency: 'IDR' }, line_total: { minor_units: 5000, currency: 'IDR' }, line_position: 2, tax_amount: { minor_units: 0, currency: 'IDR' }, tax_rate_id: null, tax_breakdown_json: null, serial_number: null, course: null, modifiers_json: null },
  ],
};

const defaultProps = {
  open: true,
  sale: mockSale,
  onClose: vi.fn(),
  onRefunded: vi.fn(),
};

// ── Helpers ────────────────────────────────────────────────────────────
// fireEvent.click on a checkbox toggles it via the component's onChange
// handler. fireEvent.change on a textbox sets the value in one step,
// saving ~20ms/char compared to userEvent.type.

function clickCheckbox(index = 0) {
  const checkboxes = screen.getAllByRole('checkbox');
  fireEvent.click(checkboxes[index]!);
  return checkboxes[index]!;
}

function fillReason(text: string) {
  const reasonInput = screen.getAllByRole('textbox')[0]!;
  fireEvent.change(reasonInput, { target: { value: text } });
}

function clickSubmitRefund() {
  const submitBtns = screen.getAllByRole('button', { name: /process refund/i });
  fireEvent.click(submitBtns[submitBtns.length - 1]!);
}

function doRefund(reason: string) {
  clickCheckbox(0);
  fillReason(reason);
  clickSubmitRefund();
}

describe('RefundModal', () => {
  beforeEach(() => {
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue(null);
  });

  // A double click on Process Refund must not refund TWICE.
  //
  // `handleRefund` sets `processing` and awaits; `processing` is STATE, so React commits
  // it on its next render -- after the second dispatch of a real double tap -- and the
  // button's own disabled state is not authoritative in the same task.
  //
  // The backend does NOT refuse this. `process_refund` bounds a refund only by the
  // CUMULATIVE refundable balance:
  //   SELECT COALESCE(SUM(total_minor), 0) FROM refunds WHERE sale_id = ?1 ...
  //   if already_refunded + refund.total > sale_total { Err }   -- refunds.rs:366-385
  // So refunding 7000 of a 35000 sale accepts BOTH writes: 14000 <= 35000. The customer
  // is refunded twice and the modal closes on the FIRST success, so the second is
  // invisible. This is the MONEY arm of the class -- unlike the refused-replay screens
  // (rounds 136-144), nothing downstream refuses the second write.
  //
  // SHAPE 3 (round 139): both clicks inside ONE act() batch, before React can re-render.
  it('sends one refund for a double click while the first is in flight', async () => {
    let releaseRefund: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { releaseRefund = resolve; });
    mockProcessRefund.mockImplementation(() => held as never);
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);

    clickCheckbox(0);
    fillReason('Wrong item');

    const submitBtns = screen.getAllByRole('button', { name: /process refund/i });
    const submitBtn = submitBtns[submitBtns.length - 1]!;
    await act(async () => {
      fireEvent.click(submitBtn);
      // The disabled flag React set is not yet authoritative for a live double click;
      // dropping it sends the second click to the handler the way a real one would.
      submitBtn.removeAttribute('disabled');
      fireEvent.click(submitBtn);
    });

    expect(
      mockProcessRefund.mock.calls.length,
      'a second click re-sent the refund while the first was in flight; the backend only ' +
        'bounds the CUMULATIVE total, so this refunds the customer twice',
    ).toBe(1);

    releaseRefund({});
    await act(async () => { await held; });
  });
  it('renders null when not open', () => {
    const { container } = renderWithFluentSync(<RefundModal {...defaultProps} open={false} />, salesFtl, refundFtl);
    expect(container.innerHTML).toBe('');
  });

  it('renders the refund form title and sale info', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    // The heading "Process Refund" appears in multiple elements (dialog aria-label + h2).
    const headings = screen.getAllByText('Process Refund');
    expect(headings.length).toBeGreaterThanOrEqual(1);
    // Fluent bidi markers wrap variables, so use a function matcher.
    expect(screen.getByText((content: string) => content.includes('Sale:') && content.includes('sale-abc'))).toBeInTheDocument();
    expect(screen.getByText('Select Items to Refund')).toBeInTheDocument();
  });

  it('shows sale line items by SKU (the SaleLine wire carries no name)', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    expect(screen.getByText('SKU-001')).toBeInTheDocument();
    expect(screen.getByText('SKU-002')).toBeInTheDocument();
  });

  it('renders refund details fields', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    expect(screen.getByText('Reason *')).toBeInTheDocument();
    expect(screen.getByText('Note (internal)')).toBeInTheDocument();
  });

  it('shows Process Refund button disabled when no items selected', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    const btns = screen.getAllByRole('button', { name: /process refund/i });
    expect(btns.length).toBeGreaterThanOrEqual(1);
    expect(btns[0]).toBeDisabled();
  });

  it('selects a line item when its checkbox is clicked', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    const checkboxes = screen.getAllByRole('checkbox');
    expect(checkboxes).toHaveLength(2);

    fireEvent.click(checkboxes[0]!);
    // Should be selected.
    expect(checkboxes[0]).toBeChecked();
  });

  it('shows qty controls when a line is selected', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    const checkbox = screen.getAllByRole('checkbox')[0]!;
    fireEvent.click(checkbox);

    // Qty controls should appear: decrement, value, increment.
    expect(screen.getByText('2')).toBeInTheDocument(); // maxQty displayed
    expect(screen.getByRole('button', { name: /decrease refund quantity/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /increase refund quantity/i })).toBeInTheDocument();
  });

  it('decrements selected qty when decrease button clicked', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    const checkbox = screen.getAllByRole('checkbox')[0]!;
    fireEvent.click(checkbox);

    // Initial qty = maxQty = 2
    expect(screen.getByText('2')).toBeInTheDocument();

    const decBtn = screen.getByRole('button', { name: /decrease refund quantity/i });
    fireEvent.click(decBtn);
    expect(screen.getByText('1')).toBeInTheDocument();
  });

  // ── Two taps on + must land as TWO units, and the MONEY must follow ────
  //
  // `updateQty` writes an ABSOLUTE value into `selectedLines`
  // (`{ ...prev, [lineId]: qty }`, RefundModal.tsx:55), while the stepper computed
  // `selectedQty + 1` from the row as it last rendered. Two clicks inside one React
  // batch both closed over that snapshot, so both wrote the same number and the second
  // tap was lost.
  //
  // THE MONEY IS THE POINT: the refunded amount is derived from `selectedQty` (:295),
  // so a lost tap refunds less than the cashier asked for — a wrong CASH amount, not
  // merely a wrong-looking stepper.
  //
  // The ceiling has to be ABOVE the batched result or `disabled={selectedQty >= line.qty}`
  // (:289) refuses the second click at the DOM and the case would pass either way. The
  // shared fixture's line-1 is qty 2 — exactly at the ceiling — so this case carries its own
  // 5-unit line, starting at 1 after selection and stepping to 3.
  //
  // Same defect and same fix shape as rounds 89-91 (retail till, shared POS cart, KDS
  // picker). MEASURED before the change: the amount read as a 2-unit refund.
  it('counts two taps on + and refunds the matching amount (batched)', async () => {
    const sale = {
      ...mockSale,
      lines: [
        {
          id: 'line-1',
          sale_id: 'sale-abc',
          sku: 'SKU-001',
          qty: 5,
          unit_price: { minor_units: 3500, currency: 'IDR' },
          line_total: { minor_units: 17500, currency: 'IDR' },
          line_position: 1,
          tax_amount: { minor_units: 0, currency: 'IDR' },
          tax_rate_id: null,
          tax_breakdown_json: null,
          serial_number: null,
          course: null,
          modifiers_json: null,
        },
      ],
    } as unknown as typeof mockSale;
    renderWithFluentSync(
      <RefundModal {...defaultProps} sale={sale} />,
      salesFtl,
      refundFtl,
    );

    // Select the line, then step DOWN to a single unit so there is headroom to the
    // ceiling of 5 — four taps down from the initial 5.
    fireEvent.click(screen.getAllByRole('checkbox')[0]!);
    const dec = screen.getByRole('button', { name: /decrease refund quantity/i });
    for (let i = 0; i < 4; i += 1) fireEvent.click(dec);
    expect(screen.getByText('1')).toBeInTheDocument();

    // Two taps on + in ONE batch — the fast double-tap a cashier makes on a touch till.
    const inc = screen.getByRole('button', { name: /increase refund quantity/i });
    await act(async () => {
      inc.click();
      inc.click();
    });

    // 1 + 2 = 3 units, which is what the money below must match.
    expect(
      screen.getByText('3'),
      'two batched taps produced fewer than two extra units, so the refund is short',
    ).toBeInTheDocument();

    // The count is the symptom; the AMOUNT is the injury. 3 of 5 units at 3500 each
    // (total_minor 17500) is round(17500 * 3 / 5) = 10500 minor units. A lost tap
    // would have left 7000 on screen while the cashier handed over cash for 10500.
    // Both the line total and the modal footer render it, so match the footer by its
    // class rather than letting a getAllBy weaken the claim.
    const totals = screen.getAllByText(/10[.,]500/);
    expect(totals.length).toBe(2);
    expect(
      document.querySelector('.refund-total-amount')?.textContent,
      'the refundable total the cashier reads before confirming',
    ).toMatch(/10[.,]500/);
  });
  it('calls onClose when close button is clicked', async () => {
    const onClose = vi.fn();
    renderWithFluentSync(<RefundModal {...defaultProps} onClose={onClose} />, salesFtl, refundFtl);
    const closeBtns = screen.getAllByRole('button', { name: /cancel refund/i });
    fireEvent.click(closeBtns[0]!);
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('calls processRefund with correct args on submit', async () => {
    mockProcessRefund.mockResolvedValueOnce({ refundId: 'ref-1', totalMinor: 7000 });
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);

    // Select first line item + enter reason + submit.
    clickCheckbox(0);
    fillReason('Customer returned');
    clickSubmitRefund();

    await waitFor(() => {
      expect(mockProcessRefund).toHaveBeenCalledTimes(1);
    });
    // 5e0d4caa: processRefund is session-scoped — token is arg 0, and the
    // user is resolved from the session server-side (no userId on the wire).
    expect(mockProcessRefund).toHaveBeenCalledWith(
      'mock-session-token',
      expect.objectContaining({
        saleId: 'sale-abc123456789',
        reason: 'Customer returned',
        lines: expect.arrayContaining([
          expect.objectContaining({ sku: 'SKU-001', qty: 2 }),
        ]),
      }),
    );
  });

  it('shows success state after refund', async () => {
    mockProcessRefund.mockResolvedValueOnce({ refundId: 'ref-done', totalMinor: 12000 });
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);

    await doRefund('Defective');

    await waitFor(() => {
      expect(screen.getByText('Refund Processed')).toBeInTheDocument();
    });
  });

  it('shows error when processRefund fails', async () => {
    mockProcessRefund.mockRejectedValueOnce(new Error('Network down'));
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);

    await doRefund('Broken');

    await waitFor(() => {
      expect(screen.getByText('Refund failed')).toBeInTheDocument();
    });
  });

  it('calls onRefunded and onClose when Done is clicked after success', async () => {
    mockProcessRefund.mockResolvedValueOnce({ refundId: 'ref-ok', totalMinor: 0 });
    const onRefunded = vi.fn();
    const onClose = vi.fn();

    renderWithFluentSync(<RefundModal {...defaultProps} onRefunded={onRefunded} onClose={onClose} />, salesFtl, refundFtl);

    clickCheckbox(0);
    fillReason('Return');
    clickSubmitRefund();

    await waitFor(() => {
      expect(screen.getByText('Refund Processed')).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: /done/i }));
    expect(onRefunded).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('shows refund total row', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    expect(screen.getByText('Refund Total')).toBeInTheDocument();
  });

  it('deselects a line item when clicked again', () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    const checkbox = screen.getAllByRole('checkbox')[0]!;
    fireEvent.click(checkbox);
    expect(checkbox).toBeChecked();
    fireEvent.click(checkbox);
    expect(checkbox).not.toBeChecked();
  });

  it('closes when backdrop overlay is clicked', async () => {
    const onClose = vi.fn();
    renderWithFluentSync(<RefundModal {...defaultProps} onClose={onClose} />, salesFtl, refundFtl);
    const overlay = screen.getByRole('dialog');
    fireEvent.click(overlay);
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });


  // ── Proration is ONE rule, not two ─────────────────────────────────
  //
  // The displayed total and the submitted payload used to disagree. The
  // total showed the exact fraction `total_minor * qty / line.qty`; the payload
  // rounded a UNIT price and multiplied it back. On the fixture below a line
  // of 700 over 2 units taken as 1 displayed 3500 but submitted 3500 -- equal
  // by luck -- so the fixture lines divide evenly and the defect is INVISIBLE
  // on them. These cases use lines that do not divide evenly.

  it('never refunds more than the line was sold for a full-line refund', async () => {
    mockProcessRefund.mockResolvedValueOnce({ refundId: 'r1', refundedMinor: 0 });
    // 999 over 7 units: rounding a unit price gives 143, and 143 * 7 = 1001,
    // which is MORE than the line was originally worth.
    const sale = {
      ...mockSale,
      lines: [{ id: 'line-x', sale_id: 'sale-abc123456789', sku: 'SKU-X', qty: 7, unit_price: { minor_units: 143, currency: 'IDR' }, line_total: { minor_units: 999, currency: 'IDR' }, line_position: 1, tax_amount: { minor_units: 0, currency: 'IDR' }, tax_rate_id: null, tax_breakdown_json: null, serial_number: null, course: null, modifiers_json: null }],
    };
    renderWithFluentSync(<RefundModal {...defaultProps} sale={sale} />, salesFtl, refundFtl);
    fillReason('defective goods');
    clickCheckbox(0);
    clickSubmitRefund();

    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalled());
    const lines = mockProcessRefund.mock.calls[0]![1].lines as Array<{ lineTotalMinor: number }>;
    expect(lines[0]!.lineTotalMinor).toBe(999);
    expect(lines[0]!.lineTotalMinor).toBeLessThanOrEqual(999);
  });

  it('refunds the same amount it displays for an uneven partial line', async () => {
    mockProcessRefund.mockResolvedValueOnce({ refundId: 'r2', refundedMinor: 0 });
    // 1000 over 7 units, 3 selected: exact share 428.57..., so the displayed
    // total and the submitted amount must both be 429.
    const sale = {
      ...mockSale,
      lines: [{ id: 'line-y', sale_id: 'sale-abc123456789', sku: 'SKU-Y', qty: 7, unit_price: { minor_units: 143, currency: 'IDR' }, line_total: { minor_units: 1000, currency: 'IDR' }, line_position: 1, tax_amount: { minor_units: 0, currency: 'IDR' }, tax_rate_id: null, tax_breakdown_json: null, serial_number: null, course: null, modifiers_json: null }],
    };
    renderWithFluentSync(<RefundModal {...defaultProps} sale={sale} />, salesFtl, refundFtl);
    fillReason('defective goods');
    clickCheckbox(0);

    // The checkbox selects the WHOLE line; the qty is walked down with the
    // minus button, which is the only qty control this dialog offers.
    for (let i = 0; i < 4; i++) {
      fireEvent.click(screen.getAllByRole('button', { name: /decrease/i })[0]!);
    }
    expect(screen.getByText('3')).toBeInTheDocument();

    // No assertion on the DISPLAYED total here: formatMoney rounds, so the
    // exact fraction 428.57... and the rounded share both render as 429. The
    // display was never visibly wrong -- the defect is the amount SUBMITTED,
    // which is what the next assertion pins. Reverting only the display to
    // the exact fraction was measured and survives, because it is
    // behaviourally equivalent.
    clickSubmitRefund();
    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalled());
    const lines = mockProcessRefund.mock.calls[0]![1].lines as Array<{ lineTotalMinor: number }>;
    expect(lines[0]!.lineTotalMinor).toBe(429);
  });

  it('does not close when modal panel is clicked', () => {
    const onClose = vi.fn();
    renderWithFluentSync(<RefundModal {...defaultProps} onClose={onClose} />, salesFtl, refundFtl);
    const panel = screen.getByRole('dialog').querySelector('.refund-modal')!;
    fireEvent.click(panel);
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe('refund modal — cumulative ceiling', () => {
  it('disables a line whose units have all been refunded already', () => {
    // REFUND-MODAL-NO-CUMULATIVE-CAP-01: the checkbox used to be capped at the
    // SOLD quantity, so a partly refunded line still offered its full quantity.
    renderWithFluentSync(
      <RefundModal
        {...defaultProps}
        sale={{ ...mockSale, refundedQtyByLine: { 'line-1': 2 } }}
      />,
      salesFtl,
      refundFtl,
    );

    const first = screen.getAllByRole('checkbox')[0] as HTMLInputElement;
    expect(first.disabled).toBe(true);
  });

  it('caps the selection at what is still refundable', () => {
    renderWithFluentSync(
      <RefundModal
        {...defaultProps}
        sale={{ ...mockSale, refundedQtyByLine: { 'line-1': 1 } }}
      />,
      salesFtl,
      refundFtl,
    );

    // line-1 sold 2, 1 already back → toggling selects 1 and `+` is at its cap.
    clickCheckbox(0);
    const increase = screen.getByRole('button', { name: /increase refund quantity/i });
    expect((increase as HTMLButtonElement).disabled).toBe(true);
    // The line's share of the refund follows the selectable quantity: half of 7000.
    expect(screen.getAllByText(/3[.,]?500/).length).toBeGreaterThan(0);
  });

  it('keeps the submit path live after a click that arrived before the session was ready', async () => {
    // The submit button is enabled regardless of session state, and handleRefund
    // returns early when `!session`. That early return used to leave the re-entry
    // ref set, so every later click -- after the session arrived and the cashier
    // selected lines and typed a reason -- silently no-op'd for the life of the mount.
    mockUseAuth.mockReturnValue({ session: null });
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);
    clickCheckbox(0);
    fillReason('Damaged item');
    clickSubmitRefund();
    expect(mockProcessRefund).not.toHaveBeenCalled();

    // Session becomes available; force a re-render the way the provider would.
    mockUseAuth.mockReturnValue({
      session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' },
    });
    mockProcessRefund.mockResolvedValue({
      refundId: 'refund-1',
      totalMinor: 7000,
      currency: 'IDR',
    });
    clickCheckbox(0); // unselect
    clickCheckbox(0); // re-select -> state change re-renders with the ready session
    clickSubmitRefund();

    await waitFor(() => {
      expect(mockProcessRefund).toHaveBeenCalledTimes(1);
    });
  });

  // The refund is dated against the STORE's calendar. A sale rung at 02:30 in a
  // +08:00 store is 01:30 on this +07:00 host on the SAME day, but a sale rung just
  // after store midnight lands on the previous host day -- which is the shape that
  // matters, because the cashier compares the date on the modal with the receipt.
  it('dates the sale on the STORE calendar, not the device calendar', async () => {
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: '+08:00' });
    renderWithFluentSync(
      <RefundModal {...defaultProps} sale={{ ...mockSale, createdAt: '2026-07-07T16:30:00.000Z' }} />,
      salesFtl,
      refundFtl,
    );

    const dateRow = await screen.findByText(/^Date: /);
    // 2026-07-07T16:30Z is 00:30 on the 8th in the store, 23:30 on the 7th here.
    expect(dateRow.textContent).toContain('7/8/2026');
    expect(dateRow.textContent).not.toContain('7/7/2026');
  });
});

// ── The four remaining exits and the note field (round 115) ──────────
//
// These are the statements the proration and ceiling cases never reached: the
// decrement-to-zero arm of the stepper updater, the focus trap's own Escape
// callback, the overlay's keydown twin, the internal note writer, and the footer
// Cancel control. The suite's other close case only drove the header button.
describe('RefundModal — decrement, Escape and the note (round 115)', () => {
  beforeEach(() => {
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue(null);
  });

  // CEILING, measured: changeQty's `next <= 0` arm (RefundModal.tsx:78-80) cannot
  // be reached from the DOM. The decrease control is `disabled={selectedQty <= 1}`
  // (:390), so no click can step the last unit away, and deselecting goes through
  // toggleLine's own delete (:45-49) instead. The case pins that ordering: the
  // stepper STOPS at one and the checkbox is what clears the line.
  it('stops the stepper at one unit and leaves clearing to the checkbox', async () => {
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);

    clickCheckbox(0);
    const checkbox = () => screen.getAllByRole('checkbox')[0]!;
    expect(checkbox()).toBeChecked();

    // line-1 sells 2 units: one decrease lands on 1, after which the control is
    // disabled and a further click cannot fire at all.
    const decrease = screen.getByRole('button', { name: /decrease refund quantity/i });
    fireEvent.click(decrease);
    expect(document.querySelector('.refund-qty-value')?.textContent).toBe('1');
    expect(decrease).toBeDisabled();
    fireEvent.click(decrease);
    expect(document.querySelector('.refund-qty-value')?.textContent).toBe('1');
    expect(checkbox()).toBeChecked();

    // The checkbox is the control that clears the line, and it restores the cap.
    fireEvent.click(checkbox());
    expect(checkbox()).not.toBeChecked();
    expect(screen.queryByRole('button', { name: /decrease refund quantity/i })).toBeNull();
    expect(screen.getByRole('button', { name: /process refund/i })).toBeDisabled();
  });

  it('closes on Escape through the focus trap', async () => {
    const onClose = vi.fn();
    renderWithFluentSync(<RefundModal {...defaultProps} onClose={onClose} />, salesFtl, refundFtl);

    await act(async () => {
      fireEvent.keyDown(document, { key: 'Escape' });
    });

    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it('closes on Escape dispatched at the overlay itself', async () => {
    const onClose = vi.fn();
    renderWithFluentSync(<RefundModal {...defaultProps} onClose={onClose} />, salesFtl, refundFtl);

    const overlay = screen.getByRole('dialog');
    fireEvent.keyDown(overlay, { key: 'Escape' });

    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it('carries the internal note into the write, trimmed', async () => {
    mockProcessRefund.mockResolvedValueOnce({ refundId: 'ref-note', totalMinor: 7000 });
    renderWithFluentSync(<RefundModal {...defaultProps} />, salesFtl, refundFtl);

    clickCheckbox(0);
    fillReason('Customer returned');
    const note = screen.getByRole('textbox', { name: /refund note/i });
    fireEvent.change(note, { target: { value: '  flag for audit  ' } });
    clickSubmitRefund();

    await waitFor(() => expect(mockProcessRefund).toHaveBeenCalledTimes(1));
    const args = mockProcessRefund.mock.calls[0]![1] as { reason: string; note: string | null };
    expect(args.reason).toBe('Customer returned');
    expect(args.note).toBe('flag for audit');
  });

  it('closes from the footer Cancel without writing a refund', async () => {
    const onClose = vi.fn();
    renderWithFluentSync(<RefundModal {...defaultProps} onClose={onClose} />, salesFtl, refundFtl);

    clickCheckbox(0);
    fillReason('Customer returned');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    expect(mockProcessRefund).not.toHaveBeenCalled();
  });
});

// CEILINGS on lineShare (RefundModal.tsx:129 and :132), both measured:
//   :129  `if (selectedQty <= 0) return 0;` -- every caller feeds it a qty already
//         filtered by `> 0` (:158) or by `selectedLines[l.id] ?? 0) > 0` (:212).
//   :132  `if (lineQty <= 0) return Math.round(totalMinor);` -- a line with qty 0 is
//         disabled by refundableQty (:139-143: sold 0 minus returned 0 = 0), so the
//         whole-line arm cannot be selected. Both are defensive duplicates of their
//         callers' predicates, kept as guards rather than rewritten in place.
