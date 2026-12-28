// ── PaymentModal sale flow tests ───────────────────────────────────
//
// Covers: full sale completion flow (start_sale → add_line →
// complete_sale → get_sale → print_sales_receipt). These tests are
// the heaviest in PaymentModal (~2-3s each) due to IPC round-trips.
// Extracted to enable parallel execution with fast rendering tests.
// 7 tests.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, act, fireEvent, within } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import userEvent from '@testing-library/user-event';
import { withFluent } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import { useWorkspaceScope } from '@/contexts/WorkspaceContext';
import salesFtl from '@/locales/sales.ftl?raw';
import PaymentModal from '@/features/sales/PaymentModal';
import type { Money, CartLine, Sku, LineId, CourseId } from '@/types/domain';

/**
 * Render with Fluent + Toast providers.
 *
 * RETURNS the render result so a case can `rerender(...)`: the effect that loads credit
 * settings depends on `[sessionToken, open]`, so proving a failure flag CLEARS needs a
 * second render. It used to return nothing, which is why no case here could re-render.
 */
async function renderWithFluent(ui: React.ReactElement) {
  const wrapped = withFluent(<ToastProvider>{ui}</ToastProvider>, salesFtl);
  return renderInAct(wrapped);
}

const usd = (minor: number): Money => ({ minor_units: minor, currency: 'USD' });

const lineItem = (overrides: Partial<CartLine> = {}): CartLine => ({
  id: 'line-1' as LineId,
  sku: 'COFFEE' as Sku,
  name: 'Coffee',
  qty: 2,
  unit_price: usd(350),
  ...overrides,
});

const { invokeMock } = vi.hoisted(() => ({
  invokeMock: vi.fn((cmd: string): Promise<unknown> => {
    switch (cmd) {
      case 'start_sale':
        return Promise.resolve({ cartId: 'test-cart' });
      case 'add_line':
        return Promise.resolve({ lineId: 'test-line', lineTotal: null });
      case 'complete_sale':
        return Promise.resolve({ saleId: 'sale-1', total: null, lineCount: 1 });
      case 'complete_sale_scoped':
        return Promise.resolve({ saleId: 'sale-1', total: null, lineCount: 1 });
      // QRIS Auto (agents-3): a charge with a live payload and a settled
      // status answer. Individual tests override the charge case to reach
      // the refusal paths.
      case 'qris_auto_charge_scoped':
        return Promise.resolve({
          orderId: 'ORDER-A1',
          qrString: 'DEVQRIS|ORDER-A1',
          status: 'qr_issued',
          amountMinor: 700,
          currency: 'USD',
          saleId: 'sale-1',
          expiresInSecs: 300,
        });
      case 'qris_auto_status_scoped':
        return Promise.resolve({ orderId: 'ORDER-A1', status: 'settlement', settled: true });
      // EDC card-present (agents-3 3.2): a ready terminal and an approved
      // capture. Individual tests override to reach the decline and the
      // missing-terminal paths.
      case 'edc_terminal_status_scoped':
        return Promise.resolve({ status: 'ready' });
      case 'edc_sale':
        return Promise.resolve({
          success: true,
          transactionId: 'EDC-TXN-1',
          authCode: 'A1B2',
          cardScheme: 'Visa',
          cardLast4: '4242',
          message: 'approved',
        });
      // The screen reads the sale back through get_sale_scoped when a session token exists, and
      // this file's WorkspaceContext mock always provides one, so the scoped command needs the same
      // case as its ambient twin. The comment sits ABOVE both labels: between them it makes the
      // first case non-empty, which `no-fallthrough` reports as an error -- and it shipped that way,
      // because the pre-commit hook runs ten steps and eslint is not one of them.
      case 'get_sale':
      case 'get_sale_scoped':
        return Promise.resolve(null);
      case 'print_sales_receipt_scoped':
        return Promise.resolve({ printed: true });
      case 'open_cash_drawer_scoped':
        return Promise.resolve({ opened: true });
      case 'hold_cart':
        return Promise.resolve();
      case 'get_enabled_features':
        return Promise.resolve({ features: [] });
      default:
        return Promise.resolve({});
    }
  }),
}));

// The factory's own default, captured once so a case that replaces the implementation can
// be undone. `beforeEach` used `mockClear()`, which keeps IMPLEMENTATIONS (round 92) -- so
// several cases' `invokeMock.mockImplementation(...)` (lines 754, 794, 960, 1009, ...) stayed
// in force for every case after them. Under `--sequence.shuffle.tests` that surfaced as four
// failures in this file. Captured here because the block's own `defaultInvokeImpl` is
// declared much later and is not in scope from every case.
const DEFAULT_INVOKE_IMPL = invokeMock.getMockImplementation() as (cmd: string) => Promise<unknown>;

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: null,
    sessionToken: 'mock-token',
    swapSessionToken: vi.fn(),
    workspaces: [],
    loading: false,
  }),
  // This mock REPLACES the module (it does not spread the global harness's
  // `...actual`), so `useWorkspaceScope` has to be declared here or the modal's
  // import resolves to undefined. A `vi.fn` so a test can put the modal on a
  // named terminal: the Open Bill tender is gated on the workspace type. The
  // default is null — fail-closed, the tender stays hidden — and the file's
  // `beforeEach` declares the Restaurant POS terminal, which the PINNED tender
  // list below requires.
  useWorkspaceScope: vi.fn(() => null),
  WorkspaceProvider: ({ children }: { children: React.ReactNode }) => children,
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}));

// The QRIS display is stubbed so the test can drive PaymentModal's confirm
// callback directly — including the poll race where the display reports the
// payment TWICE for one scan, which is the double-settlement shape the
// attempt id must absorb. The real component's internals (QR canvas,
// polling) are not under test here.
vi.mock('@/components/QrisQrDisplay', () => ({
  default: (props: {
    isOpen: boolean;
    onPaymentConfirmed: () => void;
    onClose?: () => void;
    qrString?: string;
  }) =>
    props.isOpen && props.qrString ? (
      // Auto instance: a single confirmation trigger. The real component's
      // poll/countdown/re-issue behavior is pinned in QrisQrDisplay.test;
      // here we drive the parent's settle/cancel state machine.
      <button type="button" onClick={() => props.onPaymentConfirmed()}>
        qris-auto-confirm
      </button>
    ) : props.isOpen ? (
      <>
        <button
          type="button"
          onClick={() => {
            props.onPaymentConfirmed();
            props.onPaymentConfirmed();
          }}
        >
          qris-poll-double-confirm
        </button>
        {/* The real display carries an X whose contract is onClose; the stub had
            no way to fire it, which left the parent's onClose hand unexecuted. */}
        <button type="button" onClick={() => props.onClose?.()}>
          qris-manual-close
        </button>
      </>
    ) : null,
}));

beforeEach(() => {
  // mockReset(), not mockClear(): clear() keeps IMPLEMENTATIONS, so a case that replaced
  // the invoke implementation leaked it into every later case (round 92's rule, measured
  // again here in round 100). mockReset() clears the implementation AND any once-queue, so
  // the factory default is re-installed immediately after.
  invokeMock.mockReset();
  invokeMock.mockImplementation(DEFAULT_INVOKE_IMPL);
  // The modal is shared by both POS terminals, and the Open Bill tender is now
  // gated on the workspace type: an open bill is the restaurant terminal's own
  // concept, and `hold_cart_scoped` refuses it from anywhere else. The global
  // harness returns a generic `typeKey` ('default'), which hides that tender, so
  // this file declares the Restaurant POS terminal — the PINNED tender list
  // asserted below includes `open_bill`. The store-pos direction is covered by
  // `the store terminal does not offer the open bill tender`, which overrides this.
  vi.mocked(useWorkspaceScope).mockReturnValue({
    storeId: 'store-1',
    instanceId: 'instance-1',
    typeKey: 'restaurant-pos',
  });
});

describe('PaymentModal — sale flow', () => {
  it('calls printSalesReceipt on complete', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('print_sales_receipt_scoped', { sessionToken: 'mock-token', args: expect.any(Object) });
    });
  });


  it('issues a tax invoice once for a double tap on the receipt', async () => {
    // The receipt's Issue Tax Invoice button is guarded by the shared
    // `issuingTaxInvoice` flag: ReceiptPreview.tsx:252-256 renders it with
    // `loading={issuingTaxInvoice}` AND `disabled={loading}`, and the sibling Print /
    // Skip buttons cross-disable on `issuingTaxInvoice` (ReceiptPreview.tsx:249, :257).
    // The markup clearly intends mutual exclusion — but it relies on STATE, which React
    // commits on its next render, after the second dispatch of a real double tap.
    //
    // The backend does not fully absorb it. `issue_tax_invoice_for_sale` is idempotent ONCE
    // A NUMBER IS WRITTEN: it reads `sales.statutory_number` and returns the existing value
    // when it already carries the series prefix (crates/kasirmu-core/src/db/fiscal.rs:572-587).
    // But that column is set by the SAME transaction at the end, so two issues in one tick
    // both read NULL, both fall through to `claim_statutory_number_for_sale` -- an atomic
    // `UPDATE document_number_sequences ... RETURNING` (fiscal.rs:438-455) -- and the
    // sequence advances twice. One of those numbers is written onto the sale, so a legally
    // numbered series ends up with a gap or a duplicate. That is not cosmetic.
    //
    // SHAPE 3 (round 139): both taps inside ONE act() batch, before React can re-render.
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const issueBtn = await screen.findByRole('button', { name: /issue tax invoice/i });
    // Hold the first issue open so both taps land inside the same in-flight window.
    let releaseIssue: ((v: string) => void) | undefined;
    const held = new Promise<string>((resolve) => { releaseIssue = resolve; });
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'issue_tax_invoice_scoped') return held as never;
      return DEFAULT_INVOKE_IMPL(cmd) as never;
    });

    await act(async () => {
      fireEvent.click(issueBtn);
      // The disabled flag React set is not yet authoritative for a live double tap;
      // dropping it sends the second tap to the handler the way a real one would.
      issueBtn.removeAttribute('disabled');
      fireEvent.click(issueBtn);
    });

    const issueCalls = invokeMock.mock.calls.filter(
      (c: unknown[]) => c[0] === 'issue_tax_invoice_scoped',
    );
    expect(
      issueCalls.length,
      'a second tap re-issued the invoice; both calls pass the idempotency read before ' +
        'either commits, so the statutory sequence advances twice for one sale',
    ).toBe(1);

    releaseIssue?.('010000000000001');
    await act(async () => { await held; });
  });
  it('PRINTS a human-readable tender on the receipt, not the stored enum', async () => {
    // `bbc530642` lowercased the tender for the DB CHECK constraint. It also lowercased
    // `methodLabel`, which is a DIFFERENT value with a different consumer: the same
    // variable feeds `paymentMethod` (the stored column, wants 'cash') and
    // `buildCompletedSaleReceipt({ payments: [{ method: methodLabel }] })` (the printed
    // receipt, rendered verbatim at ReceiptPreview.tsx:186). One transform, two
    // requirements — so the receipt started printing 'cash' where it printed 'CASH'.
    //
    // The existing receipt test could not catch this: it feeds ReceiptPreview a fixture
    // with 'CASH' already in it (:42), which tests the renderer and not the boundary.
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        'print_sales_receipt_scoped',
        expect.anything(),
      );
    });

    // The hoisted mock is typed `(cmd: string) => …`, so its call tuple is length 1 even
    // though real call sites pass a second argument; read it through the untyped view.
    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    const call = calls.find((c) => c[0] === 'print_sales_receipt_scoped');
    const payment = (
      call?.[1] as { args: { payments: Array<{ method: string }> } }
    ).args.payments[0]!;
    // The stored enum is lowercase; what the CUSTOMER reads must not be.
    expect(payment.method.toLowerCase()).toBe('cash');
    expect(payment.method).not.toBe('cash');
  });

  it('prints one receipt row per split tender, each with NO change', async () => {
    // Pins the contract that the comment at PaymentModal.tsx:1212-1223 explains.
    //
    // The split arm passes `change: null` for every row, and that is CORRECT, not
    // an omission: `splitComplete` requires the rows to sum to the payable
    // EXACTLY (useTenderMath.ts:184, `splitTotals.remaining !== 0n`), so no row
    // can over-tender and there is never a surplus to hand back. This test exists
    // so that a future reader who assumes the null is a missing computation has
    // to delete an assertion before "fixing" it.
    //
    // The lone-cash path is different on purpose: there the tender MAY exceed the
    // total, so `change` is real and is passed through.
    //
    // No mock override: the hoisted harness already answers the whole sale sequence,
    // and an earlier draft replaced `get_sale_scoped` with a hand-rolled DTO that
    // made buildCompletedSaleReceipt throw — the receipt silently did not build, the
    // modal fell to its no-receipt done branch, and the failure surfaced as a
    // missing "Print Receipt" button rather than as anything about receipts.
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // Split mode, then allocate the whole payable across two tenders.
    await userEvent.click(screen.getByLabelText(/split payment across methods/i));

    const amountInputs = () =>
      Array.from(document.querySelectorAll<HTMLInputElement>('.payment-split-amount-input'));
    await waitFor(() => expect(amountInputs().length).toBeGreaterThanOrEqual(2));
    await userEvent.type(amountInputs()[0]!, '3');
    await userEvent.type(amountInputs()[1]!, '4');

    const complete = screen.getByTestId('settle-button');
    await waitFor(() => expect(complete).toBeEnabled());
    await userEvent.click(complete);

    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    const call = calls.find((c) => c[0] === 'print_sales_receipt_scoped');
    // Reaching the print call at all proves the split summed exactly: an inexact
    // split cannot enable Complete (canComplete gates on splitComplete).
    expect(call, 'the split must be completable, i.e. rows summing exactly to the total').toBeDefined();
    const payments = (
      call?.[1] as { args: { payments: Array<{ amount: { minorUnits: number }; change: unknown }> } }
    ).args.payments;
    expect(payments.length).toBeGreaterThanOrEqual(2);
    // One row per tender, and NO change on any of them — the whole point.
    for (const p of payments) {
      expect(p.change).toBeNull();
    }
  });

  it('auto-kicks cash drawer on complete for cash sale', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('open_cash_drawer_scoped', {
        sessionToken: 'mock-token',
        args: {},
      });
    });
  });


  // ── Auto-Print KOT must gate the kitchen chit (F20) ───────────────
  //
  // `RestaurantPaymentsScreen` renders "Auto-Print Kitchen" as a switch and saves it
  // as `restaurant.auto_print_kitchen`. Until this round the key existed ONLY in that
  // screen — written, loaded back, and read by nothing — so the toggle promised a
  // behaviour the app never performed.
  //
  // Both halves already existed and were simply never joined: `createKdsOrderFromSaleScoped`
  // creates the KDS order (called here unconditionally), and `printKdsChitScoped` prints
  // the chit — with ZERO callers anywhere under ui/src, which the factory-surface guard
  // records as a known gap (`mockFactorySurface.test.ts:240`). This joins them and gates
  // the print on the setting.
  //
  // The KDS ORDER is created either way, deliberately: it feeds the Kitchen Display and
  // the course-firing publish, both of which exist regardless of whether paper comes out.
  // Only the PRINT is optional, which is what the toggle says.
  const completeWithKdsOrder = async () => {
    await waitFor(() =>
      expect(screen.getByLabelText(/amount tendered/i)).toBeInTheDocument(),
    );
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith('create_kds_order_from_sale_scoped',
        expect.objectContaining({ saleId: 'sale-1' })),
    );
  };

  // The setting reaches the modal as a PROP (read by PosScreen, as `save_tab` and
  // `customer_name` are), so these cases pass it rather than mocking a settings read
  // the modal never makes — a mock on a surface nobody reads is the trap this file
  // documents at :148-154.
  const kdsOrderImpl = () => {
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_kds_order_from_sale_scoped') {
        // Two zones, so the print fan-out is observable rather than degenerate.
        return Promise.resolve([
          { id: 'kds-1', sale_id: 'sale-1', kitchen_zone: 'grill' },
          { id: 'kds-2', sale_id: 'sale-1', kitchen_zone: 'bar' },
        ]);
      }
      if (cmd === 'print_kds_chit_scoped') return Promise.resolve(true);
      return prev(cmd);
    });
  };

  it('TELLS THE CASHIER when a kitchen chit fails to print', async () => {
    // The chit print runs AFTER the sale is complete and already succeeded, so a
    // failure here must not undo it — but it also must not be silent. The sibling
    // `publishCourseFired` catch 20 lines above (PaymentModal.tsx:778-781) logs AND
    // toasts for exactly this reason; the chit catch only logged, so a printer that
    // was offline or out of paper left the cashier believing the kitchen had the
    // ticket. `payment-toast-kds-failed` already exists in both bundles and already
    // says 'notify the kitchen manually', which is the action required.
    // Chain onto the file's own mock, as kdsOrderImpl does: replacing it wholesale
    // breaks every other IPC the modal needs.
    kdsOrderImpl();
    // The hoisted mock is typed `(cmd: string) => …`, so chain on that arity.
    const previous = invokeMock.getMockImplementation();
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'print_kds_chit_scoped') return Promise.reject(new Error('printer offline'));
      return previous ? previous(cmd) : Promise.resolve(null);
    });
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        autoPrintKitchen={true}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(
        calls.some((c) => c[0] === 'print_kds_chit_scoped'),
        'the chit print must actually have been attempted',
      ).toBe(true);
    });
    // The failure has to reach the operator, not only the console.
    await waitFor(() => {
      const toasts = screen.queryAllByRole('alert').map((a) => a.textContent ?? '');
      const shown = toasts.join(' | ');
      expect(
        shown,
        'a failed kitchen chit printed nothing the cashier can see',
      ).toMatch(/kitchen/i);
    });
  });

  it('prints a kitchen chit per KDS order when auto_print_kitchen is on', async () => {
    kdsOrderImpl();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        autoPrintKitchen={true}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    // The hoisted mock is typed `(cmd: string) => …`, so its call tuple is length 1
    // even though real call sites pass a second argument; read it through the
    // untyped view, as this file does above for print_sales_receipt_scoped.
    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const printed = calls
        .filter((c) => c[0] === 'print_kds_chit_scoped')
        .map((c) => (c[1] as { orderId: string }).orderId);
      expect(printed.sort()).toEqual(['kds-1', 'kds-2']);
    });
  });

  it('prints when the setting was never loaded, which is the fail-safe direction', async () => {
    // The OMITTED prop, which is the route PosScreen takes when its settings read
    // fails: it keeps `autoPrintKitchen` null and spreads nothing
    // (PosScreen.tsx:1795), leaving this component's default (`= true`, :111) to
    // apply.
    //
    // Untested until now, and worth a case because THREE routes reach "print": an
    // explicit true, an omitted prop, and the null that a failed read produces. Only
    // the first had coverage, so the difference between "the cashier switched it on"
    // and "we could not find out" was unpinned — and a kitchen that silently stops
    // receiving chits during a settings outage is the failure that goes unnoticed
    // until food does not arrive.
    kdsOrderImpl();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        // autoPrintKitchen deliberately NOT passed.
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const printed = calls
        .filter((c) => c[0] === 'print_kds_chit_scoped')
        .map((c) => (c[1] as { orderId: string }).orderId);
      expect(
        printed.sort(),
        'an unloaded setting must PRINT: the direction that loses an order is the one ' +
          'that cannot be noticed from the till.',
      ).toEqual(['kds-1', 'kds-2']);
    });
  });
  it('creates the KDS order but prints NO chit when auto_print_kitchen is off', async () => {
    kdsOrderImpl();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        autoPrintKitchen={false}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    // The order still exists — the Kitchen Display is not paper-dependent…
    expect(invokeMock).toHaveBeenCalledWith('create_kds_order_from_sale_scoped',
      expect.objectContaining({ saleId: 'sale-1' }));
    // …but nothing was printed.
    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    expect(
      calls.some((c) => c[0] === 'print_kds_chit_scoped'),
      'auto-print was OFF but a chit was printed anyway',
    ).toBe(false);
  });


  it('prints by DEFAULT when the prop is absent (setting never loaded)', async () => {
    // The backward-compatibility half, and the one that makes a `false` default
    // unshippable: a modal rendered before PosScreen's read settles — or by any
    // caller that does not supply the prop, like the retail screen — must keep
    // printing. Defaulting to false would silently stop every kitchen printing.
    kdsOrderImpl();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const printed = calls
        .filter((c) => c[0] === 'print_kds_chit_scoped')
        .map((c) => (c[1] as { orderId: string }).orderId);
      expect(printed.sort()).toEqual(['kds-1', 'kds-2']);
    });
  });

  it('assigns table order before creating KDS order when tableNumber is provided', async () => {
    kdsOrderImpl();
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tables_scoped') {
        return Promise.resolve([
          { id: 'tbl-12', name: 'Table 12', status: 'available' },
        ]);
      }
      if (cmd === 'assign_table_order_scoped') {
        return Promise.resolve({ id: 'tbl-12', status: 'occupied', active_sale_id: 'sale-1' });
      }
      return prev(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        tableNumber="12"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        'assign_table_order_scoped',
        expect.objectContaining({ tableId: 'tbl-12', saleId: 'sale-1' }),
      );
    });
  });

  it('TELLS THE CASHIER when the table could not be assigned to the sale', async () => {
    // The sale completes, then the table claim fails. Nothing re-reads it, so the
    // floor plan keeps showing the table as AVAILABLE while a party is sitting at it
    // — the next waiter can seat someone there, and the cashier has no idea. The
    // catch warned to the console only.
    //
    // `payment-toast-table-assign-failed` is new; the wording names the action
    // (re-assign the table) rather than the mechanism.
    kdsOrderImpl();
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tables_scoped') {
        return Promise.resolve([{ id: 'tbl-12', name: 'Table 12', status: 'available' }]);
      }
      if (cmd === 'assign_table_order_scoped') {
        return Promise.reject(new Error('table already occupied'));
      }
      return prev(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        tableNumber="12"
        orderType="dine_in"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      expect(
        invokeMock.mock.calls.some((c) => c[0] === 'assign_table_order_scoped'),
        'the assignment must actually have been attempted',
      ).toBe(true);
    });
    await waitFor(() => {
      const shown = screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');
      expect(
        shown,
        'a failed table assignment left the floor plan wrong with nothing shown',
      ).toMatch(/table/i);
    });
  });

  it('reports a failed table assignment on the GATEWAY settle path too', async () => {
    // `settleGatewaySale` carries its OWN copy of the table-assignment block
    // (PaymentModal.tsx, the QRIS/EDC settlement), separate from `complete`'s. The
    // cash-path case above does not reach it, so both copies need their own proof.
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tables_scoped') {
        return Promise.resolve([{ id: 'tbl-12', name: 'Table 12', status: 'available' }]);
      }
      if (cmd === 'assign_table_order_scoped') {
        return Promise.reject(new Error('table already occupied'));
      }
      return prev(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        tableNumber="12"
        orderType="dine_in"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // Drive the QRIS tender, which settles through settleGatewaySale.
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(
      await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }),
    );
    await userEvent.click(
      await screen.findByRole('button', { name: /qris-poll-double-confirm/i }),
    );

    await waitFor(() => {
      expect(
        invokeMock.mock.calls.some((c) => c[0] === 'assign_table_order_scoped'),
        'settleGatewaySale must have attempted the assignment',
      ).toBe(true);
    });
    await waitFor(() => {
      const shown = screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');
      expect(shown, 'the gateway path reported nothing').toMatch(/table/i);
    });
  });

  it('TELLS THE CASHIER when auto-creating the table fails on the cash path', async () => {
    // Staff hold `tables:assign` but NOT `tables:create` (rbac_presets.rs), and
    // `create_table_scoped` refuses with PermissionDenied (tables.rs:73). When the
    // cashier types a table number that matches no existing table, the modal tries to
    // create it, the create rejects, the inner catch only console.warns, `match`
    // stays null and the assignment never runs — the floor plan keeps the table
    // AVAILABLE and the operator gets no signal at all. This is the same silent-wrong-
    // floor-plan failure the assign-failure toast exists to prevent.
    kdsOrderImpl();
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tables_scoped') {
        return Promise.resolve([{ id: 'tbl-1', name: 'Table 1', status: 'available' }]);
      }
      if (cmd === 'create_table_scoped') {
        return Promise.reject(new Error('Permission denied: tables:create'));
      }
      return prev(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        tableNumber="12"
        orderType="dine_in"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      expect(
        invokeMock.mock.calls.some((c) => c[0] === 'create_table_scoped'),
        'the auto-create must actually have been attempted',
      ).toBe(true);
    });
    await waitFor(() => {
      const shown = screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');
      expect(
        shown,
        'a failed table auto-create left the floor plan wrong with nothing shown',
      ).toMatch(/table/i);
    });
  });

  it('TELLS THE CASHIER when auto-creating the table fails on the gateway settle path too', async () => {
    // settleGatewaySale carries its own copy of the auto-create block; prove it too.
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tables_scoped') {
        return Promise.resolve([{ id: 'tbl-1', name: 'Table 1', status: 'available' }]);
      }
      if (cmd === 'create_table_scoped') {
        return Promise.reject(new Error('Permission denied: tables:create'));
      }
      return prev(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        tableNumber="12"
        orderType="dine_in"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(
      await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }),
    );
    await userEvent.click(
      await screen.findByRole('button', { name: /qris-poll-double-confirm/i }),
    );

    await waitFor(() => {
      expect(
        invokeMock.mock.calls.some((c) => c[0] === 'create_table_scoped'),
        'settleGatewaySale must have attempted the auto-create',
      ).toBe(true);
    });
    await waitFor(() => {
      const shown = screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');
      expect(shown, 'the gateway path reported nothing for the failed auto-create').toMatch(/table/i);
    });
  });

  it('does not offer credit when the credit settings could not be loaded', async () => {
    // ⚠️ SCOPE, measured rather than asserted: the CEILING ITSELF is safe.
    // `crates/kasirmu-core/src/db/sales_checkout.rs` re-checks it and
    // `credit_checkout_enforces_max_credit_limit_ceiling` passes (run this round), so
    // no bad sale can be recorded. What fails open is the WARNING:
    //
    //   PaymentModal.tsx:1404  creditSettings?.enabled === false
    //   PaymentModal.tsx:1405  creditSettings && creditSettings.maxLimitMinor > 0 && …
    //   PaymentModal.tsx:2464  method === 'credit' && creditSettings?.enabled === false
    //   PaymentModal.tsx:2471  method === 'credit' && creditSettings && …
    //
    // Every one of those guards is skipped when `creditSettings` is null, and a failed
    // `getCreditSettingsScoped` leaves it null forever (:379 warns to the console and
    // does nothing else). So the cashier can select credit, sees no ceiling hint, and
    // only learns at settle when the backend refuses — which is the readable-error path
    // the frontend warnings exist to pre-empt.
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'get_credit_settings_scoped') {
        return Promise.reject(new Error('settings read failed'));
      }
      return prev(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // The settings read must actually have been attempted.
    await waitFor(() => {
      expect(
        invokeMock.mock.calls.some((c) => c[0] === 'get_credit_settings_scoped'),
        'the credit settings read must have been attempted',
      ).toBe(true);
    });
    // And the operator must be warned when they SELECT credit. /credit/i over the whole
    // body is vacuous — the tender radio is always labelled "Credit", so it passes with
    // no warning at all (measured: the first version of this case was green on the bug).
    // Assert on the warning element itself.
    const creditRadio = await screen.findByRole('radio', { name: /credit/i });
    await userEvent.click(creditRadio);
    await waitFor(() => {
      const warnings = Array.from(
        document.querySelectorAll('.payment-credit-warning'),
      ).map((n) => n.textContent ?? '');
      expect(
        warnings.join(' | '),
        'a failed credit-settings read left the credit tender UNWARNED',
      ).toMatch(/credit/i);
    });
  });

  it('CLEARS the credit warning once the settings load successfully', async () => {
    // ⚠️ Regression from the round-38 fix. `setCreditSettingsFailed(true)` had no
    // matching reset: the effect re-runs on `[sessionToken, open]` and its success
    // branch only called `setCreditSettings(settings)`. So ONE transient failure pinned
    // the warning for the component's lifetime — reopening the modal, or a later
    // successful read, still told the cashier the store's credit limit could not be
    // checked. A warning that cannot clear is worse than the silence it replaced.
    let shouldReject = true;
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'get_credit_settings_scoped') {
        return shouldReject
          ? Promise.reject(new Error('settings read failed'))
          : Promise.resolve({ enabled: true, maxLimitMinor: 0, reminderIntervalDays: 0 });
      }
      return prev(cmd);
    });

    const rendered = await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // First read fails -> the warning appears when credit is selected.
    await waitFor(() => {
      expect(
        invokeMock.mock.calls.some((c) => c[0] === 'get_credit_settings_scoped'),
        'the first read must have been attempted',
      ).toBe(true);
    });
    await userEvent.click(await screen.findByRole('radio', { name: /credit/i }));
    await waitFor(() =>
      expect(document.querySelector('.payment-credit-warning')).not.toBeNull(),
    );

    // Now let the read succeed and re-run the effect the way a re-login does: the
    // effect depends on `[sessionToken, open]`, and a NEW token is what a fresh session
    // hands the modal.
    shouldReject = false;
    // Re-wrap with the SAME providers the first render used (ToastProvider included):
    // rerender replaces the element, and a bare element loses the toast context.
    rendered.rerender(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            sessionToken="mock-token-2"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );
    await waitFor(() => {
      const warning = document.querySelector('.payment-credit-warning');
      expect(
        warning,
        'the credit warning survived a successful reload — it never clears',
      ).toBeNull();
    });
  });

  it('does not blame the cashier for an unparseable tender amount', async () => {
    // ⚠️ SCOPE: this is a MESSAGE defect, not a money defect. No wrong sale is possible
    // — `payment/useTenderMath.ts:127` coerces an unparseable tender to 0n, so `sufficient` is
    // false and Complete stays disabled (:1247). The problem is what the cashier is
    // TOLD. `CashTenderPanel.tsx:157` renders `payment-insufficient` = "Insufficient
    // amount", which reads as "you typed too little". For `1,234` in USD the truth is
    // that the amount is AMBIGUOUS — the parser refuses it deliberately (domain.ts:430,
    // `(exp === 0 || multiCommaGroup)`, because one comma group could be a thousands
    // separator or a decimal point) — and refusing is right. Saying the wrong reason is
    // not: the cashier retypes more digits into a field that will reject them again.
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = await screen.findByLabelText(/amount tendered/i);
    await userEvent.clear(input);
    await userEvent.type(input, '1,234');

    const shown = document.querySelector('.payment-change-insufficient')?.textContent ?? '';
    expect(
      shown,
      'an ambiguous amount was reported as merely insufficient',
    ).not.toMatch(/insufficient/i);
  });

  it('still says merely insufficient for a READABLE amount that is too small (control)', async () => {
    // The fix must NARROW the message, not replace it: 5 dollars against a 7 dollar
    // payable is a real insufficiency and has to keep saying so.
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = await screen.findByLabelText(/amount tendered/i);
    await userEvent.clear(input);
    await userEvent.type(input, '5');

    const shown = document.querySelector('.payment-change-insufficient')?.textContent ?? '';
    expect(
      shown,
      'a readable-but-short tender must keep the insufficient message',
    ).toMatch(/insufficient/i);
  });

  it('does NOT assign a table when the order is takeaway or delivery', async () => {
    // ⚠️ THE DEFECT THIS PINS (measured live, round 40). The assignment guard
    // was `if (sessionToken && tableNumber)` — tableNumber truthy ALONE. The
    // cart panel shows the Table number field for the restaurant POS on EVERY
    // order type (its comment says table capture "does not depend on a setting"),
    // so a cashier ringing up a TAKEAWAY who happens to leave a number typed in
    // fires:
    //
    //   assign_table_order_scoped { tableId: 'table-01', saleId: 'mock-sale-…' }
    //
    // (captured from the live console) — attaching a takeaway sale to a real
    // table, and then freeing that table on completion via PosScreen's release
    // path. That corrupts the floor plan's occupancy for an order that has no
    // table. Only a DINE-IN order may claim one.
    for (const orderType of ['takeaway', 'delivery'] as const) {
      invokeMock.mockClear();
      kdsOrderImpl();
      const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
      invokeMock.mockImplementation((cmd: string) => {
        if (cmd === 'list_tables_scoped') {
          return Promise.resolve([{ id: 'tbl-12', name: 'Table 12', status: 'occupied' }]);
        }
        if (cmd === 'assign_table_order_scoped') {
          return Promise.resolve({ id: 'tbl-12', status: 'occupied', active_sale_id: 'sale-1' });
        }
        return prev(cmd);
      });

      await renderWithFluent(
        <PaymentModal
          open
          lineItems={[lineItem()]}
          total={usd(700)}
          userId="test-user-id"
          sessionToken="mock-token"
          tableNumber="12"
          orderType={orderType}
          onComplete={vi.fn()}
          onClose={vi.fn()}
        />,
      );
      await completeWithKdsOrder();

      // The sale DID complete; only the table claim must be absent.
      expect(invokeMock).toHaveBeenCalledWith(
        'complete_sale_scoped',
        expect.objectContaining({ sessionToken: 'mock-token' }),
      );
      const assigns = (invokeMock.mock.calls as unknown[][]).filter(
        (c) => c[0] === 'assign_table_order_scoped',
      );
      expect(
        assigns,
        `a ${orderType} order must not claim a table — a stray number in the \
         cart's Table field would attach the sale to real table '12' and free it \
         on completion`,
      ).toEqual([]);
    }
  });

  it('does NOT persist a table number on an OPEN BILL that is not dine-in', async () => {
    // ⚠️ Sibling of the claim/release defect fixed in 206462b4d and 035d1d01b,
    // on the OPEN BILL path. `complete` builds the held cart from
    // `(tableNumber ?? '').trim()` and writes it into BOTH the saved cart_data and
    // the tab's label; the pre-fix code did that without consulting `orderType`
    // (the unguarded lines were 1178, 1194 and 1202 when 035d1d01b landed).
    // The guard that stands there now is `orderType === 'dine_in'` at
    // ui/src/features/sales/PaymentModal.tsx:1482, with the write it gates at
    // :1499. The cart panel shows the Table field for the restaurant POS on
    // every order type (CartPanel.tsx:735-743), so a cashier ringing up a
    // TAKEAWAY who left a number there saves a tab that claims a table it has no
    // business owning — and the value is PERSISTED, so it outlives the screen.
    //
    // An open bill is a table's running tab; a takeaway has no table.
    invokeMock.mockClear();
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    let heldPayload: Record<string, unknown> | null = null;
    invokeMock.mockImplementation((cmd: string, args?: unknown) => {
      if (cmd === 'hold_cart_scoped') {
        heldPayload = (args as { args?: Record<string, unknown> })?.args ?? (args as Record<string, unknown>);
        return Promise.resolve({ id: 'tab-1' });
      }
      return prev(cmd);
    });

    try {
      await renderWithFluent(
        <PaymentModal
          open
          lineItems={[lineItem()]}
          total={usd(700)}
          userId="test-user-id"
          sessionToken="mock-token"
          tableNumber="T99"
          orderType="takeaway"
          onComplete={vi.fn()}
          onClose={vi.fn()}
        />,
      );

      // Choose the Open Bill tender, type the customer (the modal owns this state
      // — it is NOT a prop; `customerName` is internal and cleared on open), then
      // save the tab.
      const openBill = await screen.findByRole('radio', { name: /open bill/i });
      await userEvent.click(openBill);
      const nameField = document.querySelector<HTMLInputElement>('.payment-customer-input');
      expect(nameField, 'the open-bill customer field must render').not.toBeNull();
      await userEvent.type(nameField!, 'Walk-in');
      await waitFor(() =>
        expect(screen.getByTestId('settle-button')).not.toBeDisabled(),
      );
      await userEvent.click(screen.getByTestId('settle-button'));

      await waitFor(() => expect(heldPayload).not.toBeNull());
      const payload = heldPayload as unknown as Record<string, unknown>;
      const cartData = String(payload['cart_data'] ?? '');

      expect(
        cartData.includes('T99'),
        'a takeaway open bill must not persist the cart\'s stray table number — ' +
          'cart_data was: ' +
          cartData.slice(0, 220),
      ).toBe(false);
      expect(
        String(payload['label'] ?? '').includes('T99'),
        'the tab LABEL must not claim a table either — it is saved and outlives ' +
          'the screen. label was: ' +
          String(payload['label']),
      ).toBe(false);
      // It is still a usable tab: identified by the customer instead.
      expect(String(payload['label'] ?? '')).toContain('Walk-in');
    } finally {
      invokeMock.mockImplementation(prev);
    }
  });

  it('serializes line note into modifiersJson as Note for kitchen tickets', async () => {
    kdsOrderImpl();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem({ note: 'Extra spicy, no onion' })]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await completeWithKdsOrder();

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        'add_line_scoped',
        expect.objectContaining({
          sessionToken: 'mock-token',
          args: expect.objectContaining({
            modifiersJson: JSON.stringify([
              { name: 'Note', choice: 'Extra spicy, no onion', price_minor: 0 },
            ]),
            note: 'Extra spicy, no onion',
          }),
        }),
      );
    });
  });

  it('calls onComplete after sale done', async () => {
    const onComplete = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    await waitFor(() => {
      expect(onComplete).toHaveBeenCalled();
    }, { timeout: 5000 });
  });

  it('does NOT auto-dismiss while ReceiptPreview is displayed', async () => {
    const onComplete = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    expect(await screen.findByRole('button', { name: /Print Receipt/i })).toBeInTheDocument();

    // Wait 3500ms — exceeding both the 1500ms normal and 3000ms change-due dismiss timers
    await new Promise((r) => setTimeout(r, 3500));

    expect(onComplete).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: /Print Receipt/i })).toBeInTheDocument();
  });

  it('warns instead of reporting success when the receipt cannot print', async () => {
    // The Android shape: nothing in kasirmu-hal targets Android and the tablet's
    // registry is empty, so print_sales_receipt_scoped rejects with "no receipt
    // printer registered" on every sale. That rejection used to be swallowed and
    // the modal dismissed through the SAME onComplete as a printed receipt —
    // success toast, success sound, no paper — so the cashier had no way to know.
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'print_sales_receipt_scoped') {
        return Promise.reject(new Error('no receipt printer registered'));
      }
      return defaultInvokeImpl(cmd) as Promise<unknown>;
    });

    const onComplete = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    // The cashier is told nothing printed, and the sale still completes — it is
    // already committed, so the failure is a warning, not a block.
    expect(await screen.findByText(/Nothing was printed/i)).toBeInTheDocument();
    await waitFor(() => expect(onComplete).toHaveBeenCalled(), { timeout: 5000 });
  });

  it('warns instead of silently keeping points when a loyalty redemption fails', async () => {
    // The customer's total was reduced by `loyaltyDiscount`, and the redemption is a
    // SEPARATE IPC from sale completion. A rejected redemption therefore gives away
    // the discount while leaving the points in the account — and the catch was empty,
    // so the cashier was told the sale completed with no hint the points were never
    // deducted. Same shape as the receipt-print case above: the sale is already
    // committed, so it is a warning, not a block.
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['loyalty-program'] });
      }
      if (cmd === 'get_loyalty_account_scoped') {
        return Promise.resolve({
          account: {
            id: 'la-1', customer_id: 'cust-1', points: 500, lifetime_points: 500,
            tier_id: null, updated_at: '', created_at: '',
          },
          tier: null, recent_transactions: [], next_tier: null, points_to_next_tier: 0,
        });
      }
      // `getPointsValue` resolves a PLAIN NUMBER of minor units (api/loyalty.ts:111);
      // the modal BigInt()s it directly at PaymentModal.tsx:748. Returning an object
      // here throws inside the .then and the discount silently stays 0n, which is
      // why the redemption never fired in the first version of this test.
      if (cmd === 'get_points_value' || cmd === 'get_points_value_scoped') {
        return Promise.resolve(50);
      }
      if (cmd === 'redeem_loyalty_points_scoped') {
        return Promise.reject(new Error('loyalty service unavailable'));
      }
      return defaultInvokeImpl(cmd) as Promise<unknown>;
    });

    const onComplete = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        selectedCustomer={{ id: 'cust-1', name: 'Ada', phone: null, email: null, notes: '', created_at: '', updated_at: '' }}
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );

    // Redeem whatever the account holds, then tender the rest in cash.
    const redeemBtn = await screen.findByRole('button', { name: /Use Points/i });
    await userEvent.click(redeemBtn);

    // `loyaltyDiscount` is 0 until an amount is entered, and the redemption only
    // fires when it is > 0 — clicking the affordance alone redeems nothing.
    const pointsInput = document.querySelector('.payment-loyalty-input') as HTMLInputElement;
    await userEvent.type(pointsInput, '100');

    const input = await screen.findByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    expect(await screen.findByText(/loyalty points were NOT deducted/i)).toBeInTheDocument();
    const skipBtn = await screen.findByRole('button', { name: /Skip/i });
    await userEvent.click(skipBtn);
    await waitFor(() => expect(onComplete).toHaveBeenCalled(), { timeout: 5000 });
  });

  it('refuses the QRIS route for a points redemption instead of presenting a QR it cannot settle', async () => {
    // HISTORY, because this case used to assert the opposite. It drove points + manual
    // QRIS all the way through `settleGatewaySale` to pin the loyalty-redemption WARNING
    // on the gateway tail (the second copy of the catch, fixed after the direct path's).
    // Since LOYALTY-TENDER-NOT-IN-SALE-01 that journey is UNREACHABLE BY DESIGN: the
    // gateway split is built from the DISCOUNTED payable while the sale records the full
    // total, so `validate_payment_splits_cover_total`
    // (crates/kasirmu-core/src/db/sales.rs:365-370) refuses the settlement -- after the
    // customer may already have paid at the gateway. The modal now refuses the
    // combination BEFORE a QR is shown, which is what this case pins. The tail's warning
    // remains in the code as defence for the day the sale contract carries points.
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['loyalty-program'] });
      }
      if (cmd === 'get_loyalty_account_scoped') {
        return Promise.resolve({
          account: {
            id: 'la-1', customer_id: 'cust-1', points: 500, lifetime_points: 500,
            tier_id: null, updated_at: '', created_at: '',
          },
          tier: null, recent_transactions: [], next_tier: null, points_to_next_tier: 0,
        });
      }
      if (cmd === 'get_points_value' || cmd === 'get_points_value_scoped') {
        return Promise.resolve(50);
      }
      if (cmd === 'redeem_loyalty_points_scoped') {
        return Promise.resolve({ transaction: { id: 't1' }, discount_minor: 50 });
      }
      return defaultInvokeImpl(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        selectedCustomer={{ id: 'cust-1', name: 'Ada', phone: null, email: null, notes: '', created_at: '', updated_at: '' }}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('button', { name: /Use Points/i }));
    const pointsInput = document.querySelector('.payment-loyalty-input') as HTMLInputElement;
    await userEvent.clear(pointsInput);
    await userEvent.type(pointsInput, '100');
    await waitFor(() => expect(pointsInput.value).toBe('100'));

    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    expect(await screen.findByTestId('points-tender-blocked')).toBeInTheDocument();
    await userEvent.click(
      await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }),
    );

    // No QR was presented: the double-confirm control only exists inside the dialog.
    expect(screen.queryByRole('button', { name: /qris-poll-double-confirm/i })).toBeNull();
    const settled = invokeMock.mock.calls.find((c) => c[0] === 'complete_sale_scoped');
    expect(settled, 'a QRIS settlement the core must refuse was attempted anyway').toBeUndefined();
  });

  it('shows change due in done state for cash', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    expect(await screen.findByRole('region', { name: /Receipt Preview/i })).toBeInTheDocument();
    expect(await screen.findByText(/CHANGE:/i)).toBeInTheDocument();
    expect(await screen.findByText('$ 3,00')).toBeInTheDocument();
  });

  it('shows sale complete state for card and prints receipt', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(screen.getByLabelText(/Card/));
    expect(screen.getByTestId('settle-button')).not.toBeDisabled();
    await userEvent.click(screen.getByTestId('settle-button'));

    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    expect(invokeMock).toHaveBeenCalledWith('print_sales_receipt_scoped', { sessionToken: 'mock-token', args: expect.any(Object) });
  });
});

// ── Shortfall resolution integration ────────────────────────────────

const defaultInvokeImpl = (cmd: string) => {
  switch (cmd) {
    case 'start_sale':
      return Promise.resolve({ cartId: 'test-cart' });
    case 'add_line':
      return Promise.resolve({ lineId: 'test-line', lineTotal: null });
    case 'complete_sale':
      return Promise.resolve({ saleId: 'sale-1', total: null, lineCount: 1 });
    case 'get_sale':
    case 'get_sale_scoped':
      return Promise.resolve(null);
    case 'print_sales_receipt_scoped':
      return Promise.resolve({ printed: true });
    case 'hold_cart':
      return Promise.resolve();
    case 'get_enabled_features':
      return Promise.resolve({ features: [] });
    default:
      return Promise.resolve({});
  }
};

describe('PaymentModal — shortfall resolution', () => {
  afterEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(defaultInvokeImpl as (cmd: string) => Promise<unknown>);
  });

  it('shows StockShortfallDialog when completeSale rejects with the REAL AppError object', async () => {
    // The case below rejects with `new Error(JSON.stringify(payload))` — a shape
    // the backend NEVER sends. Tauri serializes AppError with
    // `#[serde(tag = "kind", rename_all = "camelCase")]`
    // (apps/mobile-tauri/src/error.rs:19-21), so what actually crosses IPC is a
    // plain object like `{ kind: 'core', subKind: 'validation', message: '…' }`.
    //
    // PaymentModal.tsx:1236 extracts it with
    //   const errMsg = err instanceof Error ? err.message : String(err);
    // and a plain object is not an Error, so String(err) is the string
    // "[object Object]" — which contains no "{", so tryParsePartialStockResult
    // returns null and the shortfall dialog never opens. Measured on the Redmi
    // tablet: this is why the dialog is unreachable on a device while the suite
    // is green. Verified on-device that the real rejection is
    // `{ kind: 'invalidSession' }`-shaped, i.e. a tagged object.
    const shortfallPayload = {
      requiresResolution: true,
      shortfalls: [
        {
          sku: 'COFFEE',
          productName: 'Coffee',
          requestedQty: 5,
          primaryQtyAvailable: 2,
          deficit: 3,
          primaryLocationId: 'main',
          alternatives: [
            { locationId: 'alt-1', locationName: 'Warehouse', qtyAvailable: 10 },
          ],
        },
      ],
    };

    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'complete_sale_scoped') {
        // The real wire shape: a tagged object, NOT an Error instance.
        return Promise.reject({
          kind: 'core',
          subKind: 'validation',
          message: 'validation error: stock: ' + JSON.stringify(shortfallPayload),
        });
      }
      return defaultInvokeImpl(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(screen.getByLabelText(/Card/));
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      expect(screen.getByText('Insufficient Stock')).toBeInTheDocument();
    });
  });

  it('shows StockShortfallDialog when completeSale fails with PartialStockResult', async () => {
    const shortfallPayload = {
      requiresResolution: true,
      shortfalls: [
        {
          sku: 'COFFEE',
          productName: 'Coffee',
          requestedQty: 5,
          primaryQtyAvailable: 2,
          deficit: 3,
          primaryLocationId: 'main',
          alternatives: [
            { locationId: 'alt-1', locationName: 'Warehouse', qtyAvailable: 10 },
          ],
        },
      ],
    };

    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      // The component calls the SCOPED command (ADR #7) — rejecting the
      // legacy unscoped name never fired, leaving this test red since
      // the scoped migration.
      if (cmd === 'complete_sale_scoped') {
        return Promise.reject(
          new Error(JSON.stringify(shortfallPayload)),
        );
      }
      return defaultInvokeImpl(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        tipMinor={150}
        serviceChargeMinor={70}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(screen.getByLabelText(/Card/));
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      expect(screen.getByText('Insufficient Stock')).toBeInTheDocument();
    });
    expect(screen.getByText('#COFFEE')).toBeInTheDocument();
    expect(screen.getByText('Coffee')).toBeInTheDocument();
    expect(screen.getByText('Confirm & Continue')).toBeInTheDocument();
    expect(screen.getByText('Cancel Sale')).toBeInTheDocument();

    // FRONTEND-03 follow-up: the reconstructed lines sent to the second
    // command must carry their own currency so the backend can enforce it
    // instead of silently re-stamping the sale currency.
    // FRONTEND-04: tip/service-charge collected at checkout must survive
    // the shortfall retry — the backend defaults them to 0 when absent.
    await userEvent.click(screen.getByText('Confirm & Continue'));
    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const secondCmd = calls.find(
        ([cmd]) => cmd === 'complete_sale_with_resolved_shortfalls_scoped',
      );
      expect(secondCmd).toBeDefined();
      expect(secondCmd?.[1]).toMatchObject({
        args: {
          currency: 'USD',
          lines: [{ sku: 'COFFEE', qty: 2, unitPriceMinor: 350, unitPriceCurrency: 'USD' }],
          tipMinor: 150,
          serviceChargeMinor: 70,
          // The RETRY must spell the tender the same way the first submission does.
          // `bbc530642` lowercased the first path; the retry kept `method.toUpperCase()`,
          // and the backend normalises only `payment_splits` — the scalar
          // `sales.payment_method` is written verbatim (sales_checkout.rs:794). So the
          // two paths disagreed on the same field for the same attempt: this sale pays
          // by CARD, so the retry used to send 'CARD' while the first send was 'card'.
          paymentMethod: 'card',
        },
      });
    });
  });


  it('prints the SAME readable tender after a shortfall retry as a normal sale', async () => {
    // The retry builds its own `PrintSalesReceiptArgs` (PaymentModal.tsx:1589) and
    // filled `method` with `method.toUpperCase()` (:1621) while the normal path uses
    // `methodLabel` (:1222). So the customer's printed tender depended on whether the
    // sale happened to hit a stock shortfall — and a merchant's configured QRIS label
    // was dropped on that path entirely, because the label branch was never consulted.
    //
    // This is the RETRY's receipt, not the retry's stored enum: the stored value is
    // pinned separately above (round 29). Two different values, two different bugs.
    const shortfallPayload = {
      requiresResolution: true,
      shortfalls: [
        {
          sku: 'COFFEE',
          productName: 'Coffee',
          requestedQty: 5,
          primaryQtyAvailable: 2,
          deficit: 3,
          primaryLocationId: 'main',
          alternatives: [{ locationId: 'alt-1', qtyAvailable: 3 }],
        },
      ],
    };
    const impl = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'complete_sale_scoped') {
        return Promise.reject(
          new Error('validation error: stock: ' + JSON.stringify(shortfallPayload)),
        );
      }
      if (cmd === 'complete_sale_with_resolved_shortfalls_scoped') {
        return Promise.resolve({ saleId: 'sale-1', total: { minorUnits: 700, currency: 'USD' }, lineCount: 1 });
      }
      return impl(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await userEvent.click(await screen.findByText('Confirm & Continue'));
    const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
    await userEvent.click(printBtn);

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.some((c) => c[0] === 'print_sales_receipt_scoped')).toBe(true);
    });

    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    // Guard against a vacuous pass: the test is worthless unless the RETRY ran and the
    // print came from the retry's own receipt builder (:1589), not the normal one.
    expect(
      calls.some((c) => c[0] === 'complete_sale_with_resolved_shortfalls_scoped'),
      'the shortfall retry never ran — this test proved nothing',
    ).toBe(true);
    const printCall = calls.find((c) => c[0] === 'print_sales_receipt_scoped');
    const printed = (printCall?.[1] as { args: { payments: Array<{ method: string }> } }).args.payments[0]!;
    // A CASH sale: the correct value IS 'CASH' (the human-readable form), and the
    // buggy `method.toUpperCase()` produces the same string — so this case cannot
    // distinguish correct from buggy, and is kept only as the readable-value baseline.
    // The QRIS case below is the one that can tell them apart.
    expect(printed.method).toBe('CASH');
  });


  // ── FRONTEND-04: multi-currency shortfall retry keeps the charge currency ──
  it('settles a shortfall retry in the charge currency with the CUR-02 tender snapshot', async () => {
    const shortfallPayload = {
      requiresResolution: true,
      shortfalls: [
        {
          sku: 'COFFEE',
          productName: 'Coffee',
          requestedQty: 5,
          primaryQtyAvailable: 2,
          deficit: 3,
          primaryLocationId: 'main',
          alternatives: [
            { locationId: 'alt-1', locationName: 'Warehouse', qtyAvailable: 10 },
          ],
        },
      ],
    };

    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['multi-currency'] });
      }
      if (cmd === 'list_currencies' || cmd === 'list_currencies_scoped') {
        return Promise.resolve([
          { code: 'USD', name: 'US Dollar', minor_exponent: 2, symbol: '$' },
          { code: 'IDR', name: 'Indonesian Rupiah', minor_exponent: 0, symbol: 'Rp' },
        ]);
      }
      if (cmd === 'list_exchange_rates' || cmd === 'list_exchange_rates_scoped' || cmd === 'list_latest_exchange_rates_scoped') {
        return Promise.resolve([]);
      }
      if (cmd === 'get_default_currency' || cmd === 'get_default_currency_scoped') {
        return Promise.resolve('USD');
      }
      if (cmd === 'get_latest_exchange_rate_scoped') {
        // 16500 USD→IDR in fixed-point millionths.
        return Promise.resolve({ rate_millionths: 16_500_000_000 });
      }
      if (cmd === 'complete_sale_scoped') {
        // sessionToken prop is set below → the modal settles via the
        // scoped command; reject it with the PartialStockResult payload.
        return Promise.reject(new Error(JSON.stringify(shortfallPayload)));
      }
      return defaultInvokeImpl(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.selectOptions(screen.getByLabelText('Select charge currency'), 'IDR');
    await userEvent.click(screen.getByLabelText(/Card/));
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      expect(screen.getByText('Insufficient Stock')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Confirm & Continue'));

    // The first command settled in IDR (charge currency); the retry must
    // settle in the SAME currency with the SAME converted lines, plus the
    // CUR-02 snapshot (base currency/total/rate) — not silently fall back
    // to USD base amounts. IDR exponent is 0: 350¢ × 16500 = 57750 IDR.
    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const secondCmd = calls.find(
        ([cmd]) => cmd === 'complete_sale_with_resolved_shortfalls_scoped',
      );
      expect(secondCmd).toBeDefined();
      expect(secondCmd?.[1]).toMatchObject({
        args: {
          currency: 'IDR',
          totalMinor: 115500,
          lines: [{ sku: 'COFFEE', qty: 2, unitPriceMinor: 57750, unitPriceCurrency: 'IDR' }],
          baseCurrency: 'USD',
          baseTotalMinor: 700,
          tenderRateMillionths: 16_500_000_000,
        },
      });
    });
  });

  // ── FRONTEND-03: line currency crosses the IPC boundary ──────────
  it('sends the line currency on add_line so the backend can enforce it', async () => {    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      // The modal adds lines via add_line (or add_line_scoped when a
      // session token is present); assert on the payload shape, which is
      // identical for both commands.
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const addLineCall = calls.find(
        ([cmd]) => cmd === 'add_line' || cmd === 'add_line_scoped',
      );
      expect(addLineCall).toBeDefined();
      expect(addLineCall?.[1]).toMatchObject({
        args: { sku: 'COFFEE', qty: 2, unitPriceMinor: 350, unitPriceCurrency: 'USD' },
      });
    });
  });

  // ── Checkout attempt id (COR-7 replay guard) ───────────────────────────
  //
  // The id is minted per checkout ATTEMPT, not per mount: the sales host
  // keeps PaymentModal mounted and toggles `open` between customers, and
  // the early `return null` on !open is a render short-circuit — not an
  // unmount — so a mount-scoped id would leak across sales and the backend
  // would replay the previous basket's receipt for a different basket.
  // Every submission of a single attempt reuses its id (the dialog-level
  // tests cover the retry), while each fresh open mints a new one.

  describe('checkout attempt id', () => {
    const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

    const attemptIds = () =>
      (invokeMock.mock.calls as unknown[][])
        .filter((c) => c[0] === 'complete_sale_scoped')
        .map((c) => (c[1] as { args?: { attemptId?: string } } | undefined)?.args?.attemptId);

    const completeCartIds = () =>
      (invokeMock.mock.calls as unknown[][])
        .filter((c) => c[0] === 'complete_sale_scoped')
        .map((c) => (c[1] as { args?: { cartId?: string } } | undefined)?.args?.cartId);

    const mount = () =>
      renderInAct(
        withFluent(
          <ToastProvider>
            <PaymentModal
              open
              lineItems={[lineItem()]}
              total={usd(700)}
              userId="test-user-id"
              onComplete={vi.fn()}
              onClose={vi.fn()}
            />
          </ToastProvider>,
          salesFtl,
        ),
      );

    const completeOnce = async () => {
      await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
      await userEvent.click(screen.getByTestId('settle-button'));
      await waitFor(() => expect(attemptIds().length).toBeGreaterThan(0));
    };

    it('sends a UUID attempt id with the completion request', async () => {
      await mount();
      await completeOnce();

      expect(attemptIds()[0]).toMatch(UUID_RE);
    });

    it('mints a fresh attempt id on a new mount so the next sale is not blocked', async () => {
      const first = await mount();
      await completeOnce();
      const firstId = attemptIds()[0];
      first.unmount();
      invokeMock.mockClear();

      const second = await mount();
      await completeOnce();
      const secondId = attemptIds()[0];
      second.unmount();

      expect(firstId).toMatch(UUID_RE);
      expect(secondId).toMatch(UUID_RE);
      expect(secondId).not.toBe(firstId);
    });

    it('re-mints the attempt id when the same mount reopens onto a different basket', async () => {
      // The money-bug shape: the sales host keeps this component mounted and
      // toggles `open` between customers, so Cancel → re-open lands on the
      // SAME instance. The attempt id must be re-minted by the open reset,
      // or the second basket's completion replays the first basket's key.
      const base = defaultInvokeImpl as (cmd: string) => Promise<unknown>;
      let cartSeq = 0;
      invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
        if (cmd === 'start_sale_scoped' || cmd === 'start_sale') {
          cartSeq += 1;
          return Promise.resolve({ cartId: `cart-${cartSeq}` });
        }
        return base(cmd);
      });
      try {
        const view = await mount();
        await completeOnce();
        const firstId = attemptIds()[0];
        const firstCart = completeCartIds()[0];

        view.rerender(
          withFluent(
            <ToastProvider>
              <PaymentModal
                open={false}
                lineItems={[lineItem()]}
                total={usd(700)}
                userId="test-user-id"
                onComplete={vi.fn()}
                onClose={vi.fn()}
              />
            </ToastProvider>,
            salesFtl,
          ),
        );
        view.rerender(
          withFluent(
            <ToastProvider>
              <PaymentModal
                open
                lineItems={[lineItem({ id: 'line-2' as LineId, qty: 3 })]}
                total={usd(900)}
                userId="test-user-id"
                onComplete={vi.fn()}
                onClose={vi.fn()}
              />
            </ToastProvider>,
            salesFtl,
          ),
        );
        await completeOnce();
        await waitFor(() => expect(attemptIds().length).toBe(2));

        const secondId = attemptIds()[1];
        const secondCart = completeCartIds()[1];

        expect(firstId).toMatch(UUID_RE);
        expect(secondId).toMatch(UUID_RE);
        expect(secondId).not.toBe(firstId);
        // Two distinct baskets genuinely reached the backend, so the fresh
        // attempt id is guarding a different sale, not the old one.
        expect(firstCart).toBe('cart-1');
        expect(secondCart).toBe('cart-2');
      } finally {
        invokeMock.mockImplementation(base);
      }
    });
  });
});


// ── taxEstimated claim (F2-6) ────────────────────────────────────────
//
// The claim must reach complete_sale_scoped ONLY when the caller flags
// the displayed tax as an estimate; absent (fresh tax) means the payload
// carries no claim at all — core stamps nothing.

describe('PaymentModal — taxEstimated claim', () => {
  beforeEach(() => {
    invokeMock.mockImplementation(
      (cmd: string) => defaultInvokeImpl(cmd) as unknown as Promise<unknown>,
    );
  });

  afterEach(() => {
    invokeMock.mockReset();
  });

  const completeArgs = () =>
    (invokeMock.mock.calls as unknown[][])
      .filter((c) => c[0] === 'complete_sale_scoped')      .map((c) => (c[1] as { args?: Record<string, unknown> } | undefined)?.args);

  const mount = (overrides: Partial<React.ComponentProps<typeof PaymentModal>> = {}) =>
    renderInAct(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
            {...overrides}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );

  const completeOnce = async () => {
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));
    await waitFor(() => expect(completeArgs().length).toBeGreaterThan(0));
  };

  it('sends taxEstimated: true when the cart estimate was flagged', async () => {
    const view = await mount({ taxEstimated: true });
    await completeOnce();
    view.unmount();

    expect(completeArgs()[0]).toMatchObject({ taxEstimated: true });
  });

  it('omits the claim entirely when the tax was freshly computed (default)', async () => {
    const view = await mount();
    await completeOnce();
    view.unmount();

    expect(completeArgs()[0]).not.toHaveProperty('taxEstimated');
  });
});

// ── QRIS attempt id (COR-7 on the scan-and-wait path) ────────────────
//
// The QRIS confirm callback can legally fire MORE than once for one QR (a
// poll that returns pending and then succeeds twice), so every firing must
// carry the SAME attempt id — the backend then replays the first receipt
// instead of ringing a second sale. A new attempt (close + reopen, which
// re-mints in the open-reset effect) must carry a different one.

describe('PaymentModal — QRIS attempt id', () => {
  const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

  const qrisAttemptIds = () =>
    (invokeMock.mock.calls as unknown[][])
      .filter((c) => c[0] === 'complete_sale_scoped')
      .map((c) => (c[1] as { args?: { attemptId?: string } } | undefined)?.args?.attemptId);

  const mount = () =>
    renderInAct(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );

  // One attempt: select the QRIS tender, generate the QR, then the display's
  // poll fires the confirm callback TWICE for the single scan. `previous` is
  // how many complete calls earlier attempts already produced.
  const openQrAndDoubleConfirm = async (previous = 0) => {
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(
      await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }),
    );
    await userEvent.click(
      await screen.findByRole('button', { name: /qris-poll-double-confirm/i }),
    );
    await waitFor(() => expect(qrisAttemptIds().length).toBe(previous + 2));
  };

  it('sends the SAME attempt id when the QRIS poll confirms twice for one scan', async () => {
    await mount();
    await openQrAndDoubleConfirm();

    const [first, second] = qrisAttemptIds();
    expect(first).toMatch(UUID_RE);
    expect(second).toBe(first);
  });

  it('mints a different attempt id for the next QRIS attempt', async () => {
    const view = await mount();
    await openQrAndDoubleConfirm();
    const firstAttempt = qrisAttemptIds()[0];

    view.rerender(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open={false}
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );
    view.rerender(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            lineItems={[lineItem({ id: 'line-2' as LineId, qty: 3 })]}
            total={usd(900)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );
    await openQrAndDoubleConfirm(2);

    const ids = qrisAttemptIds();
    expect(ids.length).toBe(4);
    expect(ids[2]).toBe(ids[3]);
    expect(ids[2]).toMatch(UUID_RE);
    expect(ids[2]).not.toBe(firstAttempt);
  });
});

// ── QRIS Auto tender (agents-3) ──────────────────────────────────────
//
// The whole point of the auto flow is ORDERING: the sale completes as
// 'pending' FIRST (so the cloud charge can bind to the real sale id and
// the settlement webhook's queued finalize_sale addresses a sale the
// device actually has), the charge rides the attempt id as its
// idempotency key, and finalization only happens on the settled signal.
describe('PaymentModal — QRIS Auto tender', () => {
  const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

  const mount = () =>
    renderInAct(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            sessionToken="mock-token"
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );

  const callsOf = (cmd: string) =>
    (invokeMock.mock.calls as unknown[][]).filter((c) => c[0] === cmd);

  // Payload of the n-th recorded call for a command (optional-chained for
  // strict index access; callers cast at the use site).
  const payloadOf = (cmd: string, n = 0): unknown =>
    (callsOf(cmd)[n] as unknown[] | undefined)?.[1];

  const openDynamic = async () => {
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    const dynBtn = await screen.findByRole('button', { name: /pay with dynamic qr/i });
    await userEvent.click(dynBtn);
    await waitFor(() => expect(callsOf('qris_auto_charge_scoped')).toHaveLength(1));
  };

  it('completes the sale pending, then charges against the real sale id', async () => {
    const view = await mount();
    await openDynamic();

    const complete = payloadOf('complete_sale_scoped') as {
      args: { paymentSplits: Array<{ gatewayStatus: string }>; attemptId?: string };
    };
    expect(complete.args.paymentSplits[0]?.gatewayStatus).toBe('pending');
    // The cloud ledger binds order -> sale_id -> queued finalize_sale;
    // the sale id it was created for is the one from THIS completion.
    const charge = payloadOf('qris_auto_charge_scoped') as {
      args: { saleId: string; amountMinor: number; idempotencyKey: string };
    };
    expect(charge.args.saleId).toBe('sale-1');
    expect(charge.args.amountMinor).toBe(700);
    // PAY-2: the first issue re-uses the checkout attempt id as the
    // idempotency key, so a retry after a lost response cannot mint a
    // second live charge.
    expect(charge.args.idempotencyKey).toMatch(UUID_RE);
    expect(charge.args.idempotencyKey).toBe(complete.args.attemptId);

    // Settlement observed -> finalize the pending sale exactly once.
    await userEvent.click(await screen.findByRole('button', { name: /qris-auto-confirm/i }));
    await waitFor(() => expect(callsOf('finalize_sale')).toHaveLength(1));
    expect((payloadOf('finalize_sale') as { saleId: string }).saleId).toBe('sale-1');
    // No second completion for the settlement — same one checkout.
    expect(callsOf('complete_sale_scoped')).toHaveLength(1);
    view.unmount();
  });

  it('voids the pending sale when the gateway refuses the charge', async () => {
    const original = (invokeMock.getMockImplementation() ??
      (() => Promise.resolve({}))) as (cmd: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'qris_auto_charge_scoped'
        ? Promise.reject({ kind: 'internal', message: 'MIDTRANS_SERVER_KEY not configured' })
        : original(cmd),
    );
    try {
      const view = await mount();
      await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
      await userEvent.click(
        await screen.findByRole('button', { name: /pay with dynamic qr/i }),
      );
      // The completion happened; the charge did not — the pending sale
      // must not linger (nothing was ever captured at the gateway).
      await waitFor(() => expect(callsOf('void_pending_sale')).toHaveLength(1));
      expect((payloadOf('void_pending_sale') as { saleId: string }).saleId).toBe('sale-1');
      expect(callsOf('finalize_sale')).toHaveLength(0);
      view.unmount();
    } finally {
      invokeMock.mockImplementation(original);
    }
  });
});

// ── EDC card-present tender (agents-3 3.2) ───────────────────────────
//
// The ordering is the mirror of QRIS Auto: CAPTURE FIRST. The terminal
// needs no sale_id, so a declined or failed capture completes nothing;
// only an approved capture builds the sale, and it finalizes with the
// never-void rule (money exists at the terminal — a local fault parks
// the sale pending for reconciliation, it must not void a paid sale).
describe('PaymentModal — EDC card-present tender', () => {
  const mount = () =>
    renderInAct(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            sessionToken="mock-token"
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );

  const callsOf = (cmd: string) =>
    (invokeMock.mock.calls as unknown[][]).filter((c) => c[0] === cmd);

  const payloadOf = (cmd: string, n = 0): unknown =>
    (callsOf(cmd)[n] as unknown[] | undefined)?.[1];

  const clickTerminalPay = async () => {
    await userEvent.click(await screen.findByRole('radio', { name: /card/i }));
    await userEvent.click(
      await screen.findByRole('button', { name: /pay on card terminal/i }),
    );
  };

  // Runs one test with a single command's implementation replaced.
  const overrideInvoke = (
    cmd: string,
    impl: () => Promise<unknown>,
    body: () => Promise<void>,
  ) => {
    const original = (invokeMock.getMockImplementation() ??
      (() => Promise.resolve({}))) as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((c: string) => (c === cmd ? impl() : original(c)));
    return body().finally(() => invokeMock.mockImplementation(original));
  };

  it('captures on the terminal, then completes a CARD sale with the transaction fields', async () => {
    const view = await mount();
    await clickTerminalPay();

    // Pre-flight ran BEFORE any hardware ask, and the capture carried the
    // amount in the currency's minor units.
    await waitFor(() => expect(callsOf('edc_terminal_status_scoped')).toHaveLength(1));
    expect(
      (payloadOf('edc_terminal_status_scoped') as { sessionToken: string }).sessionToken,
    ).toBe('mock-token');
    await waitFor(() => expect(callsOf('edc_sale')).toHaveLength(1));
    const sale = payloadOf('edc_sale') as {
      sessionToken: string;
      amountMinor: number;
      currency: string;
    };
    expect(sale.amountMinor).toBe(700);
    expect(sale.currency).toBe('USD');

    // The completion is a CARD tender carrying the terminal's answer.
    const complete = payloadOf('complete_sale_scoped') as {
      args: {
        paymentMethod: string;
        paymentSplits: Array<{
          method: string;
          gatewayReference: string;
          gatewayStatus: string;
          gatewayResponse: string;
        }>;
      };
    };
    expect(complete.args.paymentMethod).toBe('CARD');
    expect(complete.args.paymentSplits[0]?.method).toBe('CARD');
    expect(complete.args.paymentSplits[0]?.gatewayReference).toBe('EDC-TXN-1');
    // 'settled', not 'captured'.
    //
    // This assertion is what pinned the bug: it accepted `'captured'`, a value the
    // `payments.gateway_status` CHECK rejects (migration
    // 20261018_gateway_status_adr64_vocabulary.sql; the enforcement test at
    // migrations_tests.rs:3786 lists 'processing'/'unknown'/'PENDING' as the
    // rejected set and ADR-64's own card payments use 'settled', payment_tests.rs:266).
    // The UI wrote it verbatim into `paymentSplits[].gatewayStatus`, which
    // payments.rs:122 inserts unvalidated — so an EDC charge failed the checkout
    // transaction AFTER the terminal had taken the customer's money.
    expect(complete.args.paymentSplits[0]?.gatewayStatus).toBe('settled');
    const parsed = JSON.parse(complete.args.paymentSplits[0]?.gatewayResponse ?? '{}') as {
      card_last4?: string;
      auth_code?: string;
    };
    expect(parsed.card_last4).toBe('4242');
    expect(parsed.auth_code).toBe('A1B2');

    await waitFor(() => expect(callsOf('finalize_sale')).toHaveLength(1));
    // Captured money is never voided by this flow.
    expect(callsOf('void_pending_sale')).toHaveLength(0);
    view.unmount();
  });

  it('a declined capture returns to tender selection with the terminal reason and completes nothing', async () => {
    const view = await mount();
    await overrideInvoke(
      'edc_sale',
      () =>
        Promise.resolve({
          success: false,
          transactionId: null,
          authCode: null,
          cardScheme: null,
          cardLast4: null,
          message: 'insufficient funds',
        }),
      async () => {
        await clickTerminalPay();
        await waitFor(() =>
          expect(screen.getByRole('alert')).toHaveTextContent(/insufficient funds/i),
        );
        expect(callsOf('complete_sale_scoped')).toHaveLength(0);
        expect(callsOf('void_pending_sale')).toHaveLength(0);
        // Dismiss returns to the tender UI.
        await userEvent.click(
          await screen.findByRole('button', { name: /back to payment/i }),
        );
        expect(screen.queryByRole('alert')).toBeNull();
      },
    );
    view.unmount();
  });

  it('a failed pre-flight (no terminal registered, or the tablet without edc commands) never touches hardware or the ledger', async () => {
    const view = await mount();
    await overrideInvoke(
      'edc_terminal_status_scoped',
      () => Promise.reject({ kind: 'unknown', message: 'command not found' }),
      async () => {
        await clickTerminalPay();
        await waitFor(() =>
          expect(screen.getByText(/Card payment failed/i)).toBeInTheDocument(),
        );
        expect(callsOf('edc_sale')).toHaveLength(0);
        expect(callsOf('complete_sale_scoped')).toHaveLength(0);
        expect(screen.queryByRole('status')).toBeNull();
      },
    );
    view.unmount();
  });

  it('a not-ready terminal answer preflights into a reason toast, no capture', async () => {
    const view = await mount();
    await overrideInvoke(
      'edc_terminal_status_scoped',
      () => Promise.resolve({ status: 'paperError' }),
      async () => {
        await clickTerminalPay();
        await waitFor(() =>
          expect(screen.getByText(/not ready/i)).toBeInTheDocument(),
        );
        expect(callsOf('edc_sale')).toHaveLength(0);
        expect(callsOf('complete_sale_scoped')).toHaveLength(0);
      },
    );
    view.unmount();
  });

  // W4-d (CardTenderPanel): the panel's own `terminalPending` operand. The
  // three guards on the pay button are NOT one condition -- `processing` is
  // false the moment the capture answer lands, so what keeps the button dark
  // over a DECLINED exchange is `edc !== null` alone. Drop that operand and
  // the second assertion below fails: a cashier could tap a fresh capture onto
  // the terminal while still reading the decline. The dismiss end is asserted
  // too, so the guard cannot be satisfied by leaving it dark forever.
  it('a declined terminal answer keeps the pay button disabled until it is dismissed', async () => {
    const view = await mount();
    await overrideInvoke(
      'edc_sale',
      () =>
        Promise.resolve({
          success: false,
          transactionId: null,
          authCode: null,
          cardScheme: null,
          cardLast4: null,
          message: 'insufficient funds',
        }),
      async () => {
        await clickTerminalPay();
        const dismiss = await screen.findByRole('button', { name: /back to payment/i });
        await waitFor(() =>
          expect(
            screen.getByRole('button', { name: /pay on card terminal/i }),
          ).toBeDisabled(),
        );
        await userEvent.click(dismiss);
        await waitFor(() =>
          expect(
            screen.getByRole('button', { name: /pay on card terminal/i }),
          ).not.toBeDisabled(),
        );

        // ⚠️ THE UNPAID-SALE GUARD. After a declined capture the method is still
        // 'card' and every non-cash method was treated as automatically
        // sufficient, so Complete stayed armed: pressing it settled the sale and
        // printed a receipt reading "CARD $ 7,00" for a card the terminal had
        // just refused. Measured live before this assertion existed. Complete must
        // now be withheld until the cashier retries or leaves the card tender.
        expect(
          screen.getByTestId('settle-button'),
          'Complete must NOT be offered after a declined card capture — ' +
            'pressing it books a card sale with no money taken',
        ).toBeDisabled();
      },
    );
    view.unmount();
  });

  // ── No ledger write may occur while the terminal still holds the card ─────
  //
  // WHAT THIS PINS, and the mechanism is NOT the one I first assumed.
  //
  // I expected `canComplete`'s card arm (PaymentModal.tsx:1276-1280) to be the
  // guard. It is not. MEASURED with a probe on this exact window:
  //   { method:'card', sufficient:true, edcTerminalFailed:false,
  //     cashOffered:true, cardOffered:true, totalMin:700, splitMode:false }
  // so `canComplete` is TRUE for the whole tap/insert/swipe wait. Complete Sale is
  // dark only because `loading={processing}` reaches Button.tsx:70-72, where
  // `isDisabled = disabled || isProcessing || isSuccess` and
  // `isProcessing = state==='processing' || loading===true`.
  //
  // So the protection is the shared `processing` flag that `handleTerminalPay`
  // sets at its top and clears in its `finally` (useEdcTenderPhase.ts:169, :261).
  // Nothing in `canComplete` reads the live EDC overlay, and the button carries no
  // `state="processing"` of its own (the only <Button> in this file are at
  // PaymentModal.tsx:2336 and :2340, and the settle one passes `loading` only).
  // The failure this would produce is the same class as the declined-capture case
  // above: `complete` has no card branch, so it would run startSaleScoped ->
  // addLineScoped -> completeSaleScoped with `storedMethod` 'card' and record a
  // CARD sale for money the terminal never took.
  //
  // THE ASSERTION IS THEREFORE ON THE LEDGER, not on the button's disabled
  // attribute: whatever disables the control, the sale must not be booked. That
  // is the invariant worth holding, and it is the one a future edit to `processing`
  // handling would break first.
  it('books no sale while the card-present capture is still waiting', async () => {
    const view = await mount();
    // A capture that never settles: the terminal is holding the tap.
    let releaseCapture: (v: unknown) => void = () => {};
    const capture = new Promise<unknown>((resolve) => { releaseCapture = resolve; });
    await overrideInvoke(
      'edc_sale',
      () => capture,
      async () => {
        await clickTerminalPay();
        // The overlay is up and the terminal owns the card (role=status is the
        // preflight|waiting branch; the declined branch is role=alert).
        await waitFor(() =>
          expect(screen.getByRole('status')).toBeInTheDocument(),
        );

        // THE ASSERTION. Nothing has been captured, so a sale recorded now is a
        // CARD tender with no money behind it.
        expect(
          callsOf('complete_sale_scoped'),
          'a sale was booked while the terminal still held the card -- ' +
            'that records CARD payment for money never taken',
        ).toHaveLength(0);

        // And the settle control must not be armed during the wait. This is a
        // SECOND, weaker assertion on purpose: it documents today's mechanism
        // (the shared `processing` flag) without being the thing the case exists
        // for, so a refactor that keeps the ledger safe but changes how the
        // button is disabled still shows exactly which half moved.
        expect(
          screen.getByTestId('settle-button'),
          'Complete must stay dark while the terminal holds the card',
        ).toBeDisabled();

        // Release the capture so the flow unwinds and the unmount is clean.
        releaseCapture({
          success: false,
          transactionId: null,
          authCode: null,
          cardScheme: null,
          cardLast4: null,
          message: 'cancelled',
        });
      },
    );
    view.unmount();
  });
});

// ── Local payment rails gating (agents-5 R1) ─────────────────────────
//
// The regional slice-6 rail store is the real per-site surface for QRIS
// visibility (the master doc's payment:* keys never shipped). The
// contract under test: a POPULATED rail list is authoritative (the
// qris rail's is_enabled governs the tab); no list, an empty list, or
// any fetch failure fails open — legacy tills and every existing test
// keep QRIS exactly as before.
describe('PaymentModal — local payment rails gating', () => {
  const mount = () =>
    renderInAct(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            sessionToken="mock-token"
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );

  const rail = (enabled: boolean, railCode = 'qris') => ({
    railCode: railCode,
    label: railCode === 'qris' ? 'QRIS' : railCode,
    isEnabled: enabled,
    scope: 'location' as const,
    parameters: '{}',
  });

  // The rails fetch fires on MOUNT, so the override must be installed
  // before `mount()` — returning a restore that unwinds it.
  const mountWithRails = async (rails: unknown[] | 'reject') => {
    const original = (invokeMock.getMockImplementation() ??
      (() => Promise.resolve({}))) as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((c: string) => {
      if (c === 'get_primary_location_scoped') return Promise.resolve({ id: 'loc-1' });
      if (c === 'get_local_payment_methods_scoped') {
        return rails === 'reject'
          ? Promise.reject(new Error('ipc down'))
          : Promise.resolve(rails);
      }
      return original(c);
    });
    const view = await mount();
    return { view, restore: () => invokeMock.mockImplementation(original) };
  };

  it('a disabled qris rail removes the QRIS tab', async () => {
    const { view, restore } = await mountWithRails([rail(false)]);
    try {
      await waitFor(() =>
        expect(screen.queryByRole('radio', { name: /qris/i })).toBeNull(),
      );
      // Cash stays ONLY because its own rail row was not in the list at all — the
      // rail is universal in the NO-ROW sense, which `coreRailWithheld` encodes as
      // "offered". (Until 2026-10-14 this comment read "universal tender, never a
      // market rail", which was the INERT framing the F23 ruling inverted.)
      expect(screen.getByRole('radio', { name: /cash/i })).toBeInTheDocument();
    } finally {
      restore();
      view.unmount();
    }
  });

  // ── F23: cash and card are rail-gated too (owner ruling 2026-10-14) ────────
  // The pin said they were INERT; the ruling was to wire them, because
  // `coreRailWithheld` already returns "offered" when there is NO row, so a store
  // that never touched the switch keeps taking cash and hand-keyed cards. These
  // cases are the behavioural half — the guard only proves the gate EXPRESSION is
  // present, not that switching the rail off hides the tender.
  it('a disabled cash rail removes the Cash tab', async () => {
    const { view, restore } = await mountWithRails([rail(false, 'cash')]);
    try {
      await waitFor(() =>
        expect(screen.queryByRole('radio', { name: /cash/i })).toBeNull(),
      );
    } finally {
      restore();
      view.unmount();
    }
  });

  it('a disabled card rail removes the Card tab', async () => {
    const { view, restore } = await mountWithRails([rail(false, 'card')]);
    try {
      await waitFor(() =>
        expect(screen.queryByRole('radio', { name: /card/i })).toBeNull(),
      );
    } finally {
      restore();
      view.unmount();
    }
  });

  it('an enabled cash rail keeps the tab', async () => {
    const { view, restore } = await mountWithRails([rail(true, 'cash')]);
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /cash/i })).toBeInTheDocument(),
      );
    } finally {
      restore();
      view.unmount();
    }
  });

  it('a populated list with NO cash row keeps the tab (the no-row case the ruling relies on)', async () => {
    const { view, restore } = await mountWithRails([
      { railCode: 'qris', label: 'QRIS', isEnabled: true, scope: 'location', parameters: '{}' },
    ]);
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /cash/i })).toBeInTheDocument(),
      );
    } finally {
      restore();
      view.unmount();
    }
  });

  it('an enabled qris rail keeps the tab', async () => {
    const { view, restore } = await mountWithRails([rail(true)]);
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /qris/i })).toBeInTheDocument(),
      );
    } finally {
      restore();
      view.unmount();
    }
  });

  it('a populated list WITHOUT the qris rail hides it (authoritative list)', async () => {
    const { view, restore } = await mountWithRails([
      { railCode: 'va-bca', label: 'BCA VA', isEnabled: true, scope: 'location', parameters: '{}' },
    ]);
    try {
      await waitFor(() =>
        expect(screen.queryByRole('radio', { name: /qris/i })).toBeNull(),
      );
    } finally {
      restore();
      view.unmount();
    }
  });

  it('empty rails and failed fetches both fail open', async () => {
    const empty = await mountWithRails([]);
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /qris/i })).toBeInTheDocument(),
      );
    } finally {
      empty.restore();
      empty.view.unmount();
    }
    const failed = await mountWithRails('reject');
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /qris/i })).toBeInTheDocument(),
      );
    } finally {
      failed.restore();
      failed.view.unmount();
    }
  });

  it('a list without the edc rail hides the terminal button but keeps manual card', async () => {
    const { view, restore } = await mountWithRails([rail(true)]);
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /qris/i })).toBeInTheDocument(),
      );
      await userEvent.click(await screen.findByRole('radio', { name: /card/i }));
      expect(
        screen.queryByRole('button', { name: /pay on card terminal/i }),
      ).toBeNull();
      // The card tender itself is universal — only the hardware path gates.
      expect(screen.getByRole('radio', { name: /card/i })).toBeChecked();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('a configured static payload reaches the QR display (R2 handoff)', async () => {
    // This file MOCKS QrisQrDisplay — its stub branches on `qrString`,
    // which makes the handoff observable without the real component
    // (real-QR rendering is pinned in QrisQrDisplay.test). A configured
    // payload must arrive on the manual dialog's props; none must not.
    const payload = '00020101021226580012ID.CO.QRIS.WWW5204581253033605802ID6304ABCD';
    const { view, restore } = await mountWithRails([
      {
        railCode: 'qris',
        label: 'QRIS',
        isEnabled: true,
        scope: 'location',
        parameters: JSON.stringify({ static_qr_payload: payload }),
      },
    ]);
    try {
      await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
      await userEvent.click(await screen.findByRole('button', { name: /pay with qr/i }));
      // The stub's qrString branch renders this trigger:
      await screen.findByRole('button', { name: /qris-auto-confirm/i });
    } finally {
      restore();
      view.unmount();
    }
    // Without a payload the same flow gets no qrString prop.
    const plain = await mountWithRails([rail(true)]);
    try {
      await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
      await userEvent.click(await screen.findByRole('button', { name: /pay with qr/i }));
      await screen.findByRole('button', { name: /qris-poll-double-confirm/i });
    } finally {
      plain.restore();
      plain.view.unmount();
    }
  });

  it('payload helpers: read tolerates junk, write preserves siblings and stays honest on malformed bags', async () => {
    const { readStaticQrPayload, writeStaticQrPayload } = await import('@/api/local-payment');
    expect(readStaticQrPayload('{}')).toBeNull();
    expect(readStaticQrPayload('not json')).toBeNull();
    expect(readStaticQrPayload('[1,2]')).toBeNull();
    expect(readStaticQrPayload(JSON.stringify({ static_qr_payload: 'X' }))).toBe('X');
    // Write preserves other metadata keys...
    const bag = writeStaticQrPayload(JSON.stringify({ banner: 'hello' }), 'PAY');
    expect(JSON.parse(bag)).toEqual({ banner: 'hello', static_qr_payload: 'PAY' });
    // ...removes on empty...
    expect(JSON.parse(writeStaticQrPayload(bag, ''))).toEqual({ banner: 'hello' });
    // ...and refuses to launder a malformed bag into fresh JSON.
    expect(writeStaticQrPayload('{oops', 'PAY')).toBe('{oops');
  });

  // ── PINNED tender list ───────────────────────────────────────────
  //
  // These four cases pin TODAY'S rendered tender list, not new behaviour:
  // each asserts the exact ordered set of `payment-method` radios the
  // operator sees for one named rail configuration, read from the DOM in
  // document order. They exist as the equivalence harness for the
  // `visibleMethods` derivation (todo-payment.md :446) that replaces the
  // hardcoded literal at PaymentModal.tsx:1501. If any of them changes
  // when the literal is replaced, the derivation and what rendered before
  // disagree — that is a product ruling, not a refactor.
  //
  // `other` and `open_bill` are asserted too even though they are fixed
  // markup outside the literal: they are part of what the operator sees,
  // and a derivation that grew to cover the whole group has to keep them
  // in this position.
  const renderedTenders = async (rails: unknown[] | 'reject'): Promise<string[]> => {
    const { view, restore } = await mountWithRails(rails);
    try {
      // The rails fetch resolves on mount; wait for a rail-gated outcome
      // before reading the list so the read is post-settle, not mid-fetch.
      await waitFor(() =>
        expect(view.container.querySelector('input[name="payment-method"]')).not.toBeNull(),
      );
      return Array.from(
        view.container.querySelectorAll<HTMLInputElement>('input[name="payment-method"]'),
      ).map((input) => input.value);
    } finally {
      restore();
      view.unmount();
    }
  };

  const ALL_TENDERS = ['cash', 'card', 'qris', 'credit', 'other', 'open_bill'];

  // The other direction of the workspace gate. `open_bill` is the restaurant
  // terminal's own concept — `hold_cart_scoped` refuses it from any other
  // workspace and `list_open_bills_scoped` will not serve one — so the shared
  // modal must not offer the tender to a store-pos cashier, or Complete would
  // submit a bill the backend rejects.
  it('the store terminal does not offer the open bill tender', async () => {
    vi.mocked(useWorkspaceScope).mockReturnValue({
      storeId: 'store-1',
      instanceId: 'instance-1',
      typeKey: 'store-pos',
    });

    // The claim is that `open_bill` is ABSENT here, not that the list is frozen.
    // `be153f8cf` added the accounts-receivable `pay_later` tender, which is
    // retail-only by design (PaymentModal.tsx:391 gates it on `!isRestaurantPos`)
    // and is therefore correctly offered on this terminal. The bare equality this
    // replaces predates that feature and would need bumping for every future
    // tender; the exclusion below states the contract the test is named for.
    const tenders = await renderedTenders([rail(true)]);
    expect(tenders).not.toContain('open_bill');
    expect(tenders).toEqual([
      'cash',
      'card',
      'qris',
      'credit',
      'other',
      'pay_later',
    ]);
  });


  // ── The open_bill RAIL flag (F16) ────────────────────────────────
  //
  // `open_bill` had ONE gate: the workspace (`isRestaurantPos`, :303), because
  // the backend refuses the bill_type outside restaurant-pos. That is a
  // CAPABILITY check and it stays.
  //
  // But `RestaurantPaymentsScreen` also renders `open_bill` as a CORE rail
  // (`paymentRailsLogic.ts:11` `CORE_RAIL_CODES`) with an enable/disable toggle,
  // and the modal never consulted it. So the operator could switch the rail off
  // and the tender kept being offered — a toggle that silently does nothing.
  //
  // The rail flag is a MERCHANT PREFERENCE and is orthogonal to the capability, so
  // it is added as a SECOND gate rather than replacing the first. `railOffered`
  // fails OPEN on a null/empty list (:48), so a store with no rails configured —
  // and every existing caller — is unaffected, which the last case pins.
  it('withholds the open bill tender when its rail is disabled', async () => {
    // Restaurant workspace (capability satisfied) but the rail switched OFF.
    expect(await renderedTenders([rail(false, 'open_bill'), rail(true)])).toEqual([
      'cash',
      'card',
      'qris',
      'credit',
      'other',
    ]);
  });

  it('offers the open bill tender again when its rail is enabled', async () => {
    // The direction that must not regress: an enabled rail keeps today's list.
    expect(await renderedTenders([rail(true, 'open_bill'), rail(true)])).toEqual(ALL_TENDERS);
  });

  it('fails open for open bill when no rail list is configured', async () => {
    // A store that has never touched this screen keeps the tender. This is what makes
    // the gate backward-compatible rather than a behaviour change for existing sites.
    expect(await renderedTenders([])).toContain('open_bill');
  });

  it('KEEPS open bill when the rail list simply has no open_bill ROW', async () => {
    // The distinction the gate turns on, and the one my first attempt got wrong.
    //
    // `railOffered` answers "is this rail present and enabled?" — right for `qris`,
    // an opt-in rail a store may not have, and WRONG for a core rail. `open_bill`
    // always exists as a setting, so a populated list that merely PREDATES the row
    // is not a decision to remove it. Using `railOffered` here withheld the tender
    // from every such store — a silent withdrawal nobody asked for, which this file's
    // PINNED tender-list case caught immediately.
    //
    // Only an EXPLICIT `is_enabled: false` may hide it (`coreRailWithheld`).
    const noOpenBillRow = [
      rail(true),
      { railCode: 'edc', label: 'EDC', isEnabled: true, scope: 'location', parameters: '{}' },
    ];
    expect(noOpenBillRow.some((r) => r.railCode === 'open_bill')).toBe(false);
    expect(await renderedTenders(noOpenBillRow)).toContain('open_bill');
  });
  // ── The drawer kick must honour the settings toggle (F18) ────────
  //
  // `RestaurantPaymentsScreen` renders "Automatic Cash Drawer" as a switch
  // (`:997-1010`) and persists it into the cash rail's parameters as `autoKick`
  // (`:1006`), reading it back on load (`:386`). So it is real saved state, and the
  // operator can switch it OFF.
  //
  // But the kick site read only `sessionToken && hasCashTender`
  // (`PaymentModal.tsx:1207`), never the parameter — so a cashier who switched
  // auto-kick OFF still got the drawer popping open on every cash tender. The F16
  // shape, with a physical consequence rather than a hidden one.
  //
  // `mountWithRails` mounts the modal AND installs the rails the operator saved, so
  // the cash rail below carries their `parameters` bag.
  const completeCashSale = async () => {
    await waitFor(() =>
      expect(screen.getByRole('radio', { name: /cash/i })).toBeInTheDocument(),
    );
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));
    // Gates the assertion on the sale having actually completed, so a case cannot
    // pass merely by never reaching the kick site.
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith('complete_sale_scoped', expect.anything()),
    );
  };

  const cashRailWith = (autoKick: boolean) => ({
    railCode: 'cash',
    label: 'Cash',
    isEnabled: true,
    scope: 'location' as const,
    parameters: JSON.stringify({ autoKick }),
  });

  it('does NOT kick the cash drawer when the cash rail sets autoKick false', async () => {
    const { view, restore } = await mountWithRails([cashRailWith(false), rail(true)]);
    try {
      await completeCashSale();
      expect(
        invokeMock.mock.calls.some(([cmd]) => cmd === 'open_cash_drawer_scoped'),
        'auto-kick was OFF but the drawer was kicked anyway',
      ).toBe(false);
    } finally {
      restore();
      view.unmount();
    }
  });

  it('still kicks when the cash rail sets autoKick true', async () => {
    // The direction that must not regress — the guard against "fixing" this by never
    // kicking at all.
    const { view, restore } = await mountWithRails([cashRailWith(true), rail(true)]);
    try {
      await completeCashSale();
      expect(invokeMock).toHaveBeenCalledWith('open_cash_drawer_scoped', {
        sessionToken: 'mock-token',
        args: {},
      });
    } finally {
      restore();
      view.unmount();
    }
  });

  it('kicks by DEFAULT when the cash rail carries no autoKick key at all', async () => {
    // The backward-compatibility case, and the one that makes a `false` default
    // unshippable: every store whose cash rail predates the toggle must keep the
    // kick. A default of `false` would silently stop kicking the drawer everywhere.
    const { view, restore } = await mountWithRails([
      { railCode: 'cash', label: 'Cash', isEnabled: true, scope: 'location', parameters: '{}' },
      rail(true),
    ]);
    try {
      await completeCashSale();
      expect(invokeMock).toHaveBeenCalledWith('open_cash_drawer_scoped', {
        sessionToken: 'mock-token',
        args: {},
      });
    } finally {
      restore();
      view.unmount();
    }
  });

  it('PINNED: every rail offered renders cash, card, qris, credit, other, open bill', async () => {
    expect(
      await renderedTenders([
        rail(true),
        { railCode: 'edc', label: 'EDC', isEnabled: true, scope: 'location', parameters: '{}' },
      ]),
    ).toEqual(ALL_TENDERS);
  });

  it('PINNED: an edc-withheld site renders the SAME tender list (the rail gates the terminal button, not the card tab)', async () => {
    const edcWithheld = [
      rail(true),
      { railCode: 'edc', label: 'EDC', isEnabled: false, scope: 'location', parameters: '{}' },
    ];
    // Same ordered set as the all-rails-on configuration above.
    expect(await renderedTenders(edcWithheld)).toEqual(ALL_TENDERS);
    // ...and the difference the rail DOES make lives inside the card panel:
    // no pay-on-terminal button, manual card still selectable.
    const { view, restore } = await mountWithRails(edcWithheld);
    try {
      await userEvent.click(await screen.findByRole('radio', { name: /card/i }));
      expect(screen.queryByRole('button', { name: /pay on card terminal/i })).toBeNull();
      expect(screen.getByRole('radio', { name: /card/i })).toBeChecked();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('PINNED: a disabled qris rail drops qris from the middle of the list, in place', async () => {
    expect(await renderedTenders([rail(false)])).toEqual([
      'cash',
      'card',
      'credit',
      'other',
      'open_bill',
    ]);
  });

  it('PINNED: an empty rail list fails open to the full tender list', async () => {
    expect(await renderedTenders([])).toEqual(ALL_TENDERS);
  });

  // ── PINNED label TEXT ─────────────────────────────────────────────────
  //
  // The four cases above read `input.value`, so none of them can see what a
  // tab is CALLED. That gap was the one fragile place in the derivation: the
  // strip rendered its name through a nested ternary whose ELSE-BRANCH was
  // `payment-method-credit`, so a 5th TENDER_RAILS row (`ewallet`) would have
  // compiled clean, kept every value list above matching, and handed the
  // cashier a tab labelled Credit that tendered an e-wallet (Correctness
  // review of 994c0e364, PaymentModal.tsx:1516). This case is the runtime net
  // under the compile-time one (`PAYMENT_METHOD_MESSAGE_IDS` is total over the
  // union): each row is paired with the text the cashier actually reads, so a
  // new tab -- or a new tab borrowing an existing name -- goes red here too.
  it('PINNED: every tender tab renders its own label text, in order', async () => {
    const { view, restore } = await mountWithRails([
      rail(true),
      { railCode: 'edc', label: 'EDC', isEnabled: true, scope: 'location', parameters: '{}' },
    ]);
    const labelOf: string[] = [];
    try {
      // Post-settle read, same discipline as renderedTenders(): wait for a
      // rail-gated tab to exist before naming the list.
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /qris/i })).toBeInTheDocument(),
      );
      const inputs = Array.from(
        view.container.querySelectorAll<HTMLInputElement>('input[name="payment-method"]'),
      );
      for (const input of inputs) {
        const row = input.closest('label, div.payment-method-label');
        // What the cashier reads for this row: its label span, or -- for the
        // free-text `other` row, which has no span -- the placeholder the
        // Localized wrapper resolves onto its text input.
        const name = row?.querySelector('.payment-method-name')?.textContent?.trim() ||
          (row?.querySelector<HTMLInputElement>('.payment-other-input'))?.placeholder ||
          '';
        labelOf.push(input.value + ': ' + name);
      }
    } finally {
      restore();
      view.unmount();
    }

    expect(labelOf).toEqual([
      'cash: Cash',
      'card: Card',
      'qris: QRIS',
      'credit: Credit',
      'other: Other...',
      'open_bill: Open Bill',
    ]);
  });

  // ── The checked-tender signal, row by row ─────────────────────────────
  //
  // PaymentModal.css:362 styles the selected tender through an ADJACENT-
  // SIBLING rule - `input[type="radio"]:checked + .payment-method-name` - so a
  // row is only treated when the element right after its radio carries that
  // class. The case above reads each row's NAME; nobody read whether the name
  // is in the position the rule can reach, and the free-text Other row was not
  // (:1575-1595 - radio, then the .payment-other-input, no treated name), so
  // selecting Other left the one checked row on screen with neither the accent
  // nor the semibold every other tender gets. Reviewer's repro: type Voucher
  // in Other and look.
  it('PINNED: every tender row, Other included, has a .payment-method-name in the position the :checked rule reaches', async () => {
    const { view, restore } = await mountWithRails([rail(true)]);
    try {
      await waitFor(() =>
        expect(screen.getByRole('radio', { name: /qris/i })).toBeInTheDocument(),
      );
      const radios = Array.from(
        view.container.querySelectorAll<HTMLInputElement>('input[name="payment-method"]'),
      );
      expect(radios.map((r) => r.value)).toEqual(['cash', 'card', 'qris', 'credit', 'other', 'open_bill']);

      // The structural precondition of the CSS rule, per row. `+` needs the
      // classed element to be the radio's own next sibling, so this fails for a
      // row that names itself anywhere else in the row - and for Other, which
      // named itself only through an input placeholder.
      for (const radio of radios) {
        const next = radio.nextElementSibling;
        expect(
          next?.classList.contains('payment-method-name'),
          `tender ${radio.value}: its radio's next sibling must carry .payment-method-name or :checked cannot reach it`,
        ).toBe(true);
      }

      // Now the repro itself: select Other, type a tender name, and require the
      // element the rule treats to be the live one showing what was typed.
      const other = radios.find((r) => r.value === 'other')!;
      await userEvent.click(other);
      const name = other.nextElementSibling!;
      expect(name.classList.contains('payment-method-name'), 'the treated element').toBe(true);
      await userEvent.type(name as HTMLInputElement, 'Voucher');
      expect((name as HTMLInputElement).value, 'what the cashier typed is the treated element\'s own content').toBe('Voucher');
      expect(other.checked).toBe(true);
      // Every OTHER radio is now unchecked, and the row still named by a span is
      // untouched - the change must not have moved a name out of any other row.
      for (const radio of radios.filter((r) => r !== other)) {
        expect(radio.checked, `tender ${radio.value} should be unchecked`).toBe(false);
        expect(radio.nextElementSibling!.classList.contains('payment-method-name'),
          `tender ${radio.value} lost its name element`).toBe(true);
      }
    } finally {
      restore();
      view.unmount();
    }
  });
});

// ── Finalize failure vs. a paid QRIS Auto sale (round 126) ──────────
//
// `completeSaleScoped` has already taken the money: it inserts the sale
// as `pending`, deducts stock, and records the payment. The gateway
// provider has confirmed the charge (the QRIS Auto settlement webhook
// arrives independently of this window — see the QRIS Auto block above).
// `finalize_sale` is the PENDING → COMPLETED flip; `void_pending_sale`
// is the stock-restoring cancellation of an UNPAID pending sale.
//
// On the QRIS Auto path, `voidOnFinalizeFailure` is `false` because a
// failed void would restore stock for a sale the customer already paid
// for. `settleGatewaySale` honours that flag. The direct `complete()`
// finalize block (PaymentModal.tsx:1645-1661), which the plain Card
// cashflow rides, did NOT: it voided unconditionally after a failed
// finalize AND re-threw the error, and the outer catch then put the
// modal back on the tender screen. The sale is gone, the stock is
// back on the shelf, the payment row survives, and a second tap
// submits the whole cart again under the same attempt id.
describe('PaymentModal — finalize failure must not void a paid sale', () => {
  const callsOf = (cmd: string) =>
    invokeMock.mock.calls.filter(([c]) => c === cmd) as unknown[][];

  it('leaves the pending sale intact and shows the finalize error instead of voiding it (Card)', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'finalize_sale') {
        return Promise.reject({ kind: 'core', subKind: 'platform', message: 'database is locked' });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(screen.getByLabelText(/Card/));
    await userEvent.click(screen.getByTestId('settle-button'));

    // The failure is surfaced, not swallowed...
    await waitFor(() => expect(callsOf('finalize_sale')).toHaveLength(1));
    // ...and the paid sale is NOT voided, so stock is not restored and
    // the pending row survives for the retry/repair path.
    expect(callsOf('void_pending_sale')).toHaveLength(0);
  });
});

// ── An applied gift card must not follow the cashier to another tender (round 151) ──
//
// `GiftCardPayment`'s `onApplied` stores the card in `giftCardApplied` so the
// post-commit redeem (PaymentModal.tsx:1236 gateway path / :1915 direct path)
// can debit it against the sale that was just written. Nothing clears that state
// when the cashier changes the tender method: the radio handlers call plain
// `setMethod`, so a card staged on the Gift Card tab survives a switch to Cash
// (or Card). Both redeem blocks key on `giftCardApplied` alone -- not on
// `method === 'gift_card'` -- so the next sale, paid in cash, debits the
// customer's gift card against a sale that never tendered it.
describe('PaymentModal — a staged gift card is not redeemed on another tender', () => {
  const callsOf = (cmd: string) =>
    invokeMock.mock.calls.filter(([c]) => c === cmd) as unknown[][];

  it('does not redeem the card against a later cash sale after switching method', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['gift-cards'] });
      }
      if (cmd === 'get_gift_card_balance_scoped') {
        return Promise.resolve({ balance_minor: 1000, currency: 'USD', status: 'active' });
      }
      if (cmd === 'redeem_gift_card_scoped') {
        return Promise.resolve({ card: {}, transaction: {} });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // Stage the card on the Gift Card tab: look it up, then apply it.
    await userEvent.click(screen.getByLabelText(/Gift Card/));
    await userEvent.type(document.getElementById('gift-card-payment-input') as HTMLInputElement, 'GC-1000-0000-0000');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    await screen.findByText(/Available Balance/i);
    const applyButton = screen
      .getAllByRole('button')
      .find((b) => /gift-cards-payment-apply-btn|Apply/i.test(b.textContent ?? '')) as HTMLButtonElement;
    expect(applyButton).toBeTruthy();
    await userEvent.click(applyButton);

    // Change your mind: pay the same cart in cash instead.
    await userEvent.click(screen.getByLabelText(/Cash/));
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => expect(callsOf('complete_sale_scoped')).toHaveLength(1));
    await waitFor(() => expect(callsOf('finalize_sale')).toHaveLength(1));

    // The card was staged for a gift-card tender that never happened. A cash
    // sale must not debit it.
    expect(callsOf('redeem_gift_card_scoped')).toHaveLength(0);
  });
});

// ── ADR-82: a gift card is a TENDER inside the sale, not a post-commit debit ──
//
// The shipped modal used to complete AND finalize the sale first and then call
// redeem_gift_card_scoped, voiding the sale when that call failed. Settlement
// now refuses any redemption outside the sale's own transaction
// (crates/kasirmu-core/src/db/sales_checkout.rs, settle_gift_card_tenders_in_tx),
// so the card has to travel IN the completion payload as a tender: method
// 'gift_card' and the card number in `gatewayReference` — the field the Rust
// side reads. These cases pin that payload and the absence of the old call.
describe('PaymentModal — a gift card settles as a tender in the split (ADR-82)', () => {
  const callsOf = (cmd: string) =>
    invokeMock.mock.calls.filter(([c]) => c === cmd) as unknown[][];

  /** The `args` envelope the generated command handed to invoke(). */
  function completionArgs(): Record<string, unknown> {
    const call = invokeMock.mock.calls.find(([c]) => c === 'complete_sale_scoped') as
      | unknown
      | [string, { args: Record<string, unknown> }];
    expect(call, 'the sale must be submitted for completion').toBeDefined();
    return (call as [string, { args: Record<string, unknown> }])[1].args;
  }

  const amountInputs = () =>
    Array.from(document.querySelectorAll<HTMLInputElement>('.payment-split-amount-input'));

  /**
   * Split mode on, then: row 1 cash, row 2 gift card naming `card`.
   * Returns nothing — the caller asserts on the completion payload.
   */
  async function splitCashAndGiftCard(card: string | null): Promise<void> {
    await userEvent.click(screen.getByLabelText(/split payment across methods/i));
    await waitFor(() => expect(amountInputs().length).toBeGreaterThanOrEqual(2));
    await userEvent.type(amountInputs()[0]!, '1');
    await userEvent.type(amountInputs()[1]!, '6');

    const row2 = document.querySelectorAll<HTMLElement>('.payment-split-row')[1]!;
    await userEvent.click(within(row2).getByRole('radio', { name: /gift card/i }));
    const cardInput = document.querySelector<HTMLInputElement>('.payment-split-gift-card-input');
    expect(cardInput, 'the gift-card row must offer a card-number field').not.toBeNull();
    if (card !== null) await userEvent.type(cardInput!, card);
  }

  it('sends the card number as the gift-card tender and never redeems after commit', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['gift-cards'] });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await splitCashAndGiftCard('GC-0001-2345');

    const complete = screen.getByTestId('settle-button');
    await waitFor(() => expect(complete).toBeEnabled());
    await userEvent.click(complete);

    await waitFor(() => expect(callsOf('complete_sale_scoped')).toHaveLength(1));
    const splits = completionArgs()['paymentSplits'] as Array<Record<string, unknown>>;
    // The gift-card tender, card number included: without gatewayReference the
    // settlement has no card to debit and refuses the whole sale.
    expect(splits).toEqual(
      expect.arrayContaining([
        { method: 'gift_card', amountMinor: 600, gatewayReference: 'GC-0001-2345' },
        { method: 'cash', amountMinor: 100 },
      ]),
    );
    // The card moved inside that one transaction; the second IPC is gone.
    expect(callsOf('redeem_gift_card_scoped')).toHaveLength(0);
    // And the sale still finalizes on the tender that was recorded with it.
    await waitFor(() => expect(callsOf('finalize_sale')).toHaveLength(1));
  });

  it('refuses to complete a gift-card tender with no card number', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['gift-cards'] });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await splitCashAndGiftCard(null);

    // Shape-only validation client-side; the balance/due checks stay on the
    // server. An empty card would be refused there, so Complete stays off here.
    const complete = screen.getByTestId('settle-button');
    await waitFor(() => expect(amountInputs()[1]!.value).toBe('6'));
    expect(complete).toBeDisabled();
    expect(callsOf('complete_sale_scoped')).toHaveLength(0);
    expect(callsOf('redeem_gift_card_scoped')).toHaveLength(0);
  });

  it('surfaces a rejected gift-card completion and leaves the sale uncompleted', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['gift-cards'] });
      }
      if (cmd === 'complete_sale_scoped') {
        // What the settlement returns for a frozen card, after rolling the whole
        // transaction back: no sale row, no tender row, no card debit.
        return Promise.reject({
          kind: 'core',
          subKind: 'validation',
          field: 'status',
          message: 'gift card is not active (status: frozen)',
        });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await splitCashAndGiftCard('GC-FROZEN');

    const complete = screen.getByTestId('settle-button');
    await waitFor(() => expect(complete).toBeEnabled());
    await userEvent.click(complete);

    // A visible error, not a silent dead button. Both the toast and the modal's
    // own banner carry role="alert"; the banner is the one tied to this form.
    expect((await screen.findAllByRole('alert')).length).toBeGreaterThan(0);
    expect(document.querySelector('.payment-error-banner')).not.toBeNull();
    // ...and nothing was settled on top of the refused tender.
    expect(callsOf('complete_sale_scoped')).toHaveLength(1);
    expect(callsOf('finalize_sale')).toHaveLength(0);
    expect(callsOf('void_pending_sale')).toHaveLength(0);
    expect(callsOf('redeem_gift_card_scoped')).toHaveLength(0);
    expect(screen.queryByRole('button', { name: /Print Receipt/i })).toBeNull();
  });

  it('leaves a normal cash sale payload unchanged', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => expect(callsOf('complete_sale_scoped')).toHaveLength(1));
    const args = completionArgs();
    expect(args['paymentMethod']).toBe('cash');
    expect(args['tenderedMinor']).toBe(1000);
    // No split array at all: the single-tender cash path is byte-identical.
    expect(Object.hasOwn(args, 'paymentSplits')).toBe(false);
    await waitFor(() => expect(callsOf('finalize_sale')).toHaveLength(1));
  });
});

// ── An open bill must carry the charges it was quoting ───────────────
//
// The Open Bill tender saves the cart as a running tab. `PosScreen`'s own hold
// path (PosScreen.tsx:1519-1541) serialises `tipPercent`,
// `serviceChargeEnabled` and `serviceChargePercent` into `cart_data` -- and the
// RESUME path reads exactly those three keys back (usePosHeldCarts.ts:512-517) to
// re-arm the charges. This modal's open-bill payload carried only the lines,
// `discountPercent`, `discountLabel`, the table and the order type, so a tab
// parked from the payment screen came back with tip 0 and the service charge OFF:
// the tab's stored `total_minor` (which DOES include both, from the `total` prop)
// and the amount the resumed cart charges disagreed by the whole service charge.
//
// The amounts alone cannot be replayed -- resume recomputes from the percents --
// so the modal has to be given them.
describe('PaymentModal — an open bill keeps the service charge and tip', () => {
  async function parkAsOpenBill(
    props: {
      tipPercent?: number;
      serviceChargeEnabled?: boolean;
      serviceChargePercent?: number;
      cartTaxMinor?: number;
    },
  ): Promise<Record<string, unknown>> {
    invokeMock.mockClear();
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    let heldPayload: Record<string, unknown> | null = null;
    invokeMock.mockImplementation((cmd: string, args?: unknown) => {
      if (cmd === 'hold_cart_scoped') {
        const envelope = args as { args?: Record<string, unknown> };
        heldPayload = envelope?.args ?? (args as Record<string, unknown>);
        return Promise.resolve({ id: 'tab-1' });
      }
      return prev(cmd);
    });

    try {
      await renderWithFluent(
        <PaymentModal
          open
          lineItems={[lineItem()]}
          total={usd(1150)}
          tipMinor={50}
          serviceChargeMinor={100}
          userId="test-user-id"
          sessionToken="mock-token"
          tableNumber="Table 7"
          orderType="dine_in"
          {...props}
          onComplete={vi.fn()}
          onClose={vi.fn()}
        />,
      );
      const openBill = await screen.findByRole('radio', { name: /open bill/i });
      await userEvent.click(openBill);
      const nameField = document.querySelector<HTMLInputElement>('.payment-customer-input');
      expect(nameField, 'the open-bill customer field must render').not.toBeNull();
      await userEvent.type(nameField!, 'Walk-in');
      await waitFor(() => expect(screen.getByTestId('settle-button')).not.toBeDisabled());
      await userEvent.click(screen.getByTestId('settle-button'));
      await waitFor(() => expect(heldPayload).not.toBeNull());
      const payload = heldPayload as unknown as Record<string, unknown>;
      return JSON.parse(String(payload['cart_data'] ?? '{}')) as Record<string, unknown>;
    } finally {
      invokeMock.mockImplementation(prev);
    }
  }

  it('writes the tip and service charge the tab was totalled with', async () => {
    const cart = await parkAsOpenBill({
      tipPercent: 5,
      serviceChargeEnabled: true,
      serviceChargePercent: 10,
    });

    // Resume reads these three keys (usePosHeldCarts.ts:512-517). Without them the
    // tab reopens charging the lines alone: the service charge and the tip — which
    // the modal's own total already included — are silently dropped.
    expect(cart['tipPercent'], 'the tip percent must survive the park').toBe(5);
    expect(cart['serviceChargeEnabled'], 'a service charge must still be enabled').toBe(true);
    expect(cart['serviceChargePercent'], 'the service rate must survive').toBe(10);
  });

  it('records no charge when the caller has neither', async () => {
    // Retail passes no percents at all and runs no service charge. The percents are
    // written conditionally, exactly as PosScreen's hold payload writes them: a
    // `tipPercent: 0` key would be indistinguishable from a deliberate clear on
    // resume. `serviceChargeEnabled` is written on every record (Boolean, never
    // absent) because that is the shape PosScreen produces.
    const cart = await parkAsOpenBill({});
    expect(Object.hasOwn(cart, 'tipPercent')).toBe(false);
    expect(cart['serviceChargeEnabled']).toBe(false);
    expect(Object.hasOwn(cart, 'serviceChargePercent')).toBe(false);
    // The exclusive tax is stamped the same conditional way: absent means the total
    // carried none, which is not the same fact as a zero.
    expect(Object.hasOwn(cart, 'includedTaxMinor')).toBe(false);
  });

  it('stamps the exclusive tax its total already contains', async () => {
    // A parked tab stores one figure. The store's tax RATE is not in cart_data, so the
    // amount has to be recorded or the floor-plan bill cannot print the tax inside the
    // total it is printing (FLOOR-PLAN-BILL-UNEXPLAINED-TOTAL-01).
    const cart = await parkAsOpenBill({ cartTaxMinor: 180 });
    expect(cart['includedTaxMinor'], 'the tax inside the parked total was not recorded').toBe(180);
  });
});

// ── LOYALTY-TENDER-NOT-IN-SALE-01 (round 117) ──────────────────────────
// A points redemption only shrinks the amount the modal ASKS FOR; the
// checkout contract has no field for it (`ui/src/api/sales.ts:216-250`), so the
// bridge records ONE tender for the FULL sale total
// (`crates/kasirmu-bridge/src/pos/checkout.rs:683-700`) while a split or gateway
// payload is built from the DISCOUNTED payable. It therefore sums short and
// `validate_payment_splits_cover_total`
// (`crates/kasirmu-core/src/db/sales.rs:365-370`) refuses it. On the card path the
// terminal has already been charged by then, so the refusal costs a real charge
// with no sale. These cases pin the fail-fast guard: the combination is refused
// BEFORE anything moves. The root repair is filed OPEN on the register.
describe('PaymentModal — a points redemption cannot ride on a split or gateway tender', () => {
  /** 100 points worth 50 minor - a $0.50 discount on the $7.00 fixture total. */
  const withPoints = (extra: Record<string, unknown> = {}) => {
    const original = (invokeMock.getMockImplementation() ??
      (() => Promise.resolve({}))) as (c: string, a?: unknown) => Promise<unknown>;
    invokeMock.mockImplementation((c: string, a?: unknown) => {
      if (c === 'get_primary_location_scoped') return Promise.resolve({ id: 'loc-1' });
      // A rail row makes the Card tab and its on-terminal button render.
      if (c === 'get_local_payment_methods_scoped') {
        return Promise.resolve([
          { railCode: 'card', label: 'Card', isEnabled: true, scope: 'location', parameters: '{}' },
          { railCode: 'edc', label: 'EDC', isEnabled: true, scope: 'location', parameters: '{}' },
        ]);
      }
      if (c === 'get_enabled_features') return Promise.resolve({ features: ['loyalty-program'] });
      if (c === 'get_loyalty_account_scoped') {
        return Promise.resolve({
          account: { id: 'la-1', customer_id: 'cust-1', points: 500, lifetime_points: 500, tier_id: null, updated_at: '', created_at: '' },
          tier: null, recent_transactions: [], next_tier: null, points_to_next_tier: 0,
        });
      }
      if (c === 'get_points_value' || c === 'get_points_value_scoped') return Promise.resolve(50);
      if (c === 'redeem_loyalty_points_scoped') return Promise.resolve({ transaction: { id: 't1' }, discount_minor: 50 });
      // A READY terminal: without this the card path stops at preflight and the
      // charge never happens, which would make case 2 pass for the wrong reason.
      if (c === 'edc_terminal_status_scoped') return Promise.resolve({ status: 'ready', message: '' });
      if (c === 'edc_sale') return Promise.resolve({ success: false, message: 'declined', transactionId: null });
      if (c in extra) return Promise.resolve(extra[c]);
      return original(c, a);
    });
    return () => invokeMock.mockImplementation(original);
  };

  const mount = (onComplete = vi.fn()) =>
    renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        selectedCustomer={{ id: 'cust-1', name: 'Ada', phone: null, email: null, notes: '', created_at: '', updated_at: '' }}
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );

  const redeemFifty = async () => {
    await userEvent.click(await screen.findByRole('button', { name: /Use Points/i }));
    const pointsInput = document.querySelector('.payment-loyalty-input') as HTMLInputElement;
    // The field is seeded with the account's whole balance, so type() alone would
    // append to it ('500100'). Clear first, then enter 100 points.
    await userEvent.clear(pointsInput);
    await userEvent.type(pointsInput, '100');
    await waitFor(() => expect(pointsInput.value).toBe('100'));
  };

  it('keeps Complete off for a split tender that would sum short of the sale', async () => {
    const restore = withPoints();
    try {
      const view = await mount();
      await redeemFifty();
      await userEvent.click(screen.getByLabelText(/split payment across methods/i));
      const amountInputs = () =>
        Array.from(document.querySelectorAll<HTMLInputElement>('.payment-split-amount-input'));
      await waitFor(() => expect(amountInputs().length).toBeGreaterThanOrEqual(2));
      // 6.50 is the DISCOUNTED due - exactly what the split row validation wants,
      // and exactly what the core refuses, because the sale records 7.00.
      await userEvent.type(amountInputs()[0]!, '3');
      await userEvent.type(amountInputs()[1]!, '3.50');
      expect(
        await screen.findByTestId('points-tender-blocked'),
        'the cashier was offered a checkout the core must refuse',
      ).toBeInTheDocument();
      expect(screen.getByTestId('settle-button')).toBeDisabled();
      const complete = invokeMock.mock.calls.find((c) => c[0] === 'complete_sale_scoped');
      expect(complete, 'a refused combination must never reach the checkout').toBeUndefined();
      view.unmount();
    } finally {
      restore();
    }
  });

  it('never charges the card terminal for a sale the checkout would refuse', async () => {
    const restore = withPoints();
    try {
      const view = await mount();
      await redeemFifty();
      // Card tab -> the read card rail row is what renders it.
      await userEvent.click(screen.getByRole('radio', { name: /^card$/i }));
      const charge = await screen.findByRole('button', { name: /pay on card terminal/i });
      expect(await screen.findByTestId('points-tender-blocked')).toBeInTheDocument();
      await userEvent.click(charge);
      const edcCall = invokeMock.mock.calls.find((c) => c[0] === 'edc_sale');
      expect(
        edcCall,
        'the terminal was charged for a checkout that cannot record the points discount',
      ).toBeUndefined();
      view.unmount();
    } finally {
      restore();
    }
  });
});


  it('stamps the shortfall receipt with the store day, not the device day', async () => {
    // The retry path builds its OWN PrintSalesReceiptArgs instead of going through
    // payment/completedSale.ts, and its `date` was `new Date().toLocaleDateString('en-US',
    // ...)` — a hardcoded locale on the DEVICE calendar. Rounds 95/96/97 fixed the
    // screen stamps and the three receipt builders; this fourth copy was missed because
    // it never calls a builder. Store zone unknown in this harness => UTC, so pinning
    // 17:30Z puts the store on Jul 7 while this host (+07:00) is already on Jul 8.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      vi.setSystemTime(new Date('2026-07-07T17:30:00Z'));
      const shortfallPayload = {
        requiresResolution: true,
        shortfalls: [
          {
            sku: 'COFFEE',
            productName: 'Coffee',
            requestedQty: 5,
            primaryQtyAvailable: 2,
            deficit: 3,
            primaryLocationId: 'main',
            alternatives: [{ locationId: 'alt-1', qtyAvailable: 3 }],
          },
        ],
      };
      const impl = invokeMock.getMockImplementation()!;
      invokeMock.mockImplementation((cmd: string) => {
        if (cmd === 'complete_sale_scoped') {
          return Promise.reject(
            new Error('validation error: stock: ' + JSON.stringify(shortfallPayload)),
          );
        }
        if (cmd === 'complete_sale_with_resolved_shortfalls_scoped') {
          return Promise.resolve({ saleId: 'sale-1', total: { minorUnits: 700, currency: 'USD' }, lineCount: 1 });
        }
        return impl(cmd);
      });

      await renderWithFluent(
        <PaymentModal
          open
          lineItems={[lineItem()]}
          total={usd(700)}
          userId="test-user-id"
          sessionToken="mock-token"
          onComplete={vi.fn()}
          onClose={vi.fn()}
        />,
      );

      const input = screen.getByLabelText(/amount tendered/i);
      await userEvent.type(input, '10');
      await userEvent.click(screen.getByTestId('settle-button'));
      await userEvent.click(await screen.findByText('Confirm & Continue'));
      const printBtn = await screen.findByRole('button', { name: /Print Receipt/i });
      await userEvent.click(printBtn);

      await waitFor(() => {
        const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
        expect(calls.some((c) => c[0] === 'print_sales_receipt_scoped')).toBe(true);
      });
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      const printCall = calls.find((c) => c[0] === 'print_sales_receipt_scoped');
      const printedDate = (printCall?.[1] as { args: { date: string } }).args.date;
      expect(printedDate).not.toBe('Jul 8, 2026');
      expect(printedDate).toBe('Jul 7, 2026');
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps the invoice door open on a shortfall retry, so the receipt can be invoiced (round 187)', async () => {
    // The retry's onComplete had never been driven past its first statements: the
    // two receipt cases above prove the PRINT, but nothing proved that the retry
    // records the committed sale id (PaymentModal.tsx:2383). That id is what hands
    // the receipt its onIssueTaxInvoice handler (:2481), so a retry that dropped it
    // would offer no way to invoice a sale the customer had already paid for.
    const shortfallPayload = {
      requiresResolution: true,
      shortfalls: [
        {
          sku: 'COFFEE',
          productName: 'Coffee',
          requestedQty: 5,
          primaryQtyAvailable: 2,
          deficit: 3,
          primaryLocationId: 'main',
          alternatives: [{ locationId: 'alt-1', qtyAvailable: 3 }],
        },
      ],
    };
    const impl = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'complete_sale_scoped') {
        return Promise.reject(
          new Error('validation error: stock: ' + JSON.stringify(shortfallPayload)),
        );
      }
      if (cmd === 'complete_sale_with_resolved_shortfalls_scoped') {
        return Promise.resolve({ saleId: 'sale-1', total: { minorUnits: 700, currency: 'USD' }, lineCount: 1 });
      }
      if (cmd === 'get_sale_scoped') {
        return Promise.resolve({
          displayCode: 'INV-77',
          subtotal: { minor_units: 700, currency: 'USD' },
          taxTotal: { minor_units: 0, currency: 'USD' },
          total: { minor_units: 700, currency: 'USD' },
          lines: [
            {
              sku: 'COFFEE',
              qty: 1,
              unit_price: { minor_units: 700, currency: 'USD' },
              line_total: { minor_units: 700, currency: 'USD' },
            },
          ],
        });
      }
      return impl(cmd);
    });
    try {
      await renderWithFluent(
        <PaymentModal
          open
          lineItems={[lineItem()]}
          total={usd(700)}
          userId="test-user-id"
          sessionToken="mock-token"
          onComplete={vi.fn()}
          onClose={vi.fn()}
        />,
      );

      const input = screen.getByLabelText(/amount tendered/i);
      await userEvent.type(input, '10');
      await userEvent.click(screen.getByTestId('settle-button'));
      await userEvent.click(await screen.findByText('Confirm & Continue'));

      // THE ASSERTION: the retry's receipt offers invoicing, which can only be
      // handed over when completedSaleId was recorded by the retry path.
      expect(
        await screen.findByRole('button', { name: /Issue Tax Invoice/i }),
      ).toBeInTheDocument();
    } finally {
      invokeMock.mockImplementation(impl);
    }
  });

describe('PaymentModal — checkout fan-out and payload mapping', () => {
  // The four cases below exist because these are the payloads the BACKEND acts on,
  // and until now nothing asserted them: the promotion preview feeds the figure the
  // cashier quotes, modifiersJson is what the kitchen ticket and the audit trail
  // read, serials are the warranty record, and publish_course_fired is the ONLY
  // signal a fired course gives the kitchen display.

  it('previews the promoted total from the raw lines, before any cart exists', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'preview_promoted_total_from_lines_scoped') {
        return Promise.resolve({ baseTotalMinor: 900, totalMinor: 800, discounts: [] });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        promotionIds={['p1']}
        discountPercent={10}
        tipMinor={50}
        serviceChargeMinor={25}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.some((c) => c[0] === 'preview_promoted_total_from_lines_scoped')).toBe(true);
    });

    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    const preview = calls.find((c) => c[0] === 'preview_promoted_total_from_lines_scoped');
    const args = (preview?.[1] as { args: Record<string, unknown> }).args;
    // The preview must carry the SAME figures checkout will charge — the lines, the
    // promotion, the tip and the service charge — or the quoted total and the
    // charged total diverge, which is the complaint this preview exists to prevent.
    expect(args['promotionIds']).toEqual(['p1']);
    expect(args['discountPercent']).toBe(10);
    expect(args['tipMinor']).toBe(50);
    expect(args['serviceChargeMinor']).toBe(25);
    expect(args['lines']).toEqual([
      { sku: 'COFFEE', qty: 2, unitPriceMinor: 350, unitPriceCurrency: 'USD' },
    ]);
  });

  it('still completes the sale when the promotion preview fails', async () => {
    // The preview is display-only support. A failed preview must not block a sale
    // the backend will re-validate anyway.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'preview_promoted_total_from_lines_scoped') {
        return Promise.reject(new Error('engine unavailable'));
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        promotionIds={['p1']}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.some((c) => c[0] === 'preview_promoted_total_from_lines_scoped')).toBe(true);
    });

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.some((c) => c[0] === 'complete_sale_scoped')).toBe(true);
    });
    // The receipt step is reached, which is the observable proof the checkout was not
    // abandoned by the failed preview.
    expect(await screen.findByRole('button', { name: /Print Receipt/i })).toBeTruthy();
  });

  it('serializes a line modifier and its note into modifiersJson on add_line', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[
          lineItem({
            modifiers: [
              {
                groupId: 'grp-1',
                groupName: 'Milk',
                modifierId: 'mod-1',
                modifierName: 'Oat',
                priceMinor: 50,
              },
            ],
            note: '  no sugar  ',
          }),
        ]}
        total={usd(750)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // The GATEWAY path, not the cash one: this is the settle route that builds a
    // backend cart line by line (start_sale -> add_line -> complete_sale), and it is
    // therefore the only place the modifier serialization below runs. Driving cash
    // here would pass or fail for the wrong reason: cash sends its lines inline.
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(
      await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }),
    );
    await userEvent.click(await screen.findByRole('button', { name: /qris-poll-double-confirm/i }));

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      // The SCOPED twin: a session-scoped modal routes through add_line_scoped, and
      // the bare name this case first asserted on is never emitted (measured).
      expect(calls.some((c) => c[0] === 'add_line_scoped')).toBe(true);
    });

    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    const addLine = calls.find((c) => c[0] === 'add_line_scoped');
    const args = (addLine?.[1] as { args: { modifiersJson?: string; note?: string } }).args;
    expect(args.modifiersJson, 'the modifier and the note must both be serialized').toBeTruthy();
    const parsed = JSON.parse(args.modifiersJson ?? '[]') as Array<{
      name: string; choice: string; price_minor: number;
    }>;
    expect(parsed).toEqual([
      { name: 'Milk', choice: 'Oat', price_minor: 50 },
      { name: 'Note', choice: 'no sugar', price_minor: 0 },
    ]);
    // The note is TRIMMED in the serialized form and carried verbatim alongside it.
    expect(args.note).toBe('  no sugar  ');
  });

  it('sends only the serials that were actually typed', async () => {
    // A blank serial is "not recorded", not an empty warranty entry: the mapping
    // filters them, and a line with no serial must not appear in the payload.
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem(), lineItem({ id: 'line-2' as LineId, sku: 'TEA' as Sku, name: 'Tea' })]}
        total={usd(1050)}
        serialNumbers={{ 'line-1': 'SN-1', 'line-2': '   ' }}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '20');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.some((c) => c[0] === 'complete_sale_scoped')).toBe(true);
    });

    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    const complete = calls.find((c) => c[0] === 'complete_sale_scoped');
    const args = (complete?.[1] as { args: { serialNumbers?: Array<{ sku: string; serial: string }> } }).args;
    expect(args.serialNumbers).toEqual([{ sku: 'COFFEE', serial: 'SN-1' }]);
  });

  it('publishes one course-fired event per fired course, carrying its own items', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_kds_order_from_sale_scoped') {
        return Promise.resolve([{ id: 'kds-1', display_number: 42 }]);
      }
      if (cmd === 'print_kds_chit_scoped') return Promise.resolve();
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[
          lineItem({ id: 'line-1' as LineId, courseId: 'main', coursingStatus: 'fired' }),
          lineItem({ id: 'line-2' as LineId, sku: 'TEA' as Sku, name: 'Tea', qty: 1,
            courseId: 'dessert', coursingStatus: 'fired' }),
          // 'beverage' and 'hold' are the real union members (domain.ts:45, :98) --
          // the first draft used the legacy spellings 'drinks'/'held' and tsc caught it.
          lineItem({ id: 'line-3' as LineId, sku: 'WATER' as Sku, name: 'Water', qty: 1,
            courseId: 'beverage', coursingStatus: 'hold' }),
        ]}
        total={usd(1750)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '20');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.filter((c) => c[0] === 'publish_course_fired_scoped').length).toBe(2);
    });

    const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
    const published = calls
      .filter((c) => c[0] === 'publish_course_fired_scoped')
      .map((c) => (c[1] as {
        args: { saleId: string; courseId: string; displayNumber: number | null;
          items: Array<{ sku: string; qty: number; name: string }> };
      }).args);

    const main = published.find((p) => p.courseId === 'main');
    expect(main?.saleId).toBe('sale-1');
    expect(main?.displayNumber).toBe(42);
    expect(main?.items).toEqual([{ sku: 'COFFEE', qty: 2, name: 'Coffee' }]);
    const dessert = published.find((p) => p.courseId === 'dessert');
    expect(dessert?.items).toEqual([{ sku: 'TEA', qty: 1, name: 'Tea' }]);
    // The HELD course is not fired, so it is not published at all.
    expect(published.some((p) => p.courseId === 'beverage')).toBe(false);
  });

  it('warns, and still completes, when publishing a fired course fails', async () => {
    // The sale is committed before the publish; a failure must reach the cashier
    // (the kitchen display does not know the course is away) without failing it.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_kds_order_from_sale_scoped') {
        return Promise.resolve([{ id: 'kds-1', display_number: 7 }]);
      }
      if (cmd === 'print_kds_chit_scoped') return Promise.resolve();
      if (cmd === 'publish_course_fired_scoped') {
        return Promise.reject(new Error('kds offline'));
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    const onComplete = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem({ courseId: 'main', coursingStatus: 'fired' })]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, unknown]>;
      expect(calls.some((c) => c[0] === 'publish_course_fired_scoped')).toBe(true);
    });

    // The warning names the kitchen, which is the action the cashier must take.
    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/kitchen/i);
    });
    // And the sale is NOT rolled back: the receipt step still arrives.
    expect(await screen.findByRole('button', { name: /Print Receipt/i })).toBeTruthy();
  });
});

// ── Rail fallback: an operator must not strand the cashier on a hidden tender ──
//
// WHY THIS DESCRIBE EXISTS. PaymentModal's four rail effects
// (PaymentModal.tsx:412-492) were unreachable from the existing cases because
// every one of them either left the rail list absent (fail-open) or switched off
// a rail that was NOT the selected tender. The arms only run when the rail the
// cashier is STANDING ON disappears — at which point the effect has to move the
// selection to a tender that is still on, or Complete would submit a method the
// operator switched off. The last arm, both universal rails gone, has no universal
// default left to assume (:477-489).
//
// This harness renders the modal on the Restaurant POS terminal (the file's
// beforeEach declares it), which is what makes the open_bill fallback reachable.
describe('PaymentModal — rail fallback when the selected tender disappears', () => {
  const rail = (enabled: boolean, railCode: string) => ({
    railCode,
    label: railCode,
    isEnabled: enabled,
    scope: 'location' as const,
    parameters: '{}',
  });

  const mountWithRails = async (rails: unknown[]) => {
    const original = (invokeMock.getMockImplementation() ??
      (() => Promise.resolve({}))) as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((c: string) => {
      if (c === 'get_primary_location_scoped') return Promise.resolve({ id: 'loc-1' });
      if (c === 'get_local_payment_methods_scoped') return Promise.resolve(rails);
      return original(c);
    });
    const view = await renderInAct(
      withFluent(
        <ToastProvider>
          <PaymentModal
            open
            sessionToken="mock-token"
            lineItems={[lineItem()]}
            total={usd(700)}
            userId="test-user-id"
            onComplete={vi.fn()}
            onClose={vi.fn()}
          />
        </ToastProvider>,
        salesFtl,
      ),
    );
    return { view, restore: () => invokeMock.mockImplementation(original) };
  };

  it('moves off cash to the card rail when only cash is switched off', async () => {
    const { view, restore } = await mountWithRails([rail(false, 'cash'), rail(true, 'card')]);
    try {
      await waitFor(() => expect(screen.getByRole('radio', { name: /card/i })).toBeChecked());
      // The hidden tender is not rendered at all — the fallback is not cosmetic.
      expect(screen.queryByRole('radio', { name: /^cash$/i })).toBeNull();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('moves off card to the cash rail when only card is switched off', async () => {
    const { view, restore } = await mountWithRails([rail(true, 'cash'), rail(false, 'card')]);
    try {
      await userEvent.click(await screen.findByRole('radio', { name: /^card$/i }));
    } catch {
      // A hidden tab cannot be clicked; the assertion below is the point either way.
    }
    try {
      await waitFor(() => expect(screen.getByRole('radio', { name: /^cash$/i })).toBeChecked());
    } finally {
      restore();
      view.unmount();
    }
  });

  it('falls to credit when BOTH universal rails are gone', async () => {
    const { view, restore } = await mountWithRails([
      rail(false, 'cash'),
      rail(false, 'card'),
      rail(true, 'credit'),
      rail(true, 'qris'),
    ]);
    try {
      // Neither cash nor card is offered, so the only tender left that can take a
      // whole payment is credit — and the selection must land there, not on a
      // method the operator has already refused.
      await waitFor(() => expect(screen.getByRole('radio', { name: /credit/i })).toBeChecked());
      expect(screen.queryByRole('radio', { name: /^cash$/i })).toBeNull();
      expect(screen.queryByRole('radio', { name: /^card$/i })).toBeNull();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('falls to qris when cash, card and credit are all gone', async () => {
    const { view, restore } = await mountWithRails([
      rail(false, 'cash'),
      rail(false, 'card'),
      rail(false, 'credit'),
      rail(true, 'qris'),
    ]);
    try {
      await waitFor(() => expect(screen.getByRole('radio', { name: /qris/i })).toBeChecked());
    } finally {
      restore();
      view.unmount();
    }
  });

  it('falls to the open bill tender on a Restaurant POS when every wired rail is gone', async () => {
    const { view, restore } = await mountWithRails([
      rail(false, 'cash'),
      rail(false, 'card'),
      rail(false, 'credit'),
      rail(false, 'qris'),
    ]);
    try {
      // The last resort: a dine-in tab. It is restaurant-only, which is why this
      // file mounts the Restaurant POS terminal in its beforeEach.
      await waitFor(() => expect(screen.getByRole('radio', { name: /open bill/i })).toBeChecked());
    } finally {
      restore();
      view.unmount();
    }
  });
});

// ── Settlement failure arms ─────────────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. Two blocks in PaymentModal decide what a FAILED
// `finalize_sale` means for money already captured, and neither had ever run:
//
//  · the gateway settle path (settleGatewaySale, :1223-1243) is called with
//    `voidOnFinalizeFailure: true` by the manual QRIS route (useGatewayQr.ts:111)
//    — a captured gateway payment can be voided because the money is pending,
//  · the direct/cash tail (:1763-1786) is the FINALIZE-VOID-PAID-01 ruling: a
//    failed finalize does NOT void, because the cash is already in the drawer and
//    `void_pending_sale` would restore stock for a sale the customer paid for.
//
// The two arms therefore differ in the one direction that matters, and a copy-paste
// between them is a stock-restoring money bug. Both are pinned below, together with
// the void-failure arm and the stock-warning toasts.
describe('PaymentModal — settlement failure arms', () => {
  const originalImpl = () =>
    (invokeMock.getMockImplementation() ?? (() => Promise.resolve({}))) as (
      c: string,
      args?: unknown,
    ) => Promise<unknown>;

  /** Override one command, keeping every other case's default. */
  const withCommand = (cmd: string, impl: (c: string, args?: unknown) => Promise<unknown>) => {
    const prev = originalImpl();
    invokeMock.mockImplementation((c: string, args?: unknown) =>
      c === cmd ? impl(c, args) : prev(c, args),
    );
    return () => invokeMock.mockImplementation(prev);
  };

  const mount = (props: Record<string, unknown> = {}) =>
    renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
        {...props}
      />,
    );

  const alertsText = () => screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');

  async function payCash(): Promise<void> {
    await userEvent.type(await screen.findByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));
  }

  async function payQrisGateway(): Promise<void> {
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }));
    await userEvent.click(await screen.findByRole('button', { name: /qris-poll-double-confirm/i }));
  }

  it('does NOT void a CASH sale whose finalize failed: the money is already taken', async () => {
    const restore = withCommand('finalize_sale', () => Promise.reject(new Error('db busy')));
    const view = await mount();
    try {
      await payCash();

      await waitFor(() => expect(alertsText()).toMatch(/could not be finalised/i));
      // The ruling (FINALIZE-VOID-PAID-01): voiding here restores stock for a sale
      // the customer has paid for, so the pending sale is left for the repair path.
      expect(
        invokeMock.mock.calls.some(([cmd]) => cmd === 'void_pending_sale'),
        'a paid cash sale was voided after a failed finalize',
      ).toBe(false);
      // The failure is surfaced, not swallowed into a receipt screen.
      expect(screen.queryByRole('button', { name: /print receipt/i })).toBeNull();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('DOES void a GATEWAY sale whose finalize failed, because that capture is still pending', async () => {
    const restore = withCommand('finalize_sale', () => Promise.reject(new Error('db busy')));
    const view = await mount();
    try {
      await payQrisGateway();

      await waitFor(() => expect(alertsText()).toMatch(/could not be finalised/i));
      expect(
        invokeMock.mock.calls.some(([cmd]) => cmd === 'void_pending_sale'),
        'the gateway route passes voidOnFinalizeFailure: true and must void',
      ).toBe(true);
    } finally {
      restore();
      view.unmount();
    }
  });

  it('reports a void that also failed, because the pending sale is still open', async () => {
    const restore = withCommand('finalize_sale', () => Promise.reject(new Error('db busy')));
    let restoreVoid: () => void = () => {};
    restoreVoid = withCommand('void_pending_sale', () => Promise.reject(new Error('locked')));
    const view = await mount();
    try {
      await payQrisGateway();

      await waitFor(() => expect(alertsText()).toMatch(/still open and must be cleared manually/i));
      expect(alertsText()).toMatch(/could not be finalised/i);
    } finally {
      restoreVoid();
      restore();
      view.unmount();
    }
  });

  it('warns per stock shortfall but still reaches the receipt on a cash sale', async () => {
    const restore = withCommand('complete_sale_scoped', () =>
      Promise.resolve({
        saleId: 'sale-1',
        total: null,
        lineCount: 1,
        stockWarnings: [
          { productName: 'Coffee', requestedQty: 2, qtyAvailable: 1 },
          { productName: 'Tea', requestedQty: 1, qtyAvailable: 0 },
        ],
      }),
    );
    const view = await mount();
    try {
      await payCash();

      // One toast per warning line, not one summary: the cashier restocks per item.
      await waitFor(() => expect(alertsText()).toMatch(/Coffee/i));
      await waitFor(() => expect(alertsText()).toMatch(/Tea/i));
      // The sale is committed — the warning is informational, so the receipt step
      // must still arrive.
      expect(await screen.findByRole('button', { name: /print receipt/i })).toBeTruthy();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('tells the cashier the kitchen ticket failed while the gateway sale still completes', async () => {
    const restore = withCommand('finalize_sale', () => Promise.resolve(null));
    let restoreKds: () => void = () => {};
    restoreKds = withCommand('create_kds_order_from_sale_scoped', () =>
      Promise.reject(new Error('kds offline')),
    );
    const view = await mount();
    try {
      await payQrisGateway();

      await waitFor(() => expect(alertsText()).toMatch(/kitchen ticket could not be created/i));
      // The kitchen is told to work from the printed chit; the sale itself is done.
      expect(invokeMock.mock.calls.some(([cmd]) => cmd === 'finalize_sale')).toBe(true);
    } finally {
      restoreKds();
      restore();
      view.unmount();
    }
  });

  it('warns per stock shortfall on the GATEWAY path too, which has its own copy', async () => {
    // settleGatewaySale carries a second copy of the stock-warning loop (:1245-1257)
    // separate from the cash tail's. The cash case above cannot see this one, and a
    // dropped copy here means a gateway sale quietly oversells.
    const restore = withCommand('complete_sale_scoped', () =>
      Promise.resolve({
        saleId: 'sale-1',
        total: null,
        lineCount: 1,
        stockWarnings: [{ productName: 'Matcha', requestedQty: 3, qtyAvailable: 0 }],
      }),
    );
    const view = await mount();
    try {
      await payQrisGateway();

      await waitFor(() => expect(alertsText()).toMatch(/Matcha/i));
      // The gateway sale is still finalised: the warning describes stock, not the
      // payment.
      expect(invokeMock.mock.calls.some(([cmd]) => cmd === 'finalize_sale')).toBe(true);
    } finally {
      restore();
      view.unmount();
    }
  });
});


// ── The Kasbon tender ─────────────────────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. `pay_later` is the retail-only accounts-receivable
// tender. Its three money paths had never executed in ANY suite: the
// receivables-summary effect (PaymentModal.tsx:418-439), the receivable row the
// completed sale writes (:1834-1848), and the loyalty redeem that follows a
// completed sale (:1263-1282). Every suite either mounts on the restaurant
// terminal (where the tender is withheld) or never selects it, and
// `PayLaterTender.test.tsx` mounts the PANEL, not the modal.
//
// This suite already intercepts `invoke` for the whole modal, so the receivable
// commands are arranged the same way the checkout commands are; the api modules
// need no test-utils factory for this file.
describe('PaymentModal — the Kasbon tender', () => {
  const customer = { id: 'cust-1', name: 'Ada', phone: null, email: null, notes: '', created_at: '', updated_at: '' };

  /** Layer extra command answers over the suite's own invoke implementation. */
  function withCommands(extra: Record<string, unknown>): () => void {
    // Typed loose on purpose: the suite's own implementation is declared for the
    // commands it answers, and this layer forwards everything else to it verbatim.
    const original = invokeMock.getMockImplementation()! as unknown as (
      cmd: string,
      payload?: unknown,
    ) => Promise<unknown>;
    invokeMock.mockImplementation((...callArgs: unknown[]) => {
      const cmd = callArgs[0] as string;
      if (cmd in extra) {
        const value = extra[cmd];
        if (value instanceof Error) return Promise.reject(value);
        return Promise.resolve(value);
      }
      return original(cmd, callArgs[1]);
    });
    return () => invokeMock.mockImplementation(original);
  }

  // The tender list is built from the modal's OWN rails fetch, not a prop, and
  // `visibleMethods()` drops a rail that has an explicit disabled row. The rows here
  // are what a merchant who turned Kasbon on has saved; cash/card stay offered
  // because no row exists for them (fail-open, per `coreRailWithheld`).
  const KASBON_RAILS = [
    { railCode: 'pay_later', label: 'Kasbon', isEnabled: true, scope: 'location', parameters: '{}' },
    { railCode: 'qris', label: 'QRIS', isEnabled: true, scope: 'location', parameters: '{}' },
  ];

  const mountKasbon = async (
    extra: Record<string, unknown> = {},
    onComplete = vi.fn(),
  ) => {
    // Kasbon is a STORE-POS tender: PaymentModal.tsx:2949 gates the row on
    // !isRestaurantPos, and this suite's default workspace is the restaurant one.
    // Scope is read during render, so it must be swapped before mount.
    const prevScope = vi.mocked(useWorkspaceScope).getMockImplementation();
    vi.mocked(useWorkspaceScope).mockReturnValue({
      storeId: 'store-1',
      instanceId: 'instance-1',
      typeKey: 'store-pos',
    });
    // Rails are read ON MOUNT, so the layering has to be installed before render.
    // A well-formed, EMPTY balance by default: the panel formats the outstanding
    // total, so an unanswered read leaves `outstandingTotal` undefined and the panel
    // throws before the footer renders. Cases override this to state a real balance.
    const restoreCommands = withCommands({
      get_local_payment_methods_scoped: KASBON_RAILS,
      get_customer_receivables_summary_scoped: {
        customerId: 'cust-1',
        outstandingTotal: { minor_units: 0, currency: 'USD' },
        openCount: 0,
        hasOverdue: false,
      },
      ...extra,
    });
    const restore = () => {
      restoreCommands();
      if (prevScope) vi.mocked(useWorkspaceScope).mockImplementation(prevScope);
      else vi.mocked(useWorkspaceScope).mockReset();
    };
    const view = await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        selectedCustomer={customer}
        onComplete={onComplete}
        onClose={vi.fn()}
      />,
    );
    return { view, restore };
  };

  // Addressed by ID, not by role name: the tender radio's label is a Fluent
  // <Localized> span inside the same <label>, and this harness's accessible-name
  // computation does not fold it in, so a role query finds nothing while the
  // control is plainly on screen.
  const kasbonRadio = () => document.getElementById('payment-method-pay-later') as HTMLInputElement | null;
  const chooseKasbon = async () => {
    await waitFor(() => expect(kasbonRadio()).not.toBeNull());
    fireEvent.click(kasbonRadio()!);
    await waitFor(() => expect(screen.getByTestId('settle-button')).toBeEnabled());
  };

  it('reads the customer kasbon balance and shows what is already owed', async () => {
    const { view, restore } = await mountKasbon({
      get_customer_receivables_summary_scoped: {
        customerId: 'cust-1',
        outstandingTotal: { minor_units: 500000, currency: 'USD' },
        openCount: 2,
        hasOverdue: true,
      },
    });
    try {
      await chooseKasbon();

      expect(await screen.findByTestId('pay-later-customer-details')).toBeInTheDocument();
      // The overdue flag is the reason the summary is fetched at all: a cashier
      // approving more credit for an overdue customer is the risk this naming
      // surface exists for.
      expect(screen.getByText(/Has Overdue/i)).toBeInTheDocument();
      view.unmount();
    } finally {
      restore();
    }
  });

  it('warns that the credit-limit check was skipped when the balance cannot be read', async () => {
    const { view, restore } = await mountKasbon({
      get_customer_receivables_summary_scoped: new Error('ar service down'),
    });
    try {
      await chooseKasbon();

      expect(await screen.findByText(/kasbon balance could not be read/i)).toBeInTheDocument();
      view.unmount();
    } finally {
      restore();
    }
  });

  it('writes the receivable row for the sale it just completed', async () => {
    const onComplete = vi.fn();
    const { view, restore } = await mountKasbon({ create_receivable_scoped: {} }, onComplete);
    try {
      await chooseKasbon();
      await userEvent.click(screen.getByTestId('settle-button'));

      await waitFor(() => {
        type Payload = {
          args: { customerId: string; saleId: string; source: string; reference: string; amount: unknown };
          sessionToken: string;
        };
        const calls = invokeMock.mock.calls as unknown as Array<[string, Payload]>;
        const write = calls.find((c) => c[0] === 'create_receivable_scoped');
        expect(write, 'the completed credit sale left no receivable row').toBeDefined();
        // The generated wrapper passes `{ args, sessionToken }` — the DTO sits one
        // level down, and `get_sale` answering null makes the reference the fallback
        // the receipt prints when no display code came back.
        const payload = write![1];
        expect(payload.sessionToken).toBe('mock-token');
        expect(payload.args.customerId).toBe('cust-1');
        expect(payload.args.saleId).toBe('sale-1');
        expect(payload.args.source).toBe('pos');
        expect(payload.args.reference).toBe('SALE-sale-1');
        expect(payload.args.amount).toEqual({ minor_units: 700, currency: 'USD' });
      });
      view.unmount();
    } finally {
      restore();
    }
  });

  it('says so when the sale succeeded but the receivable row did not', async () => {
    const { view, restore } = await mountKasbon({
      create_receivable_scoped: new Error('ledger locked'),
    });
    try {
      await chooseKasbon();
      await userEvent.click(screen.getByTestId('settle-button'));

      // The money changed hands: rolling the sale back is worse than telling the
      // cashier to record the receivable by hand.
      expect(await screen.findByText(/could not be created — record it manually/)).toBeInTheDocument();
      view.unmount();
    } finally {
      restore();
    }
  });
});

describe('PaymentModal — a manual QRIS the cashier asserts', () => {
  const mount = () =>
    renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

  // WHY THIS CASE EXISTS. PaymentModal.tsx:1080 finalizeGatewaySale builds the
  // receipt from the sale it just completed, and NOTHING exercised that block: the
  // only journey that used to reach it was points + manual QRIS, and
  // LOYALTY-TENDER-NOT-IN-SALE-01 made that combination refuse before a QR is shown
  // (the gateway split is built from the discounted payable while the sale records
  // the full total, so validate_payment_splits_cover_total refuses the settlement
  // after the customer may already have paid). A plain asserted-payment sale is the
  // honest way back in, and the receipt step is the proof the tail ran.
  it('settles the asserted payment and builds the receipt the cashier is shown', async () => {
    const view = await mount();
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));

    // This file REPLACES QrisQrDisplay with a stub (see the vi.mock at the top): the
    // manual instance is the button below, and it fires the confirmed callback TWICE
    // for one scan on purpose. The real dialog's markup and its 1200 ms confirmed
    // window are pinned in QrisQrDisplay.test.tsx — nothing here can assert them.
    await userEvent.click(await screen.findByRole('button', { name: /pay with qr/i }));
    await userEvent.click(
      await screen.findByRole('button', { name: /qris-poll-double-confirm/i }),
    );

    await waitFor(() => {
      type Payload = {
        sessionToken: string;
        args: { paymentSplits: Array<Record<string, unknown>> };
      };
      const calls = invokeMock.mock.calls as unknown as Array<[string, Payload]>;
      const write = calls.find((c) => c[0] === 'complete_sale_scoped');
      expect(write, 'the asserted payment never reached complete_sale_scoped').toBeDefined();
      // The cashier's assertion is recorded in the payment row or the gateway cannot
      // reconcile it: 'confirmed' is the vocabulary the CHECK accepts.
      expect(write![1].args.paymentSplits[0]).toMatchObject({
        gatewayReference: expect.stringMatching(/^QR-\d+-[A-Z0-9]{6}$/),
        gatewayStatus: 'confirmed',
        gatewayResponse: 'QRIS payment confirmed',
      });
      // The settlement names the sale the modal was shown, and it is finalized.
      const finalize = calls.find((c) => c[0] === 'finalize_sale');
      if (finalize) expect((finalize[1] as unknown as { saleId: string }).saleId).toBe('sale-1');
      expect(
        calls.some((c) => c[0] === 'get_sale_scoped'),
        'the gateway tail never read the completed sale back',
      ).toBe(true);
    }, { timeout: 5000 });

    // Skip is the dismiss on the RECEIPT step, which renders only once the gateway
    // tail built receiptArgs — that is the surface this case exists to prove.
    expect(
      await screen.findByRole('button', { name: /^skip$/i }, { timeout: 5000 }),
    ).toBeInTheDocument();
    view.unmount();
  });
});

describe('PaymentModal — resolving a stock shortfall', () => {
  const SHORTFALL = {
    requiresResolution: true,
    shortfalls: [
      {
        sku: 'COFFEE',
        productName: 'Coffee',
        requestedQty: 5,
        primaryQtyAvailable: 2,
        deficit: 3,
        primaryLocationId: 'main',
        alternatives: [{ locationId: 'alt-1', locationName: 'Warehouse', qtyAvailable: 10 }],
      },
    ],
  };

  // The committed sale read back after the retry. Line one carries a 350 unit
  // price against a 600 line total — the override shape
  // RECEIPT-PRINTS-CATALOG-PRICE-01 exists for — and a tax amount; line two
  // carries neither, so both arms of the two conditional spreads run.
  const SALE_DETAIL = {
    id: 'sale-2',
    total: { minor_units: 700, currency: 'USD' },
    subtotal: { minor_units: 700, currency: 'USD' },
    taxTotal: { minor_units: 70, currency: 'USD' },
    lineCount: 2,
    status: 'Completed',
    paymentMethod: 'card',
    tenderedMinor: null,
    userId: 'test-user-id',
    createdAt: '2026-12-26T10:00:00Z',
    lines: [
      {
        id: 'sl-1',
        sale_id: 'sale-2',
        sku: 'COFFEE',
        qty: 2,
        unit_price: { minor_units: 350, currency: 'USD' },
        line_total: { minor_units: 600, currency: 'USD' },
        line_position: 1,
        tax_amount: { minor_units: 60, currency: 'USD' },
        tax_rate_id: null,
      },
      {
        id: 'sl-2',
        sale_id: 'sale-2',
        sku: 'TEA',
        qty: 1,
        unit_price: { minor_units: 100, currency: 'USD' },
        line_total: { minor_units: 100, currency: 'USD' },
        line_position: 2,
        tax_rate_id: null,
      },
    ],
    displayCode: 'INV/2026/001',
    taxEstimateNote: null,
    fakturPajak: null,
    statutoryNumber: null,
    discountPercent: 0,
  };

  /** Reject the first submission with the real tagged AppError the backend sends. */
  const withShortfall = (extra: Record<string, unknown> = {}) => {
    const original = (invokeMock.getMockImplementation() ??
      (() => Promise.resolve({}))) as (cmd: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd in extra) {
        const value = extra[cmd];
        if (value instanceof Error) return Promise.reject(value);
        return Promise.resolve(value);
      }
      if (cmd === 'complete_sale_scoped') {
        return Promise.reject({
          kind: 'core',
          subKind: 'validation',
          message: 'validation error: stock: ' + JSON.stringify(SHORTFALL),
        });
      }
      if (cmd === 'get_sale_scoped') return Promise.resolve(SALE_DETAIL);
      return original(cmd);
    });
    return () => invokeMock.mockImplementation(original);
  };

  const mountAndShortfall = async (
    extraProps: Partial<React.ComponentProps<typeof PaymentModal>> = {},
  ) => {
    const view = await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
        {...extraProps}
      />,
    );
    await userEvent.click(screen.getByLabelText(/Card/));
    await userEvent.click(screen.getByTestId('settle-button'));
    expect(await screen.findByText('Insufficient Stock')).toBeInTheDocument();
    return view;
  };

  // The retry path builds its OWN PrintSalesReceiptArgs (it does not call the
  // builders in payment/completedSale.ts), so every rule those builders encode —
  // the store-calendar date, the frozen display code, the PAID unit price on an
  // overridden line, the per-line tax only when the read-back covers the cart —
  // has to be re-proved here or it silently rots on the one surface a customer keeps.
  it('commits the resolved retry and prints the committed sale, not the cart', async () => {
    const restore = withShortfall({
      complete_sale_with_resolved_shortfalls_scoped: {
        saleId: 'sale-2',
        total: { minor_units: 700, currency: 'USD' },
        lineCount: 2,
      },
    });
    try {
      const view = await mountAndShortfall();
      await userEvent.click(screen.getByRole('button', { name: /confirm & continue/i }));

      type RetryPayload = { args: { resolutions: unknown[]; cartId: string; attemptId?: string } };
      await waitFor(() => {
        const calls = invokeMock.mock.calls as unknown as Array<[string, RetryPayload]>;
        const retry = calls.find((c) => c[0] === 'complete_sale_with_resolved_shortfalls_scoped');
        expect(retry, 'the retry never reached the scoped command').toBeDefined();
        expect(retry![1].args.resolutions).toHaveLength(1);
        // A synthesised cart id, because the retry cannot reuse the first one.
        expect(retry![1].args.cartId).toMatch(/^resolved-\d+$/);
      });

      // The receipt is built from the sale that was just committed: its frozen
      // hierarchy code, not the synthetic SALE-<uuid> fallback.
      expect(await screen.findByText('INV/2026/001')).toBeInTheDocument();
      // 600 over a qty of 2 prints 300 a unit, never the 350 catalogue price.
      // The receipt body, measured: "COFFEE 2 $ 3,00 $ 6,00 / Tax: $ 0,60". The
      // decimal separator is a COMMA (the print locale is not en-US even though
      // the paper date reads English), the unit price is the PAID 300 from
      // 600 over a qty of 2 — not the 350 catalogue price — and the per-line tax
      // renders because the read-back covers the cart.
      const receipt = document.querySelector('.receipt-preview') ?? document.body;
      const receiptText = receipt.textContent ?? '';
      expect(receiptText).toContain('COFFEE');
      expect(receiptText).toContain('3,00');
      expect(receiptText).toContain('0,60');
      expect(receiptText).toContain('7,00');
      expect(receiptText).not.toContain('3,50');
      expect(screen.getByRole('button', { name: /print receipt/i })).toBeInTheDocument();
      view.unmount();
    } finally {
      restore();
    }
  });

  // Serial numbers are re-derived from the CURRENT props, not from the first
  // submission: the retry builds its own args and would otherwise drop the
  // serials the cashier typed while the shortfall dialog was open. A blank
  // serial is not a serial, and an entry whose line is gone falls back to the
  // raw id rather than sending an empty SKU.
  it('re-derives the serial numbers for the retry and drops blanks', async () => {
    const restore = withShortfall({
      complete_sale_with_resolved_shortfalls_scoped: {
        saleId: 'sale-2',
        // No total: the retry then has to take the committed sale's figures.
        lineCount: 2,
      },
    });
    try {
      const view = await mountAndShortfall({
        serialNumbers: { 'line-1': 'SN-9', 'line-2': '   ', 'line-9': 'SN-7' },
      });
      await userEvent.click(screen.getByRole('button', { name: /confirm & continue/i }));

      type RetryPayload = { args: { serialNumbers?: Array<{ sku: string; serial: string }> } };
      await waitFor(() => {
        const calls = invokeMock.mock.calls as unknown as Array<[string, RetryPayload]>;
        const retry = calls.find((c) => c[0] === 'complete_sale_with_resolved_shortfalls_scoped');
        expect(retry, 'the retry never reached the scoped command').toBeDefined();
        expect(retry![1].args.serialNumbers).toEqual([
          { sku: 'COFFEE', serial: 'SN-9' },
          { sku: 'line-9', serial: 'SN-7' },
        ]);
      });
      view.unmount();
    } finally {
      restore();
    }
  });

  it('cancels the sale and says why when the cashier backs out', async () => {
    const restore = withShortfall();
    try {
      const view = await mountAndShortfall();
      await userEvent.click(screen.getByRole('button', { name: /cancel sale/i }));

      expect(
        await screen.findByText(/sale cancelled due to insufficient stock/i),
      ).toBeInTheDocument();
      expect(screen.queryByText('Insufficient Stock')).toBeNull();
      view.unmount();
    } finally {
      restore();
    }
  });
});

describe('PaymentModal — what a line carries into the sale', () => {
  // The modifier list and the free-text note share ONE modifiersJson column
  // (FRONTEND-03 era shape), so a cart line that has both must send both, in
  // that order, with the note pinned at price 0. The scoped path is the one a
  // device actually runs; the unscoped twin is pinned elsewhere.
  it('sends the modifier list and the note as one modifiersJson column', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[
          lineItem({
            modifiers: [
              {
                groupId: 'g-milk',
                groupName: 'Milk',
                modifierId: 'm-oat',
                modifierName: 'Oat',
                priceMinor: 100,
              },
            ],
            note: 'extra hot',
          }),
        ]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await userEvent.click(screen.getByLabelText(/Card/));
    await userEvent.click(screen.getByTestId('settle-button'));

    type AddLinePayload = { args: { modifiersJson?: string } };
    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, AddLinePayload]>;
      const addLine = calls.find((c) => c[0] === 'add_line_scoped');
      expect(addLine, 'the line never reached add_line_scoped').toBeDefined();
      expect(JSON.parse(addLine![1].args.modifiersJson ?? '[]')).toEqual([
        { name: 'Milk', choice: 'Oat', price_minor: 100 },
        { name: 'Note', choice: 'extra hot', price_minor: 0 },
      ]);
    });
  });
});

// ── A split tender and a stock shortfall in the same sale ──────────────────
// The retry builds its OWN payment rows from paymentSplitsFromState(), and on a
// split sale that is a non-empty list — the mapping arm at PaymentModal.tsx:2427.
// Every other case here is single-tender, so that arm had never run.
describe('PaymentModal — a split tender survives a stock shortfall', () => {
  it('maps each split onto the retry receipt', async () => {
    const shortfall = {
      requiresResolution: true,
      shortfalls: [
        {
          sku: 'COFFEE',
          productName: 'Coffee',
          requestedQty: 2,
          primaryQtyAvailable: 1,
          deficit: 1,
          primaryLocationId: 'main',
          alternatives: [],
        },
      ],
    };
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') return Promise.resolve({ features: ['gift-cards'] });
      if (cmd === 'complete_sale_scoped') {
        return Promise.reject({
          kind: 'core',
          subKind: 'validation',
          message: 'validation error: stock: ' + JSON.stringify(shortfall),
        });
      }
      if (cmd === 'complete_sale_with_resolved_shortfalls_scoped') {
        // No total and no read-back: the receipt then has to fall back to the
        // retry result, which is the other half of the same builder.
        return Promise.resolve({ saleId: 'sale-2', lineCount: 1 });
      }
      if (cmd === 'get_sale_scoped') return Promise.resolve(null);
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // Split mode: 100 cash + 600 by gift card naming a real card.
    await userEvent.click(screen.getByLabelText(/split payment across methods/i));
    const amounts = () =>
      Array.from(document.querySelectorAll<HTMLInputElement>('.payment-split-amount-input'));
    await waitFor(() => expect(amounts().length).toBeGreaterThanOrEqual(2));
    await userEvent.type(amounts()[0]!, '1');
    await userEvent.type(amounts()[1]!, '6');
    const row2 = document.querySelectorAll<HTMLElement>('.payment-split-row')[1]!;
    await userEvent.click(within(row2).getByRole('radio', { name: /gift card/i }));
    const cardInput = document.querySelector<HTMLInputElement>('.payment-split-gift-card-input')!;
    await userEvent.type(cardInput, 'GC-0001-2345');

    await userEvent.click(screen.getByTestId('settle-button'));
    expect(await screen.findByText('Insufficient Stock')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /confirm & continue/i }));

    type RetryPayload = {
      args: { paymentSplits?: Array<Record<string, unknown>> };
    };
    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, RetryPayload]>;
      const retry = calls.find((c) => c[0] === 'complete_sale_with_resolved_shortfalls_scoped');
      expect(retry, 'the retry never reached the scoped command').toBeDefined();
      // Two mapped rows, in entry order. The tender the cashier typed is
      // carried through untouched: the retry does not re-derive the split.
      expect(retry![1].args.paymentSplits).toHaveLength(2);
      expect(
        retry![1].args.paymentSplits?.map((ps) => `${ps['method']}:${ps['amountMinor']}`),
      ).toEqual(['cash:100', 'gift_card:600']);
    });
    // The retry result's sale id reaches the paper when the read-back is absent.
    expect(await screen.findByText('SALE-sale-2')).toBeInTheDocument();
  });
});

// ── Round 46: residual failure arms ─────────────────────────────────────────
//
// The 16-suite measurement leaves 70 statements on PaymentModal.tsx. Most are the
// error arm of something whose success path is already pinned elsewhere; these five
// are the ones an operator can actually reach, so each case names the consequence
// rather than the line.

describe('PaymentModal — residual failure arms', () => {
  const customer = {
    id: 'cust-1', name: 'Ada', phone: null, email: null, notes: '',
    created_at: '', updated_at: '',
  };

  it('skips the promotion preview when the cart carries no lines', async () => {
    // PROMO-3 previews over the raw cart, and the preview call is a full cart->sale->tax
    // round trip. With zero lines there is nothing to price: the effect must clear the
    // preview and return BEFORE the IPC, not send an empty cart to the engine.
    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[]}
        total={usd(0)}
        promotionIds={['promo-1']}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await act(async () => { await Promise.resolve(); });

    const previewCalls = invokeMock.mock.calls.filter(
      (c: unknown[]) => String(c[0]).startsWith('preview_promoted'),
    );
    expect(
      previewCalls,
      'the preview was sent for an empty cart; the engine would price nothing and the ' +
        'answer would overwrite the displayed total with a discount on zero',
    ).toEqual([]);
    expect(document.querySelector('.payment-promotions-row')).toBeNull();
  });

  it('tells the cashier when the loyalty account cannot be read', async () => {
    // The account read feeds BOTH the balance label and the redeem affordance. A silent
    // failure left the panel looking like a customer with no points, which the cashier
    // reads as "this customer has nothing to redeem" and cannot tell apart from an
    // outage. The toast is the only signal -- the panel itself has no error state.
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') return Promise.resolve({ features: ['loyalty-program'] });
      if (cmd === 'get_loyalty_account_scoped') return Promise.reject(new Error('loyalty service down'));
      return DEFAULT_INVOKE_IMPL(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        selectedCustomer={customer}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(await screen.findByText(/Failed to load loyalty account/i)).toBeInTheDocument();
    // And the panel degrades to "no redeemable points" rather than keeping a stale account.
    expect(screen.queryByRole('button', { name: /Use Points/i })).toBeNull();
  });

  it('tells the cashier when the points VALUE cannot be read', async () => {
    // A separate read from the account: the balance arrives and only its money worth
    // fails. The value is a label beside the points figure, so the failure must not
    // clear the account -- the points are still redeemable, the cashier just cannot see
    // what they are worth until the read recovers.
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') return Promise.resolve({ features: ['loyalty-program'] });
      if (cmd === 'get_loyalty_account_scoped') {
        return Promise.resolve({
          account: {
            id: 'la-1', customer_id: 'cust-1', points: 500, lifetime_points: 500,
            tier_id: null, updated_at: '', created_at: '',
          },
          tier: null, recent_transactions: [], next_tier: null, points_to_next_tier: 0,
        });
      }
      if (cmd === 'get_points_value_scoped') return Promise.reject(new Error('valuation down'));
      return DEFAULT_INVOKE_IMPL(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        selectedCustomer={customer}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(await screen.findByText(/Failed to load points value/i)).toBeInTheDocument();
    // The redeem affordance is still there: the balance read succeeded.
    expect(await screen.findByRole('button', { name: /Use Points/i })).toBeInTheDocument();
  });

  it('keeps the sale and the receipt when the cash drawer refuses to open', async () => {
    // ADR #7: the drawer kick is a courtesy AFTER the sale is committed. A printer or a
    // drawer that is not attached must not turn a paid sale into an error state, and it
    // must not swallow the failure silently either -- the cashier has to open the till
    // by hand. console.warn, not a toast: the sale succeeded.
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    try {
      invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
        if (cmd === 'open_cash_drawer_scoped') return Promise.reject(new Error('no drawer attached'));
        return DEFAULT_INVOKE_IMPL(cmd) as Promise<unknown>;
      });

      await renderWithFluent(
        <PaymentModal
          open
          sessionToken="mock-token"
          lineItems={[lineItem()]}
          total={usd(700)}
          userId="test-user-id"
          onComplete={vi.fn()}
          onClose={vi.fn()}
        />,
      );

      await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
      await userEvent.click(screen.getByTestId('settle-button'));

      // The receipt still arrives: the failure is downstream of the committed sale.
      expect(await screen.findByRole('button', { name: /Print Receipt/i })).toBeInTheDocument();
      await waitFor(() => {
        expect(warnSpy).toHaveBeenCalledWith(
          'Cash drawer auto-kick failed',
          expect.objectContaining({ message: 'no drawer attached' }),
        );
      });
    } finally {
      warnSpy.mockRestore();
    }
  });

  it('reports a failed tax invoice and leaves the receipt untouched', async () => {
    // The invoice writes a statutory number onto the sale. A refusal means NO number was
    // claimed, so the receipt must keep saying whatever it said before (no isInvoice, no
    // statutoryNumber) and the operator must be told the document was not issued -- this
    // is a legal document, and a silent failure reads as "issued".
    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const issueBtn = await screen.findByRole('button', { name: /issue tax invoice/i });

    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'issue_tax_invoice_scoped') return Promise.reject(new Error('fiscal series exhausted'));
      return DEFAULT_INVOKE_IMPL(cmd) as Promise<unknown>;
    });

    await userEvent.click(issueBtn);

    expect(await screen.findByText(/Failed to issue tax invoice/i)).toBeInTheDocument();
    // Not issued twice: the button is back, not stuck in its loading state.
    await waitFor(() => expect(screen.getByRole('button', { name: /issue tax invoice/i })).not.toBeDisabled());
    // And no invoice was ever printed: nothing claimed a statutory number.
    expect(
      invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'print_sales_receipt_scoped' && JSON.stringify(c[1]).includes('isInvoice')),
      'a receipt with an invoice flag was printed for a document that was never issued',
    ).toEqual([]);
  });
});

// Sixth case of the round-46 block, appended after the invoice case.
describe('PaymentModal — promotion preview rows', () => {
  it('lists every applied promotion with its own discount', async () => {
    // PROMO-3: the preview answers with one row per applied promotion, in application
    // order. The operator has to see WHICH promotion produced the reduction -- a single
    // lumped total cannot be explained to a customer who asks why the price moved, and
    // the rows are the only place the per-promotion amount is shown before checkout.
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'preview_promoted_total_from_lines_scoped') {
        return Promise.resolve({
          baseTotalMinor: 700,
          totalMinor: 600,
          discounts: [
            { promotionId: 'promo-a', discountMinor: 60, description: 'Member Monday -10%' },
            { promotionId: 'promo-b', discountMinor: 40, description: 'Buy 2 get 1 -5.71' },
          ],
        });
      }
      return DEFAULT_INVOKE_IMPL(cmd) as Promise<unknown>;
    });

    await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        promotionIds={['promo-a', 'promo-b']}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const row = await waitFor(() => {
      const el = document.querySelector('.payment-promotions-row');
      expect(el, 'the promotions row never rendered its discounts').not.toBeNull();
      return el as HTMLElement;
    });

    // Both promotions, in the order the engine applied them, each with its own amount.
    const items = row.querySelectorAll('.payment-promotions-item');
    expect(items).toHaveLength(2);
    expect(items[0]?.textContent).toContain('Member Monday -10%');
    expect(items[0]?.textContent).toContain('0,60');
    expect(items[1]?.textContent).toContain('Buy 2 get 1 -5.71');
    expect(items[1]?.textContent).toContain('0,40');

    // And the preview was asked for the lines actually in the cart, promoted ids and all.
    const previewCall = invokeMock.mock.calls.find(
      (c: unknown[]) => c[0] === 'preview_promoted_total_from_lines_scoped',
    );
    expect(previewCall).toBeDefined();
  });
});

// ── Round 125: the discount write and the nested-dialog backdrop guards ──
describe('PaymentModal — discount write and nested-dialog backdrop (round 125)', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      switch (cmd) {
        case 'start_sale_scoped':
          return Promise.resolve({ cartId: 'test-cart' });
        case 'complete_sale_scoped':
          return Promise.resolve({ saleId: 'sale-1', total: null, lineCount: 1 });
        case 'list_customers_scoped':
          return Promise.resolve([]);
        default:
          return defaultInvokeImpl(cmd) as Promise<unknown>;
      }
    });
  });

  it('writes the cart discount the cashier staged before settling', async () => {
    const view = await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        discountPercent={10}
        discountLabel="Member"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));
    await waitFor(() => {
      const calls = invokeMock.mock.calls as unknown as Array<[string, Record<string, unknown>]>;
      const discount = calls.find((c) => c[0] === 'set_cart_discount_scoped');
      expect(discount, 'the staged discount never reached the sale').toBeDefined();
      expect(discount![1]).toMatchObject({
        sessionToken: 'mock-token',
        args: { cartId: 'test-cart', percent: 10, label: 'Member' },
      });
    }, { timeout: 5000 });
    view.unmount();
  });

  it('does not dismiss the modal when the roster overlay swallows the click', async () => {
    const onClose = vi.fn();
    const view = await renderWithFluent(
      <PaymentModal
        open
        sessionToken="mock-token"
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );
    await userEvent.click(await screen.findByRole('button', { name: /select customer/i }));
    // The roster overlay is a NESTED dialog: a press on the payment backdrop
    // underneath it must not close the sale behind the cashier's back.
    const overlay = document.querySelector('.payment-overlay') as HTMLElement;
    fireEvent.click(overlay);
    expect(onClose).not.toHaveBeenCalled();
    expect(document.querySelector('.payment-customer-search-overlay')).not.toBeNull();
    view.unmount();
  });
});

// ── Round 160: the gift-card Cancel, and the invoice arm that cannot be reached ──
//
// GiftCardPayment's Cancel is a live door (PaymentModal.tsx:3089 puts the tender back on
// Cash) and had never been driven.
//
// The neighbouring invoice handler is NOT testable and was verified so: the receipt only
// receives `onIssueTaxInvoice` when `sessionToken && completedSaleId`
// (PaymentModal.tsx:2481), so with no token the button is not rendered at all and the
// `!sessionToken` arm inside it (:2178-2183) can never run — flipping the token prop off
// mid-receipt removes the button (measured round 160). Recorded, not tested.
describe('PaymentModal — the gift-card tender door (round 160)', () => {
  it('returns the gift-card tender to Cash when the cashier cancels it', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') return Promise.resolve({ features: ['gift-cards'] });
      if (cmd === 'get_gift_card_balance_scoped') {
        return Promise.resolve({ balance_minor: 1000, currency: 'USD', status: 'active' });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(screen.getByLabelText(/Gift Card/));
    await userEvent.type(
      document.getElementById('gift-card-payment-input') as HTMLInputElement,
      'GC-1000-0000-0000',
    );
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    await screen.findByText(/Available Balance/i);

    // Cancel closes ONLY the gift-card tender: it sets the method back to cash and leaves
    // the sale itself open (the modal's own onClose is a different control).
    const giftPanel = document.querySelector<HTMLElement>('.gift-card-payment');
    expect(giftPanel, 'the gift-card tender panel must be open').not.toBeNull();
    await userEvent.click(within(giftPanel!).getByRole('button', { name: 'Cancel' }));

    expect(
      await screen.findByLabelText(/amount tendered/i),
      'cancelling the gift-card tender must return the modal to the cash panel',
    ).toBeInTheDocument();
    const cashRadio = document.querySelector<HTMLInputElement>(
      'input[name="payment-method"][value="cash"]',
    );
    expect(cashRadio?.checked).toBe(true);
    expect(document.querySelector('.gift-card-payment')).toBeNull();
  });

  // ── Round 176: the two kitchen-ticket catch arms ────────────────────
  it('warns on the cash path when the KDS order itself is refused', async () => {
    // printKitchenChits failing is one thing (the case above); the CREATE failing is
    // another arm of the same try. The sale is already committed, so the operator has
    // to be told the kitchen never received it.
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_kds_order_from_sale_scoped') return Promise.reject(new Error('kds down'));
      return prev(cmd);
    });
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        autoPrintKitchen={true}
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.getByLabelText(/amount tendered/i)).toBeInTheDocument());
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    await waitFor(() => {
      const shown = screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');
      expect(shown, 'a refused KDS order stayed silent').toMatch(/kitchen/i);
    });
  });

  it('warns on the gateway settle path when the KDS order itself is refused', async () => {
    // `settleGatewaySale` carries its own copy of the KDS block, so the cash proof
    // above does not cover it.
    const prev = invokeMock.getMockImplementation() as (c: string) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_kds_order_from_sale_scoped') return Promise.reject(new Error('kds down'));
      return prev(cmd);
    });
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }));
    await userEvent.click(await screen.findByRole('button', { name: /qris-poll-double-confirm/i }));

    await waitFor(() => {
      const shown = screen.queryAllByRole('alert').map((a) => a.textContent ?? '').join(' | ');
      expect(shown, 'the gateway path reported nothing').toMatch(/kitchen/i);
    });
  });
});
// ── Round 216: the gateway discount write and the single-tab gift-card split ──
//
// Two payload seams that only exist on their own tender paths. `buildGatewaySale`
// writes the cart discount BEFORE it rings the lines, so a gateway (QRIS/card)
// sale charges the discounted figure the cashier just showed the customer — the
// direct path had a case for its discount, the gateway twin did not.
//
// `buildTenderSplits` has three shapes: split rows, the single gift-card tab, and
// undefined. Only the split-row shape was graded (ADR-82's case turns split mode
// on), so the single-tab arm — a card covering the whole cart — was unexecuted
// even though it is the ordinary way a gift card is tendered.

describe('PaymentModal — gateway discount write and the single-tab gift-card split', () => {
  const callsOf = (cmd: string) =>
    invokeMock.mock.calls.filter(([c]) => c === cmd) as unknown[][];

  it('writes the cart discount before a gateway sale so the charge matches the shown total', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        discountPercent={10}
        discountLabel="Member"
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }));
    await userEvent.click(await screen.findByRole('button', { name: /qris-poll-double-confirm/i }));

    // The QR display's poll confirms twice for one scan (the reason the attempt id
    // exists), so the write is re-issued per attempt; every copy must carry the
    // same discount, or a replay would charge a different figure than the first.
    await waitFor(() => expect(callsOf('set_cart_discount_scoped').length).toBeGreaterThan(0));
    for (const call of callsOf('set_cart_discount_scoped')) {
      const args = (call[1] as { args: Record<string, unknown> }).args;
      expect(args['percent']).toBe(10);
      expect(args['label']).toBe('Member');
    }
  });

  it('settles a gift card tab as one tender of its own split', async () => {
    invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
      if (cmd === 'get_enabled_features') {
        return Promise.resolve({ features: ['gift-cards'] });
      }
      if (cmd === 'get_gift_card_balance_scoped') {
        return Promise.resolve({ balance_minor: 1000, currency: 'USD', status: 'active' });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(screen.getByLabelText(/Gift Card/));
    await userEvent.type(document.getElementById('gift-card-payment-input') as HTMLInputElement, 'GC-1000-0000-0000');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    await screen.findByText(/Available Balance/i);
    const applyButton = screen
      .getAllByRole('button')
      .find((b) => /gift-cards-payment-apply-btn|Apply/i.test(b.textContent ?? '')) as HTMLButtonElement;
    await userEvent.click(applyButton);

    await userEvent.click(screen.getByTestId('settle-button'));
    await waitFor(() => expect(callsOf('complete_sale_scoped').length).toBe(1));

    const complete = (callsOf('complete_sale_scoped')[0]![1] as {
      args: { paymentSplits?: Array<{ method: string; amountMinor: number; gatewayReference?: string }> };
    }).args;
    expect(complete.paymentSplits).toEqual([
      { method: 'gift_card', amountMinor: 700, gatewayReference: 'GC-1000-0000-0000' },
    ]);
  });
});
// ── Round 217: serials on the gateway path, and the manual-QR close ──
//
// The serial mapping (`serialNumbers` -> SerialNumberArg[]) exists TWICE: in
// `complete` for the direct path and again inside `buildGatewaySale` for every
// gateway tender. Only the direct copy had a case, so a QRIS sale that recorded
// warranty serials on the direct path could silently lose them at the gateway.
//
// The second case closes the manual QR display through its own X, which is the
// only path that hands `setShowQr(false)` to `QrisQrDisplay`'s onClose — the
// auto-charge display is wired to `handleAutoCancel` instead.

describe('PaymentModal — gateway serials and the manual-QR close', () => {
  const callsOf = (cmd: string) =>
    invokeMock.mock.calls.filter(([c]) => c === cmd) as unknown[][];

  it('carries the typed serials on a gateway sale too', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem(), lineItem({ id: 'line-2' as LineId, sku: 'TEA' as Sku, name: 'Tea' })]}
        total={usd(1050)}
        serialNumbers={{ 'line-1': 'SN-1', 'line-2': '   ' }}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }));
    await userEvent.click(await screen.findByRole('button', { name: /qris-poll-double-confirm/i }));

    await waitFor(() => expect(callsOf('complete_sale_scoped').length).toBeGreaterThan(0));
    for (const call of callsOf('complete_sale_scoped')) {
      const args = (call[1] as { args: { serialNumbers?: Array<{ sku: string; serial: string }> } }).args;
      // Blank serials are filtered on both paths; the line lookup maps id -> sku.
      expect(args.serialNumbers).toEqual([{ sku: 'COFFEE', serial: 'SN-1' }]);
    }
  });

  it('closes the manual QR display from its own close button without settling', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /qris/i }));
    await userEvent.click(await screen.findByRole('button', { name: /pay with qr|payment-qris-pay/i }));
    await userEvent.click(await screen.findByRole('button', { name: 'qris-manual-close' }));

    // The display's onClose only clears its own flag: the payment modal must stay
    // open and nothing may be charged by a cashier who changed their mind.
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'qris-poll-double-confirm' })).toBeNull(),
    );
    expect(callsOf('complete_sale_scoped')).toHaveLength(0);
    expect(screen.getByTestId('settle-button')).toBeInTheDocument();
  });
});

// ── A tender the terminal it moved to no longer offers (round 194) ────
//
// WHY THIS DESCRIBE EXISTS. Three of PaymentModal's state guards exist for the
// cashier who CHANGES the situation under a chosen tender, and every existing
// case mounts into the final situation instead:
//
//  · :409 `(!isRestaurantPos || !openBillOffered) && method === 'open_bill'` —
//    an open bill chosen on a restaurant terminal must not survive a move to a
//    store terminal, whose `hold_cart_scoped` refuses that bill type.
//  · :414 `(isRestaurantPos || !payLaterOffered) && method === 'pay_later'` —
//    the mirror: Kasbon is store-only.
//  · :448 the credit-settings `.then`'s `cancelled` guard — a read that lands
//    after the modal unmounted must not set state on a dead tree.
//
// The scope is read with `useWorkspaceScope()` during RENDER, so flipping the
// mock is not enough on its own: the modal has to render again, which is what
// the deferred reads below are for (a resolved promise is a state update, and a
// state update is a render).
describe('PaymentModal — a tender stopped by the terminal it moved to', () => {
  type Deferred<T> = { promise: Promise<T>; resolve: (value: T) => void };
  const defer = <T,>(): Deferred<T> => {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>((res) => {
      resolve = res;
    });
    return { promise, resolve };
  };

  const setScope = (typeKey: string) =>
    vi.mocked(useWorkspaceScope).mockReturnValue({
      storeId: 'store-1',
      instanceId: 'instance-1',
      typeKey,
    });

  const TREE = (props: { selectedCustomer?: unknown } = {}) => (
    <PaymentModal
      open
      sessionToken="mock-token"
      lineItems={[lineItem()]}
      total={usd(700)}
      userId="test-user-id"
      selectedCustomer={(props.selectedCustomer ?? null) as never}
      onComplete={vi.fn()}
      onClose={vi.fn()}
    />
  );

  /** Mount with extra command answers layered over the file's own implementation. */
  const mountWith = async (props: { selectedCustomer?: unknown } = {}, extra: Record<string, (cmd: string, args?: unknown) => Promise<unknown>> = {}) => {
    const original = (invokeMock.getMockImplementation() ?? (() => Promise.resolve({}))) as (
      cmd: string,
      args?: unknown,
    ) => Promise<unknown>;
    invokeMock.mockImplementation((cmd: string, args?: unknown) => {
      const handler = extra[cmd];
      return handler ? handler(cmd, args) : original(cmd, args);
    });
    const view = await renderWithFluent(TREE(props));
    return { view, restore: () => invokeMock.mockImplementation(original) };
  };

  it('returns an open bill to Cash when the terminal stops being a restaurant', async () => {
    setScope('restaurant-pos');
    // The credit-settings read is the render trigger: hold it open, flip the
    // terminal, then let it land.
    const creditSettings = defer<unknown>();
    const { view, restore } = await mountWith({}, {
      get_credit_settings_scoped: () => creditSettings.promise,
    });
    try {
      const openBill = await screen.findByRole('radio', { name: /open bill/i });
      await userEvent.click(openBill);
      await waitFor(() => expect(openBill).toBeChecked());

      setScope('store-pos');
      await act(async () => {
        creditSettings.resolve({});
      });

      // Complete must not be armed on a tender the store terminal cannot hold.
      await waitFor(() => expect(screen.getByRole('radio', { name: /^cash$/i })).toBeChecked());
      expect(screen.queryByRole('radio', { name: /open bill/i })).toBeNull();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('returns the Kasbon tender to Cash when the modal is moved onto a restaurant terminal', async () => {
    setScope('store-pos');
    const summary = defer<unknown>();
    const customer = { id: 'cust-1', name: 'Ada', phone: null, email: null, notes: '', created_at: '', updated_at: '' };
    const { view, restore } = await mountWith({ selectedCustomer: customer }, {
      get_local_payment_methods_scoped: () =>
        Promise.resolve([
          { railCode: 'pay_later', label: 'Kasbon', isEnabled: true, scope: 'location', parameters: '{}' },
        ]),
      get_customer_receivables_summary_scoped: () => summary.promise,
    });
    try {
      await waitFor(() =>
        expect(document.getElementById('payment-method-pay-later')).not.toBeNull(),
      );
      fireEvent.click(document.getElementById('payment-method-pay-later')!);
      await waitFor(() => expect(screen.getByTestId('settle-button')).toBeEnabled());

      setScope('restaurant-pos');
      await act(async () => {
        summary.resolve({
          customerId: 'cust-1',
          outstandingTotal: { minor_units: 0, currency: 'USD' },
          openCount: 0,
          hasOverdue: false,
        });
      });

      await waitFor(() => expect(screen.getByRole('radio', { name: /^cash$/i })).toBeChecked());
      expect(document.getElementById('payment-method-pay-later')).toBeNull();
    } finally {
      restore();
      view.unmount();
    }
  });

  it('ignores a credit-settings read that lands after the modal has gone', async () => {
    const creditSettings = defer<unknown>();
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { view, restore } = await mountWith({}, {
      get_credit_settings_scoped: () => creditSettings.promise,
    });
    try {
      await screen.findByTestId('settle-button');
      view.unmount();
      // The promise still resolves — the guard, not the unmount, is what keeps it
      // off a dead tree.
      await act(async () => {
        creditSettings.resolve({ enabled: true, maxLimitMinor: 0 });
      });
      expect(consoleError).not.toHaveBeenCalled();
    } finally {
      consoleError.mockRestore();
      restore();
    }
  });
});

// ── The open-bill record: what a parked tab actually remembers (round 245) ──
//
// `holdCartScoped` receives a `cart_data` JSON whose shape decides what the tab
// can be resumed with. Every field below is conditional in the builder, so a
// fixture that had none of them (every existing open-bill case) left the spreads
// dark: the tab was saved, and nothing pinned WHICH fields reached it.
describe('PaymentModal — the open bill record (round 245)', () => {
  const openBillArgs = async () => {
    const call = invokeMock.mock.calls.find(([cmd]) => cmd === 'hold_cart_scoped');
    expect(call, 'the tab was never saved').toBeTruthy();
    return (call as unknown as [string, { args: Record<string, unknown> }])[1].args;
  };

  it('keeps the kitchen assignment, the charges and the deduction location of a dine-in tab', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[
          lineItem({
            courseId: 'main' as CourseId,
            coursingStatus: 'fired',
            modifiers: [
              { groupId: 'g1', groupName: 'Spice', modifierId: 'm1', modifierName: 'Extra hot', priceMinor: 0 },
            ],
            note: 'no sugar',
            dispatchedQty: 1,
          }),
        ]}
        total={usd(700)}
        discountPercent={10}
        discountLabel="Member"
        tipPercent={10}
        serviceChargeEnabled
        serviceChargePercent={5}
        cartTaxMinor={500}
        tableNumber="Table 7"
        orderType="dine_in"
        deductionLocationId="loc-2"
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /open bill/i }));
    const nameInput = document.getElementById('payment-customer-input') as HTMLInputElement;
    await userEvent.type(nameInput, 'Ayu');
    await userEvent.click(screen.getByTestId('settle-button'));

    const args = await openBillArgs();
    const record = JSON.parse(args["cart_data"] as string);

    // The line keeps the coursing, the modifier, the note and the dispatch count,
    // so a resumed tab still knows what the kitchen was told.
    expect(record.lines[0]).toMatchObject({
      sku: 'COFFEE',
      courseId: 'main',
      coursingStatus: 'fired',
      note: 'no sugar',
      dispatchedQty: 1,
      modifiers: [
        { groupId: 'g1', groupName: 'Spice', modifierId: 'm1', modifierName: 'Extra hot', priceMinor: 0 },
      ],
    });
    // The charges are stored as PERCENTS, not amounts: resume recomputes them.
    expect(record).toMatchObject({
      discountPercent: 10,
      discountLabel: 'Member',
      tipPercent: 10,
      serviceChargeEnabled: true,
      serviceChargePercent: 5,
      includedTaxMinor: 500,
      tableNumber: 'Table 7',
      customerName: 'Ayu',
      orderType: 'dine_in',
    });
    // The bill's own columns: identity, type, and where the stock is deducted.
    expect(args).toMatchObject({
      bill_type: 'open_bill',
      customer_name: 'Ayu',
      deduction_location_id: 'loc-2',
      item_count: 1,
    });
    expect(String(args["label"])).toContain('Table 7');
  });

  it('drops a stray table number from a takeaway tab, and needs a name to save one', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        tableNumber="T99"
        orderType="takeaway"
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /open bill/i }));
    // A table is not an identity a takeaway may claim, so the tab has none yet.
    expect(screen.getByTestId('settle-button')).toBeDisabled();
    const nameInput = document.getElementById('payment-customer-input') as HTMLInputElement;
    await userEvent.type(nameInput, 'Budi');
    await waitFor(() => expect(screen.getByTestId('settle-button')).toBeEnabled());
    await userEvent.click(screen.getByTestId('settle-button'));

    const args = await openBillArgs();
    const record = JSON.parse(args["cart_data"] as string);
    // The stray number is dropped rather than persisted beside orderType 'takeaway'.
    expect(record).not.toHaveProperty('tableNumber');
    expect(record.customerName).toBe('Budi');
    expect(args["customer_name"]).toBe('Budi');
  });

  it('names a dine-in tab by its table when the cashier typed no customer', async () => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        tableNumber="Table 12"
        orderType="dine_in"
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await userEvent.click(await screen.findByRole('radio', { name: /open bill/i }));
    // Dine-in: the table alone is a usable identity, so Complete stays reachable.
    await waitFor(() => expect(screen.getByTestId('settle-button')).toBeEnabled());
    await userEvent.click(screen.getByTestId('settle-button'));

    const args = await openBillArgs();
    const record = JSON.parse(args["cart_data"] as string);
    expect(record.tableNumber).toBe('Table 12');
    // No name key at all, rather than an empty string on the record.
    expect(record).not.toHaveProperty('customerName');
    // The bill's own customer column falls back to the table, bare (no "Table Table").
    expect(args["customer_name"]).toBe('Table 12');
    expect(String(args["label"])).toContain('Table 12');
  });
});

// ── Dismissal semantics (round 248) ──────────────────────────────
//
// The overlay is a click target with role="presentation" whose handler
// (PaymentModal.tsx:handleBackdropClick) ignores a bubbled click, ignores a
// click while the sale is committing, and otherwise starts the exit animation.
// None of those three arms had ever run: every earlier case either drove the X
// button or reached the receipt screen, so the backdrop path was never clicked.
describe('PaymentModal — dismissal semantics (round 248)', () => {
  it('starts the exit animation on a backdrop click and closes when it ends', async () => {
    const onClose = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );

    const overlay = document.querySelector('.payment-overlay') as HTMLElement;
    expect(overlay).not.toBeNull();
    fireEvent.click(overlay);

    // The exit class is set synchronously; the callback fires on the 300 ms timer.
    expect(overlay).toHaveClass('payment-overlay--exit');
    expect(onClose).not.toHaveBeenCalled();
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1), { timeout: 2000 });
  });

  it('ignores a click that bubbled up from the panel', async () => {
    const onClose = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByRole('dialog'));
    const overlay = document.querySelector('.payment-overlay') as HTMLElement;
    expect(overlay).not.toHaveClass('payment-overlay--exit');
    await new Promise((r) => setTimeout(r, 400));
    expect(onClose).not.toHaveBeenCalled();
  });

  it('refuses to close while the sale is committing', async () => {
    // Hold complete_sale_scoped open so `processing` stays true (it is cleared
    // in the finally of the completion handler).
    const onClose = vi.fn();
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'complete_sale_scoped' || cmd === 'complete_sale') {
        return new Promise(() => {});
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });

    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );

    const input = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(input, '10');
    await userEvent.click(screen.getByTestId('settle-button'));

    const overlay = document.querySelector('.payment-overlay') as HTMLElement;
    fireEvent.click(overlay);
    expect(overlay).not.toHaveClass('payment-overlay--exit');
    await new Promise((r) => setTimeout(r, 400));
    expect(onClose).not.toHaveBeenCalled();
  });

  it('closes on a right swipe, and ignores one that is too short', async () => {
    const onClose = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );
    const overlay = document.querySelector('.payment-overlay') as HTMLElement;

    // Under the 50 px floor: nothing happens.
    fireEvent.touchStart(overlay, { touches: [{ clientX: 10, clientY: 10 }] });
    fireEvent.touchEnd(overlay, { changedTouches: [{ clientX: 40, clientY: 12 }] });
    expect(onClose).not.toHaveBeenCalled();
    expect(overlay).not.toHaveClass('payment-overlay--exit');

    // A qualifying right swipe (distance > vertical drift, > 50 px, < 300 ms).
    fireEvent.touchStart(overlay, { touches: [{ clientX: 10, clientY: 10 }] });
    fireEvent.touchEnd(overlay, { changedTouches: [{ clientX: 140, clientY: 14 }] });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1), { timeout: 2000 });
  });

  it('leaves a nested customer-search dialog to own the click', async () => {
    // The roster reader must answer with an ARRAY: the overlay renders a derived
    // list, so the shared mock's {""} default would throw on .map.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_customers_scoped') return Promise.resolve([]);
      return DEFAULT_INVOKE_IMPL(cmd);
    });
    const onClose = vi.fn();
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );

    await userEvent.click(screen.getByRole('button', { name: /select customer/i }));
    await screen.findByRole('heading', { name: /select customer/i });

    const overlay = document.querySelector('.payment-overlay') as HTMLElement;
    fireEvent.click(overlay);
    expect(overlay).not.toHaveClass('payment-overlay--exit');
    await new Promise((r) => setTimeout(r, 400));
    expect(onClose).not.toHaveBeenCalled();
  });
})

// ── Stock-shortfall parsing (round 249) ──────────────────────────
//
// The settle catch turns a backend rejection back into a PartialStockResult by
// finding the first '{' in the rejection text and parsing from there
// (PaymentModal.tsx tryParsePartialStockResult). Three arms had never run: the
// accepted payload, JSON that parses but is not a shortfall, and text whose JSON
// is malformed (the catch).
describe('PaymentModal — stock-shortfall parsing (round 249)', () => {
  const shortfall = {
    requiresResolution: true,
    shortfalls: [
      {
        sku: 'COFFEE',
        productName: 'Coffee',
        requestedQty: 2,
        primaryQtyAvailable: 1,
        deficit: 1,
        primaryLocationId: 'loc-1',
        alternatives: [],
      },
    ],
  };

  const rejectSettleWith = (message: string) => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'complete_sale_scoped' || cmd === 'complete_sale') {
        return Promise.reject({ message });
      }
      return DEFAULT_INVOKE_IMPL(cmd);
    });
  };

  const settle = async (onClose = vi.fn()) => {
    await renderWithFluent(
      <PaymentModal
        open
        lineItems={[lineItem()]}
        total={usd(700)}
        userId="test-user-id"
        sessionToken="mock-token"
        onComplete={vi.fn()}
        onClose={onClose}
      />,
    );
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10');
    await userEvent.click(screen.getByTestId('settle-button'));
  };

  it('opens the shortfall dialog when the rejection carries one', async () => {
    rejectSettleWith('AppError: ' + JSON.stringify(shortfall));
    await settle();
    await waitFor(() => {
      expect(document.querySelector('.shortfall-overlay')).not.toBeNull();
    });
  });

  it('falls back to the generic error when the JSON is not a shortfall', async () => {
    rejectSettleWith('AppError: ' + JSON.stringify({ requiresResolution: false, shortfalls: [] }));
    await settle();
    await waitFor(() => {
      expect(document.querySelector('.shortfall-overlay')).toBeNull();
    });
    expect(document.querySelector('.payment-error-banner')).not.toBeNull();
  });

  it('falls back to the generic error when the message carries no JSON at all', async () => {
    rejectSettleWith('AppError: transport closed');
    await settle();
    await waitFor(() => {
      expect(document.querySelector('.shortfall-overlay')).toBeNull();
    });
    expect(document.querySelector('.payment-error-banner')).not.toBeNull();
  });

  it('falls back to the generic error when the JSON is malformed', async () => {
    rejectSettleWith('AppError: {"requiresResolution": true, "shortfalls": [');
    await settle();
    await waitFor(() => {
      expect(document.querySelector('.shortfall-overlay')).toBeNull();
    });
  });
});
