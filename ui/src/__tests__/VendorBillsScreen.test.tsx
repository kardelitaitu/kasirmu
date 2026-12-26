import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluentLocale } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import purchasingFtl from '@/locales/purchasing.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import purchasingIdFtl from '@/locales/purchasing.id.ftl?raw';
import sharedIdFtl from '@/locales/shared.id.ftl?raw';
import * as payablesApi from '@/api/payables';
import * as purchasingApi from '@/api/purchasing';
import VendorBillsScreen from '@/features/purchasing/VendorBillsScreen';

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-test', activeInstance: null }),
}));

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

// The store's REP-03 offset, pinned so the default-date case does not depend on the host.
vi.mock('@/hooks/useStoreTimezone', () => ({
  useStoreTimezone: () => '+07:00',
}));

// The shell is a module-level fact, not React state (utils/shellKind.ts), so it is
// mocked here as a mutable flag: the desktop cases leave it false and the tablet
// case flips it for the length of one test.
const shell = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  getShellKind: () => (shell.tablet ? 'tablet' : 'desktop'),
  setShellKind: vi.fn(),
}));

const sampleSuppliers: purchasingApi.SupplierDto[] = [
  {
    id: 'sup-1',
    code: 'SUP-001',
    name: 'PT Kopi Nusantara',
    contact_person: 'Budi',
    phone: '0812345678',
    email: 'budi@kopi.co.id',
    address: 'Bandung',
    tax_id: '12.345.678.9-012.000',
    payment_terms: 'net30',
    notes: '',
    status: 'active',
    created_at: '2026-10-21T00:00:00Z',
    updated_at: '2026-10-21T00:00:00Z',
  },
];

const samplePayable1: payablesApi.PayableDto = {
  id: 'pay-1',
  tenantId: 'default',
  supplierId: 'sup-1',
  poId: 'po-101',
  source: 'po_receive',
  reference: 'INV-101',
  amount: { minor_units: 3000000, currency: 'IDR' },
  paid: { minor_units: 1000000, currency: 'IDR' },
  balance: { minor_units: 2000000, currency: 'IDR' },
  dueDate: '2026-11-15',
  status: 'partial',
  isOverdue: false,
  note: '',
  createdAt: '2026-10-21T00:00:00Z',
  updatedAt: '2026-10-21T00:00:00Z',
  settledAt: null,
  writtenOffAt: null,
};

const samplePayable2: payablesApi.PayableDto = {
  id: 'pay-2',
  tenantId: 'default',
  supplierId: 'sup-1',
  poId: null,
  source: 'manual',
  reference: 'INV-102',
  amount: { minor_units: 1500000, currency: 'IDR' },
  paid: { minor_units: 0, currency: 'IDR' },
  balance: { minor_units: 1500000, currency: 'IDR' },
  dueDate: '2026-10-10',
  status: 'open',
  isOverdue: true,
  note: 'Overdue milk supply',
  createdAt: '2026-10-21T00:00:00Z',
  updatedAt: '2026-10-21T00:00:00Z',
  settledAt: null,
  writtenOffAt: null,
};

describe('VendorBillsScreen', () => {
  beforeEach(() => {
    shell.tablet = false;
    vi.clearAllMocks();
    vi.spyOn(purchasingApi, 'listSuppliers').mockResolvedValue(sampleSuppliers);
    vi.spyOn(payablesApi, 'listPayablesScoped').mockResolvedValue([samplePayable1, samplePayable2]);
    vi.spyOn(payablesApi, 'recordPayablePaymentScoped').mockResolvedValue(samplePayable1);
    vi.spyOn(payablesApi, 'writeOffPayableScoped').mockResolvedValue(samplePayable2);
    vi.spyOn(payablesApi, 'createPayableScoped').mockResolvedValue(samplePayable1);
  });

  it('renders stats, table with bills, and overdue badges', async () => {
    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    expect(screen.getByText('Vendor Bills (Hutang Supplier)')).toBeInTheDocument();
    expect(screen.getByText('INV-101')).toBeInTheDocument();
    expect(screen.getByText('INV-102')).toBeInTheDocument();
    expect(screen.getAllByText('PT Kopi Nusantara')[0]).toBeInTheDocument();
    expect(screen.getByText('OVERDUE')).toBeInTheDocument();
  });

  // ── The outstanding total may not add currencies together ────────────────
  //
  // The stat card summed every open/partial balance and stamped the STORE's
  // currency on the result ({currency} {formatMinor(total, currency)} at
  // VendorBillsScreen.tsx:299), so a USD supplier bill beside the store's IDR
  // ones produced one number that exists in no currency. Rows below the stat are
  // per-currency correct; only the headline was not.
  it('reports the outstanding debt per currency instead of adding codes together', async () => {
    const usdBill: payablesApi.PayableDto = {
      ...samplePayable2,
      id: 'pay-usd',
      reference: 'INV-USD',
      amount: { minor_units: 5000, currency: 'USD' },
      paid: { minor_units: 0, currency: 'USD' },
      balance: { minor_units: 5000, currency: 'USD' },
    };
    vi.spyOn(payablesApi, 'listPayablesScoped').mockResolvedValue([samplePayable1, usdBill]);

    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    const stat = document.querySelectorAll('.vendor-bill-stat-val')[0];
    expect(stat, 'the outstanding stat card moved — re-point this test').toBeTruthy();
    const text = stat?.textContent ?? '';
    // formatMinor groups with the HOST locale (toLocaleString(undefined, …)), which is
    // a separate display quirk; match either grouping so the case is about the CODE.
    expect(text).toMatch(/IDR 2[.,]000[.,]000/);
    expect(text).toContain('USD 50.00');
    // Two currencies summed and stamped with the store's code.
    expect(text).not.toContain('IDR 2.005.000');
  });

  it('records payment when Pay button is clicked and confirmed', async () => {
    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    const payBtns = screen.getAllByRole('button', { name: /Pay/i });
    expect(payBtns[0]).toBeDefined();
    fireEvent.click(payBtns[0]!);

    expect(screen.getByText('Record Vendor Payment')).toBeInTheDocument();

    const confirmBtn = screen.getByRole('button', { name: /Disburse Payment/i });
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(payablesApi.recordPayablePaymentScoped).toHaveBeenCalledWith(
        'tok-test',
        expect.objectContaining({
          payableId: 'pay-1',
          method: 'cash',
        }),
      );
    });
  });

  it('writes off debt when Write Off button is clicked and confirmed', async () => {
    // The confirmation is a ConfirmDialog, not window.confirm, so this drives the
    // real two-step flow and asserts that clicking the row button alone writes
    // nothing off — the destructive call needs the dialog's confirm.

    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    const writeOffBtns = screen.getAllByRole('button', { name: /Write Off/i });
    expect(writeOffBtns[0]).toBeDefined();
    fireEvent.click(writeOffBtns[0]!);

    expect(payablesApi.writeOffPayableScoped).not.toHaveBeenCalled();

    const confirmBtn = await screen.findByTestId('confirm-dialog-confirm');
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(payablesApi.writeOffPayableScoped).toHaveBeenCalledWith('tok-test', 'pay-1');
    });
  });

  it('creates manual bill when Add Vendor Bill modal is submitted', async () => {
    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    const addBtn = screen.getByRole('button', { name: /\+ Add Vendor Bill/i });
    fireEvent.click(addBtn);

    expect(screen.getByText('Add Vendor Bill')).toBeInTheDocument();

    const supplierSelect = screen.getByLabelText(/Supplier \*/i);
    fireEvent.change(supplierSelect, { target: { value: 'sup-1' } });

    const refInput = screen.getByPlaceholderText(/e\.g\. INV-9981/i);
    fireEvent.change(refInput, { target: { value: 'INV-NEW-99' } });

    const amountInput = screen.getByLabelText(/Bill Amount/i);
    fireEvent.change(amountInput, { target: { value: '2500000' } });

    const saveBtn = screen.getByRole('button', { name: /Save Bill/i });
    fireEvent.click(saveBtn);

    await waitFor(() => {
      expect(payablesApi.createPayableScoped).toHaveBeenCalledWith(
        'tok-test',
        expect.objectContaining({
          supplierId: 'sup-1',
          source: 'manual',
          reference: 'INV-NEW-99',
          amount: { minor_units: 2500000, currency: 'IDR' },
        }),
      );
    });
  });

  // VENDOR-BILLS-TABLET-WRITE-01. Payables is a desktop-only command module:
  // apps/mobile-tauri registers none of the five names (the tablet section of
  // scripts/ipc-parity-allowlist.json lists create_payable_scoped,
  // list_payables_scoped, record_payable_payment_scoped, write_off_payable_scoped
  // and get_ap_aging_report_scoped). This screen is nevertheless registered on
  // every shell (features/index.ts:141 <- main.mobile.tsx:16) with no shell gate,
  // so on a tablet the operator reached the header's "+ Add Vendor Bill", filled
  // the form, and handleCreateBill skipped the IPC under `if (!isTabletShell())`
  // (VendorBillsScreen.tsx:208) and then toasted "Vendor bill recorded
  // successfully" (:218) and closed the modal. Nothing was written: the bill the
  // operator just entered does not exist and no error ever mentions it. The same
  // shape sits on the payment and write-off handlers (:155, :180); those two are
  // unreachable only because the list above them never loads on the tablet.
  describe('on the tablet shell', () => {
    it('withdraws the screen rather than offer a bill it cannot create', async () => {
      shell.tablet = true;
      await renderWithFluent(
        <ToastProvider>
          <VendorBillsScreen />
        </ToastProvider>,
        purchasingFtl,
        sharedFtl,
      );

      expect(screen.getByTestId('vendor-bills-tablet-unavailable')).toBeInTheDocument();
      // No authoring affordance: the command behind it does not exist here.
      expect(screen.queryByRole('button', { name: /Add Vendor Bill/i })).toBeNull();
      expect(screen.queryByRole('button', { name: /Save Bill/i })).toBeNull();
      expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();
    });

    it('never reports a recorded bill, even if the old affordance is driven', async () => {
      shell.tablet = true;
      await renderWithFluent(
        <ToastProvider>
          <VendorBillsScreen />
        </ToastProvider>,
        purchasingFtl,
        sharedFtl,
      );

      // Before the withdrawal the create path was reachable and lied. Step through
      // it if it is still there, so this assertion measures the lie itself and not
      // the shape of the fix.
      const addBtn = screen.queryByRole('button', { name: /Add Vendor Bill/i });
      if (addBtn) {
        fireEvent.click(addBtn);
        fireEvent.change(screen.getByLabelText(/Supplier \*/i), { target: { value: 'sup-1' } });
        fireEvent.change(screen.getByLabelText(/Bill Amount/i), { target: { value: '2500000' } });
        fireEvent.click(screen.getByRole('button', { name: /Save Bill/i }));
        await waitFor(() => {
          expect(screen.queryByText('Vendor bill recorded successfully')).toBeNull();
        });
      }

      expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();
      expect(screen.queryByText('Vendor bill recorded successfully')).toBeNull();
    });
  });

  // The vendor-bill form lives beside PurchaseOrderForm and labels the same
  // select with the same `po-form-supplier-label`. PurchaseOrderForm renders
  // its empty option with `l10n.getString('po-form-supplier-select')`
  // (PurchaseOrderForm.tsx:222) — a key both bundles ship
  // (purchasing.ftl:26 "-- Select --", purchasing.id.ftl:26 "-- Pilih --").
  // This form hardcoded "-- Select Supplier --" instead, so the key was dead
  // here and an Indonesian user saw English under a label that had already
  // been translated for them.
  it('renders the supplier placeholder from the bundle, not a hardcoded string', async () => {
    await renderInAct(
      withFluentLocale(
        'id',
        <ToastProvider>
          <VendorBillsScreen />
        </ToastProvider>,
        purchasingIdFtl,
        sharedIdFtl,
      ),
    );

    fireEvent.click(screen.getByRole('button', { name: '+ Catat Hutang Pemasok' }));

    const supplierSelect = screen.getByLabelText(/Pemasok \*/i);
    expect(supplierSelect).toBeInTheDocument();
    // The shipped translation, not the English literal.
    expect(
      Array.from(supplierSelect.querySelectorAll('option')).map((o) => o.textContent),
    ).toContain('-- Pilih --');
    expect(
      Array.from(supplierSelect.querySelectorAll('option')).map((o) => o.textContent),
    ).not.toContain('-- Select Supplier --');
  });

  // PURCHASING-DUE-DATE-DEVICE-CLOCK-01 — same defect as ReceivePoModal's default:
  // 30 LOCAL days added to `new Date()`, then read back as the UTC day.
  it("defaults a new bill's due date to the STORE's day plus thirty, not the UTC day", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // 2026-12-23T23:00Z is already 2026-12-24 in a +07:00 store.
    vi.setSystemTime(new Date('2026-12-23T23:00:00Z'));
    try {
      const { container } = await renderWithFluent(
        <ToastProvider>
          <VendorBillsScreen />
        </ToastProvider>,
        purchasingFtl,
        sharedFtl,
      );
      fireEvent.click(await screen.findByRole('button', { name: /Add Vendor Bill/i }));
      const due = container.querySelector('input[type="date"]') as HTMLInputElement | null;
      expect(due).not.toBeNull();
      expect(due!.value).toBe('2027-01-23');
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('VendorBillsScreen — a double-tapped payment disburses once', () => {
  it('records one payment when Disburse Payment is tapped twice', async () => {
    // VENDOR-BILL-DOUBLE-PAYMENT-01. `record_payable_payment_scoped` inserts a
    // payable_payments row and decrements the payable balance (crates/kasirmu-core/
    // src/db/payables.rs record_payable_payment). `payingLoading` is React state, so
    // the button's disabled/loading attributes are only correct on the NEXT render:
    // two taps dispatched before that re-render reach the handler twice and disburse
    // the money twice. The guard has to be a ref, like KasbonSettlementModal's.
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    vi.spyOn(payablesApi, 'recordPayablePaymentScoped').mockImplementation(() => held as never);

    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getAllByRole('button', { name: /Pay/i })[0]!);
    const confirm = screen.getByRole('button', { name: /Disburse Payment/i });
    await act(async () => {
      fireEvent.click(confirm);
      // The attribute React set is not authoritative for a live double tap.
      confirm.removeAttribute('disabled');
      fireEvent.click(confirm);
    });

    await waitFor(() => {
      expect(
        (payablesApi.recordPayablePaymentScoped as unknown as { mock: { calls: unknown[] } }).mock.calls.length,
        'a second tap disbursed the supplier twice',
      ).toBe(1);
    });

    release({});
  });
});

describe('VendorBillsScreen — a double-tapped Add Vendor Bill raises one debt', () => {
  it('creates one payable when Save Bill is tapped twice', async () => {
    // Same class as VENDOR-BILL-DOUBLE-PAYMENT-01. `create_payable_scoped` INSERTs a
    // payable row, so two dispatches invent a second supplier debt out of one bill,
    // and the modal's `addLoading` is render-deferred state, not a guard.
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    vi.spyOn(payablesApi, 'createPayableScoped').mockImplementation(() => held as never);

    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getByRole('button', { name: /\+ Add Vendor Bill/i }));
    fireEvent.change(screen.getByLabelText(/Supplier \*/i), { target: { value: 'sup-1' } });
    fireEvent.change(screen.getByLabelText(/Bill Amount/i), { target: { value: '2500000' } });

    const save = screen.getByRole('button', { name: /Save Bill/i });
    await act(async () => {
      fireEvent.click(save);
      save.removeAttribute('disabled');
      fireEvent.click(save);
    });

    await waitFor(() => {
      expect(
        (payablesApi.createPayableScoped as unknown as { mock: { calls: unknown[] } }).mock.calls.length,
        'a second tap raised a second supplier debt',
      ).toBe(1);
    });

    release({});
  });
});

describe('VendorBillsScreen — a double-tapped write-off settles once', () => {
  it('writes off once when the dialog confirm is tapped twice', async () => {
    // Completes VENDOR-BILL-DOUBLE-PAYMENT-01's family: `write_off_payable_scoped`
    // settles the payable, and its second dispatch is a core refusal the operator
    // sees as a FAILURE toast for an action that actually succeeded.
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    vi.spyOn(payablesApi, 'writeOffPayableScoped').mockImplementation(() => held as never);

    await renderWithFluent(
      <ToastProvider>
        <VendorBillsScreen />
      </ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );

    fireEvent.click(screen.getAllByRole('button', { name: /Write Off/i })[0]!);
    const confirm = await screen.findByTestId('confirm-dialog-confirm');
    await act(async () => {
      fireEvent.click(confirm);
      confirm.removeAttribute('disabled');
      fireEvent.click(confirm);
    });

    await waitFor(() => {
      expect(
        (payablesApi.writeOffPayableScoped as unknown as { mock: { calls: unknown[] } }).mock.calls.length,
        'a second tap re-settled a debt that was already written off',
      ).toBe(1);
    });

    release({});
  });
});
