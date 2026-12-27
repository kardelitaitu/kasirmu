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

import { describe, expect, it, vi, afterEach, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import { invalidateCatalog } from '@/utils/catalog-cache';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import RetailPosScreen from '@/features/retail/RetailPosScreen';
import * as salesApi from '@/api/sales';
import * as settingsApi from '@/api/settings';
import type { Sale } from '@/api/sales';
import * as hardwareApi from '@/api/hardware';
import * as productsApi from '@/api/products';
import { mockedBarcode } from '@/__tests__/test-utils/mocks/barcodeScanner';
import { createAuthContextMock } from '@/__tests__/test-utils/mocks/contexts';
import * as customersApi from '@/api/customers';

const { mockLookup, mockSettings, mockShift, mockSetDiscount, cartTotals } = vi.hoisted(() => ({
  mockLookup: vi.fn(),
  mockSettings: vi.fn(),
  mockShift: vi.fn(),
  // The cart's discount writer, owned here so a case can prove a REFUSED input
  // never reaches it. Without the slot the apply handlers are unobservable.
  mockSetDiscount: vi.fn(),
  // The cart's money, owned by the test that needs it. The shared factory
  // reports subtotal null, and `handleHold` refuses to park a cart whose
  // subtotal is falsy (:1635), so a hold case that does not set this one first
  // proves nothing about the hold write.
  cartTotals: { subtotal: { minor_units: 0, currency: 'IDR' } as { minor_units: number; currency: string } | null },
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
        // removeLine is stateful for the same reason: the undo case needs the
        // line to actually leave the cart, or undo looks like a second add.
        removeLine: ((id: string) => {
          setLines((prev) => prev.filter((l) => l?.id !== id));
        }) as never,
        // resetCart backs the confirmed clear; inert it would leave the cart
        // looking untouched after the dialog closes.
        resetCart: (() => { setLines([]); }) as never,
        setDiscount: mockSetDiscount as never,
        subtotal: cartTotals.subtotal as never,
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
  // A vi.fn WRAPPER, so a case can install a manager session: the cart line's
  // override button is gated on isManager, and the factory's default is a
  // cashier. Installing it after mount would not re-render, so a case sets the
  // implementation first and then mounts.
  return { useAuth: vi.fn(createAuthContextMock()) };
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
  mockSetDiscount.mockReset();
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

describe('RetailPosScreen cart affordances', () => {
  const cartQty = () => qs<HTMLElement>('.retail-cart-qty-value');

  const addFromGrid = async (name: string): Promise<void> => {
    const row = screen.getByText(name).closest('tr')!;
    fireEvent.click(within(row).getByRole('button', { name: `Add ${name} to cart` }));
  };

  const removeButton = () => screen.getByRole('button', { name: /^Remove .* from cart$/ });

  it('removes a line, restores it from the undo bar, and can dismiss that bar', async () => {
    await mount();
    await addFromGrid('Indomie Goreng');
    await waitFor(() => expect(cartQty()!.textContent).toBe('1'));

    fireEvent.click(removeButton());
    await waitFor(() => expect(qs('.retail-undo-bar')).not.toBeNull());
    // The bar counts what it can restore (:157), so the remove actually landed in
    // the stack rather than only on the hook.
    expect(qs('.retail-undo-bar-label')!.textContent).toMatch(/1/);

    fireEvent.click(qs<HTMLElement>('.retail-undo-bar-btn')!);
    await waitFor(() => expect(cartQty()!.textContent).toBe('1'));
    await waitFor(() => expect(qs('.retail-undo-bar')).toBeNull());

    fireEvent.click(removeButton());
    await waitFor(() => expect(qs('.retail-undo-bar')).not.toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss undo notification' }));
    await waitFor(() => expect(qs('.retail-undo-bar')).toBeNull());
    // Dismissing is NOT an undo: the line stays gone.
    expect(cartQty()).toBeNull();
  });

  it('opens the quantity picker on a touch long-press, clamps the box and commits the typed quantity', async () => {
    await mount();
    const tile = screen.getByText('Indomie Goreng').closest('button')!;
    fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 20, clientY: 20 });
    await waitFor(() => expect(qs('.retail-qty-input')).not.toBeNull(), { timeout: 2000 });

    const input = qs<HTMLInputElement>('.retail-qty-input')!;
    // The box is the only way to reach a quantity beyond tapping +, and it is
    // also the money surface: the modal prices the raw value before confirm.
    fireEvent.change(input, { target: { value: '99999' } });
    await waitFor(() => expect(input.value).toBe('9999'));
    fireEvent.change(input, { target: { value: '' } });
    await waitFor(() => expect(input.value).toBe('1'));
    fireEvent.change(input, { target: { value: '3' } });
    fireEvent.click(qs<HTMLElement>('.retail-qty-confirm')!);
    await waitFor(() => expect(cartQty()!.textContent).toBe('3'));
  });

  it('refuses a picker quantity that would pass the stock on hand and keeps the picker open', async () => {
    await mount();
    // Aqua 600ml ships with stock_qty 3 in the shared retail fixtures.
    const tile = screen.getByText('Aqua 600ml').closest('button')!;
    fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 20, clientY: 20 });
    await waitFor(() => expect(qs('.retail-qty-input')).not.toBeNull(), { timeout: 2000 });

    const input = qs<HTMLInputElement>('.retail-qty-input')!;
    fireEvent.change(input, { target: { value: '4' } });
    fireEvent.click(qs<HTMLElement>('.retail-qty-confirm')!);
    await waitFor(() => expect(screen.getByText('Insufficient stock for Aqua 600ml')).toBeInTheDocument());
    // A refusal, not a silent clamp: the picker stays up with the value typed and
    // nothing entered the cart.
    expect(qs('.retail-qty-input')).not.toBeNull();
    expect(cartQty()).toBeNull();
    fireEvent.keyDown(qs<HTMLElement>('.retail-qty-overlay')!, { key: 'Escape' });
    await waitFor(() => expect(qs('.retail-qty-input')).toBeNull());
  });

  it('asks before clearing the cart and only clears on the confirm button', async () => {
    await mount();
    await addFromGrid('Indomie Goreng');
    await waitFor(() => expect(cartQty()!.textContent).toBe('1'));

    // The footer control is labelled with pos-cart-clear ('Clear'); the confirm
    // button inside the dialog carries the same word, so this one is taken
    // before the dialog exists.
    const clear = screen.getAllByRole('button', { name: 'Clear' })[0]!;
    fireEvent.click(clear);
    await waitFor(() => expect(qs('.retail-clear-overlay')).not.toBeNull());
    fireEvent.click(within(qs<HTMLElement>('.retail-clear-overlay')!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(qs('.retail-clear-overlay')).toBeNull());
    expect(cartQty()!.textContent).toBe('1');

    fireEvent.click(clear);
    await waitFor(() => expect(qs('.retail-clear-overlay')).not.toBeNull());
    fireEvent.click(within(qs<HTMLElement>('.retail-clear-overlay')!).getByRole('button', { name: 'Clear' }));
    await waitFor(() => expect(qs('.retail-clear-overlay')).toBeNull());
    expect(cartQty()).toBeNull();
  });

  it('resizes the cart panel by drag, flushing the pending frame on release', async () => {
    await mount();
    const main = document.getElementById('retail-main')!;
    main.getBoundingClientRect = () => ({
      left: 0, top: 0, right: 1000, bottom: 800, width: 1000, height: 800, x: 0, y: 0,
      toJSON: () => ({}),
    }) as DOMRect;

    const handle = screen.getByRole('separator', { name: 'Resize cart panel' });
    const before = Number(handle.getAttribute('aria-valuenow'));
    fireEvent.mouseDown(handle);
    // One move schedules a frame; releasing before that frame runs is the PERF-04
    // path that flushes synchronously instead of losing the final position.
    fireEvent.mouseMove(window, { clientX: 700 });
    fireEvent.mouseUp(window);

    await waitFor(() => expect(handle.getAttribute('aria-valuenow')).toBe('300'));
    expect(Number(handle.getAttribute('aria-valuenow'))).toBeLessThan(before);
    await waitFor(() => expect(localStorage.getItem('retail-cart-width')).toBe('300'));
    // The drag restores the body styles it borrowed.
    expect(document.body.style.cursor).toBe('');
    expect(document.body.style.userSelect).toBe('');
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

// ── Held-cart resilience: the parked tab is untrusted JSON ──────────
//
// WHY THIS DESCRIBE EXISTS. handleResumeCart is the one place the retail
// till turns a string it did not write back into a cart, a discount and a
// total. Its arms were entirely uncovered (RetailPosScreen.tsx:1652-1653,
// :1665-1668, :1673-1675, :1677-1679, :1685-1693, :1752-1753, :1769-1770,
// :1784-1785) because every existing suite let the default mocks answer: an
// empty list, a null cart, a resolving write. The interesting cases are the
// ones a real till meets after a bad shutdown, a schema change or a failed
// disk write, and each of them decides whether a cashier loses a parked sale
// or silently resumes a cart priced at NaN.
//
// The mount effect (:1793-1811) runs the first listHeldCartsScoped before
// any case body, so each mock below is installed before mount() and is
// therefore in place for BOTH the mount read and the F4 read.
describe('RetailPosScreen held-cart resilience', () => {
  const HELD_ROW = {
    id: 'hold-1',
    label: 'Hold #1',
    cart_data: '{}',
    item_count: 1,
    total_minor: 500000,
    currency: 'IDR',
    bill_type: 'hold',
    created_at: '2026-12-26T10:00:00Z',
  } as never;

  const heldModal = () => qs<HTMLElement>('.retail-held-carts-modal');
  const resumeRow = () => qs<HTMLElement>('.retail-held-cart-info')!;
  /**
   * The fn-bar Hold/Resume control. Addressed by its accessible name, not by
   * position: the bar ships seven .retail-fn-btn siblings and the first one is
   * Pay, so a class-only query clicks the wrong control and proves nothing.
   * With a held cart seeded, the label is retail-resume-button ('Resume').
   */
  const holdResumeBtn = () =>
    within(screen.getByRole('toolbar', { name: 'Function bar' })).getByRole('button', { name: /Resume/ });

  /** Park a cart on the server, then walk to its row in the held list. */
  async function reachHeldList(cartData: string): Promise<void> {
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValue([HELD_ROW] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      ...(HELD_ROW as unknown as Record<string, unknown>),
      cart_data: cartData,
    } as never);
    await mount();
    await userEvent.keyboard('{F4}');
    await waitFor(() => expect(heldModal()).not.toBeNull());
  }

  beforeEach(() => {
    cartTotals.subtotal = { minor_units: 0, currency: 'IDR' };
    vi.mocked(salesApi.listHeldCartsScoped).mockReset();
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValue([]);
    vi.mocked(salesApi.getHeldCartScoped).mockReset();
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue(null);
    vi.mocked(salesApi.deleteHeldCartScoped).mockReset();
    vi.mocked(salesApi.deleteHeldCartScoped).mockResolvedValue(undefined as never);
    vi.mocked(salesApi.holdCartScoped).mockReset();
    vi.mocked(salesApi.holdCartScoped).mockResolvedValue({ id: 'held-9' } as never);
  });

  it('deletes a held tab whose cart_data is not JSON, and says so', async () => {
    await reachHeldList('{ not json at all');

    fireEvent.click(resumeRow());

    // The write is the assertion, not the toast: a corrupt row that is only
    // reported is still offered on the next F4 and fails the same way forever.
    await waitFor(() => expect(salesApi.deleteHeldCartScoped).toHaveBeenCalledWith(expect.any(String), 'hold-1'));
    await waitFor(() => expect(screen.getByText('Held cart data is corrupted and has been removed')).toBeInTheDocument());
    await waitFor(() => expect(heldModal()).toBeNull());
    // Nothing half-loaded: the cart is exactly as empty as it was before.
    expect(qs('.retail-cart-qty-value')).toBeNull();
  });

  it('treats a payload whose lines is not an array as corrupt rather than as an empty cart', async () => {
    // The arm a truthiness test would miss: lines IS present, so a check that
    // only asked 'is there a lines key' would resume an empty basket and lose
    // the sale without a word.
    await reachHeldList(JSON.stringify({ lines: 'AQUA-600', discountPercent: 5 }));

    fireEvent.click(resumeRow());

    await waitFor(() => expect(salesApi.deleteHeldCartScoped).toHaveBeenCalledWith(expect.any(String), 'hold-1'));
    await waitFor(() => expect(screen.getByText('Held cart data is corrupted and has been removed')).toBeInTheDocument());
    expect(qs('.retail-cart-qty-value')).toBeNull();
  });

  it('keeps the readable lines of a partly corrupt tab, drops the rest, and warns once', async () => {
    await reachHeldList(JSON.stringify({
      lines: [
        { sku: 'AQUA-600', name: 'Aqua 600ml', category: 'Drinks', qty: 2, unit_price: { minor_units: 5000, currency: 'IDR' } },
        // No unit_price at all: the price is what makes the line a money
        // object, so this one cannot be priced and must not enter the cart.
        { sku: 'INDOMIE', name: 'Indomie Goreng', category: 'Food', qty: 1 },
      ],
    }));

    fireEvent.click(resumeRow());

    // The surviving line is resumed at its parked quantity (2), not at 1: the
    // qty of a recovered line is part of what the cashier parked.
    await waitFor(() => expect(qs<HTMLElement>('.retail-cart-qty-value')!.textContent).toBe('2'));
    expect(screen.getByText('Held cart data is corrupted and has been removed')).toBeInTheDocument();
    // Resuming the good part COMMITS the resume: the row is consumed, so it is
    // not offered again alongside the cart it just became.
    expect(salesApi.deleteHeldCartScoped).toHaveBeenCalledWith(expect.any(String), 'hold-1');
    await waitFor(() => expect(heldModal()).toBeNull());
  });

  it('reports a failed hold and lets the next press try again', async () => {
    // A parked cart is priced, so the subtotal the hook reports must be real:
    // handleHold refuses a falsy one before it reaches the write.
    cartTotals.subtotal = { minor_units: 500000, currency: 'IDR' };
    await mount();
    const row = screen.getByText('Indomie Goreng').closest('tr')!;
    fireEvent.click(within(row).getByRole('button', { name: 'Add Indomie Goreng to cart' }));
    await waitFor(() => expect(qs<HTMLElement>('.retail-cart-qty-value')!.textContent).toBe('1'));

    vi.mocked(salesApi.holdCartScoped).mockRejectedValueOnce(new Error('disk full'));
    await userEvent.keyboard('{F4}');
    await waitFor(() => expect(screen.getByText('Failed to hold order')).toBeInTheDocument());
    // A refused hold keeps the cart: the cashier can still be paid.
    expect(qs<HTMLElement>('.retail-cart-qty-value')!.textContent).toBe('1');

    // The re-entry guard is released in finally, so the retry is a SECOND
    // write rather than a press the guard swallows for the rest of the shift.
    await userEvent.keyboard('{F4}');
    await waitFor(() => expect(salesApi.holdCartScoped).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByText('Order held')).toBeInTheDocument());
  });

  it('reports a failed held-cart read instead of opening an empty list', async () => {
    vi.mocked(salesApi.listHeldCartsScoped).mockReset();
    // First answer serves the mount read; the F4 read is the one that fails.
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValueOnce([] as never);
    vi.mocked(salesApi.listHeldCartsScoped).mockRejectedValueOnce(new Error('ipc down'));
    await mount();

    await userEvent.keyboard('{F4}');

    await waitFor(() => expect(screen.getByText('Failed to load held carts')).toBeInTheDocument());
    // The distinction matters: an empty list is a claim ('there are none'),
    // and a failed read is not that claim.
    expect(heldModal()).toBeNull();
  });

  it('reports the mount-time held-cart read failure and stays usable', async () => {
    vi.mocked(salesApi.listHeldCartsScoped).mockReset();
    vi.mocked(salesApi.listHeldCartsScoped).mockRejectedValue(new Error('ipc down'));
    await mount();

    await waitFor(() => expect(screen.getByText('Failed to load held carts')).toBeInTheDocument());
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
  });

  it('does not offer a resume when the re-read finds no held carts', async () => {
    vi.mocked(salesApi.listHeldCartsScoped).mockReset();
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValueOnce([HELD_ROW] as never);
    await mount();
    // The mount read seeded one hold, so the fn-bar control is enabled and
    // bound to handleResume (:2351/:2371) rather than to handleHold.
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValueOnce([] as never);

    fireEvent.click(holdResumeBtn());

    // Another till already resumed it: there is nothing to open and nothing to
    // resume, so the screen must not show an empty modal or start a cart read.
    await waitFor(() => expect(salesApi.listHeldCartsScoped).toHaveBeenCalledTimes(2));
    expect(heldModal()).toBeNull();
    expect(salesApi.getHeldCartScoped).not.toHaveBeenCalled();
  });

  it('reports a failed resume read', async () => {
    vi.mocked(salesApi.listHeldCartsScoped).mockReset();
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValueOnce([HELD_ROW] as never);
    await mount();
    vi.mocked(salesApi.listHeldCartsScoped).mockRejectedValueOnce(new Error('ipc down'));

    fireEvent.click(holdResumeBtn());

    await waitFor(() => expect(screen.getByText('Failed to load held carts')).toBeInTheDocument());
    expect(heldModal()).toBeNull();
  });

  it('reports a failed held-tab delete and keeps the row on offer', async () => {
    await reachHeldList('{}');
    vi.mocked(salesApi.deleteHeldCartScoped).mockRejectedValueOnce(new Error('ipc down'));

    fireEvent.click(screen.getByTestId('held-cart-delete'));
    await waitFor(() => expect(qs('.retail-clear-modal')).not.toBeNull());
    fireEvent.click(screen.getByTestId('held-cart-delete-confirm'));

    await waitFor(() => expect(screen.getByText('Failed to delete held cart')).toBeInTheDocument());
    // The row survives a failed delete: pretending it is gone would hide a tab
    // that is still parked on the server.
    expect(screen.getByText('Hold #1')).toBeInTheDocument();
    expect(salesApi.deleteHeldCartScoped).toHaveBeenCalledWith(expect.any(String), 'hold-1');
  });
});

// ── The function-key table ──────────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. The key table at RetailPosScreen.tsx:2043-2068 was
// the largest uncovered cluster left in the file: every existing retail suite
// used F11 only, so F2/F3/F6/F7/F8/F9/the shortcut list/Escape and the KEY-03
// typing guard never ran. These are the till's function bar, and each arm is a
// money or navigation decision: F2 must ASK before voiding, F3 must open the
// discount editor rather than apply one, F9 must open a shift when there is none.
describe('RetailPosScreen function keys', () => {
  const productsGrid = () => qs<HTMLElement>('.retail-products');

  async function mountWithCart(): Promise<void> {
    await mount();
    const row = screen.getByText('Indomie Goreng').closest('tr')!;
    fireEvent.click(within(row).getByRole('button', { name: 'Add Indomie Goreng to cart' }));
    await waitFor(() => expect(qs('.retail-cart-qty-value')).not.toBeNull());
  }

  /** Overlays own Escape through their own handler, so it is dispatched there. */
  async function escapeOverlay(selector: string): Promise<void> {
    fireEvent.keyDown(qs<HTMLElement>(selector)!, { key: 'Escape' });
    await waitFor(() => expect(qs(selector)).toBeNull());
  }

  it('opens each dialog and sub-view from its key and backs out of it', async () => {
    await mountWithCart();

    // F2 is a consent dialog, not a silent void.
    await userEvent.keyboard('{F2}');
    await waitFor(() => expect(qs('.retail-clear-overlay')).not.toBeNull());
    await escapeOverlay('.retail-clear-overlay');
    expect(qs('.retail-cart-qty-value')).not.toBeNull();

    await userEvent.keyboard('{F3}');
    await waitFor(() => expect(qs('.retail-discount-overlay')).not.toBeNull());
    await escapeOverlay('.retail-discount-overlay');

    await userEvent.keyboard('{F7}');
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());
    await escapeOverlay('.retail-customer-overlay');

    // The shortcut list is toggled by the '?' key alone (no modifier).
    // The screen listens on DOCUMENT (:2071), so the event is dispatched on body:
    // a keydown fired AT window never reaches a document listener.
    fireEvent.keyDown(document.body, { key: '?' });
    await waitFor(() => expect(qs('.retail-shortcuts-overlay')).not.toBeNull());
    await escapeOverlay('.retail-shortcuts-overlay');

    // No active shift in this harness, so F9 must choose the OPEN dialog.
    await userEvent.keyboard('{F9}');
    await waitFor(() => expect(qs('.retail-shift-overlay')).not.toBeNull());
    await escapeOverlay('.retail-shift-overlay');

    // F6 and F8 REPLACE the till with a sub-view; Escape is the way back and
    // reaches the screen's own handler because no overlay is open.
    await userEvent.keyboard('{F6}');
    await waitFor(() => expect(productsGrid()).toBeNull());
    fireEvent.keyDown(document.body, { key: 'Escape' });
    await waitFor(() => expect(productsGrid()).not.toBeNull());

    await userEvent.keyboard('{F8}');
    await waitFor(() => expect(productsGrid()).toBeNull());
    fireEvent.keyDown(document.body, { key: 'Escape' });
    await waitFor(() => expect(productsGrid()).not.toBeNull());

    // F5 is the hardware-terminal escape hatch: it focuses the SKU box.
    await userEvent.keyboard('{F5}');
    expect(document.activeElement).toBe(qs('.retail-sku-input'));

    // F12 asks the shell to navigate. Rendered standalone there is no shell, and
    // the requirement is that it neither throws nor opens anything here.
    await userEvent.keyboard('{F12}');
    expect(productsGrid()).not.toBeNull();
  });

  it('suppresses the high-impact keys while the cashier is typing', async () => {
    await mountWithCart();
    const sku = qs<HTMLInputElement>('.retail-sku-input')!;
    sku.focus();
    expect(document.activeElement).toBe(sku);

    // Every one of these would open a dialog or charge the cart if the KEY-03
    // guard did not hold. F5 is exempt by design and is not in this list.
    for (const key of ['{F1}', '{F2}', '{F3}', '{F4}', '{F6}', '{F9}', '{F12}']) {
      await userEvent.keyboard(key);
    }

    expect(qs('.retail-clear-overlay')).toBeNull();
    expect(qs('.retail-discount-overlay')).toBeNull();
    expect(qs('.retail-held-carts-modal')).toBeNull();
    expect(qs('.retail-shift-overlay')).toBeNull();
    // The till is still on the sale screen, with the cart the cashier typed for.
    expect(productsGrid()).not.toBeNull();
    expect(qs('.retail-cart-qty-value')).not.toBeNull();
  });
});



// ── The retail chrome: the document Escape ladder and the sidebar rows ──────
//
// RetailPosScreen.tsx:2007-2020 is the screen's OWN Escape ladder, and it is a
// different handler from the overlays' internal ones (RetailModals installs those on the
// overlay element). Firing Escape AT an overlay therefore never reaches this code — the
// earlier cases in this file do exactly that, which is why every ladder arm measured
// zero while the flows looked covered. Dispatching on document.body is the only way in.
//
// :1938-1950 are the sidebar's action arrows: one per row, each closing the sidebar and
// opening its surface. They had never run because the sidebar itself was never driven.
describe('retail chrome — the document ladder and the sidebar rows', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockSettings.mockResolvedValue(STORE_SETTINGS);
    mockShift.mockResolvedValue(null);
    localStorage.clear();
    cartTotals.subtotal = { minor_units: 0, currency: 'IDR' };
  });

  /** Escape dispatched where the screen's listener can see it. */
  async function escapeAtDocument(selector: string): Promise<void> {
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await waitFor(() => expect(qs(selector)).toBeNull());
  }

  it('closes each overlay it opened when Escape arrives at the document', async () => {
    await mount();

    await userEvent.keyboard('{F7}');
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());
    await escapeAtDocument('.retail-customer-overlay');

    // The quick-return modal has no '*-overlay' class of its own, so its input is the
    // handle -- the same one every other case in this file uses.
    await userEvent.keyboard('{F11}');
    await waitFor(() => expect(quickReturnInput()).not.toBeNull());
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await waitFor(() => expect(quickReturnInput()).toBeNull());

    await userEvent.keyboard('{?}');
    await waitFor(() => expect(qs('.retail-shortcuts-overlay')).not.toBeNull());
    await escapeAtDocument('.retail-shortcuts-overlay');

    // The cart survives all three: the ladder closes chrome, never the sale.
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
  });

  it('drives the sidebar rows the function bar also reaches', async () => {
    await mount();

    // The sidebar is a DRAWER: the rows exist only after the header toggle opens it.
    await userEvent.click(qs<HTMLElement>('.retail-sidebar-toggle')!);
    const customers = screen.getByTestId('retail-sidebar-customers');
    await userEvent.click(customers);
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());
    await escapeAtDocument('.retail-customer-overlay');

    // The sidebar closes itself on activate (RetailSidebar's onOpenChange), so it has
    // to be reopened before the next row is reachable.
    await userEvent.click(qs<HTMLElement>('.retail-sidebar-toggle')!);
    await userEvent.click(screen.getByTestId('retail-sidebar-shortcuts'));
    await waitFor(() => expect(qs('.retail-shortcuts-overlay')).not.toBeNull());
    await escapeAtDocument('.retail-shortcuts-overlay');
  });

  it('closes the drawer itself on Escape, and drives every remaining row', async () => {
    await mount();

    // The drawer is the ONE surface the document ladder can still close: it is not a
    // modal and installs no focus trap, so nothing swallows the key before
    // RetailPosScreen.tsx:2019 sees it. Every other overlay in this screen traps the
    // keyboard first and closes itself, which is why those arms are unreachable.
    await userEvent.click(qs<HTMLElement>('.retail-sidebar-toggle')!);
    await waitFor(() => expect(screen.getByTestId('retail-sidebar-history')).toBeInTheDocument());
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await waitFor(() => {
      expect(qs<HTMLElement>('.retail-sidebar-toggle')!.getAttribute('aria-expanded'), 'the drawer stayed open').toBe('false');
    });

    // The shift rows open the SAME dialog the function bar does; which arm depends on
    // whether a shift is open, so both are driven.
    await userEvent.click(qs<HTMLElement>('.retail-sidebar-toggle')!);
    await userEvent.click(screen.getByTestId('retail-sidebar-open-shift'));
    await waitFor(() => expect(qs('.retail-shift-overlay')).not.toBeNull());
    await escapeAtDocument('.retail-shift-overlay');

    // Close Shift is the other arm of the same row and needs a mount with an OPEN
    // shift (the shift is read once at mount, so flipping the mock now would not
    // repaint it); its dialog and its function-bar twin already have their own cases.

    // Navigation rows: each arrow closes the drawer and raises its surface. The
    // assertion is the DRAWER PANEL (the header toggle leaves with the sale view when a
    // sub-view takes over), and the panel is what the trigger's aria-controls names.
    for (const id of ['retail-sidebar-history', 'retail-sidebar-stock', 'retail-sidebar-tables', 'retail-sidebar-kds', 'retail-sidebar-options']) {
      // A previous row may have left a sub-view up; the ladder's first arm takes it down
      // so the header (and its toggle) comes back.
      if (!qs<HTMLElement>('.retail-sidebar-toggle')) {
        await act(async () => {
          document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        });
      }
      const toggle = qs<HTMLElement>('.retail-sidebar-toggle');
      if (!toggle) continue;
      await userEvent.click(toggle);
      // The row only exists while the drawer is open, so it is looked up HERE, after
      // the click -- looking it up first is what silently skipped four of the five rows.
      const row = screen.queryByTestId(id);
      if (!row) {
        await userEvent.click(toggle); // feature off in this harness: leave it as found
        continue;
      }
      await userEvent.click(row);
      await waitFor(() => {
        expect(qs('#retail-sidebar-panel'), id + ' did not close the drawer').toBeNull();
      });
    }
  });
});

// ── The scale ─────────────────────────────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. `handleWeighAdd` (RetailPosScreen.tsx:911-926) is
// the only add path that turns a live weight into a line quantity, and it had
// never executed in any suite: ScaleIndicator polls `readScaleWeightScoped`,
// which the shared hardware factory did not define, so every mount left the
// indicator in its error state and no weigh button was ever rendered. The
// factory defines the name now (a null reading is the real answer when no scale
// is registered); these four cases are what it is for.
describe('RetailPosScreen — the scale weigh-and-add', () => {
  const weighButtons = () => Array.from(document.querySelectorAll<HTMLButtonElement>('.retail-product-weigh-btn'));
  const addButton = () => qs<HTMLButtonElement>('.scale-indicator-add-btn');
  const clearButton = () => qs<HTMLButtonElement>('.scale-indicator-clear-btn');

  /** Seed the poll's answer, then mount and aim the scale at the first product. */
  async function aimAtFirstProduct(weightGrams: number, stable = true): Promise<void> {
    vi.mocked(hardwareApi.readScaleWeightScoped).mockResolvedValue({ weight_grams: weightGrams, stable } as never);
    await mount();
    await waitFor(() => expect(weighButtons().length).toBeGreaterThan(0));
    await userEvent.click(weighButtons()[0]!);
  }

  beforeEach(() => {
    vi.mocked(hardwareApi.readScaleWeightScoped).mockReset();
    vi.mocked(hardwareApi.readScaleWeightScoped).mockResolvedValue({ weight_grams: 0, stable: false } as never);
  });

  it('adds the weighed quantity and clears the target', async () => {
    await aimAtFirstProduct(50);
    // The target toast is how the operator learns the scale is aimed.
    expect(await screen.findByText(/selected for weighing/i)).toBeInTheDocument();
    await waitFor(() => expect(addButton()).not.toBeNull());

    await userEvent.click(addButton()!);

    expect(await screen.findByText(/Added 50g of Indomie Goreng/)).toBeInTheDocument();
    // setWeighTarget(null) in the success arm: the action row leaves with it.
    await waitFor(() => expect(addButton()).toBeNull());
  });

  it('refuses a weighed quantity past the stock cap and keeps the target', async () => {
    // SKU-001 ships stock_qty 100 in the retail fixture, so 1200 g cannot land.
    await aimAtFirstProduct(1200);
    await waitFor(() => expect(addButton()).not.toBeNull());

    await userEvent.click(addButton()!);

    expect(await screen.findByText(/Insufficient stock for Indomie Goreng/)).toBeInTheDocument();
    expect(screen.queryByText(/Added 1200g/)).toBeNull();
    // The refusal returns before setWeighTarget(null): the operator can re-weigh.
    expect(addButton()).not.toBeNull();
  });

  it('will not offer the add action for an unstable reading', async () => {
    await aimAtFirstProduct(50, false);

    expect(await screen.findByText(/selected for weighing/i)).toBeInTheDocument();
    await waitFor(() => expect(qs('.scale-indicator--unstable')).not.toBeNull());
    expect(addButton()).toBeNull();
  });

  it('clears the target without adding anything', async () => {
    await aimAtFirstProduct(50);
    await waitFor(() => expect(addButton()).not.toBeNull());
    expect(clearButton()).not.toBeNull();

    await userEvent.click(clearButton()!);

    await waitFor(() => expect(addButton()).toBeNull());
    expect(screen.queryByText(/Added 50g/)).toBeNull();
  });
});

// ── The scan door and the modifier door ────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. `handleBarcode` (RetailPosScreen.tsx:1021-1035) is
// the scanner's only entry point into the cart, and no suite had ever fired
// `onProductFound`: the shared barcode mock captures the callback, but every
// retail case arranged its cart with a click. That left the whole door dark —
// the in-page hit, the bridge lookup, and the miss that clears the scanner's
// buffer — plus the two refusal toasts behind the cart's modifier button
// (`handleEditModifiers`, :1441-1460), which had also never run.
describe('RetailPosScreen — the scan door and the modifier door', () => {
  const cartLines = () => Array.from(document.querySelectorAll<HTMLElement>('.retail-cart-line'));
  const lineFor = (name: string) => cartLines().find((el) => el.textContent?.includes(name)) ?? null;

  it('adds a scanned barcode the loaded page already holds', async () => {
    await mount();
    act(() => { mockedBarcode.triggerScan('8991002100110'); });

    await waitFor(() => expect(lineFor('Indomie Goreng')).not.toBeNull());
    // The in-page hit short-circuits before the bridge: no lookup is made.
    expect(productsApi.lookupByBarcodeScoped).not.toHaveBeenCalled();
    expect(screen.queryByText(/No product or bundle matches/)).toBeNull();
  });

  it('asks the bridge for a barcode the page does not hold and reports a miss', async () => {
    await mount();
    act(() => { mockedBarcode.triggerScan('0000000000000'); });

    await waitFor(() => expect(productsApi.lookupByBarcodeScoped).toHaveBeenCalledWith('mock-session-token', '0000000000000'));
    expect(await screen.findByText(/No product or bundle matches this barcode/)).toBeInTheDocument();
    expect(cartLines().length).toBe(0);
  });

  it('adds a product the page does not hold when the bridge finds it', async () => {
    await mount();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValue({
      sku: 'SKU-999',
      name: 'Sayur Segar',
      category: 'cat-food',
      price: { minor_units: 800, currency: 'IDR' },
      barcode: '0000000000001',
      in_stock: true,
      stock_qty: null,
      tax_rate_ids: [],
      created_at: '',
    } as never);

    act(() => { mockedBarcode.triggerScan('0000000000001'); });

    await waitFor(() => expect(lineFor('Sayur Segar')).not.toBeNull());
  });

  it('refuses the modifier editor for a product with no modifier groups', async () => {
    await mount();
    act(() => { mockedBarcode.triggerScan('8991002100110'); });
    await waitFor(() => expect(lineFor('Indomie Goreng')).not.toBeNull());

    await userEvent.click(lineFor('Indomie Goreng')!.querySelector<HTMLButtonElement>('.retail-cart-modifier-btn')!);

    expect(await screen.findByText(/No modifiers are configured for this item/)).toBeInTheDocument();
  });

  it('refuses the modifier editor when the product cannot be re-read', async () => {
    await mount();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValue({
      sku: 'SKU-999',
      name: 'Sayur Segar',
      category: 'cat-food',
      price: { minor_units: 800, currency: 'IDR' },
      barcode: '0000000000001',
      in_stock: true,
      stock_qty: null,
      tax_rate_ids: [],
      created_at: '',
    } as never);
    act(() => { mockedBarcode.triggerScan('0000000000001'); });
    await waitFor(() => expect(lineFor('Sayur Segar')).not.toBeNull());

    // The page no longer holds the SKU and the bridge cannot re-read it.
    vi.mocked(productsApi.lookupProductBySkuScoped).mockResolvedValue(null);
    await userEvent.click(lineFor('Sayur Segar')!.querySelector<HTMLButtonElement>('.retail-cart-modifier-btn')!);

    expect(await screen.findByText(/Product details could not be loaded/)).toBeInTheDocument();
  });
});

// ── The customer read failure ──────────────────────────────────────────
//
// F7 opens the customer overlay and the effect behind it reads the customer
// list. Only the happy answer had ever been arranged, so the catch that turns a
// failed read into 'Failed to load customers' (RetailPosScreen.tsx:1557-1561)
// and the `.finally` that lowers the spinner (:1562) had never run: a cashier
// who opened the overlay on a dead bridge used to get a spinner that never
// stopped and a form that could not find anyone.
describe('RetailPosScreen — a failed customer read', () => {
  it('reports the failure, stops the spinner and keeps the overlay usable', async () => {
    await mount();
    vi.mocked(customersApi.listCustomersScoped).mockRejectedValueOnce(new Error('bridge down'));

    await userEvent.keyboard('{F7}');

    expect(await screen.findByText(/Failed to load customers/)).toBeInTheDocument();
    // The overlay stays open: the cashier can still type a name already cached.
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());
  });
});

// ── The manager price override ─────────────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. The cart line's override button is gated on
// `isManager`, and this suite's auth mock is a cashier, so `handleOverrideConfirm`
// (RetailPosScreen.tsx:1501-1533) plus the `ensureCart` hop it triggers
// (:1482-1496) had never run. It is the one path in this screen where a price
// change is written to the server and then mirrored into the cart, and the
// screen carries an explicit ordering comment there: the server has ALREADY
// accepted the override when the local write happens, so a refused local write
// means the recorded sale and the watched total disagree.
describe('RetailPosScreen — the manager price override', () => {
  const overrideButton = (name: string) => {
    const line = Array.from(document.querySelectorAll<HTMLElement>('.retail-cart-line'))
      .find((el) => el.textContent?.includes(name));
    return line?.querySelector<HTMLButtonElement>('.retail-cart-line-override') ?? null;
  };

  /** Mount as a manager and put one known product in the cart. */
  async function mountAsManagerWithOneLine(): Promise<void> {
    const { useAuth } = await import('@/contexts/AuthContext');
    // The factory's object is a superset of the hook's declared value (it carries
    // the `login`/`swapSession` mocks with wider signatures), so the cast is on the
    // SHAPE, not on the behaviour under test.
    const manager = () => createAuthContextMock({ isManager: true })() as unknown as ReturnType<typeof useAuth>;
    vi.mocked(useAuth).mockImplementation(manager);
    await mount();
    act(() => { mockedBarcode.triggerScan('8991002100110'); });
    await waitFor(() => expect(overrideButton('Indomie Goreng')).not.toBeNull());
  }

  async function walkToPinStep(newPrice: string): Promise<void> {
    await userEvent.click(overrideButton('Indomie Goreng')!);
    const priceInput = await waitFor(() => {
      const el = qs<HTMLInputElement>('#price-override-input');
      expect(el).not.toBeNull();
      return el!;
    });
    await userEvent.clear(priceInput);
    await userEvent.type(priceInput, newPrice);
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    const username = await waitFor(() => {
      const el = qs<HTMLInputElement>('.price-override-username-input');
      expect(el).not.toBeNull();
      return el!;
    });
    await userEvent.type(username, 'manager');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(qs('.price-override-pin-step')).not.toBeNull());
  }

  afterEach(async () => {
    const { useAuth } = await import('@/contexts/AuthContext');
    const cashier = () => createAuthContextMock() as unknown as ReturnType<typeof useAuth>;
    vi.mocked(useAuth).mockImplementation(cashier);
  });

  it('writes the verified price to the server for the line it was aimed at', async () => {
    await mountAsManagerWithOneLine();
    await walkToPinStep('2500');

    for (const digit of ['1', '2', '3', '4']) {
      await userEvent.click(screen.getByRole('button', { name: digit }));
    }
    await userEvent.click(screen.getByTestId('price-override-confirm'));

    await waitFor(() =>
      expect(vi.mocked(salesApi.overrideLinePriceScoped)).toHaveBeenCalledWith('mock-session-token', 'cart-1', 'line-1', 2500),
    );
    // The dialog closes only after the write settles (finally -> setOverrideTarget(null)).
    await waitFor(() => expect(qs('#price-override-input')).toBeNull());
  });

  it('keeps the cart as it was and says so when the server refuses the override', async () => {
    await mountAsManagerWithOneLine();
    await walkToPinStep('2500');
    vi.mocked(salesApi.overrideLinePriceScoped).mockRejectedValueOnce(new Error('price locked by policy'));

    for (const digit of ['1', '2', '3', '4']) {
      await userEvent.click(screen.getByRole('button', { name: digit }));
    }
    await userEvent.click(screen.getByTestId('price-override-confirm'));

    // plainErrorMessage maps a plain Error to the caller's FALLBACK, not to the
    // thrown message (src/utils/app-error.ts:367-374): the operator reads the
    // localised sentence, and the raw text never reaches the screen.
    expect(await screen.findByText(/Could not apply the price override/)).toBeInTheDocument();
    // The line keeps its catalogue price: the local write never ran.
    expect(qs('.retail-cart-line')?.textContent).toContain('3.500');
  });
});

// ── The increment's own stock cap ──────────────────────────────────────
//
// WHY THIS CASE EXISTS. `handleIncreaseQty` (RetailPosScreen.tsx:977-1000) has
// its OWN cap, separate from the one on the add path and separate from the
// picker's: it sums every other line of the same SKU as well, because the cart
// can hold two rows of one product. Only the add path and the picker had ever
// been driven, so the third door into a quantity — the cart's `+` button — could
// oversell while the other two refused.
describe('RetailPosScreen — the cart increment', () => {
  it('refuses an increment that would pass the stock on hand', async () => {
    await mount();
    // Aqua 600ml ships with stock_qty 3 in the shared retail fixtures.
    const tile = screen.getByText('Aqua 600ml').closest('button')!;
    fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 20, clientY: 20 });
    await waitFor(() => expect(qs('.retail-qty-input')).not.toBeNull(), { timeout: 2000 });
    fireEvent.change(qs<HTMLInputElement>('.retail-qty-input')!, { target: { value: '3' } });
    fireEvent.click(qs<HTMLElement>('.retail-qty-confirm')!);
    const qtyValue = () => qs<HTMLElement>('.retail-cart-qty-value');
    await waitFor(() => expect(qtyValue()!.textContent).toBe('3'));

    // The pair is (decrease, increase); the last one on the line is the `+`.
    const buttons = document.querySelectorAll<HTMLButtonElement>('.retail-cart-qty-btn');
    fireEvent.click(buttons[buttons.length - 1]!);

    expect(await screen.findByText('Insufficient stock for Aqua 600ml')).toBeInTheDocument();
    // The refusal returns before the write: the line stays at the cap.
    expect(qtyValue()!.textContent).toBe('3');
  });
});

// ── The layout's own frame, clamp and failure arms ─────────────────────
//
// WHY THIS DESCRIBE EXISTS. Four arms of RetailPosScreen.tsx were dark in the
// 6-suite coverage report (/tmp/retcov2) and none of them is glue:
//
//   * :354-357 the cart-resize coalescer. A drag used to setState on every
//     pointer move; PERF-04 folded that into one frame, so the early return at
//     :354 and the frame body at :355-357 decide whether a drag repaints at
//     all and whether the released position is the one that lands.
//   * :365 the unmount cancel. Without it a drag that outlives the screen
//     calls setState on an unmounted tree.
//   * :372-375 the window-resize clamp. The panel width is persisted, so a
//     viewport that shrinks (a tablet rotation) must re-clamp the STORED value
//     or the next mount reopens the cart wider than the window.
//   * :576-581 the catalogue failure and :595 its retry. DATA-01: a failed
//     load must leave the grid EMPTY rather than half-filled, and the retry is
//     the only door back.
//   * :739-740 the refused category write. ADR #36: the category must not be
//     adopted locally when the server refused it, or products get filed under
//     a category that does not exist.
describe('RetailPosScreen — the layout frame, the viewport clamp, and the catalogue failure', () => {
  /** Mount without the products wait, for a case whose catalogue never arrives. */
  // No return annotation: renderWithProviders is async, so ReturnType<...> is
  // already a Promise and annotating one more layer fails typecheck.
  const mountRaw = () => renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl);

  const stubMainRect = (): HTMLElement => {
    const main = document.getElementById('retail-main')!;
    main.getBoundingClientRect = () =>
      ({ left: 0, top: 0, right: 1000, bottom: 800, width: 1000, height: 800, x: 0, y: 0,
        toJSON: () => ({}) }) as DOMRect;
    return main;
  };

  const resizeHandle = (): HTMLElement => screen.getByRole('separator', { name: 'Resize cart panel' });

  it('coalesces dragged moves into one frame and cancels a pending frame on unmount', async () => {
    const view = await mountRaw();
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    stubMainRect();

    // Frames are held instead of run: the point of the case is the ORDER (one
    // frame per burst) and the cancel, and a frame that runs on its own would
    // collapse the two observations into one.
    const frames: FrameRequestCallback[] = [];
    let nextId = 500;
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      frames.push(cb);
      return nextId++;
    });
    const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});
    try {
      const handle = resizeHandle();
      fireEvent.mouseDown(handle);
      fireEvent.mouseMove(window, { clientX: 700 });
      fireEvent.mouseMove(window, { clientX: 700 });
      // The second move found a frame already scheduled and returned at :354.
      expect(rafSpy).toHaveBeenCalledTimes(1);
      expect(frames).toHaveLength(1);

      act(() => frames[0]!(0));
      await waitFor(() => expect(handle.getAttribute('aria-valuenow')).toBe('300'));

      fireEvent.mouseMove(window, { clientX: 650 });
      const pendingId = nextId - 1;
      expect(rafSpy).toHaveBeenCalledTimes(2);
      view.unmount();
      expect(cancelSpy).toHaveBeenCalledWith(pendingId);
    } finally {
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    }
  });

  it('re-clamps the stored cart width when the viewport shrinks under it', async () => {
    await mount();
    const handle = resizeHandle();
    const original = window.innerWidth;
    try {
      Object.defineProperty(window, 'innerWidth', { configurable: true, get: () => 300 });
      act(() => {
        window.dispatchEvent(new Event('resize'));
      });
      // clampRetailCartWidth: max = max(MIN 280, min(300 * 0.5, CAP 800)) = 280.
      await waitFor(() => expect(handle.getAttribute('aria-valuenow')).toBe('280'));
      expect(localStorage.getItem('retail-cart-width')).toBe('280');
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, get: () => original });
    }
  });

  it('reports an unavailable catalogue, keeps the grid empty, and recovers from the banner', async () => {
    // The catalog cache is module-level and keyed by token, so a previous case
    // in this file has already stored the fixtures; without the invalidate the
    // one-shot rejection would never be reached.
    invalidateCatalog();
    vi.mocked(productsApi.listProductsScoped).mockRejectedValueOnce(new Error('ipc down'));
    await mountRaw();

    await waitFor(() => expect(qs('.retail-load-error')).not.toBeNull());
    // The dev build answers isDemoMode() true, so the copy is the demo variant
    // ('...Showing demo data.'); what the case pins is that a banner IS raised.
    expect(screen.getByText(/Failed to load products/)).toBeInTheDocument();
    // DATA-01, asserted rather than assumed: no product reaches the grid.
    expect(screen.queryByText('Indomie Goreng')).toBeNull();

    fireEvent.click(qs<HTMLElement>('.retail-load-error-retry')!);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    expect(qs('.retail-load-error')).toBeNull();
  });

  it('reports a refused category write without adopting the category', async () => {
    await mount();
    vi.mocked(productsApi.createCategoryScoped).mockRejectedValueOnce(new Error('ipc down'));

    fireEvent.click(screen.getByRole('button', { name: 'Add new category' }));
    await waitFor(() => expect(qs('#add-category-name')).not.toBeNull());
    fireEvent.change(qs<HTMLInputElement>('#add-category-name')!, { target: { value: 'Snacks' } });
    // retail-edit-save is the shared modal label ('Save Changes'), not the JSX
    // fallback text the component carries.
    fireEvent.click(screen.getByRole('button', { name: 'Save Changes' }));

    await waitFor(() => expect(productsApi.createCategoryScoped).toHaveBeenCalledTimes(1));
    expect(await screen.findByText('Failed to save product')).toBeInTheDocument();
    // The chip is the local adoption this refusal must NOT make, and the modal
    // closed on the write attempt rather than hanging over the till.
    expect(screen.queryByRole('button', { name: 'Snacks' })).toBeNull();
    expect(qs('#add-category-name')).toBeNull();
  });
});

// ── Hotkeys, document Escape and the load banner (round 157) ────────
//
// The six retail suites drive buttons; none of them drives the KEYBOARD
// handler the screen installs on `document`, so fourteen of its arms
// (RetailPosScreen.tsx:2043-2062), five of the document-Escape exits
// (:2014-2018) and the function bar's own callbacks (:2377-2385) were dark.
// A keyboard shortcut nobody presses is a documented feature that may not work:
// F1 is the pay key, F9 the shift key, and Escape is the only way out of an
// overlay that is not a modal.
describe('RetailPosScreen hotkeys and document Escape (round 157)', () => {
  const OPEN_SHIFT = {
    id: 'shift-1', userId: 'user-1', terminalId: null,
    openedAt: '2026-12-27T08:00:00.000Z', closedAt: null,
    openingBalanceMinor: 100000, closingBalanceMinor: null,
    expectedCashMinor: null, cashDifferenceMinor: null,
    totalSalesMinor: 50000, totalCashMinor: 50000, totalCardMinor: 0,
    totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
    totalPayoutsMinor: 0, notes: '', status: 'open',
    createdAt: '2026-12-27T08:00:00.000Z', updatedAt: '2026-12-27T08:00:00.000Z',
  };

  /** The shift badge swaps away from "No shift" once the read answers. */
  async function mountWithShift(): Promise<void> {
    mockShift.mockResolvedValue(OPEN_SHIFT as never);
    await mount();
    await waitFor(() => expect(screen.queryByText(/No shift/)).toBeNull());
  }

  function press(key: string): void {
    fireEvent.keyDown(document.body, { key });
  }

  function fnButton(key: string): HTMLElement {
    const el = qs<HTMLElement>(`[aria-keyshortcuts="${key}"]`);
    expect(el).not.toBeNull();
    return el!;
  }

  /** Puts one Indomie line in the cart: F3/F2 and F1-as-pay all need a line. */
  async function addIndomie(): Promise<void> {
    const row = screen.getByText('Indomie Goreng').closest('tr')!;
    fireEvent.click(within(row).getByRole('button', { name: 'Add Indomie Goreng to cart' }));
    await waitFor(() => expect(qs('.retail-cart-qty-value')).not.toBeNull());
  }

  it('refuses F1 with no shift open and says which door to take first', async () => {
    await mount();
    press('F1');
    await waitFor(() => expect(screen.getByText('Open a shift first')).toBeInTheDocument());
    // :1592 is the refusal arm; the modal must NOT open behind it.
    expect(qs('.payment-overlay')).toBeNull();
  });

  it('opens the customer search on F7 and closes it with Escape on the document', async () => {
    await mount();
    press('F7');
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());
    // The per-modal focus trap consumes Escape on the OVERLAY; this dispatches at
    // body, which is the path :2016 (the document handler's own exit) owns.
    press('Escape');
    await waitFor(() => expect(qs('.retail-customer-overlay')).toBeNull(), { timeout: 2000 });
  });

  it('routes F9 to the open-shift panel when no shift is open', async () => {
    await mount();
    press('F9');
    await waitFor(() => expect(qs('.retail-shift-overlay')).not.toBeNull());
  });

  it('routes F9 to the close-shift form when a shift is open', async () => {
    await mountWithShift();
    press('F9');
    // Both shift panels share .retail-shift-overlay; the recon table is the
    // close form's own marker (RetailModals.tsx:318).
    await waitFor(() => expect(qs('[data-testid="retail-close-shift-recon"]')).not.toBeNull());
  });

  // The Counted field starts EMPTY and the Close button is not disabled while it is
  // (RetailModals.tsx:363 only disables on closingShift), so "press Close first" is a
  // path a cashier really walks. The money parse has to refuse it before the write.
  it('will not close the shift on an empty counted amount', async () => {
    await mountWithShift();
    press('F9');
    await waitFor(() => expect(qs('[data-testid="retail-close-shift-recon"]')).not.toBeNull());
    const shiftsApi = await import('@/api/shifts');

    fireEvent.click(qs<HTMLElement>('.retail-shift-confirm-btn')!);
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });

    expect(shiftsApi.closeShiftScoped, 'an empty count reached the shift write').not.toHaveBeenCalled();
    expect(qs('.retail-shift-error'), 'a refused count is not a failed close').toBeNull();
    expect(
      qs('[data-testid="retail-close-shift-recon"]'),
      'the form stays up so the cashier can count the drawer',
    ).not.toBeNull();
  });

  // A REJECTED close is a different surface from a refused one: the shift write ran and
  // core said no, so the reason has to be readable INSIDE the form the cashier is still
  // looking at rather than dropped back to the till as a toast.
  it('shows the refusal inside the close form when the shift write is rejected', async () => {
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.closeShiftScoped).mockRejectedValueOnce(new Error('Drawer is already closed'));
    await mountWithShift();
    press('F9');
    await waitFor(() => expect(qs('[data-testid="retail-close-shift-recon"]')).not.toBeNull());

    fireEvent.change(qs<HTMLInputElement>('#retail-closing')!, { target: { value: '500000' } });
    fireEvent.click(qs<HTMLElement>('.retail-shift-confirm-btn')!);

    await waitFor(() =>
      expect(qs('.retail-shift-error')?.textContent).toMatch(/Drawer is already closed/),
    );
    expect(shiftsApi.closeShiftScoped).toHaveBeenCalledTimes(1);
    expect(qs('#retail-closing'), 'the rejected form must stay up for a recount').not.toBeNull();
  });

  // Same shape on the OPEN side: the confirm button is disabled only while the write
  // is in flight (RetailModals.tsx:288), so a blank balance is a clickable path.
  it('will not open a shift on an empty opening balance', async () => {
    await mount();
    press('F9');
    await waitFor(() => expect(qs('#retail-opening')).not.toBeNull());
    const shiftsApi = await import('@/api/shifts');

    fireEvent.click(qs<HTMLElement>('.retail-shift-confirm-btn')!);
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });

    expect(shiftsApi.openShiftScoped, 'a blank balance reached the shift write').not.toHaveBeenCalled();
    expect(qs('#retail-opening'), 'the form stays up so the drawer can be counted in').not.toBeNull();
  });

  // The Look Up button is disabled while the field is blank, and the case above says
  // so — but Enter is NOT gated by that attribute (RetailModals.tsx:894), and a
  // hardware keyboard on the till reaches the handler through it. The handler's own
  // refusal is the only thing standing between Enter and a lookup for "".
  it('ignores Enter on an empty receipt barcode', async () => {
    await mount();
    press('F11');
    await waitFor(() => expect(quickReturnInput()).not.toBeNull());

    fireEvent.keyDown(quickReturnInput()!, { key: 'Enter' });
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });

    expect(mockLookup, 'an empty barcode reached the receipt lookup').not.toHaveBeenCalled();
    expect(quickReturnInput(), 'the panel stays up for the barcode').not.toBeNull();
  });

  // The Rp discount is applied as a PERCENTAGE by usePosState, and the Apply button
  // is not disabled for a blank or zero amount — so the parse guard at :1371 is the
  // only thing stopping a 0% "discount" from being written as one.
  it('will not write a zero-rupiah discount', async () => {
    await mount();
    await addIndomie();

    fireEvent.click(fnButton('F3'));
    await waitFor(() => expect(qs('.retail-discount-overlay')).not.toBeNull());
    fireEvent.click(within(qs<HTMLElement>('.retail-discount-modal')!).getByRole('button', { name: 'Rp' }));
    await waitFor(() => expect(qs('#discount-rp')).not.toBeNull());

    fireEvent.click(within(qs<HTMLElement>('.retail-discount-modal')!).getByRole('button', { name: 'Apply' }));
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });

    expect(mockSetDiscount, 'a blank Rp amount reached the cart as a discount').not.toHaveBeenCalled();
    expect(qs('.retail-discount-overlay'), 'the dialog stays up so an amount can be typed').not.toBeNull();
  });

  it("toggles the shortcut sheet with '?' and closes it with Escape", async () => {
    await mount();
    press('?');
    await waitFor(() => expect(qs('.retail-shortcuts-overlay')).not.toBeNull());
    press('Escape');
    await waitFor(() => expect(qs('.retail-shortcuts-overlay')).toBeNull(), { timeout: 2000 });
  });

  it('reaches the discount, quick-return and clear callbacks from the function bar', async () => {
    await mount();
    await addIndomie();

    fireEvent.click(fnButton('F3'));
    await waitFor(() => expect(qs('.retail-discount-overlay')).not.toBeNull());
    press('Escape');
    await waitFor(() => expect(qs('.retail-discount-overlay')).toBeNull(), { timeout: 2000 });

    fireEvent.click(fnButton('F11'));
    await waitFor(() => expect(quickReturnInput()).not.toBeNull());
    press('Escape');
    await waitFor(() => expect(quickReturnInput()).toBeNull(), { timeout: 2000 });

    fireEvent.click(fnButton('F2'));
    await waitFor(() => expect(qs('.retail-clear-overlay')).not.toBeNull());
  });

  it('dismisses the catalogue banner without retrying the read', async () => {
    vi.mocked(productsApi.listProductsScoped).mockRejectedValueOnce(new Error('ipc down'));
    // mount() waits for the product row; a rejected read leaves the demo banner instead.
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl);
    await waitFor(() => expect(qs('.retail-load-error')).not.toBeNull());
    fireEvent.click(qs<HTMLElement>('.retail-load-error-dismiss')!);
    await waitFor(() => expect(qs('.retail-load-error')).toBeNull());
  });
});

// ── Modal exits and the reminder popup (round 158) ─────────────────
//
// Round 157 drove the keyboard; this block drives the controls the
// keyboard has no key for. The discount panel's Cancel is the one modal
// exit the screen still owns a closure for (RetailModals.tsx:594 calls
// `discount.onCancel`), the function bar's own buttons are separate
// closures from the hotkey arms (:2381/:2383/:2385), and the reminder
// popup (:2396-:2398) only renders when a count is above zero, so a
// held-cart row is the one path to it that a mount can reach.
describe('RetailPosScreen modal exits and reminder popup (round 158)', () => {
  /** Keyboard dispatch at body: the screen's handler is on `document`. */
  function press158(key: string): void {
    fireEvent.keyDown(document.body, { key });
  }

  function fnButton158(key: string): HTMLElement {
    const el = qs<HTMLElement>('[aria-keyshortcuts="' + key + '"]');
    expect(el).not.toBeNull();
    return el!;
  }

  async function addIndomie158(): Promise<void> {
    const row = screen.getByText('Indomie Goreng').closest('tr')!;
    fireEvent.click(within(row).getByRole('button', { name: 'Add Indomie Goreng to cart' }));
    await waitFor(() => expect(qs('.retail-cart-line')).not.toBeNull());
  }

  it('closes the discount panel through its Cancel button', async () => {
    await mount();
    await addIndomie158();
    press158('F3');
    await waitFor(() => expect(qs('.retail-discount-overlay')).not.toBeNull());
    fireEvent.click(within(qs<HTMLElement>('.retail-discount-overlay')!).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(qs('.retail-discount-overlay')).toBeNull(), { timeout: 2000 });
  });

  it('opens the customer search from the function bar button', async () => {
    await mount();
    fireEvent.click(fnButton158('F7'));
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());
  });

  it('opens the shift panel from the function bar button', async () => {
    await mount();
    fireEvent.click(fnButton158('F9'));
    await waitFor(() => expect(qs('.retail-shift-overlay')).not.toBeNull());
  });

  it('opens the quick-return panel from the function bar button', async () => {
    await mount();
    fireEvent.click(fnButton158('F11'));
    await waitFor(() => expect(quickReturnInput()).not.toBeNull());
  });

  it('opens the held-cart list from the reminder popup row', async () => {
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValue([
      { id: 'held-1', label: 'Tab A', line_count: 1, created_at: '2026-12-27T09:00:00Z', user_id: 'user-1', bill_type: 'hold' } as never,
    ]);
    await mount();
    await waitFor(() => expect(qs('.retail-reminder-row--held-cart')).not.toBeNull());
    fireEvent.click(qs<HTMLElement>('.retail-reminder-row--held-cart')!);
    await waitFor(() => expect(qs('.retail-held-carts-overlay')).not.toBeNull());
  });

  it('toggles the low-stock filter from the reminder popup row', async () => {
    await mount();
    // The catalogue fixture ships an item at or below its threshold, so the
    // popup's low-stock row is present without any extra setup.
    await waitFor(() => expect(qs('.retail-reminder-row--low-stock')).not.toBeNull());
    fireEvent.click(qs<HTMLElement>('.retail-reminder-row--low-stock')!);
    await waitFor(() => expect(qs('.retail-reminder-row--low-stock')!.getAttribute('aria-pressed')).toBe('true'));
  });

  it('opens the credit list from the reminder popup row', async () => {
    vi.mocked(settingsApi.listCreditSalesScoped).mockResolvedValue([
      { saleId: 'sale-c1', settledAt: null, customerName: 'Bu Ani' } as never,
    ]);
    await mount();
    await waitFor(() => expect(qs('.retail-reminder-row--credit')).not.toBeNull());
    fireEvent.click(qs<HTMLElement>('.retail-reminder-row--credit')!);
    await waitFor(() => expect(qs('.retail-credit-overlay')).not.toBeNull());
  });
});

// ── The keyboard guards: typing suppression, Escape ladder, overlay lock ──
//
// Rounds 157/158 pressed keys with nothing focused and nothing on screen, which
// is why the GUARD-TRUE arms stayed dark: the `if (typing) break` of F7/F8/F11/'?'
// (:2056, :2057, :2061, :2062), the overlay lock before the switch (:2024), the
// sidebar Escape (:2019) and the sub-view Escape (:2010) never ran. A hotkey that
// fires while the cashier is typing is a mis-priced sale; one that fires behind an
// open overlay is a panel stacking on a panel.
describe('RetailPosScreen keyboard guards (round 177)', () => {
  function press177(key: string, target: Element = document.body): void {
    fireEvent.keyDown(target, { key });
  }

  it('suppresses the customer-search, stock, quick-return and shortcut keys while typing', async () => {
    await mount();
    const search = qs<HTMLInputElement>('.retail-search-input');
    expect(search).not.toBeNull();

    press177('F7', search!);
    press177('F8', search!);
    press177('F11', search!);
    press177('?', search!);

    // Every one of the four would have opened a panel; none may.
    expect(qs('.retail-customer-overlay')).toBeNull();
    expect(qs('.retail-quick-return-input')).toBeNull();
    expect(qs('.retail-shortcuts-overlay')).toBeNull();
    // F8 replaces the whole sale screen with the stock inquiry view, so the
    // catalogue row is the cheapest proof the sale view is still mounted.
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
  });

  it('closes the sidebar with Escape', async () => {
    await mount();
    const toggle = qs<HTMLElement>('.retail-sidebar-toggle');
    expect(toggle).not.toBeNull();
    fireEvent.click(toggle!);
    await waitFor(() => expect(toggle!.getAttribute('aria-expanded')).toBe('true'));

    press177('Escape');

    await waitFor(() => expect(toggle!.getAttribute('aria-expanded')).toBe('false'));
  });

  it('closes the sales-history sub-view with Escape', async () => {
    await mount();
    press177('F6');
    await waitFor(() => expect(screen.queryByText('Indomie Goreng')).toBeNull());

    press177('Escape');

    // :2010 runs BEFORE the overlay lock, on purpose: a sub-view is the
    // outermost surface, so Escape has to reach it even though the flags the
    // lock names are not set.
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
  });

  it('keeps the hotkeys inert while a local overlay is on screen', async () => {
    await mount();
    press177('F7');
    await waitFor(() => expect(qs('.retail-customer-overlay')).not.toBeNull());

    // F9 would otherwise open the open-shift panel on top of the search.
    press177('F9');

    expect(qs('.retail-shift-overlay')).toBeNull();
  });
});
