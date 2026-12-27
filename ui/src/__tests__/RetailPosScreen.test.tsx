// ── RetailPosScreen tests — fast rendering + navigation ─────────
//
// Covers: rendering, products/categories, search, keyboard shortcuts,
// hold/resume, barcode registration, credit reminders, table
// management, KDS navigation. Fast isolated tests that don't trigger
// the payment modal or long-press timers. 24 tests.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, renderWithProvidersSync, rerenderWithProviders } from '@/__tests__/test-utils/render';
import { createUsePosStateMock } from '@/__tests__/test-utils/mocks/usePosState';
import { mockedBarcode } from '@/__tests__/test-utils/mocks/barcodeScanner';
import { retailProducts } from '@/__tests__/test-utils/mocks/retailPos';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import RetailPosScreen from '@/features/retail/RetailPosScreen';
import { useTheme } from '@/app/ThemeProvider';
import type { ReactNode } from 'react';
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

vi.mock('@/api/products', async () => {
  const { createRetailProductsApiMock } =
    await import('@/__tests__/test-utils/mocks/retailPos');
  return createRetailProductsApiMock();
});

vi.mock('@/api/shifts', async () => {
  const { createShiftsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createShiftsApiMock({
    // The bridge returns Ok(None) when no shift is open (crates/kasirmu-bridge/
    // src/shifts.rs:346), and ui/src/api/shifts.ts types it ShiftDto | null. A
    // REJECTION therefore means the read failed, not "no shift" — modelling it
    // as a rejection is what made a failed read render as "No shift".
    getActiveShiftScoped: vi.fn(() => Promise.resolve(null)),
  });
});

vi.mock('@/api/settings', async () => {
  const { createSettingsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createSettingsApiMock({
    getStoreSettingsScoped: vi.fn(() =>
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
  return createSalesApiMock();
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

// Mutable so a test can SWITCH STORES; declared ABOVE the factory so the mock closes
// over it, and createWorkspaceContextMock reads it live on every render.
const wsState = vi.hoisted(() => ({ sessionToken: 'mock-session-token' }));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { createWorkspaceContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  // Pass wsState ITSELF, not wsState.sessionToken: the factory closes over the
  // object, so a later mutation is seen. Passing the VALUE captures it at
  // registration time and the switch is invisible -- measured, not theorised.
  return createWorkspaceContextMock({ get sessionToken() { return wsState.sessionToken; } });
});

const catFtl = `
  category-cat-food = Makanan
  category-cat-drink = Minuman
`;

function ToggleThemeWrapper({ children }: { children: ReactNode }) {
  const { setTheme } = useTheme();
  return (
    <div>
      <button type="button" onClick={() => setTheme('dark')}>Dark</button>
      <button type="button" onClick={() => setTheme('light')}>Light</button>
      {children}
    </div>
  );
}

// ── Helper to click "All Categories" button ──────────────────────

async function showAllProducts() {
  // The category strip is the ARIA tab pattern (restaurant POS parity), so
  // "All Categories" is a tab, not a button.
  const allTab = await screen.findByRole('tab', { name: /^all categories$/i });
  if (allTab) await userEvent.click(allTab);
}

// ── Tests ─────────────────────────────────────────────────────────

describe('RetailPosScreen — rendering', () => {
  beforeEach(async () => {
    // The store-switch cases MUTATE this and it must not leak: a case that starts with
    // the token already at its target value sees no change, so its effect never re-runs
    // and it races nothing while still passing. Found by bisecting this suite -- with
    // the shift case ahead of the store-settings case the latter saw ONE read, and
    // exactly two with that predecessor removed.
    wsState.sessionToken = 'mock-session-token';
    mockedBarcode.reset();
    const sp = await import('@/features/sales/usePosState');
    vi.mocked(sp.usePosState).mockReset();
    vi.mocked(sp.usePosState).mockReturnValue(createUsePosStateMock());
    // The global test-setup beforeEach calls vi.clearAllMocks(), which clears
    // call HISTORY but keeps mock IMPLEMENTATIONS. Any test that resolves a
    // held-carts read therefore leaks that answer into the next test in this
    // file, which is why the suite was order-dependent. Reset the two reads
    // the held-cart tests override so each test starts from the api mock
    // defaults, matching the intent of this block.
    const sales = await import('@/api/sales');
    vi.mocked(sales.listHeldCartsScoped).mockReset();
    vi.mocked(sales.getHeldCartScoped).mockReset();
    // Same reason, for the two reads the store-switch and shift-badge cases override:
    // a surviving `mockResolvedValue` leaks an open shift into every later case.
    const shifts = await import('@/api/shifts');
    vi.mocked(shifts.getActiveShiftScoped).mockReset();
    const settings = await import('@/api/settings');
    vi.mocked(settings.getStoreSettingsScoped).mockReset();
  });

  it('renders the store header with name, branch, and clock', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('TOKO TEST')).toBeInTheDocument());
    expect(screen.getByText(/Cabang A/)).toBeInTheDocument();
    expect(screen.getByText('Jl. Contoh No. 123')).toBeInTheDocument();
    // The cashier identity was removed from the Store POS header in 945fbb505
    // (the header now carries store name, branch, clock and shift only).
    expect(document.querySelector('.retail-header-cashier')).toBeNull();
  });

  it('shows empty cart state initially', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText(/Cart is empty/)).toBeInTheDocument());
  });

  it('renders the function bar with all shortcut buttons', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    expect(screen.getByText('F2')).toBeInTheDocument();
    expect(screen.getByText('F3')).toBeInTheDocument();
    expect(screen.getByText('F4')).toBeInTheDocument();
    expect(screen.getByText('F5')).toBeInTheDocument();
    expect(screen.getByText('F9')).toBeInTheDocument();
    expect(screen.getByText('F10')).toBeInTheDocument();
  });

  it('exposes one main landmark and one named function-bar region (axe region/landmark-one-main)', async () => {
    // Measured 2026-12-16 on the dev mock at 1440x900 with ?memos=2: axe
    // reported landmark-one-main plus 101 region nodes because #retail-main was
    // a div outside any landmark, and the function bar sat outside one too.
    // Every control and the whole product table must be inside a landmark.
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    const main = screen.getByRole('main');
    expect(main.id).toBe('retail-main');
    expect(main.querySelector('.retail-products-column')).not.toBeNull();
    expect(main.querySelector('.retail-cart')).not.toBeNull();
    const region = screen.getByRole('region', { name: 'Function bar' });
    expect(region.querySelector('.retail-fn-bar')).not.toBeNull();
    // The cart totals card is inside <main>, so it must not become a page footer
    // (contentinfo must stay top-level).
    expect(document.querySelectorAll('footer')).toHaveLength(0);
  });

  // A store switch must not let a SLOWER earlier shift read win (guard added in
  // 116803906). The sink is the header shift badge, one of three distinct strings.
  //
  // Order by CALL COUNT, and the two arms answer DISTINCTLY (a shift, then null).
  it('ignores a slower earlier shift read after a token change', async () => {
    let releaseStale: (v: unknown) => void = () => {};
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });

    const shifts = await import('@/api/shifts');
    // Read 1 (store A) held open; read 2 answers null at once.
    vi.mocked(shifts.getActiveShiftScoped).mockImplementationOnce(() => stalePending as never);
    vi.mocked(shifts.getActiveShiftScoped).mockResolvedValue(null as never);

    const view = renderWithProvidersSync(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(shifts.getActiveShiftScoped).toHaveBeenCalledTimes(1));

    wsState.sessionToken = 'mock-session-token-2';
    await act(async () => {
      rerenderWithProviders(view, <RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    });
    await waitFor(() => expect(shifts.getActiveShiftScoped).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByText(/No shift/)).toBeInTheDocument());

    // Only NOW does the store-A read settle, after store B already won.
    await act(async () => {
      releaseStale({ id: 'shift-from-store-a', totalSalesMinor: 99000, openedAt: new Date().toISOString(), closedAt: null, status: 'open' });
      await stalePending;
    });

    // The guard held: the late shift did not replace the idle badge.
    expect(screen.getByText(/No shift/)).toBeInTheDocument();
  });


  // A store switch must not let a SLOWER earlier store-settings read win (eee76b542).
  // THE SINK IS MONEY: `storeSettings.currency` feeds minorUnitExponent() when parsing
  // the opening and closing drawer balances and the manual discount, so IDR (exponent
  // 0) against USD (exponent 2) misreads those amounts by a factor of 100.
  //
  // The observable is the shift badge, which formats `totalSalesMinor` with
  // `storeSettings.currency` (RetailHeader.tsx:95): the SAME 99000 minor units render as
  // a different AMOUNT, not merely a different settings object. The locale renders it as
  // '$ 990,00', which is asserted with the comma rather than a dot.
  //
  // This case depends on the beforeEach restoring wsState.sessionToken. Without it an
  // earlier store-switch case leaves the token already at its target value, the switch
  // is a NO-OP, the effect never re-runs, and the test would pass while racing nothing.
  it('ignores a slower earlier store-settings read after a token change', async () => {
    let releaseStale: (v: unknown) => void = () => {};
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });

    const settings = await import('@/api/settings');
    const shifts = await import('@/api/shifts');

    // A shift is open so the badge renders a formatted amount at all. Set for EVERY read,
    // not once: the token switch re-issues this read, and a once-value would leave the
    // second one on the module default (a rejection), clearing the badge before the
    // assertion -- measured, not guessed.
    vi.mocked(shifts.getActiveShiftScoped).mockResolvedValue({
      id: 'shift-1', totalSalesMinor: 99000, openedAt: new Date().toISOString(), closedAt: null, status: 'open',
    } as never);

    // Read 1 (store A, held open) answers IDR; read 2 (store B) answers USD.
    vi.mocked(settings.getStoreSettingsScoped).mockReturnValueOnce(stalePending as never);
    vi.mocked(settings.getStoreSettingsScoped).mockReturnValueOnce(
      Promise.resolve({ name: 'TOKO B', address: '', taxId: '', currency: 'USD', branch: '', logo: '' }) as never,
    );

    const view = renderWithProvidersSync(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(settings.getStoreSettingsScoped).toHaveBeenCalledTimes(1));

    wsState.sessionToken = 'mock-session-token-2';
    await act(async () => {
      rerenderWithProviders(view, <RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    });
    await waitFor(() => expect(settings.getStoreSettingsScoped).toHaveBeenCalledTimes(2));

    // Store B is USD: the same minor units format as $ 990,00 rather than IDR's 99.000.
    await waitFor(() => {
      expect(screen.getByText(/990,00/)).toBeInTheDocument();
    });

    // Only NOW does store A's IDR settings settle, after store B already won.
    await act(async () => {
      releaseStale({ name: 'TOKO A', address: '', taxId: '', currency: 'IDR', branch: '', logo: '' });
      await stalePending;
    });

    // The guard held: the amount is still formatted as USD, not IDR.
    expect(screen.getByText(/990,00/)).toBeInTheDocument();
  });

  it('displays "No shift" badge when no active shift', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText(/No shift/)).toBeInTheDocument());
  });

  it('re-enables the function bar after closing the shift and dismissing its summary', async () => {
    // Measured on the dev mock 2026-12-17 at 960x600: after Close Shift -> Done
    // the function bar's Customer / Open Shift buttons did nothing because the
    // closed-shift form gate (showCloseShift) was never reset on success, so
    // isAnyOverlayOpen() stayed true forever.
    const shifts = await import('@/api/shifts');
    const now = new Date().toISOString();
    const openShift = {
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: now, closedAt: null,
      openingBalanceMinor: 100000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 50000, totalCashMinor: 50000, totalCardMinor: 0,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: now, updatedAt: now,
    };
    vi.mocked(shifts.getActiveShiftScoped).mockResolvedValue(openShift as never);
    vi.mocked(shifts.closeShiftScoped).mockResolvedValueOnce({
      ...openShift, status: 'closed', closedAt: now,
      closingBalanceMinor: 500000, expectedCashMinor: 50000, cashDifferenceMinor: 0,
    } as never);

    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    const closeBtn = await screen.findByRole('button', { name: /Close Shift/i });
    await userEvent.click(closeBtn);
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(dialog.querySelector('input')!, { target: { value: '500000' } });
    await userEvent.click(within(dialog).getByRole('button', { name: /^Close$/i }));
    await waitFor(() => expect(shifts.closeShiftScoped).toHaveBeenCalled());
    await screen.findByText('Shift Closed');
    await userEvent.click(screen.getByRole('button', { name: /^Done$/i }));
    await waitFor(() => expect(screen.queryByText('Shift Closed')).not.toBeInTheDocument(), { timeout: 1500 });

    await userEvent.click(screen.getByRole('button', { name: /Customer/i }));
    await waitFor(() => expect(screen.getByText('Select Customer')).toBeInTheDocument());
  });

  // A REJECTED active-shift read is not "no shift open" — the bridge answers
  // Ok(None) for that. Collapsing the failure to null made the header assert
  // "No shift" and made Pay tell the cashier to open a shift first, for a read
  // that never answered at all.
  it('says the shift is unknown when the read fails, not "No shift"', async () => {
    const shifts = await import('@/api/shifts');
    vi.mocked(shifts.getActiveShiftScoped).mockRejectedValueOnce(new Error('Server offline'));

    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText(/Shift unknown/)).toBeInTheDocument());
    expect(screen.queryByText(/^No shift$/)).toBeNull();
  });

  it('loads and displays products', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await showAllProducts();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
    expect(screen.getByText('Nasi Goreng Spesial')).toBeInTheDocument();
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();
  });

  // ── SERVICE items are sellable here, not just creatable ──────────────
  //
  // `'service'` is the third value of the closed `product_type` set
  // (migration 20261020_product_type_check.sql:41) and is backend-supported:
  // `products_stock_query.rs:403` reads `is_service` and SKIPS stock deduction. But
  // this grid filtered on `'retail'` alone and the restaurant grid on `'restaurant'`
  // alone, so a service item — an installation fee, an hourly rate — could be created
  // from ProductManagementScreen and then never added to a sale in EITHER workspace.
  // A type the UI can write but no grid can sell is the write-only shape.
  it('shows a service item on the grid, not just in the catalog', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    expect(screen.getByText('Installation Fee')).toBeInTheDocument();
  });

  it('shows low-stock badge for products with stock_qty <= 5', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await waitFor(() => expect(screen.getByText('3')).toBeInTheDocument());
  });

  it('filters to low-stock products when reminder row is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());

    // Click the low-stock reminder row — filter on
    const lowStockRow = document.querySelector('.retail-reminder-row--low-stock')!;
    expect(lowStockRow).toBeInTheDocument();
    await userEvent.click(lowStockRow);

    // Only Aqua (stock_qty=3 <= 5) should remain visible
    await waitFor(() => expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument());
    expect(screen.queryByText('Teh Botol Sosro')).not.toBeInTheDocument();
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();

    // Click again — filter off, all products return
    await userEvent.click(lowStockRow);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();
  });

  it('renders category filter buttons', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText(/All Categories/i)).toBeInTheDocument());
    expect(screen.getByText('Makanan')).toBeInTheDocument();
    expect(screen.getByText('Minuman')).toBeInTheDocument();
  });

  it('filters products by category', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.click(screen.getByText('Minuman'));
    expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument();
    expect(screen.queryByText('Nasi Goreng Spesial')).not.toBeInTheDocument();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();
  });

  it('clears category filter when clicking "All"', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.click(screen.getByText('Minuman'));
    expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument();
    await userEvent.click(screen.getByText(/All Categories/i));
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
  });

  // ── Search ───────────────────────────────────────────────────

  it('searches products by name', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    const searchInput = screen.getByPlaceholderText('Cari produk\u2026');
    await userEvent.type(searchInput, 'Teh');
    expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
  });

  it('searches products by SKU', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    const searchInput = screen.getByPlaceholderText('Cari produk\u2026');
    await userEvent.type(searchInput, 'SKU-004');
    expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument();
    expect(screen.getAllByText('Aqua 600ml').length).toBeGreaterThanOrEqual(1);
  });

  it('clears search when clicking the clear button', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    const searchInput = screen.getByPlaceholderText('Cari produk\u2026');
    await userEvent.type(searchInput, 'Teh');
    const clearButton = screen.getByLabelText('Clear search');
    await userEvent.click(clearButton);
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
  });

  it('shows empty state when no products match search', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    const searchInput = screen.getByPlaceholderText('Cari produk\u2026');
    await userEvent.type(searchInput, 'ZZZZZZ');
    expect(screen.getByText(/No products match your search/)).toBeInTheDocument();
  });

  // ── Barcode registration ─────────────────────────────────────

  it('registers the barcode scanner on mount', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(mockedBarcode.useBarcodeScanner).toHaveBeenCalled());
  });

  // ── Keyboard shortcuts / non-interaction ─────────────────────

  it('shows shortcuts overlay on ? key', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('?');
    expect(screen.getByText(/Keyboard Shortcuts/)).toBeInTheDocument();
  });

  // ── Held-cart discount restore ───────────────────────────────────
  //
  // The resume path validates every line it restores and then restored the
  // discount with a TRUTHINESS test on an `unknown`:
  //   if (data['discountPercent']) setDiscount(data['discountPercent'] as number, ...)
  // The main POS already guards the identical field with a typeof check
  // (features/sales/hooks/usePosHeldCarts.ts:209), so the retail copy had
  // drifted. A STRING passes a truthiness test, and setDiscount does
  // Math.round(percent) -- Math.round of a non-numeric string is NaN, and
  // Math.max(0, Math.min(100, NaN)) is still NaN because every comparison
  // against NaN is false.
  //
  // NaN then FAILS the `discountPercent <= 0` guard in usePosState without
  // taking its early return, so the memos carry on to `100 - NaN` and the
  // cart total becomes NaN minor units -- not merely an unvoided discount.

  /** Drive the real resume path: reminder -> held list -> resume. */
  async function resumeHeldCartWith(discountPercent: unknown) {
    const posState = await import('@/features/sales/usePosState');
    const sales = await import('@/api/sales');
    const setDiscount = vi.fn();
    vi.mocked(posState.usePosState).mockReturnValue(
      createUsePosStateMock({ setDiscount }),
    );
    const cartData = JSON.stringify({ lines: [], discountPercent });
    vi.mocked(sales.listHeldCartsScoped).mockResolvedValue([{
      id: 'held-1',
      label: 'Hold #1',
      cart_data: cartData,
      item_count: 0,
      total_minor: 0,
      currency: 'IDR',
      bill_type: 'hold',
    }] as never);
    vi.mocked(sales.getHeldCartScoped).mockResolvedValue({
      id: 'held-1',
      cart_data: cartData,
    } as never);
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl);
    // handleResume (RetailPosScreen.tsx:1238-1241) auto-resumes when exactly
    // ONE held cart exists, so the list modal never opens for a single row.
    await userEvent.click(await screen.findByRole('button', { name: /resume/i }));
    await waitFor(() => {
      expect(vi.mocked(sales.getHeldCartScoped)).toHaveBeenCalled();
    });
    return setDiscount;
  }

  it('does not restore a discount from a non-numeric cart field', async () => {
    const setDiscount = await resumeHeldCartWith('abc');

    // The whole point: setDiscount is where Math.round(NaN) would enter.
    expect(setDiscount).not.toHaveBeenCalled();
  });

  it('ignores an object discount rather than passing it through', async () => {
    const setDiscount = await resumeHeldCartWith({ pct: 10 });
    expect(setDiscount).not.toHaveBeenCalled();
  });

  it('restores a numeric discount from a held cart', async () => {
    const setDiscount = await resumeHeldCartWith(25);
    // The guard is a typeof test, not a blanket refusal: a real number must
    // still restore, or the fix would be "never resume a discount".
    expect(setDiscount).toHaveBeenCalledWith(25, '');
  });

  it('shows hold warning when no cart items', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    const holdBtn = await screen.findByRole('button', { name: /F4.*Hold/i });
    expect(holdBtn).toBeDisabled();
  });

  it('hides credit reminders button when no outstanding credits', async () => {
    const sp = await import('@/features/sales/usePosState');
    vi.mocked(sp.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: 'cat-food', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    expect(screen.queryByText(/Credit Reminders/)).not.toBeInTheDocument();
  });

  // ── Table Management ─────────────────────────────────────────

  it('renders the Tables button when TABLE_MANAGEMENT feature is enabled', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    expect(screen.getByRole('button', { name: /table/i })).toBeInTheDocument();
  });

  it('hides the Tables button when TABLE_MANAGEMENT feature is disabled', async () => {
    const settingsApi = await import('@/api/settings');
    vi.mocked(settingsApi.getEnabledFeatures).mockResolvedValueOnce({
      features: ['simple-retail', 'cash-payment'],
    });
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    expect(screen.queryByRole('button', { name: /table/i })).not.toBeInTheDocument();
  });

  it('opens TableManagementScreen when the Tables button is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /table/i }));
    await waitFor(() => expect(screen.getByTestId('table-management-screen')).toBeInTheDocument());
    expect(screen.getByText('Table Management Floor Plan')).toBeInTheDocument();
  });

  it('dismisses TableManagementScreen when the back button is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /table/i }));
    await waitFor(() => expect(screen.getByTestId('table-management-screen')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /back/i }));
    await waitFor(() => expect(screen.queryByTestId('table-management-screen')).not.toBeInTheDocument());
    expect(screen.getByText('F1')).toBeInTheDocument();
  });

  // ── KDS (F12) shortcut ──────────────────────────────────────

  it('F12 navigates to KDS workspace via onNavigate', async () => {
    const onNavigate = vi.fn();
    await renderWithProviders(<RetailPosScreen onNavigate={onNavigate} />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{F12}');
    expect(onNavigate).toHaveBeenCalledWith('kds');
  });

  it('F12 button in function bar calls onNavigate with kds', async () => {
    const onNavigate = vi.fn();
    await renderWithProviders(<RetailPosScreen onNavigate={onNavigate} />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /F12/i }));
    expect(onNavigate).toHaveBeenCalledWith('kds');
  });

  it('does not crash when F12 is pressed and onNavigate is undefined', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{F12}');
    expect(screen.queryByTestId('kds-screen')).not.toBeInTheDocument();
  });

  // ── Low-stock filter (Ctrl+L) shortcut ─────────────────────

  it('shows filtered indicator when low-stock filter is active', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());

    // No indicator before filtering
    expect(screen.queryByText(/filtered/i)).not.toBeInTheDocument();

    // Toggle on
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.getByText(/filtered/i)).toBeInTheDocument());

    // Toggle off — indicator disappears
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.queryByText(/filtered/i)).not.toBeInTheDocument());
  });

  it('clears the low-stock filter from the strip itself (pointer affordance, not just Ctrl+L)', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.getByText(/filtered/i)).toBeInTheDocument());

    // The status region carries the count; the Clear control sits BESIDE it,
    // not inside a live region (a focusable child inside role=status is
    // announced as part of the status and is easy for screen readers to miss).
    const indicator = document.querySelector('.retail-filter-indicator')!;
    const status = indicator.querySelector('[role="status"]')!;
    const clear = screen.getByRole('button', { name: /clear the low-stock filter/i });
    expect(status.contains(clear)).toBe(false);
    expect(indicator.contains(clear)).toBe(true);

    await userEvent.click(clear);
    await waitFor(() => expect(screen.queryByText(/filtered/i)).not.toBeInTheDocument());
    expect(screen.queryByRole('button', { name: /clear the low-stock filter/i })).not.toBeInTheDocument();
    // Unfiltered list is back.
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
  });

  it('stacks the low-stock filter strip above the product pane in the left column', async () => {
    // Regression: the strip used to be a direct child of the flex-row .retail-main,
    // where it rendered as a tall ~171px column that squeezed the product pane
    // (measured at 1440x900: indicator w171 h811, products pushed to x171 w915).
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.getByText(/filtered/i)).toBeInTheDocument());

    const indicator = document.querySelector('.retail-filter-indicator')!;
    const column = document.querySelector('.retail-products-column')!;
    const products = document.querySelector('.retail-products')!;
    const main = document.getElementById('retail-main')!;

    expect(column).not.toBeNull();
    expect(column.parentElement).toBe(main);
    expect(column.contains(indicator)).toBe(true);
    expect(column.contains(products)).toBe(true);
    // The strip and the product pane are siblings inside the column, not siblings of the cart.
    expect(indicator.parentElement).toBe(column);
    expect(main.children).not.toContain(indicator);
  });

  it('Ctrl+K opens the credit reminders list', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{Control>}k{/Control}');
    await waitFor(() => expect(screen.getByRole('heading', { name: /credit reminders/i })).toBeInTheDocument());
  });

  it('settles a credit sale once for a double tap while the first is in flight', async () => {
    // The credit list is a real write surface that had never been exercised: before this
    // case no test in the suite named `settleCreditScoped` at all, so a double tap here was
    // invisible.
    //
    // `RetailModals.tsx:387` disables the row button on `settlingId === c.saleId` -- a
    // STATE guard, so React commits it on its next render, after the second dispatch of a
    // real double tap. Unlike the batch handlers, this one is per-row: a different row can
    // legitimately settle concurrently, which is why the guard is per-sale rather than global
    // and why the same-task case is the one that matters.
    //
    // The backend does not refuse the replay either:
    //   UPDATE payments SET settled_at = ?1 WHERE sale_id = ?2 AND method = 'credit'
    // (crates/kasirmu-bridge/src/settings.rs:657) -- no status predicate, no idempotency key,
    // and it writes on ZERO matched rows without checking `rows`, so it reports success even
    // for a sale that was already settled or was never a credit sale. A double tap therefore
    // moves `settled_at` to a LATER timestamp: the payment record now claims the credit was
    // cleared a second time, and the first timestamp is gone -- the round-143 last-write-wins
    // shape, on a payment.
    const sp = await import('@/features/sales/usePosState');
    vi.mocked(sp.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: 'cat-food', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    const { createSettingsApiMock } = await import('@/__tests__/test-utils/mocks/api');
    const settingsMock = createSettingsApiMock({
      getStoreSettingsScoped: vi.fn(() =>
        Promise.resolve({ name: 'TOKO TEST', address: '', taxId: '', currency: 'IDR', branch: '', logo: '' })),
      listCreditSalesScoped: vi.fn(() => Promise.resolve([
        { saleId: 'sale-c1', total: { minor_units: 35000, currency: 'IDR' },
          createdAt: '2026-07-01T10:00:00Z', settledAt: null },
      ])),
    });
    const settle = settingsMock.settleCreditScoped as ReturnType<typeof vi.fn>;
    let releaseSettle: ((v: unknown) => void) | undefined;
    const held = new Promise((resolve) => { releaseSettle = resolve; });
    settle.mockImplementation(() => held as never);

    // Re-point the module mock at this instance so the handler calls the spy we read.
    const settingsMod = await import('@/api/settings');
    Object.assign(settingsMod, { listCreditSalesScoped: settingsMock.listCreditSalesScoped, settleCreditScoped: settle });

    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{Control>}k{/Control}');
    await waitFor(() => expect(screen.getByRole('heading', { name: /credit reminders/i })).toBeInTheDocument());

    const settleBtn = screen.getByRole('button', { name: /settle/i });
    // Both taps in ONE batch: a real double tap dispatches twice before React can commit
    // `settlingId` and disable the row (round 148's shape).
    await act(async () => {
      fireEvent.click(settleBtn);
      settleBtn.removeAttribute('disabled');
      fireEvent.click(settleBtn);
    });

    expect(
      settle.mock.calls.length,
      'a second tap re-settled the credit sale; the UPDATE has no status predicate, so ' +
        'settled_at moves to a later time and the first timestamp is lost',
    ).toBe(1);

    releaseSettle?.(undefined);
    await act(async () => { await held; });
  });
  it('says so when a credit settlement fails, and keeps the row to retry', async () => {
    // The success path and the double-tap guard are pinned above; the FAILURE arm
    // (RetailPosScreen.tsx:1886) was never driven, so a refused settlement could have
    // vanished silently instead of leaving the row for a second attempt.
    const sp = await import('@/features/sales/usePosState');
    vi.mocked(sp.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: 'cat-food', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    const { createSettingsApiMock } = await import('@/__tests__/test-utils/mocks/api');
    const settingsMock = createSettingsApiMock({
      getStoreSettingsScoped: vi.fn(() =>
        Promise.resolve({ name: 'TOKO TEST', address: '', taxId: '', currency: 'IDR', branch: '', logo: '' })),
      listCreditSalesScoped: vi.fn(() => Promise.resolve([
        { saleId: 'sale-c1', total: { minor_units: 35000, currency: 'IDR' },
          createdAt: '2026-07-01T10:00:00Z', settledAt: null },
      ])),
      settleCreditScoped: vi.fn(() => Promise.reject(new Error('ledger locked'))),
    });
    const settingsMod = await import('@/api/settings');
    Object.assign(settingsMod, {
      listCreditSalesScoped: settingsMock.listCreditSalesScoped,
      settleCreditScoped: settingsMock.settleCreditScoped,
    });

    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{Control>}k{/Control}');
    await waitFor(() => expect(screen.getByRole('heading', { name: /credit reminders/i })).toBeInTheDocument());

    await act(async () => { fireEvent.click(screen.getByRole('button', { name: /settle/i })); });

    await waitFor(() => expect(screen.getByText(/Failed to settle credit/i)).toBeInTheDocument());
    // The row must survive the refusal: the list is filtered only on success.
    expect(screen.getByRole('button', { name: /settle/i })).toBeInTheDocument();
  });

  it('F11 key badge is present in the function bar', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    // F11 badge should exist (was previously missing; keyboard shortcut tested via code review)
    expect(screen.getByText('F11')).toBeInTheDocument();
  });

  it('Ctrl+L toggles low-stock filter in the product grid', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());

    // Toggle on: Ctrl+L
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument());
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();

    // Toggle off: Ctrl+L again
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
  });

  it('shows the low-stock-specific empty message when the filter matches nothing (P1-2)', async () => {
    // Override the products so every stock_qty is above the threshold → the
    // low-stock filter yields zero rows and the grid shows its dedicated message.
    // Persistent mock (not Once) since the load path may re-run (abort/retry).
    const productsApi = await import('@/api/products');
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue(
      retailProducts.map((p) => ({ ...p, stock_qty: 100 })),
    );

    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await showAllProducts();
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());

    // No low-stock message before the filter is active
    expect(screen.queryByText(/No products below the low-stock threshold/)).not.toBeInTheDocument();

    // Ctrl+L toggles the filter → every product is filtered out
    await userEvent.keyboard('{Control>}l{/Control}');
    await waitFor(() => expect(screen.getByText(/No products below the low-stock threshold/)).toBeInTheDocument());
    expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument();
    expect(screen.queryByText('Aqua 600ml')).not.toBeInTheDocument();

    // Reset the persistent mock so high stock values don't leak into later tests
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue(retailProducts);
  });

  it('inherits the theme from the global provider instead of re-declaring it on the retail root', async () => {
    await renderWithProviders(
      <ToggleThemeWrapper><RetailPosScreen /></ToggleThemeWrapper>,
      salesFtl, productsFtl, tablesFtl, catFtl,
    );
    await waitFor(() => expect(screen.getByText('TOKO TEST')).toBeInTheDocument());
    const retailRoot = document.querySelector('.retail-pos') as HTMLElement;
    expect(retailRoot).toBeInTheDocument();

    // The theme lives on <html>; a data-theme on the retail root would
    // re-declare the static token block and outrank the inline contrast
    // and brand-colour overrides that ThemeProvider writes on <html>.
    expect(retailRoot).not.toHaveAttribute('data-theme');

    await userEvent.click(screen.getByRole('button', { name: 'Dark' }));
    await waitFor(() => expect(document.documentElement.getAttribute('data-theme')).toBe('dark'));
    expect(retailRoot).not.toHaveAttribute('data-theme');

    await userEvent.click(screen.getByRole('button', { name: 'Light' }));
    await waitFor(() => expect(document.documentElement.getAttribute('data-theme')).toBe('light'));
    expect(retailRoot).not.toHaveAttribute('data-theme');
  });
});
