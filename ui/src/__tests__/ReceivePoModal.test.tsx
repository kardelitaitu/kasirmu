import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import purchasingFtl from '@/locales/purchasing.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import * as purchasingApi from '@/api/purchasing';
import * as payablesApi from '@/api/payables';
import ReceivePoModal from '@/features/purchasing/ReceivePoModal';

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

// The store's REP-03 offset, pinned so the default-date cases below do not depend on
// where the test host sits.
const storeTz = vi.hoisted(() => ({ value: '+07:00' as string | null }));
vi.mock('@/hooks/useStoreTimezone', () => ({
  useStoreTimezone: () => storeTz.value,
}));

// Which shell is rendering. create_payable_scoped is desktop-only (its command module
// exists in apps/desktop-tauri only, and scripts/ipc-parity-allowlist.json lists it under
// the tablet section), so the tablet build was offering an On-Account term whose debt it
// could never record: the receipt landed, the payable was skipped, and the modal reported
// success. These cases pin the term to the shell that can honour it.
const shell = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  getShellKind: () => (shell.tablet ? 'tablet' : 'desktop'),
  setShellKind: vi.fn(),
}));

const samplePo: purchasingApi.PurchaseOrderDto = {
  id: 'po-101',
  po_number: 'PO-2026-101',
  supplier_id: 'sup-1',
  supplier_name: 'PT Kopi Nusantara',
  status: 'approved',
  order_date: '2026-10-21',
  expected_date: '2026-10-25',
  received_date: null,
  subtotal_minor: 5000000,
  tax_minor: 0,
  total_minor: 5000000,
  notes: 'Kopi Arabika 50kg',
  created_by: 'owner-1',
  created_at: '2026-10-21T00:00:00Z',
  updated_at: '2026-10-21T00:00:00Z',
  lines: [],
};

describe('ReceivePoModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    shell.tablet = false;
    vi.spyOn(purchasingApi, 'receivePurchaseOrderScoped').mockResolvedValue(samplePo);
    vi.spyOn(payablesApi, 'createPayableScoped').mockResolvedValue({
      id: 'pay-1',
      tenantId: 'default',
      supplierId: 'sup-1',
      poId: 'po-101',
      source: 'po_receive',
      reference: 'INV-999',
      amount: { minor_units: 5000000, currency: 'IDR' },
      paid: { minor_units: 0, currency: 'IDR' },
      balance: { minor_units: 5000000, currency: 'IDR' },
      dueDate: '2026-11-20',
      status: 'open',
      isOverdue: false,
      note: '',
      createdAt: '2026-10-21T00:00:00Z',
      updatedAt: '2026-10-21T00:00:00Z',
      settledAt: null,
      writtenOffAt: null,
    });
  });

  it('renders PO number, supplier, total amount and default cash option', async () => {
    await renderWithFluent(
      <ReceivePoModal
        po={samplePo}
        sessionToken="tok-test"
        onClose={vi.fn()}
        onReceived={vi.fn()}
      />,
      purchasingFtl,
      sharedFtl,
    );

    expect(screen.getByText('PO-2026-101')).toBeInTheDocument();
    expect(screen.getByText('PT Kopi Nusantara')).toBeInTheDocument();
    expect(screen.getByText(/Cash \(Paid Now\)/i)).toBeInTheDocument();
    expect(screen.getByText(/On Account \(Beli Tempo\)/i)).toBeInTheDocument();
  });

  it('submits cash receipt without creating a payable when Cash is chosen', async () => {
    const onReceived = vi.fn();
    const onClose = vi.fn();

    await renderWithFluent(
      <ReceivePoModal
        po={samplePo}
        sessionToken="tok-test"
        onClose={onClose}
        onReceived={onReceived}
      />,
      purchasingFtl,
      sharedFtl,
    );

    const confirmBtn = screen.getByRole('button', { name: /Confirm Receipt/i });
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(purchasingApi.receivePurchaseOrderScoped).toHaveBeenCalledWith('tok-test', 'po-101');
      expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();
      expect(onReceived).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    });
  });

  it('calls createPayableScoped when On Account (Beli Tempo) is selected and submitted', async () => {
    const onReceived = vi.fn();
    const onClose = vi.fn();

    await renderWithFluent(
      <ReceivePoModal
        po={samplePo}
        sessionToken="tok-test"
        onClose={onClose}
        onReceived={onReceived}
      />,
      purchasingFtl,
      sharedFtl,
    );

    // Select On Account
    const onAccountCard = screen.getByRole('radio', { name: /On Account \(Beli Tempo\)/i });
    fireEvent.click(onAccountCard);

    // Enter Invoice Ref
    const invoiceInput = screen.getByPlaceholderText(/e\.g\. INV-2026-001/i);
    fireEvent.change(invoiceInput, { target: { value: 'INV-KOPI-99' } });

    const confirmBtn = screen.getByRole('button', { name: /Confirm Receipt/i });
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(purchasingApi.receivePurchaseOrderScoped).toHaveBeenCalledWith('tok-test', 'po-101');
      expect(payablesApi.createPayableScoped).toHaveBeenCalledWith(
        'tok-test',
        expect.objectContaining({
          supplierId: 'sup-1',
          poId: 'po-101',
          source: 'po_receive',
          reference: 'INV-KOPI-99',
        }),
      );
      expect(onReceived).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    });
  });

  it('receives and books the payable once when Confirm Receipt is double-tapped', async () => {
    // The replay is refused by the backend (only an 'approved' PO is receivable) and
    // lands in the catch as po-error-receive — an error over a receipt that worked.
    // Worse on the On-Account path: the first call already created the payable, so the
    // operator is told the receipt failed while a supplier debt exists.
    await renderWithFluent(
      <ReceivePoModal
        po={samplePo}
        sessionToken="tok-test"
        onClose={vi.fn()}
        onReceived={vi.fn()}
      />,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getByRole('radio', { name: /On Account \(Beli Tempo\)/i }));

    const confirmBtn = screen.getByRole('button', { name: /Confirm Receipt/i });
    await act(async () => {
      fireEvent.click(confirmBtn);
      fireEvent.click(confirmBtn);
    });

    await waitFor(() => {
      expect(purchasingApi.receivePurchaseOrderScoped).toHaveBeenCalledTimes(1);
      expect(payablesApi.createPayableScoped).toHaveBeenCalledTimes(1);
    });
  });

  it('refuses On Account on a zero-total order instead of moving stock for a debt it cannot record', async () => {
    // PO-RECEIVE-PAYABLE-UNATOMIC-01. The receipt used to land first and the payable
    // second; `createPayableScoped` refuses `<= 0`, so a zero-total On-Account order
    // moved the stock, lost the debt, and told the operator the receipt had failed.
    // Both writes are unrepeatable (the status gate blocks a second receive), so the
    // only safe moment to refuse is BEFORE the first one.
    const onReceived = vi.fn();

    await renderWithFluent(
      <ReceivePoModal
        po={{ ...samplePo, subtotal_minor: 0, total_minor: 0 }}
        sessionToken="tok-test"
        onClose={vi.fn()}
        onReceived={onReceived}
      />,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getByRole('radio', { name: /On Account/i }));
    fireEvent.click(screen.getByRole('button', { name: /Confirm Receipt/i }));

    await waitFor(() =>
      expect(screen.getByText(/nothing to owe/i)).toBeInTheDocument(),
    );
    expect(purchasingApi.receivePurchaseOrderScoped).not.toHaveBeenCalled();
    expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();
    expect(onReceived).not.toHaveBeenCalled();
  });

  // PURCHASING-DUE-DATE-DEVICE-CLOCK-01. The default due date was built by adding 30
  // LOCAL days to `new Date()` and then reading the UTC day (`toISOString().split('T')[0]`),
  // so for any store that is not on UTC it named a different day than the store's own
  // calendar — the REP-03 anchor every report surface already uses.
  it("defaults the due date to the STORE's day plus thirty, not the UTC day", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // 2026-12-23T23:00Z is 2026-12-24 06:00 in a +07:00 store, so the store has already
    // crossed midnight while UTC has not.
    vi.setSystemTime(new Date('2026-12-23T23:00:00Z'));
    try {
      const { container } = await renderWithFluent(
        <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={vi.fn()} />,
        purchasingFtl,
        sharedFtl,
      );
      fireEvent.click(screen.getByRole('radio', { name: /On Account/i }));
      const due = container.querySelector('input[type="date"]') as HTMLInputElement | null;
      expect(due).not.toBeNull();
      expect(due!.value).toBe('2027-01-23');
    } finally {
      vi.useRealTimers();
    }
  });

  it("defaults the due date to the store's day west of UTC too", async () => {
    storeTz.value = '-05:00';
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // 2026-12-24T02:00Z is still 2026-12-23 (21:00) for a -05:00 store.
    vi.setSystemTime(new Date('2026-12-24T02:00:00Z'));
    try {
      const { container } = await renderWithFluent(
        <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={vi.fn()} />,
        purchasingFtl,
        sharedFtl,
      );
      fireEvent.click(screen.getByRole('radio', { name: /On Account/i }));
      const due = container.querySelector('input[type="date"]') as HTMLInputElement | null;
      expect(due).not.toBeNull();
      expect(due!.value).toBe('2027-01-22');
    } finally {
      vi.useRealTimers();
      storeTz.value = '+07:00';
    }
  });

  // VENDOR-BILLS-TABLET-WRITE-01 was the screen; this is its modal sibling. The tablet
  // build has no payables command, so an On-Account receipt there recorded the stock and
  // dropped the supplier debt, then closed the modal with a success the operator read as
  // 'both done'. Withdrawing the term is the fix that needs no transaction: the only term
  // the shell can honour is Cash, and the note says where the debt can be recorded.
  it('does not offer the tablet a supplier-debt term it cannot record', async () => {
    shell.tablet = true;
    await renderWithFluent(
      <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={vi.fn()} />,
      purchasingFtl,
      sharedFtl,
    );

    expect(screen.queryByRole('radio', { name: /On Account \(Beli Tempo\)/i })).toBeNull();
    expect(screen.getByTestId('receive-po-tablet-on-account-unavailable')).toHaveTextContent(
      /desktop/i,
    );
    // The fields that only exist to describe the missing payable must go with it.
    expect(screen.queryByText(/Payment Due Date/i)).toBeNull();
  });

  it('still receives on the tablet, as cash, and books no payable', async () => {
    shell.tablet = true;
    const onReceived = vi.fn();
    await renderWithFluent(
      <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={onReceived} />,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getByRole('button', { name: /Confirm Receipt/i }));

    await waitFor(() => {
      expect(purchasingApi.receivePurchaseOrderScoped).toHaveBeenCalledWith('tok-test', 'po-101');
      expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();
      expect(onReceived).toHaveBeenCalled();
    });
  });

  it('keeps the On-Account term on the desktop, where the payable can be recorded', async () => {
    await renderWithFluent(
      <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={vi.fn()} />,
      purchasingFtl,
      sharedFtl,
    );

    expect(screen.getByRole('radio', { name: /On Account \(Beli Tempo\)/i })).toBeInTheDocument();
    expect(screen.queryByTestId('receive-po-tablet-on-account-unavailable')).toBeNull();
  });
// ── Handler arms the earlier cases left untouched ─────────────────────────
  //
  // The two term cards are divs with role="radio" and handlers of their own: a click and
  // a keydown each. The earlier cases only ever CLICKED On Account and never touched the
  // Cash card, so the cash onClick (:168) and BOTH onKeyDown arrows (:173, :192) sat
  // unexecuted. The three On-Account fields likewise had no case driving their onChange
  // (:254 due date, :269 note), and a refused receipt had no case at all (:112).

  it('reports a refused receipt in the modal and keeps it open', async () => {
    vi.mocked(purchasingApi.receivePurchaseOrderScoped).mockRejectedValueOnce(
      new Error('po is not approved'),
    );
    const onReceived = vi.fn();
    const onClose = vi.fn();

    await renderWithFluent(
      <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={onClose} onReceived={onReceived} />,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getByRole('button', { name: /Confirm Receipt/i }));

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent(/could not receive|failed to receive/i),
    );
    // Nothing may be announced to the host as received, and the modal stays for a retry.
    expect(onReceived).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('switches back to Cash by clicking the card and by keyboard on both cards', async () => {
    await renderWithFluent(
      <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={vi.fn()} />,
      purchasingFtl,
      sharedFtl,
    );

    const cash = screen.getByRole('radio', { name: /Cash \(Paid Now\)/i });
    const onAccount = screen.getByRole('radio', { name: /On Account \(Beli Tempo\)/i });
    expect(cash).toHaveAttribute('aria-checked', 'true');

    // Keyboard: Space on On Account selects it (the arrow at :192).
    fireEvent.keyDown(onAccount, { key: ' ' });
    expect(onAccount).toHaveAttribute('aria-checked', 'true');
    expect(cash).toHaveAttribute('aria-checked', 'false');

    // Click back to Cash (the onClick at :168).
    fireEvent.click(cash);
    expect(cash).toHaveAttribute('aria-checked', 'true');

    // Keyboard: Enter on On Account selects it, then Space on Cash returns (the arrow at :173).
    fireEvent.keyDown(onAccount, { key: 'Enter' });
    expect(onAccount).toHaveAttribute('aria-checked', 'true');
    fireEvent.keyDown(cash, { key: 'Enter' });
    expect(cash).toHaveAttribute('aria-checked', 'true');

    // Any other key is inert — the term must not change under a stray keystroke.
    fireEvent.keyDown(onAccount, { key: 'a' });
    expect(cash).toHaveAttribute('aria-checked', 'true');
  });

  it('sends the edited due date and note on the payable, trimmed', async () => {
    await renderWithFluent(
      <ReceivePoModal po={samplePo} sessionToken="tok-test" onClose={vi.fn()} onReceived={vi.fn()} />,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getByRole('radio', { name: /On Account/i }));

    const due = document.querySelector('input[type="date"]') as HTMLInputElement;
    fireEvent.change(due, { target: { value: '2027-02-28' } });
    expect(due.value).toBe('2027-02-28');

    const note = screen.getByPlaceholderText(/optional remarks/i);
    fireEvent.change(note, { target: { value: '  driver took 2 crates back  ' } });

    fireEvent.click(screen.getByRole('button', { name: /Confirm Receipt/i }));

    await waitFor(() => expect(payablesApi.createPayableScoped).toHaveBeenCalledTimes(1));
    const payload = vi.mocked(payablesApi.createPayableScoped).mock.calls[0]![1];
    expect(payload).toMatchObject({
      dueDate: '2027-02-28',
      note: 'driver took 2 crates back',
      amount: { minor_units: 5000000, currency: 'IDR' },
    });
    // The invoice ref was left blank, so the key must be absent rather than empty.
    expect(payload).not.toHaveProperty('reference');
  });
});
