// ── RetailPosScreen: quick return, stock caps, sorting, settings failure ──
//
// WHY THIS FILE EXISTS. ui/src/features/retail/RetailPosScreen.tsx is the
// largest under-covered screen in the renderer (the 2026-12-26 full run put it
// at 81.20% lines / 315 uncovered statements, the biggest single mass left).
// The uncovered blocks were not random: they are the paths the four existing
// retail suites never drove — the F11 Quick Return lookup and its three
// outcomes (:227-284), the per-add stock cap (:896-904), the column sort
// state machine (:831-869), and the store-settings read failure (:1091-1099).
// Each of those is a money-or-truth surface rather than glue:
//
//   * Quick Return hands a sale to the refund modal. Its barcode lookup used
//     to reach a mock factory that did not define
//     `lookupSaleByReceiptBarcodeScoped` at all (recorded as a KNOWN_GAPS
//     entry AND as reachable in mockFactorySurface.test.ts), so no suite could
//     open the modal without crashing. That entry is now defined and this file
//     is the first suite to await it.
//   * The stock cap refuses an add that would take a line past `stock_qty`.
//     A silent over-add is an oversell.
//   * The sort machine decides which product sits under the cashier's finger.
//
// Nothing in production was edited for this file; no class, id or testid was
// added. Selectors are the ones the screen already ships.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import RetailPosScreen from '@/features/retail/RetailPosScreen';
import type { Sale } from '@/api/sales';

const { mockLookup, mockSettings, mockShift } = vi.hoisted(() => ({
  mockLookup: vi.fn(),
  mockSettings: vi.fn(),
  mockShift: vi.fn(),
}));

// The cart hook is STATEFUL here, unlike the shared factory.
//
// createUsePosStateMock returns `lines: []` and `vi.fn()` actions, so the cart
// never grows: every add is a recorded call on an inert array. That is fine for
// reading the grid, and it is why the per-add stock cap had no behaviour to
// test — `handleAdd` accumulates over `linesRef.current`, which an inert mock
// keeps at zero forever. This suite owns one case that needs the accumulation to
// be real, so the hook keeps its own lines and appends to them.
vi.mock('@/features/sales/usePosState', async () => {
  const React = await import('react');
  const { createUsePosStateMock } = await import('@/__tests__/test-utils/mocks/usePosState');
  return {
    usePosState: () => {
      const [lines, setLines] = React.useState<ReturnType<ReturnType<typeof createUsePosStateMock>['lines']['find']>[]>([]);
      return createUsePosStateMock({
        lines: lines as never,
        addProduct: ((product: { sku: string; name: string; price: unknown }, qty = 1) => {
          setLines((prev) => {
            const existing = prev.find((l) => l?.sku === product.sku);
            if (existing) {
              return prev.map((l) => (l?.sku === product.sku ? { ...l!, qty: l!.qty + qty } : l));
            }
            return [
              ...prev,
              {
                id: `line-${prev.length + 1}`,
                sku: product.sku,
                name: product.name,
                qty,
                unit_price: product.price,
                modifiers: [],
              } as never,
            ];
          });
        }) as never,
      });
    },
  };
});
vi.mock('@/features/sales/useBarcodeScanner', async () => {
  const { createBarcodeScannerModuleMock } = await import('@/__tests__/test-utils/mocks/barcodeScanner');
  return createBarcodeScannerModuleMock();
});
vi.mock('@/api/products', async () => {
  const { createRetailProductsApiMock } = await import('@/__tests__/test-utils/mocks/retailPos');
  return createRetailProductsApiMock();
});
vi.mock('@/api/shifts', async () => {
  const { createShiftsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createShiftsApiMock({ getActiveShiftScoped: mockShift });
});
vi.mock('@/api/settings', async () => {
  const { createSettingsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createSettingsApiMock({
    getStoreSettingsScoped: mockSettings,
    getStoreSettings: vi.fn(() => Promise.resolve({
      name: 'TOKO TEST', address: 'Jl. Contoh No. 123', taxId: '', currency: 'IDR', branch: 'Cabang A', logo: '',
    })),
  });
});
vi.mock('@/api/hardware', async () => {
  const { createHardwareApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createHardwareApiMock();
});
vi.mock('@/api/sales', async () => {
  const { createSalesApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createSalesApiMock({ lookupSaleByReceiptBarcodeScoped: mockLookup });
});
vi.mock('@/api/kds', async (importOriginal) => {
  const { createRetailKdsApiMock } = await import('@/__tests__/test-utils/mocks/retailPos');
  // eslint-disable-next-line @typescript-eslint/consistent-type-imports
  return createRetailKdsApiMock(await importOriginal<typeof import('@/api/kds')>());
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
  return { useAuth: createAuthContextMock() };
});
vi.mock('@/contexts/WorkspaceContext', async () => {
  const { createWorkspaceContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  return createWorkspaceContextMock();
});

const qs = <T extends Element>(s: string): T | null => document.querySelector<T>(s);
const quickReturnInput = () => qs<HTMLInputElement>('.retail-quick-return-input');
const refundOverlay = () => qs<HTMLElement>('.refund-overlay');

/** The store-settings answer every case gets unless it is testing the failure. */
const STORE_SETTINGS = {
  name: 'TOKO TEST', address: 'Jl. Contoh No. 123', taxId: '', currency: 'IDR', branch: 'Cabang A', logo: '',
};

/**
 * A completed sale as the receipt-barcode door returns it.
 *
 * `lines: []` on purpose: this file is about the LOOKUP, and an empty basket
 * still walks the whole found path (the mapping block, the modal swap, the
 * barcode reset) without reproducing RefundModal's own line-selection suite.
 */
const FOUND_SALE = {
  id: 'sale-9',
  total: { minor_units: 0, currency: 'IDR' },
  subtotal: { minor_units: 0, currency: 'IDR' },
  tax_total: { minor_units: 0, currency: 'IDR' },
  line_count: 0,
  status: 'completed',
  payment_method: 'cash',
  tendered_minor: 0,
  user_id: 'user-1',
  created_at: '2026-12-01T10:00:00Z',
  lines: [],
  discount_percent: null,
  discount_label: null,
  tip_minor: 0,
  service_charge_minor: 0,
} as unknown as Sale;

async function mount(): Promise<void> {
  await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl);
  await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
}

async function openQuickReturn(): Promise<HTMLInputElement> {
  await userEvent.keyboard('{F11}');
  await waitFor(() => expect(quickReturnInput()).not.toBeNull());
  return quickReturnInput()!;
}

function lookupButton(): HTMLElement {
  return within(qs<HTMLElement>('.retail-shift-modal')!).getByRole('button', { name: 'Look Up' });
}

beforeEach(() => {
  mockLookup.mockReset();
  mockLookup.mockResolvedValue(null);
  mockSettings.mockReset();
  mockSettings.mockResolvedValue(STORE_SETTINGS);
  mockShift.mockReset();
  mockShift.mockRejectedValue(new Error('no shift'));
});

describe('RetailPosScreen quick return (F11)', () => {
  it('opens on F11, refuses an empty lookup, and closes by Cancel, Escape and an overlay click', async () => {
    await mount();

    for (const how of ['cancel', 'escape', 'overlay'] as const) {
      await openQuickReturn();
      // :2464 disables Look Up while the field is blank, so an empty submit is
      // not a code path — it is visibly impossible.
      expect(lookupButton()).toBeDisabled();

      if (how === 'cancel') {
        fireEvent.click(within(qs<HTMLElement>('.retail-shift-modal')!).getByRole('button', { name: 'Cancel' }));
      } else if (how === 'escape') {
        fireEvent.keyDown(qs<HTMLElement>('.retail-shift-overlay')!, { key: 'Escape' });
      } else {
        // :876 dismisses only when the overlay itself is the target.
        fireEvent.click(qs<HTMLElement>('.retail-shift-overlay')!);
      }
      await waitFor(() => expect(quickReturnInput()).toBeNull());
    }
    expect(mockLookup).not.toHaveBeenCalled();
  });

  it('trims the typed barcode and reports a receipt that matches no sale', async () => {
    await mount();
    const input = await openQuickReturn();

    fireEvent.change(input, { target: { value: '  RCPT-404  ' } });
    await waitFor(() => expect(input.value).toBe('  RCPT-404  '));
    fireEvent.keyDown(input, { key: 'Enter' });

    await waitFor(() => expect(screen.getByText('Sale not found for this receipt barcode')).toBeInTheDocument());
    // The trim is the assertion: the bridge scans by exact barcode, so a stray
    // space is a miss that looks like a wrong receipt.
    expect(mockLookup).toHaveBeenCalledWith(expect.any(String), 'RCPT-404');
    // A miss keeps the modal open for the next scan, and the text is NOT cleared
    // (`:270-272` only resets on success).
    expect(quickReturnInput()).not.toBeNull();
  });

  it('reports a lookup failure, re-enables the button, and leaves the text for a retry', async () => {
    await mount();
    const input = await openQuickReturn();
    mockLookup.mockRejectedValueOnce(new Error('bridge down'));

    fireEvent.change(input, { target: { value: 'RCPT-500' } });
    fireEvent.click(lookupButton());

    await waitFor(() => expect(screen.getByText('Failed to look up receipt')).toBeInTheDocument());
    await waitFor(() => expect(lookupButton()).toBeEnabled());
    expect(quickReturnInput()!.value).toBe('RCPT-500');
  });

  it('maps a found sale into the refund modal and re-reads the shift when that modal closes', async () => {
    await mount();
    const input = await openQuickReturn();
    mockLookup.mockResolvedValueOnce(FOUND_SALE);
    const shiftReadsBefore = mockShift.mock.calls.length;

    fireEvent.change(input, { target: { value: 'RCPT-900' } });
    fireEvent.click(lookupButton());

    // The refund modal, not a toast: `:248-269` builds the SaleDetail the modal
    // consumes and then swaps the two overlays.
    await waitFor(() => expect(refundOverlay()).not.toBeNull());
    await waitFor(() => expect(quickReturnInput()).toBeNull());

    // `:1220-1235` re-reads the active shift because the refund moves money on it.
    // Cancel is enough to prove the wiring: both `onClose` and `onRefunded` reach
    // the same callback (RetailModals.tsx:915-916).
    fireEvent.click(within(refundOverlay()!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(refundOverlay()).toBeNull());
    await waitFor(() => expect(mockShift.mock.calls.length).toBeGreaterThan(shiftReadsBefore));

    // The next F11 starts clean rather than resuming the last receipt code.
    const again = await openQuickReturn();
    expect(again.value).toBe('');
  });

  it('submits once while the first lookup is still in flight', async () => {
    await mount();
    const input = await openQuickReturn();
    let release: (sale: Sale | null) => void = () => {};
    mockLookup.mockImplementationOnce(() => new Promise<Sale | null>((resolve) => { release = resolve; }));

    fireEvent.change(input, { target: { value: 'RCPT-777' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    // The button is disabled while loading, so the second attempt is the keyboard
    // repeat an impatient cashier produces — the ref guard (:232) is what stops it.
    fireEvent.keyDown(input, { key: 'Enter' });

    expect(mockLookup).toHaveBeenCalledTimes(1);
    await act(async () => { release(null); });
    await waitFor(() => expect(screen.getByText('Sale not found for this receipt barcode')).toBeInTheDocument());
    expect(mockLookup).toHaveBeenCalledTimes(1);
  });
});

describe('RetailPosScreen product adds', () => {
  it('stops at the stock on hand and says why', async () => {
    await mount();
    // Aqua 600ml ships with stock_qty 3 in the shared retail fixtures.
    const row = screen.getByText('Aqua 600ml').closest('tr')!;
    const add = within(row).getByRole('button', { name: 'Add Aqua 600ml to cart' });

    for (let i = 0; i < 3; i += 1) {
      fireEvent.click(add);
      await waitFor(() => expect(qs<HTMLElement>('.retail-cart-qty-value')!.textContent).toBe(String(i + 1)));
    }

    fireEvent.click(add);
    await waitFor(() => expect(screen.getByText('Insufficient stock for Aqua 600ml')).toBeInTheDocument());
    // The refusal is a refusal: the cart still holds exactly what it held.
    expect(qs<HTMLElement>('.retail-cart-qty-value')!.textContent).toBe('3');
  });
});

describe('RetailPosScreen column sorting', () => {
  it('sorts ascending on a first click, flips on a second, and keeps one sorted column at a time', async () => {
    await mount();

    const header = (col: string) => qs<HTMLElement>(`th.retail-col-${col}`)!;
    const clickHeader = (col: string) => {
      fireEvent.click(within(header(col)).getByRole('button'));
    };
    const sortState = (col: string) => header(col).getAttribute('aria-sort');

    // Default is popularity/desc; every column header starts unsorted.
    expect(sortState('sku')).toBe('none');

    clickHeader('sku');
    await waitFor(() => expect(sortState('sku')).toBe('ascending'));
    await waitFor(() => expect(screen.getByText('Aqua 600ml')).toBeInTheDocument());

    // A second click on the SAME field flips direction — this is the `sortField === field`
    // arm, and it is the one a reader of `handleSort` cannot see working anywhere else.
    clickHeader('sku');
    await waitFor(() => expect(sortState('sku')).toBe('descending'));

    // A different field takes the sort over (and leaves sku unsorted).
    clickHeader('name');
    await waitFor(() => expect(sortState('name')).toBe('ascending'));
    expect(sortState('sku')).toBe('none');

    clickHeader('stock');
    await waitFor(() => expect(sortState('stock')).toBe('ascending'));

    clickHeader('price');
    await waitFor(() => expect(sortState('price')).toBe('ascending'));

    // Popularity is NOT a column header — it has its own control, and its first
    // click means most-popular-first (:834-837), i.e. descending.
    fireEvent.click(qs<HTMLElement>('.retail-sort-popularity-btn')!);
    await waitFor(() => expect(qs<HTMLElement>('.retail-sort-popularity-btn')!.getAttribute('aria-pressed')).toBe('true'));
    expect(sortState('price')).toBe('none');
  });
});

describe('RetailPosScreen store settings', () => {
  it('reports a failed settings read once and keeps the till usable', async () => {
    mockSettings.mockRejectedValueOnce(new Error('ipc down'));
    await mount();

    await waitFor(() => expect(screen.getByText('Failed to load store settings')).toBeInTheDocument());
    // The failure is a toast, not a dead screen: the catalog still renders and the
    // search box still takes input.
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    const search = qs<HTMLInputElement>('.retail-search-input');
    expect(search).not.toBeNull();
  });
});
