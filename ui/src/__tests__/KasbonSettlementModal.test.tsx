import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import customersFtl from '@/locales/customers.ftl?raw';
import KasbonSettlementModal from '@/features/customers/KasbonSettlementModal';
import type { CustomerDto } from '@/api/customers';
import type { Receivable } from '@/api/receivables';
import { formatMoney } from '@/types/domain';
import * as receivablesApi from '@/api/receivables';
import * as hardwareApi from '@/api/hardware';

// The store's configured currency, as <CurrencyProvider> would publish it. A cashier
// screen must never name a currency of its own: this module is read for the ONE case
// where the screen has no money row to take a code from.
const currencyState = vi.hoisted(() => ({ code: 'IDR' }));
// The store's zone, as <WorkspaceProvider> would publish it. Fixed +07:00 so the
// two STORE-EVENT-STAMP tests below can name the wall clock a +07:00 store reads.
const storeTzState = vi.hoisted(() => ({ tz: '+07:00' as string | null }));
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => storeTzState.tz }));
vi.mock('@/contexts/CurrencyContext', () => ({
  useOptionalCurrency: () => ({ currency: currencyState.code, setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
  useCurrency: () => ({ currency: currencyState.code, setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
}));


const dummyCustomer: CustomerDto = {
  id: 'cust-123',
  name: 'Ibu Siti',
  email: 'siti@example.com',
  phone: '08198765432',
  notes: 'Warung Bu Siti',
  created_at: '2026-10-21T00:00:00Z',
  updated_at: '2026-10-21T00:00:00Z',
};

const dummy1: Receivable = {
  id: 'rec-1',
  tenantId: 'tenant-1',
  customerId: 'cust-123',
  saleId: 'sale-1',
  source: 'pos',
  reference: 'SALE-1001',
  amount: { minor_units: 5000000, currency: 'IDR' }, // 50.000
  paid: { minor_units: 1000000, currency: 'IDR' },   // 10.000
  balance: { minor_units: 4000000, currency: 'IDR' },// 40.000
  dueDate: '2026-11-01',
  status: 'partial',
  isOverdue: false,
  note: '',
  createdAt: '2026-10-21T00:00:00Z',
  updatedAt: '2026-10-21T00:00:00Z',
  settledAt: null,
  writtenOffAt: null,
};

const dummy2: Receivable = {
  id: 'rec-2',
  tenantId: 'tenant-1',
  customerId: 'cust-123',
  saleId: 'sale-2',
  source: 'pos',
  reference: 'SALE-1002',
  amount: { minor_units: 3000000, currency: 'IDR' }, // 30.000
  paid: { minor_units: 0, currency: 'IDR' },
  balance: { minor_units: 3000000, currency: 'IDR' },// 30.000
  dueDate: '2026-10-20',
  status: 'open',
  isOverdue: true,
  note: '',
  createdAt: '2026-10-20T00:00:00Z',
  updatedAt: '2026-10-20T00:00:00Z',
  settledAt: null,
  writtenOffAt: null,
};

const dummyReceivables: Receivable[] = [dummy1, dummy2];

describe('KasbonSettlementModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    currencyState.code = 'IDR';
    vi.spyOn(receivablesApi, 'listCustomerReceivablesScoped').mockResolvedValue(dummyReceivables);
    vi.spyOn(receivablesApi, 'recordReceivablePaymentScoped').mockResolvedValue(dummy1);
    vi.spyOn(receivablesApi, 'writeOffReceivableScoped').mockResolvedValue(dummy2);
  });

  it('renders customer name, total owed, and list of receivables', async () => {
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    expect(screen.getByText('Ibu Siti')).toBeInTheDocument();
    expect(screen.getByText('SALE-1001')).toBeInTheDocument();
    expect(screen.getByText('SALE-1002')).toBeInTheDocument();
    expect(screen.getByText('partial')).toBeInTheDocument();
    expect(screen.getByText('open')).toBeInTheDocument();
  });

  // ── The "Total Owed" pill may not add currencies together ────────────────
  //
  // The header summed every open/partial balance and stamped the FIRST row's
  // currency on the result: `receivables[0]?.amount.currency ?? 'IDR'`. A customer
  // whose tab was opened in two currencies (a sale rung in USD beside the store's
  // IDR ones, or an old tab left over from before a currency switch) saw one
  // number that exists in no currency — the class `utils/moneyByCurrency` was
  // written for, and the one the dashboard's category totals already avoid. The
  // rows themselves were always per-currency correct; only the total was not.
  it('reports the amount owed per currency instead of stamping one code on a mixed sum', async () => {
    const usdTab: Receivable = {
      ...dummy2,
      id: 'rec-usd',
      reference: 'SALE-USD',
      amount: { minor_units: 5000, currency: 'USD' },
      paid: { minor_units: 0, currency: 'USD' },
      balance: { minor_units: 5000, currency: 'USD' },
      dueDate: '2026-11-05',
    };
    vi.spyOn(receivablesApi, 'listCustomerReceivablesScoped').mockResolvedValue([usdTab, dummy1]);

    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    const pill = document.querySelector('.kasbon-modal-total-val');
    expect(pill, 'the total pill moved — re-point this test at it').not.toBeNull();
    const text = pill?.textContent ?? '';

    // Each currency's own balance, in its own units.
    expect(text).toContain(formatMoney({ minor_units: 4_000_000, currency: 'IDR' }));
    expect(text).toContain(formatMoney({ minor_units: 5_000, currency: 'USD' }));
    // And NOT the sum of two currencies stamped with the first row's code.
    expect(text).not.toContain(formatMoney({ minor_units: 4_005_000, currency: 'USD' }));
    expect(text).not.toContain(formatMoney({ minor_units: 4_005_000, currency: 'IDR' }));
  });

  it('opens repayment drawer when Pay is clicked, and records payment on submit', async () => {
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    const payBtns = screen.getAllByRole('button', { name: /Pay/i });
    expect(payBtns[0]).toBeDefined();
    fireEvent.click(payBtns[0]!);

    expect(screen.getByText('Record Repayment')).toBeInTheDocument();

    const submitBtn = screen.getByRole('button', { name: /Confirm Payment/i });
    fireEvent.click(submitBtn);

    await waitFor(() => {
      expect(receivablesApi.recordReceivablePaymentScoped).toHaveBeenCalledWith(
        'mock-token',
        expect.objectContaining({
          receivableId: 'rec-1',
          method: 'cash',
        }),
      );
    });
  });

  it('reads a grouped IDR amount as thousands, not as a decimal', async () => {
    // KASBON-AMOUNT-GROUPING-01: the settlement field is typed by an operator reading a
    // written-down debt ("30.000" for thirty thousand rupiah, a partial repayment of the
    // 3_000_000-unit balance). `parseFloat('30.000')` is THIRTY — the grouping dot is read as
    // a decimal point — and the modal accepted it because 30 minor units is below the balance.
    // The customer is then recorded as having repaid Rp 30 against a Rp 30.000 payment.
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    // The second receivable (SALE-1002) is open with a 3_000_000-unit balance.
    fireEvent.click(screen.getAllByRole('button', { name: /Pay/i })[1]!);
    const amountInput = document.querySelector('input#kasbon-pay-amount') as HTMLInputElement | null;
    if (!amountInput) throw new Error('amount field not found');
    fireEvent.change(amountInput, { target: { value: '30.000' } });

    fireEvent.click(screen.getByRole('button', { name: /Confirm Payment/i }));

    await waitFor(() => {
      expect(receivablesApi.recordReceivablePaymentScoped).toHaveBeenCalledWith(
        'mock-token',
        expect.objectContaining({
          receivableId: 'rec-2',
          amount: expect.objectContaining({ minor_units: 30_000 }),
        }),
      );
    });
  });

  it('accepts a multi-dot grouped amount, which a number input cannot hold', async () => {
    // KASBON-AMOUNT-GROUPING-01 (second half): the field must be able to RECEIVE the
    // grouped form. `<input type="number">` rejects "3.000.000" outright — the value
    // stays empty, so the parser fix could never be exercised by an operator typing the
    // amount they read on the debt slip.
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    // SALE-1002 is open with a 3_000_000-unit balance; type it the way it is written down.
    fireEvent.click(screen.getAllByRole('button', { name: /Pay/i })[1]!);
    const amountInput = document.querySelector('input#kasbon-pay-amount') as HTMLInputElement | null;
    if (!amountInput) throw new Error('amount field not found');
    expect(amountInput.type).not.toBe('number');
    fireEvent.change(amountInput, { target: { value: '3.000.000' } });
    expect(amountInput.value).toBe('3.000.000');

    fireEvent.click(screen.getByRole('button', { name: /Confirm Payment/i }));

    await waitFor(() => {
      expect(receivablesApi.recordReceivablePaymentScoped).toHaveBeenCalledWith(
        'mock-token',
        expect.objectContaining({
          receivableId: 'rec-2',
          amount: expect.objectContaining({ minor_units: 3_000_000 }),
        }),
      );
    });
  });

  it('records a repayment once for a double click while the first is in flight', async () => {
    // THE MONEY CASE. `record_receivable_payment` reads the balance before opening its
    // transaction (receivables.rs:242-289) and CASes on STATUS, which stays 'partial' after
    // a partial payment. So a second call with a PARTIAL amount passes the overpayment
    // check, inserts a SECOND receivable_payments row, and overwrites paid_minor with a
    // stale sum: the customer reads as having paid twice, with no error shown. The default
    // amount is the full balance, where the CAS refuses the replay and reports "Failed to
    // record repayment" over a payment that landed. Either way the second call must not be
    // sent. This case sets a PARTIAL amount, the silent arm.
    let releasePayment: ((v: unknown) => void) | undefined;
    vi.spyOn(receivablesApi, 'recordReceivablePaymentScoped').mockImplementation(
      () => new Promise((resolve) => { releasePayment = resolve; }) as never,
    );

    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    fireEvent.click(screen.getAllByRole('button', { name: /Pay/i })[0]!);
    const amountInput = document.querySelector('input#kasbon-pay-amount') as HTMLInputElement | null;
    if (!amountInput) throw new Error('amount field not found');
    fireEvent.change(amountInput, { target: { value: '10000' } });

    const submitBtn = screen.getByRole('button', { name: /Confirm Payment/i });
    // fireEvent, not userEvent: userEvent awaits its own act(), which flushes the pending
    // chain so the first payment would have settled and the clicks would never overlap.
    // The disabled flag React set is dropped for the second click so the atomic guard is
    // what is measured, not the DOM.
    await act(async () => {
      fireEvent.click(submitBtn);
      submitBtn.removeAttribute('disabled');
      fireEvent.click(submitBtn);
    });

    expect(
      (receivablesApi.recordReceivablePaymentScoped as unknown as { mock: { calls: unknown[] } }).mock.calls.length,
      'a double click on Confirm Payment sent the repayment twice; a partial amount is ' +
        'ACCEPTED by the backend both times, so the customer is recorded as paying twice',
    ).toBe(1);

    releasePayment?.(dummy1);
  });

  it('calls writeOffReceivableScoped when Write Off is clicked and confirmed', async () => {
    // This used to mock window.confirm and click once. The confirmation is now a
    // ConfirmDialog, so the test drives the real two-step flow: the row button
    // only OPENS the dialog, and the write-off fires from the dialog's confirm.
    // That is stronger than the old assertion — it proves the destructive call
    // cannot happen without the operator confirming.

    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    const writeOffBtns = screen.getAllByRole('button', { name: /Write Off/i });
    expect(writeOffBtns[0]).toBeDefined();
    fireEvent.click(writeOffBtns[0]!);

    // Opening the dialog must not write anything off on its own.
    expect(receivablesApi.writeOffReceivableScoped).not.toHaveBeenCalled();

    const confirmBtn = await screen.findByTestId('confirm-dialog-confirm');
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(receivablesApi.writeOffReceivableScoped).toHaveBeenCalledWith('mock-token', 'rec-1');
    });
  });

  it('calls printKasbonSettlementSlipScoped when print checkbox is enabled on submit', async () => {
    const printSpy = vi.spyOn(hardwareApi, 'printKasbonSettlementSlipScoped').mockResolvedValue({ printed: true });
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    const payBtns = screen.getAllByRole('button', { name: /Pay/i });
    fireEvent.click(payBtns[0]!);

    expect(screen.getByLabelText(/Print Receipt/i)).toBeChecked();

    const submitBtn = screen.getByRole('button', { name: /Confirm Payment/i });
    fireEvent.click(submitBtn);

    await waitFor(() => {
      expect(printSpy).toHaveBeenCalledWith(
        'mock-token',
        expect.objectContaining({
          customerName: 'Ibu Siti',
          paymentMethod: 'cash',
        }),
      );
    });
  });

  // ── An empty tab names the STORE's currency, not a hardcoded one ─────────
  //
  // The header's empty branch was `formatMoney({ minor_units: 0, currency: 'IDR' })`,
  // so a USD store's customer with no open receivables read 'Total Owed: Rp 0' while
  // every other branch of the same pill was per-currency (and the rows below it were
  // priced in the store's money). A zero still has a currency, and it is the store's.
  it('names the store currency on an empty total instead of a hardcoded rupiah', async () => {
    currencyState.code = 'USD';
    vi.spyOn(receivablesApi, 'listCustomerReceivablesScoped').mockResolvedValue([]);
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    const pill = document.querySelector('.kasbon-modal-total-val');
    expect(pill, 'the total pill moved — re-point this test at it').not.toBeNull();
    await waitFor(() => {
      expect(pill?.textContent).toBe(formatMoney({ minor_units: 0, currency: 'USD' }));
    });
    expect(pill?.textContent).not.toContain(formatMoney({ minor_units: 0, currency: 'IDR' }));
  });

  // ── STORE-EVENT-STAMP-DEVICE-ZONE-01, the two sites this file owned ──────
  //
  // The settlement slip is a document of record and the receivables table lists when
  // the debt was taken; both printed a bare `new Date().toLocaleString()`, which reads
  // the DEVICE zone. A +07:00 store printing from a UTC tablet dated the slip seven
  // hours early (and the wrong DAY across midnight), and the table's day came from the
  // host calendar. The assertions below pin the STORE clock, so they fail on a UTC host
  // against the old code and pass under every host zone.
  it('stamps the printed settlement slip on the store clock, not the machine clock', async () => {
    storeTzState.tz = '+07:00';
    // Only the clock the slip reads is pinned; real timers keep act() and waitFor()
    // behaving, so the modal's own async loads still resolve normally.
    const nowSpy = vi.spyOn(Date, 'now').mockReturnValue(Date.parse('2026-07-07T10:00:00.000Z')); // 17:00 in the store
    const printSpy = vi.spyOn(hardwareApi, 'printKasbonSettlementSlipScoped').mockResolvedValue({ printed: true });
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    try {
      await renderInAct(wrapped);

      fireEvent.click(screen.getAllByRole('button', { name: /Pay/i })[0]!);
      fireEvent.click(screen.getByRole('button', { name: /Confirm Payment/i }));

      await waitFor(() => {
        expect(printSpy).toHaveBeenCalledWith(
          'mock-token',
          expect.objectContaining({ date: expect.stringContaining('5:00:00 PM') }),
        );
      });
    } finally {
      nowSpy.mockRestore();
    }
  });

  it('prints the receivables table day on the store calendar', async () => {
    storeTzState.tz = '+07:00';
    // 20:00Z on 07-05 is 03:00 on 07-06 in the store: the device in UTC would print
    // "Jul 5" while every other store-day surface prints "Jul 6".
    vi.spyOn(receivablesApi, 'listCustomerReceivablesScoped').mockResolvedValue([
      { ...dummy1, id: 'rec-cross', createdAt: '2026-07-05T20:00:00.000Z' },
    ]);
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal
          customer={dummyCustomer}
          sessionToken="mock-token"
          onClose={vi.fn()}
        />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);

    await waitFor(() => {
      expect(screen.getByText('Jul 6, 2026')).toBeInTheDocument();
    });
  });
});

describe('KasbonSettlementModal — a refused repayment says why', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    currencyState.code = 'IDR';
    vi.spyOn(receivablesApi, 'listCustomerReceivablesScoped').mockResolvedValue(dummyReceivables);
    vi.spyOn(receivablesApi, 'recordReceivablePaymentScoped').mockResolvedValue(dummy1);
  });

  async function openFirstPayDrawer() {
    const wrapped = withFluent(
      <ToastProvider>
        <KasbonSettlementModal customer={dummyCustomer} sessionToken="mock-token" onClose={vi.fn()} />
      </ToastProvider>,
      customersFtl,
    );
    await renderInAct(wrapped);
    fireEvent.click(screen.getAllByRole('button', { name: /Pay/i })[0]!);
    const amountInput = document.querySelector('input#kasbon-pay-amount') as HTMLInputElement | null;
    if (!amountInput) throw new Error('amount field not found');
    return amountInput;
  }

  it('names the balance ceiling instead of silently ignoring an over-payment', async () => {
    // KASBON-OVERPAY-SILENT-REFUSAL-01. The drawer prefilled the 40.000 balance of
    // rec-1; typing 50.000 and pressing Confirm Payment returned from the handler with
    // no message, no IPC call and an enabled button, so the cashier could not tell the
    // refusal from a hung app.
    // rec-1's balance is 4_000_000 minor units (Rp 4.000.000), so 5.000.000 is over it.
    const amountInput = await openFirstPayDrawer();
    fireEvent.change(amountInput, { target: { value: '5.000.000' } });
    fireEvent.click(screen.getByRole('button', { name: /Confirm Payment/i }));

    await waitFor(() => {
      // By id, not by role: a success toast from an earlier test in this file also
      // carries role="alert" while the drawer stays mounted.
      const message = document.getElementById('kasbon-pay-error');
      expect(message).not.toBeNull();
      // The figure the ceiling is about, formatted for the operator.
      expect(message!.textContent).toMatch(/4[.,]000[.,]000/);
    });
    expect(receivablesApi.recordReceivablePaymentScoped).not.toHaveBeenCalled();
    expect(amountInput.getAttribute('aria-invalid')).toBe('true');
  });

  it('names an unreadable amount instead of silently doing nothing', async () => {
    const amountInput = await openFirstPayDrawer();
    fireEvent.change(amountInput, { target: { value: 'abc' } });
    // The form's required/pattern attributes are not the only contract: an
    // unreadable value must be explained, not left to a refused submit.
    fireEvent.click(screen.getByRole('button', { name: /Confirm Payment/i }));

    await waitFor(() => {
      const message = document.getElementById('kasbon-pay-error');
      expect(message).not.toBeNull();
      expect(message!.textContent).toMatch(/amount/i);
    });
    expect(receivablesApi.recordReceivablePaymentScoped).not.toHaveBeenCalled();
    expect(amountInput.getAttribute('aria-invalid')).toBe('true');
  });
});
