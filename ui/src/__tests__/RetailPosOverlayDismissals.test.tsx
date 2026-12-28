// ── RetailPosScreen interaction tests ──────────────────────────────
//
// Covers: long-press quantity picker, SKU/barcode input, barcode
// scanning, shift management, discount modal, clear cart. These
// tests involve userEvent interactions and moderate async waits.
// Round 243 companion: the screen passes every overlay a requestClose wrapper
// (RetailPosScreen.tsx:2430-2493). The RetailModals suite drives those panels with
// SPY props, so the wrappers themselves -- and each panel's own close control that
// reaches them -- had never run inside the screen.

import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import { createUsePosStateMock } from '@/__tests__/test-utils/mocks/usePosState';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import RetailPosScreen from '@/features/retail/RetailPosScreen';
import type { CustomerDto } from '@/api/customers';
import type { LineId, Sku } from '@/types/domain';
// ── Mock modules ──────────────────────────────────────────────────

vi.mock('@/features/sales/usePosState', async () => {
  const { createUsePosStateMock } =
    await import('@/__tests__/test-utils/mocks/usePosState');
  return { usePosState: vi.fn(() => createUsePosStateMock()) };
});

vi.mock('@/features/sales/useBarcodeScanner', async () => {
  const { createBarcodeScannerModuleMock } =
    await import('@/__tests__/test-utils/mocks/barcodeScanner');
  return createBarcodeScannerModuleMock();
});

// AddProductModal is a real form; driving it here would drag in the whole retail
// harness. A one-button stub that calls the screen's real `addProduct.onSave`
// (RetailPosScreen.tsx:2311/:2326) keeps the wiring under test and the form out of it.
vi.mock('@/features/retail/AddProductModal', () => ({
  AddProductModal: (props: {
    isOpen?: boolean;
    onSave?: (p: unknown) => void;
    categories?: readonly { name?: string }[];
  }) =>
    props.isOpen ? (
      <button
        type="button"
        data-testid="stub-add-product-save"
        onClick={() => {
          props.onSave?.({
            sku: 'SKU-NEW',
            name: 'Brand New Product',
            category: props.categories?.[0]?.name ?? 'Makanan',
            price: { minor_units: 1000, currency: 'IDR' },
            barcode: null,
            in_stock: true,
            stock_qty: 10,
            tax_rate_ids: [],
            product_type: 'retail',
          });
        }}
      >
        save new product
      </button>
    ) : null,
}));

// Same treatment for the EDIT modal: a one-button stub that calls the screen's real
// `editProduct.onSave` (RetailPosScreen.tsx:1949), so the optimistic-update wiring is
// under test and the form is not.
vi.mock('@/features/retail/EditProductModal', () => ({
  EditProductModal: (props: { isOpen?: boolean; product?: Record<string, unknown> | null; onSave?: (p: unknown) => void }) =>
    props.isOpen && props.product ? (
      <button
        type="button"
        data-testid="stub-edit-product-save"
        onClick={() => {
          props.onSave?.({ ...props.product, name: 'EDITED NAME', price: { minor_units: 999, currency: 'IDR' } });
        }}
      >
        save edited product
      </button>
    ) : null,
}));

vi.mock('@/api/products', async () => {
  const { createRetailProductsApiMock } =
    await import('@/__tests__/test-utils/mocks/retailPos');
  return createRetailProductsApiMock();
});

vi.mock('@/api/shifts', async () => {
  const { createShiftsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createShiftsApiMock({
    // Ok(None) is the bridge's "no shift open" (crates/kasirmu-bridge/src/
    // shifts.rs:346); a REJECTION means the read failed. Modelling "no shift"
    // as a rejection is what made a failed read render as "No shift" and made
    // handlePay's open-shift guard fire for a read that never answered.
    getActiveShiftScoped: vi.fn(() => Promise.resolve(null)),
  });
});

vi.mock('@/api/settings', async () => {
  const { createSettingsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createSettingsApiMock({
    getStoreSettings: vi.fn(() =>
      Promise.resolve({ name: 'TOKO TEST', address: 'Jl. Contoh No. 123', taxId: '', currency: 'IDR', branch: 'Cabang A', logo: '' }),
    ),
  });
});

vi.mock('@/api/hardware', async () => {
  const { createHardwareApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createHardwareApiMock();
});

vi.mock('@/api/sales', async () => {
  const { createSalesApiMock } = await import('@/__tests__/test-utils/mocks/api');
  // The quick-return receipt lookup is NOT part of the shared factory, and its absence is
  // silent: the call resolves to undefined and the handler reads it as "no such sale".
  // Added here so the quick-return cases can run AND count their calls.
  return { ...createSalesApiMock(), lookupSaleByReceiptBarcodeScoped: vi.fn(async () => null) };
});

vi.mock('@/api/kds', async (importOriginal) => {
  const { createRetailKdsApiMock } = await import('@/__tests__/test-utils/mocks/retailPos');
  // Spread the real module so a future @/api/kds export cannot be missing here.
  // eslint-disable-next-line @typescript-eslint/consistent-type-imports
  return createRetailKdsApiMock(await importOriginal<typeof import('@/api/kds')>());
});

vi.mock('@/features/tables/TableManagementScreen', async () => {
  const { createTableManagementScreenStub } = await import('@/__tests__/test-utils/mocks/retailPos');
  return createTableManagementScreenStub();
});

vi.mock('@/features/sales/SalesHistoryScreen', async () => {
  const { createSalesHistoryScreenStub } = await import('@/__tests__/test-utils/mocks/retailPos');
  return createSalesHistoryScreenStub();
});

vi.mock('@/features/products/ProductLookupScreen', async () => {
  const { createProductLookupScreenStub } = await import('@/__tests__/test-utils/mocks/retailPos');
  return createProductLookupScreenStub();
});

vi.mock('@/api/currency', async () => {
  const { createRetailCurrencyApiMock } = await import('@/__tests__/test-utils/mocks/retailPos');
  return createRetailCurrencyApiMock();
});

vi.mock('@/api/customers', async () => {
  const { createRetailCustomersApiMock } = await import('@/__tests__/test-utils/mocks/retailPos');
  return createRetailCustomersApiMock();
});

vi.mock('@/contexts/AuthContext', async () => {
  const { createAuthContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  return {
    useAuth: createAuthContextMock(),
  };
});

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { createWorkspaceContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  return createWorkspaceContextMock();
});

const catFtl = `
  category-cat-food = Makanan
  category-cat-drink = Minuman
`;

// ── Tests ─────────────────────────────────────────────────────────


describe('RetailPosScreen — overlay dismissals (round 243)', () => {
  const overlay = (cls: string) => document.querySelector<HTMLElement>(cls);

  it('closes the quantity picker from its own Cancel button', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));
    const productBtn = screen.getAllByText('Indomie Goreng')[0]!.closest('button')!;
    fireEvent.pointerDown(productBtn);
    await act(async () => { await new Promise((r) => setTimeout(r, 500)); });
    fireEvent.pointerUp(productBtn);
    await waitFor(() => expect(overlay('.retail-qty-modal')).not.toBeNull());
    fireEvent.click(within(overlay('.retail-qty-modal')!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(overlay('.retail-qty-modal')).toBeNull());
  });

  it('closes the discount panel from Cancel, discarding what was typed', async () => {
    const posState = await import('@/features/sales/usePosState');
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await userEvent.click(await screen.findByRole('button', { name: /^discount$/i }));
    const panel = await screen.findByRole('dialog');
    const input = panel.querySelector('input')!;
    fireEvent.change(input, { target: { value: '10' } });
    fireEvent.click(within(panel).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // Reopening shows the field empty: Cancel cleared the draft, it did not merely hide it.
    await userEvent.click(await screen.findByRole('button', { name: /^discount$/i }));
    const reopened = await screen.findByRole('dialog');
    expect((reopened.querySelector('input') as HTMLInputElement).value).toBe('');
  });

  it('closes the clear-cart confirmation from Cancel without emptying the cart', async () => {
    const posState = await import('@/features/sales/usePosState');
    const resetCart = vi.fn();
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      resetCart,
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await userEvent.click(await screen.findByRole('button', { name: /^clear$/i }));
    const panel = await screen.findByRole('dialog');
    fireEvent.click(within(panel).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(resetCart).not.toHaveBeenCalled();
  });

  it('closes the customer sheet from its Close button', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));
    await userEvent.keyboard('{F7}');
    await waitFor(() => expect(overlay('.retail-customer-close-btn')).not.toBeNull());
    fireEvent.click(overlay('.retail-customer-close-btn')!);
    await waitFor(() => expect(document.querySelectorAll('[role="dialog"]').length).toBe(0));
  });

  it('closes the held-carts list and the delete confirmation from their own buttons', async () => {
    const salesApi = await import('@/api/sales');
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValue([
      { id: 'held-1', label: 'Hold #100', item_count: 2, total_minor: 8500, currency: 'IDR', created_at: '2026-01-01T00:00:00Z', bill_type: 'hold', customer_name: null },
    ]);
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));
    // The list has no F-key of its own: F4 holds/resumes. The reminder popup's held-cart
    // row is the only affordance that opens it (RetailPosScreen.tsx:2398).
    const reminder = await waitFor(() => {
      const el = document.querySelector<HTMLElement>('.retail-reminder-row--held-cart');
      expect(el).not.toBeNull();
      return el!;
    });
    await userEvent.click(reminder);
    await waitFor(() => expect(screen.getByText('Hold #100')).toBeInTheDocument());

    // Delete row -> its confirmation owns a Cancel that closes only the confirmation.
    await userEvent.click(screen.getAllByTestId('held-cart-delete')[0]!);
    // Two dialogs are stacked here: the confirmation over the list, so the query names it.
    const confirmPanel = await screen.findByRole('dialog', { name: /delete held cart/i });
    fireEvent.click(within(confirmPanel).getByRole('button', { name: /cancel/i }));
    // By ROLE: the list row's own delete button carries an sr-only 'Delete held cart ...'
    // label, so a text query would match the layer underneath.
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /delete held cart/i })).toBeNull());
    expect(salesApi.deleteHeldCartScoped).not.toHaveBeenCalled();
    // The list itself is still on screen: the confirmation is a layer, not a route.
    expect(screen.getByText('Hold #100')).toBeInTheDocument();

    const listPanel = screen.getByRole('dialog', { name: /held carts/i });
    fireEvent.click(within(listPanel).getByRole('button', { name: /^close$/i }));
    await waitFor(() => expect(screen.queryByText('Hold #100')).toBeNull());
  });

  it('closes the credit reminders from the command shortcut and Close', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));
    await userEvent.keyboard('{Meta>}k{/Meta}');
    const panel = await waitFor(() => {
      const el = screen.queryByRole('dialog');
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    fireEvent.click(within(panel).getByRole('button', { name: /^close$/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('closes the quick return panel from Cancel', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));
    await userEvent.keyboard('{F11}');
    const panel = await waitFor(() => {
      const el = overlay('.retail-shift-modal');
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    fireEvent.click(within(panel).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(overlay('.retail-shift-modal')).toBeNull());
  });

  it('completes a cash sale and hands the till back empty', async () => {
    const posState = await import('@/features/sales/usePosState');
    const resetCart = vi.fn();
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      resetCart,
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValue({
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: '2026-07-05T08:00:00Z', closedAt: null,
      openingBalanceMinor: 100000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 50000, totalCashMinor: 40000, totalCardMinor: 10000,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: '2026-07-05T08:00:00Z', updatedAt: '2026-07-05T08:00:00Z',
    });
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await userEvent.click(await screen.findByRole('button', { name: /^pay$/i }));
    // The dialog carries data-testid="payment-modal" (PaymentModal.tsx:2469); its
    // accessible name comes from the bundle's payment-title, which this harness loads raw.
    const dialog = await screen.findByTestId('payment-modal');
    const tendered = within(dialog).getByLabelText(/amount tendered/i);
    // Exact tender: with no change due the done screen auto-dismisses after 1.5 s
    // (PaymentModal.tsx:2071-2082); a change-due sale waits 3 s.
    fireEvent.change(tendered, { target: { value: '3500' } });
    await userEvent.click(screen.getByTestId('settle-button'));
    // onComplete (RetailPosScreen.tsx:2111) closes the dialog, empties the cart and
    // announces the sale -- three side effects no suite had ever triggered in this screen.
    // A receipt preview follows the sale (PaymentModal.tsx:2472-2505); Skip is the route
    // that hands control back, which is what runs the screen's onComplete prop.
    await userEvent.click(await screen.findByRole('button', { name: /skip/i }, { timeout: 4000 }));
    await waitFor(() => expect(resetCart).toHaveBeenCalled(), { timeout: 4000 });
    await waitFor(() => expect(screen.queryByTestId('payment-modal')).toBeNull());
  });

  it('keeps the customer it picked, and forgets it on Clear', async () => {
    const customersApi = await import('@/api/customers');
    const alice = { id: 'cus-1', name: 'Alice Wong', phone: '0812-1111-2222', email: null } as unknown as CustomerDto;
    vi.mocked(customersApi.listCustomersScoped).mockResolvedValue([alice]);
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));

    await userEvent.keyboard('{F7}');
    const panel = await screen.findByRole('dialog');
    await userEvent.click(await within(panel).findByText('Alice Wong'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // Reopening proves the selection SURVIVED the close, and offers the Clear control
    // that only exists while someone is selected.
    await userEvent.keyboard('{F7}');
    const again = await screen.findByRole('dialog');
    expect(again.querySelector('.retail-customer-search-item--selected')).not.toBeNull();
    await userEvent.click(within(again).getByRole('button', { name: /clear/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await userEvent.keyboard('{F7}');
    const third = await screen.findByRole('dialog');
    expect(third.querySelector('.retail-customer-search-item--selected')).toBeNull();
    expect(within(third).queryByRole('button', { name: /clear/i })).toBeNull();
  });

  it('closes the shortcut list from Close', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getAllByText('Indomie Goreng').length).toBeGreaterThan(0));
    await userEvent.keyboard('?');
    const panel = await waitFor(() => {
      const el = screen.queryByRole('dialog');
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    fireEvent.click(within(panel).getByRole('button', { name: /^close$/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
