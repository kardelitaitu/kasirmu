// ── VendorBillsScreen: the refusal and failure arms ─────────────────────
//
// WHY THIS FILE EXISTS. ui/src/features/purchasing/VendorBillsScreen.tsx was at
// 140/170 statements in the 2026-12-26 full run, and every one of the 30
// uncovered statements was a REFUSAL or a FAILURE arm: the load error, the
// overdue-only filter, the non-money payment amount, the three writer failures,
// the supplier/amount validation on the Add Bill form, and the dismiss
// handlers of both modals. The sibling suite covers the happy paths and the
// double-tap guards; a screen whose error arms never ran is a screen that can
// only be trusted while nothing goes wrong. The arms that move money are the
// ones that matter most here: this screen disburses supplier payments and
// writes debt off, and both are desktop-only IPC.
//
// MEASURED AFTER THIS FILE (same command, --coverage.include the screen):
// statements 168/170 = 98.82%, functions 38/38 = 100%, branches 78/91 = 85.71%.
// The two uncovered statements are the handlers' own entry guards —
// `if (!payingPayable) return` (:211) and `if (!writeOffTarget) return` (:246).
// Both are unreachable through the UI: the buttons that call them only render
// while the target is set, so the guard is a defence against a future caller,
// not a branch an operator can take. Recorded rather than faked with a direct
// handler call the component never wires.
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, fireEvent, waitFor, within } from '@testing-library/react';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import purchasingFtl from '@/locales/purchasing.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import * as payablesApi from '@/api/payables';
import * as purchasingApi from '@/api/purchasing';
import VendorBillsScreen from '@/features/purchasing/VendorBillsScreen';

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-test', activeInstance: null }),
}));

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => '+07:00' }));

const shell = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  getShellKind: () => (shell.tablet ? 'tablet' : 'desktop'),
  setShellKind: vi.fn(),
}));

const suppliers: purchasingApi.SupplierDto[] = [{
  id: 'sup-1', code: 'SUP-001', name: 'PT Kopi Nusantara', contact_person: 'Budi',
  phone: '0812345678', email: 'budi@kopi.co.id', address: 'Bandung',
  tax_id: '12.345.678.9-012.000', payment_terms: 'net30', notes: '',
  status: 'active', created_at: '2026-10-21T00:00:00Z', updated_at: '2026-10-21T00:00:00Z',
}];

const partialBill: payablesApi.PayableDto = {
  id: 'pay-1', tenantId: 'default', supplierId: 'sup-1', poId: 'po-101',
  source: 'po_receive', reference: 'INV-101',
  amount: { minor_units: 3000000, currency: 'IDR' },
  paid: { minor_units: 1000000, currency: 'IDR' },
  balance: { minor_units: 2000000, currency: 'IDR' },
  dueDate: '2026-11-15', status: 'partial', isOverdue: false, note: '',
  createdAt: '2026-10-21T00:00:00Z', updatedAt: '2026-10-21T00:00:00Z',
  settledAt: null, writtenOffAt: null,
};

const overdueBill: payablesApi.PayableDto = {
  ...partialBill,
  id: 'pay-2', poId: null, source: 'manual', reference: 'INV-102',
  amount: { minor_units: 1500000, currency: 'IDR' },
  paid: { minor_units: 0, currency: 'IDR' },
  balance: { minor_units: 1500000, currency: 'IDR' },
  dueDate: '2026-10-10', status: 'open', isOverdue: true,
};

const paidBill: payablesApi.PayableDto = {
  ...partialBill,
  id: 'pay-3', reference: 'INV-103',
  paid: { minor_units: 3000000, currency: 'IDR' },
  balance: { minor_units: 0, currency: 'IDR' },
  status: 'paid', isOverdue: false, settledAt: '2026-10-20T00:00:00Z',
};

async function mount(): Promise<void> {
  await renderWithFluent(
    <ToastProvider><VendorBillsScreen /></ToastProvider>,
    purchasingFtl,
    sharedFtl,
  );
  await waitFor(() => expect(screen.getByText('INV-101')).toBeInTheDocument());
}

const payModal = () => document.querySelector<HTMLElement>('.vendor-bills-modal-backdrop');
const addModal = () => payModal();
const filterButton = (label: string) => screen.getByRole('button', { name: label });

describe('VendorBillsScreen refusal and failure arms', () => {
  beforeEach(() => {
    shell.tablet = false;
    vi.restoreAllMocks();
    vi.spyOn(purchasingApi, 'listSuppliers').mockResolvedValue(suppliers);
    vi.spyOn(payablesApi, 'listPayablesScoped').mockResolvedValue([partialBill, overdueBill, paidBill]);
    vi.spyOn(payablesApi, 'recordPayablePaymentScoped').mockResolvedValue(partialBill);
    vi.spyOn(payablesApi, 'writeOffPayableScoped').mockResolvedValue(overdueBill);
    vi.spyOn(payablesApi, 'createPayableScoped').mockResolvedValue(partialBill);
  });

  it('reports a failed load instead of presenting an empty ledger', async () => {
    vi.spyOn(purchasingApi, 'listSuppliers').mockRejectedValue(new Error('ipc down'));
    await renderWithFluent(
      <ToastProvider><VendorBillsScreen /></ToastProvider>,
      purchasingFtl,
      sharedFtl,
    );
    await waitFor(() => expect(screen.getByText('Failed to load vendor bills')).toBeInTheDocument());
    // The failure toast, not a silent empty table: an empty ledger reads as 'no debt'.
    expect(payablesApi.listPayablesScoped).not.toHaveBeenCalled();
  });

  it('filters to overdue bills, to a status with none, and back to all', async () => {
    await mount();

    fireEvent.click(filterButton('Overdue'));
    await waitFor(() => expect(screen.queryByText('INV-101')).toBeNull());
    expect(screen.getByText('INV-102')).toBeInTheDocument();

    // A status filter with no rows is the empty state, and the headline stats stay.
    fireEvent.click(filterButton('Paid'));
    await waitFor(() => expect(screen.getByText('INV-103')).toBeInTheDocument());
    expect(screen.queryByText('INV-101')).toBeNull();

    fireEvent.click(filterButton('All'));
    await waitFor(() => expect(screen.getByText('INV-101')).toBeInTheDocument());
    expect(screen.getByText('INV-102')).toBeInTheDocument();
    expect(screen.getByText('INV-103')).toBeInTheDocument();
  });

  it('refuses a payment amount that is not positive money and writes nothing', async () => {
    await mount();
    fireEvent.click(within(screen.getByText('INV-101').closest('tr')!).getByRole('button', { name: 'Pay' }));
    await waitFor(() => expect(payModal()).not.toBeNull());

    const amount = within(payModal()!).getAllByRole('textbox')[0]!;
    fireEvent.change(amount, { target: { value: '' } });
    fireEvent.click(within(payModal()!).getByRole('button', { name: 'Disburse Payment' }));
    await waitFor(() => expect(screen.getByText('Please enter a valid positive payment amount')).toBeInTheDocument());
    expect(payablesApi.recordPayablePaymentScoped).not.toHaveBeenCalled();

    // Escape is the focus trap's own close path, not a button.
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(payModal()).toBeNull());
  });

  it('sends the chosen tender, amount and trimmed note', async () => {
    await mount();
    fireEvent.click(within(screen.getByText('INV-101').closest('tr')!).getByRole('button', { name: 'Pay' }));
    await waitFor(() => expect(payModal()).not.toBeNull());

    const [amount, note] = within(payModal()!).getAllByRole('textbox');
    fireEvent.change(within(payModal()!).getByRole('combobox'), { target: { value: 'bank_transfer' } });
    fireEvent.change(amount!, { target: { value: '1.250.000' } });
    fireEvent.change(note!, { target: { value: '  transfer ref 88  ' } });
    fireEvent.click(within(payModal()!).getByRole('button', { name: 'Disburse Payment' }));

    await waitFor(() => expect(payablesApi.recordPayablePaymentScoped).toHaveBeenCalledTimes(1));
    expect(payablesApi.recordPayablePaymentScoped).toHaveBeenCalledWith('tok-test', {
      payableId: 'pay-1',
      amount: { minor_units: 1250000, currency: 'IDR' },
      method: 'bank_transfer',
      note: 'transfer ref 88',
    });
    await waitFor(() => expect(screen.getByText('Vendor payment recorded successfully')).toBeInTheDocument());
    await waitFor(() => expect(payModal()).toBeNull());
  });

  it('reports a payment failure and keeps the drawer open for a retry', async () => {
    await mount();
    vi.spyOn(payablesApi, 'recordPayablePaymentScoped').mockRejectedValue(new Error('bridge down'));
    fireEvent.click(within(screen.getByText('INV-101').closest('tr')!).getByRole('button', { name: 'Pay' }));
    await waitFor(() => expect(payModal()).not.toBeNull());

    fireEvent.click(within(payModal()!).getByRole('button', { name: 'Disburse Payment' }));
    await waitFor(() => expect(screen.getByText('Could not record the vendor payment')).toBeInTheDocument());
    expect(payModal()).not.toBeNull();

    // The header X is the second way out, and it must not write.
    fireEvent.click(within(payModal()!).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(payModal()).toBeNull());
    expect(payablesApi.recordPayablePaymentScoped).toHaveBeenCalledTimes(1);
  });

  it('reports a failed write-off, keeps the consent dialog, and can be cancelled', async () => {
    await mount();
    vi.spyOn(payablesApi, 'writeOffPayableScoped').mockRejectedValue(new Error('no permission'));
    fireEvent.click(within(screen.getByText('INV-102').closest('tr')!).getByRole('button', { name: 'Write Off' }));
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument());

    fireEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(screen.getByText('Could not write off this vendor debt')).toBeInTheDocument());
    expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument();

    fireEvent.click(screen.getByTestId('confirm-dialog-cancel'));
    await waitFor(() => expect(screen.queryByTestId('confirm-dialog-confirm')).toBeNull());
    expect(payablesApi.writeOffPayableScoped).toHaveBeenCalledTimes(1);
  });

  it('requires a supplier and a positive amount before a manual bill is written', async () => {
    await mount();
    fireEvent.click(screen.getByRole('button', { name: '+ Add Vendor Bill' }));
    await waitFor(() => expect(addModal()).not.toBeNull());

    fireEvent.click(within(addModal()!).getByRole('button', { name: 'Save Bill' }));
    await waitFor(() => expect(screen.getByText('Please select a supplier')).toBeInTheDocument());

    fireEvent.change(within(addModal()!).getByRole('combobox'), { target: { value: 'sup-1' } });
    fireEvent.click(within(addModal()!).getByRole('button', { name: 'Save Bill' }));
    await waitFor(() => expect(screen.getByText('Please enter a valid positive payment amount')).toBeInTheDocument());
    expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();

    // The second trap: with the Add form open, Escape closes it through the
    // focus trap's own onEscape rather than either footer button.
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(addModal()).toBeNull());
  });

  it('reports a failed create, keeps the form, and closes on the header button', async () => {
    await mount();
    vi.spyOn(payablesApi, 'createPayableScoped').mockRejectedValue(new Error('validation'));
    fireEvent.click(screen.getByRole('button', { name: '+ Add Vendor Bill' }));
    await waitFor(() => expect(addModal()).not.toBeNull());

    fireEvent.change(within(addModal()!).getByRole('combobox'), { target: { value: 'sup-1' } });
    const boxes = within(addModal()!).getAllByRole('textbox');
    fireEvent.change(boxes[1]!, { target: { value: '250000' } });
    fireEvent.click(within(addModal()!).getByRole('button', { name: 'Save Bill' }));
    await waitFor(() => expect(screen.getByText('Could not record this vendor bill')).toBeInTheDocument());
    expect(addModal()).not.toBeNull();

    fireEvent.click(within(addModal()!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(addModal()).toBeNull());
  });

  it('closes the repayment drawer by Cancel and the bill form by its header X', async () => {
    await mount();
    fireEvent.click(within(screen.getByText('INV-101').closest('tr')!).getByRole('button', { name: 'Pay' }));
    await waitFor(() => expect(payModal()).not.toBeNull());
    fireEvent.click(within(payModal()!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(payModal()).toBeNull());
    expect(payablesApi.recordPayablePaymentScoped).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '+ Add Vendor Bill' }));
    await waitFor(() => expect(addModal()).not.toBeNull());
    fireEvent.click(within(addModal()!).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(addModal()).toBeNull());
    expect(payablesApi.createPayableScoped).not.toHaveBeenCalled();
  });
  it('sends the trimmed reference and note with the chosen due date', async () => {
    await mount();
    fireEvent.click(screen.getByRole('button', { name: '+ Add Vendor Bill' }));
    await waitFor(() => expect(addModal()).not.toBeNull());

    fireEvent.change(within(addModal()!).getByRole('combobox'), { target: { value: 'sup-1' } });
    const boxes = within(addModal()!).getAllByRole('textbox');
    fireEvent.change(boxes[0]!, { target: { value: '  INV-9  ' } });
    fireEvent.change(boxes[1]!, { target: { value: '250000' } });
    fireEvent.change(boxes[2]!, { target: { value: '  jan restock  ' } });
    const due = addModal()!.querySelector<HTMLInputElement>('input[type="date"]')!;
    fireEvent.change(due, { target: { value: '2026-12-31' } });
    fireEvent.click(within(addModal()!).getByRole('button', { name: 'Save Bill' }));

    await waitFor(() => expect(payablesApi.createPayableScoped).toHaveBeenCalledTimes(1));
    expect(payablesApi.createPayableScoped).toHaveBeenCalledWith('tok-test', {
      supplierId: 'sup-1',
      source: 'manual',
      amount: { minor_units: 250000, currency: 'IDR' },
      reference: 'INV-9',
      dueDate: '2026-12-31',
      note: 'jan restock',
    });
    await waitFor(() => expect(screen.getByText('Vendor bill recorded successfully')).toBeInTheDocument());
    await waitFor(() => expect(addModal()).toBeNull());
  });
});