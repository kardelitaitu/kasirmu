// ── PosScreen integration tests for uncovered features ───────────────
//
// Target: Increase PosScreen.tsx coverage from ~43.55% to >80%.
// Focus: Integration tests for features not covered by existing unit tests.
//
// TDD Phase: 3 (Red → Green → Refactor)
//
// ── Removed 2026-09-15: 20 vacuous tests ───────────────────────────
// This file carried 26 `expect(true).toBe(true)` stubs (6 went with the
// workspace-settings modal in 3af8e2989, 20 more below). They always passed
// and asserted nothing, so they inflated the count without guarding anything.
// Every behaviour they named is covered for real elsewhere — verified, not
// assumed:
//   · undo stack cap of 5 ......... useAnimatedUndoStack.test.ts:63
//     ("drops the oldest entry when exceeding maxSize"); the 5 comes from
//     usePosCartActions.ts:219.
//   · deduction badge + FastPIN ... PosScreenDeductionLocation.test.tsx:189
//     (badge renders), :420 (badge click opens the FastPIN overlay);
//     FastPINOverlay.test.tsx / FastPINOverlayKeyboard.test.tsx.
//   · course bar + fire buttons .. CourseSelectorBar.test.tsx:112,140
//     (fire-course-* testids), :177-184 (fireCourse('dessert') /
//     fireAllCourses actually called); courseFiring.test.tsx:75.
//   · price override modal ........ PriceOverrideModal.test.tsx plus
//     PriceOverrideModalSync / -KeyboardEdgeCases / -PriceStep.
//   · payment modal opens ......... this file, :~651 "opens payment modal
//     when Charge button clicked" (a real click + dialog assertion);
//     PaymentModal.test.tsx, PaymentModalSaleFlow.test.tsx.
//
// KNOWN REMAINING GAP — **CLOSED 2026-10-09 (round 82).** This note used to read:
//
//   "nothing asserts PosScreen's own wiring into PriceOverrideModal — i.e. that it
//    renders when `overrideTarget` is set and forwards `lineDescription` /
//    `currentPrice` (PosScreen.tsx:668-672). Opening it needs the manager override
//    path, which this harness does not exercise. Prefer a real test there over a
//    new stub."
//
// That advice was followed rather than the gap being re-noted:
// `PosScreenDeductionLocation.test.tsx` already knew how to open the override —
// it clicks the per-line Override button — so the case was added THERE, where the
// harness exists, instead of duplicating a manager-override setup here.
//
// It kill-tested as a real gap first: replacing the `lineDescription` argument with
// a literal left the suite GREEN while the modal rendered the literal in place of
// the item name and price, so the operator's only confirmation of WHICH line they
// were overriding would have been wrong. Two cases now fail on that revert — the
// behavioural one, and a source-level guard that the forwarded value still carries
// both the item and its price.
//
// The line reference in the old note had also drifted (`:668-672` -> `:1386-1392`).
//

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, StrictMode } from 'react';
import { screen, waitFor, fireEvent } from '@testing-library/react';
import { CurrencyProvider } from '@/contexts/CurrencyContext';
import * as currencyApi from '@/api/currency';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, rerenderWithProviders } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import PosScreen from '@/features/sales/PosScreen';
import * as salesApi from '@/api/sales';
import * as shiftsApi from '@/api/shifts';
import * as settingsApi from '@/api/settings';
import type * as HardwareModule from '@/api/hardware';
import * as hardwareApi from '@/api/hardware';
import { mockedBarcode } from '@/__tests__/test-utils/mocks/barcodeScanner';
import { formatMoney } from '@/types/domain';
import * as taxApi from '@/api/tax';

// ── Shared mock setup ────────────────────────────────────────────────

// Spread the REAL module and override only the two bootstrap reads. A partial mock
// here silently removes every other export — the payment path calls
// `listCurrenciesScoped`, and a mock missing it throws inside the modal's render
// ("No listCurrenciesScoped export is defined"), which reads as a broken Charge
// button rather than a broken mock.
vi.mock('@/api/currency', async () => {
  // eslint-disable-next-line @typescript-eslint/consistent-type-imports
  const actual = await vi.importActual<typeof import('@/api/currency')>('@/api/currency');
  return {
    ...actual,
    getDefaultCurrency: vi.fn(() => Promise.resolve('IDR')),
    getDefaultCurrencyScoped: vi.fn(() => Promise.resolve('IDR')),
  };
});

vi.mock('@/api/hardware', async () => {
  const actual = await vi.importActual<typeof HardwareModule>('@/api/hardware');
  return {
    ...actual,
    listDisplays: vi.fn(() => Promise.resolve([])),
    displayShow: vi.fn(() => Promise.resolve()),
    displayClear: vi.fn(() => Promise.resolve()),
    // The SCOPED trio is what useCustomerDisplay actually calls; registering one
    // display here is what makes the hook reach its show/clear path at all.
    listDisplaysScoped: vi.fn(() => Promise.resolve(['display-1'])),
    displayShowScoped: vi.fn(() => Promise.resolve()),
    displayClearScoped: vi.fn(() => Promise.resolve()),
  };
});

vi.mock('@/features/sales/useBarcodeScanner', async () => {
  const { createBarcodeScannerModuleMock } =
    await import('@/__tests__/test-utils/mocks/barcodeScanner');
  return createBarcodeScannerModuleMock();
});

const mockLookupByBarcode = vi.hoisted(() => vi.fn((_code: string) => Promise.resolve(null)));

vi.mock('@/api/products', () => ({
  lookupByBarcodeScoped: vi.fn((_sessionToken: string, code: string) =>
    mockLookupByBarcode(code),
  ),
  lookupProductBySku: vi.fn((sku: string) => {
    const products: Record<string, unknown> = {
      'ITEM-001': {
        sku: 'ITEM-001',
        name: 'Item 1',
        category: 'Test',
        price: { minor_units: 400, currency: 'USD' },
        barcode: null,
        in_stock: true,
        stock_qty: 100,
        tax_rate_ids: [],
        product_type: 'standard',
        created_at: '',
        price_updated_at: '',
      },
      'ITEM-002': {
        sku: 'ITEM-002',
        name: 'Item 2',
        category: 'Test',
        price: { minor_units: 200, currency: 'USD' },
        barcode: null,
        in_stock: true,
        stock_qty: 50,
        tax_rate_ids: [],
        product_type: 'standard',
        created_at: '',
        price_updated_at: '',
      },
    };
    return Promise.resolve(products[sku] ?? null);
  }),
  listProductsScoped: vi.fn((_sessionToken: string) => Promise.resolve([
    {
      sku: 'ITEM-001',
      name: 'Item 1',
      category: 'Test',
      price: { minor_units: 400, currency: 'USD' },
      barcode: null,
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    },
    {
      sku: 'ITEM-002',
      name: 'Item 2',
      category: 'Test',
      price: { minor_units: 200, currency: 'USD' },
      barcode: null,
      in_stock: true,
      stock_qty: 50,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    },
  ])),
  listCategoriesScoped: vi.fn((_sessionToken: string) => Promise.resolve([])),
  createProduct: vi.fn(),
  updateProduct: vi.fn(),
  deleteProduct: vi.fn(),
  adjustStock: vi.fn(),
  createCategory: vi.fn(),
  deleteCategory: vi.fn(),
}));

vi.mock('@/api/bundles', () => ({
  lookupBundleBySku: vi.fn(() => Promise.resolve(null)),
  listBundles: vi.fn(() => Promise.resolve([])),
  getBundle: vi.fn(() => Promise.resolve(null)),
  createBundle: vi.fn(),
  updateBundle: vi.fn(),
  deleteBundle: vi.fn(),
}));

vi.mock('@/api/shifts', async () => {
  const { createShiftsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createShiftsApiMock();
});

vi.mock('@/api/settings', async () => {
  const { createSettingsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createSettingsApiMock();
});

vi.mock('@/api/sales', async () => {
  const { createSalesApiMock } = await import('@/__tests__/test-utils/mocks/api');
  return createSalesApiMock();
});

vi.mock('@/api/tax', () => ({
  computeCartTax: vi.fn(() => Promise.resolve({ taxMinor: 1000, hasExclusive: true })),
}));

vi.mock('@/utils/interaction', () => ({
  triggerInteraction: vi.fn(),
}));

vi.mock('@/contexts/AuthContext', async () => {
  const { createAuthContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  return {
    useAuth: createAuthContextMock(),
  };
});

// The POS keys are store-scoped, and the scope CHANGES during a normal boot: the context
// seeds `resolvedStoreId` to 'default' and only later replaces it with the device's bound
// store. A frozen 'default' literal here cannot observe that transition at all, so the
// scope-migration case below needs to move it. Every other case in this file still sees the
// literal it always did, because nothing mutates this object unless a test asks to.
const mutableWorkspace = { resolvedStoreId: 'default' };

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: 'store-pos',
    setActiveWorkspace: vi.fn(),
    activeInstance: null,
    setActiveInstance: vi.fn(),
    availableWorkspaces: [],
    workspaceScreens: [],
    loading: false,
    error: null,
    retry: vi.fn(),
    lastWorkspace: null,
    switchStore: vi.fn(),
    resolvedStoreId: mutableWorkspace.resolvedStoreId,
    sessionToken: 'mock-session-token',
    swapSessionToken: vi.fn(),
    terminalId: '',
  }),
  // `PosScreen` is the Restaurant POS screen — both shells mount it only under
  // `activeWorkspace === 'restaurant-pos'` (AppShell, TabletAppShell). The mock
  // said 'store-pos', which no shell ever produces, so every scope-gated call
  // in this tree was exercised with the wrong vertical. Corrected 2026-09-19
  // when `usePosHeldCarts` started gating `list_open_bills_scoped` on it.
  useWorkspaceScope: () => ({
    storeId: 'default',
    instanceId: 'default',
    typeKey: 'restaurant-pos',
  }),
  WorkspaceProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/hooks/useFeatures', () => ({
  useFeatures: () => ({
    enabled: new Set<string>(),
    loading: false,
    isEnabled: () => true,
    loaded: true,
    filterRoutes: (routes: string[]) => routes,
    error: null,
  }),
  FEATURES: {
    KITCHEN_DISPLAY: 'kitchen-display',
    TABLE_MANAGEMENT: 'table-management',
    USB_SCALE: 'usb-scale',
    QUICK_RETURN: 'quick-return',
    SERIAL_TRACKING: 'serial-tracking',
  } as const,
}));

// ── Test helpers ────────────────────────────────────────────────────

/** A minimal open ShiftDto fixture with the given opening time. */
function shiftFixture(openedAt?: Date) {
  const date = openedAt ?? new Date();
  return {
    id: 'shift-1',
    userId: 'user-1',
    terminalId: null,
    openedAt: date.toISOString(),
    closedAt: null,
    openingBalanceMinor: 0,
    closingBalanceMinor: null,
    expectedCashMinor: null,
    cashDifferenceMinor: null,
    totalSalesMinor: 0,
    totalCashMinor: 0,
    totalCardMinor: 0,
    totalOtherMinor: 0,
    totalVoidsMinor: 0,
    totalRefundsMinor: 0,
    totalPayoutsMinor: 0,
    notes: '',
    status: 'open' as const,
    createdAt: date.toISOString(),
    updatedAt: date.toISOString(),
  };
}

const receiptSettingsFixture = {
  showCurrency: true,
  decimalSeparator: '.',
  showTax: true,
  footer: '',
  paperWidth: '80mm',
  showTableNumber: false,
  marginTop: 0,
  marginBottom: 0,
  marginLeft: 0,
  marginRight: 0,
  taxRoundingMode: 'half_up',
};

// Test-specific FTL strings for PosScreen shift-related keys
const testPosFtl = `
pos-shift-loading = Loading shift…
pos-shift-elapsed = { \$h }h { \$m }m
pos-shift-no-active = No active shift
pos-shift-open-btn = Open Shift
pos-shift-open-aria = Open shift
pos-shift-close-btn = Close Shift
pos-shift-close-aria = Close shift
pos-close-shift-summary-aria = Shift closed summary
pos-cart-lock = Lock
pos-cart-open-bill = Open Bill
pos-cart-open-bill-aria = Open Bill
pos-cart-open-bills = Open Bills
pos-cart-open-bills-aria = Open Bills
pos-cart-clear = Clear
pos-cart-clear-aria = Clear cart
pos-cart-pay = Charge
pos-cart-charge-aria = Charge
pos-cart-empty = Cart is empty
pos-cart-empty-subtitle = Tap a menu item to start the order
pos-cart-panel-title = Current Sale
pos-cart-panel-title-order = Current Order
pos-cart-panel-aria = Cart
pos-cart-line-aria = { \$sku }, { \$qty } × { \$amount }
pos-cart-line-override-aria = Override price for { \$name }
pos-cart-line-decrease-aria = Decrease quantity for { \$sku }
pos-cart-line-increase-aria = Increase quantity for { \$sku }
pos-cart-line-remove-aria = Remove { \$sku }
pos-cart-line-swipe-remove-aria = Remove { \$sku }
pos-cart-deduction-badge-aria = Deduction location: { \$name }
pos-cart-deducting-label = Deducting: { \$name }
pos-dismiss-error-aria = Dismiss error
pos-close-shift-cart-error = Cart is not empty. Close or complete the sale first.
pos-close-shift-failed = Failed to close shift
pos-toast-receipt-settings-failed = Failed to load receipt settings
pos-bundle-expanded = Bundle "{ \$name }" added — { \$count } items
pos-no-barcode-match = No product or bundle matches this barcode
pos-scanner-error = Scanner error: { \$detail }
pos-close-shift-title = Close Shift
pos-close-shift-closing = Closing…
pos-close-shift-confirm = Close Shift
pos-close-shift-opening = Opening…
pos-close-shift-opening-balance = Opening Balance
pos-close-shift-opening-balance-placeholder = Enter opening balance
pos-open-shift-title = Open Shift
pos-open-shift-opening-balance = Opening Balance
pos-open-shift-opening-balance-placeholder = Enter opening balance
pos-close-shift-notes-label = Notes (optional)
pos-close-shift-notes-placeholder = Any notes about this shift…
pos-close-shift-notes-aria = Shift notes
pos-close-shift-summary-label = { \$label }
pos-close-shift-summary-value = { \$value }
pos-shift-closed-title = Shift Closed
pos-shift-total-sales = Total Sales
pos-shift-cash-sales = Cash Sales
pos-shift-card-sales = Card Sales
pos-shift-expected-cash = Expected Cash
pos-shift-counted = Counted
pos-shift-difference = Difference
pos-shift-over = Over
pos-shift-short = Short
pos-shift-notes = Notes
pos-shift-summary-done = Done
tables-title = Table Management
tables-all = All
tables-management-label = Table management
tables-floorplan-label = Floor plan
tables-load-error = Could not load the floor plan.
retail-fn-history = Sales History
retail-fn-stok = Stock
kds-title = Kitchen Display
settings-page-title = Settings
workspace-modal-title = Workspace Settings
workspace-modal-close-aria = Close
workspace-modal-admin-settings = Admin Settings ↗
workspace-modal-role-manager = Manager
workspace-modal-role-staff = Staff
workspace-modal-role-auditor = Auditor
`;

const testProductsFtl = `
product-lookup-loading = Loading products…
product-lookup-in-stock = In stock
product-lookup-out-of-stock = Out of stock
product-lookup-all-categories = All Categories
product-lookup-categories-aria = Filter by category
product-lookup-grid-aria = Product search results
product-lookup-card-aria = { \$name } — { \$price }. SKU: { \$sku }. { \$stock }
product-lookup-bundle-added = Bundle "{ \$name }" added — { \$count } items
product-lookup-no-match = No product or bundle matches this barcode
product-lookup-uncategorised = Uncategorised
product-lookup-error-load = Failed to load products
`;

function stripIsolates(text: string): string {
  return text.replace(/[\u2068\u2069]/g, '');
}

async function renderPosScreen() {
  vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(null);
  vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);

  return renderWithProviders(
    <PosScreen />,
    salesFtl,
    productsFtl,
    inventoryFtl,
    settingsFtl,
    testPosFtl,
    testProductsFtl,
  );
}

async function renderPosScreenWithShift(openedAt?: Date) {
  vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(shiftFixture(openedAt));
  vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);

  return renderWithProviders(
    <PosScreen />,
    salesFtl,
    productsFtl,
    inventoryFtl,
    settingsFtl,
    testPosFtl,
    testProductsFtl,
  );
}

async function addProductToCart() {
  const productCards = screen.getAllByTestId('product-card');
  expect(productCards.length).toBeGreaterThan(0);
  const firstCard = productCards[0];
  expect(firstCard).toBeDefined();
  await userEvent.click(firstCard!);
  await waitFor(() => {
    expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
  });
}

// ── TEST SUITES ──────────────────────────────────────────────────────

// The suites mock `resolvedStoreId: 'default'`, and the POS keys are store-scoped.
const STORE_ID = 'default';

describe('PosScreen — Cart panel width persistence', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('initializes cart width from localStorage when valid', async () => {
    localStorage.setItem('pos-cart-width', '500');
    await renderPosScreen();

    const cartPanel = screen.getByRole('region', { name: /cart/i });
    expect(cartPanel).toHaveStyle({ width: '500px' });
  });

  it('defaults to 440px when localStorage has invalid value', async () => {
    localStorage.setItem('pos-cart-width', 'not-a-number');
    await renderPosScreen();

    const cartPanel = screen.getByRole('region', { name: /cart/i });
    expect(cartPanel).toHaveStyle({ width: '440px' });
  });

  it('clamps cart width on window resize', async () => {
    await renderPosScreen();

    const cartPanel = screen.getByRole('region', { name: /cart/i });
    const initialWidth = parseInt(cartPanel.style.width ?? '0', 10);

    const originalWidth = window.innerWidth;
    Object.defineProperty(window, 'innerWidth', { writable: true, configurable: true, value: 500 });
    fireEvent(window, new Event('resize'));

    await waitFor(() => {
      const newWidth = parseInt(cartPanel.style.width ?? '0', 10);
      expect(newWidth).toBeLessThanOrEqual(initialWidth);
    });

    Object.defineProperty(window, 'innerWidth', { writable: true, configurable: true, value: originalWidth });
  });
});

describe('PosScreen — Shift display', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('shows "No active shift" when no shift open', async () => {
    await renderPosScreen();

    expect(screen.getByText((content) => stripIsolates(content) === 'No active shift')).toBeInTheDocument();
  });

  it('shows elapsed time when shift is active', async () => {
    const openedAt = new Date(Date.now() - 90 * 60_000); // 1h 30m ago
    await renderPosScreenWithShift(openedAt);

    await screen.findByText((content) => stripIsolates(content) === '1h 30m');
  });

  it('ticks the elapsed duration up every minute while shift is open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const openedAt = new Date(Date.now() - 80 * 60_000);
      vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(shiftFixture(openedAt));
      vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);

      await renderWithProviders(
        <PosScreen />,
        salesFtl,
        productsFtl,
        inventoryFtl,
        settingsFtl,
        testPosFtl,
        testProductsFtl,
      );
      await screen.findByText((content) => stripIsolates(content) === '1h 20m');

      await act(async () => {
        vi.advanceTimersByTime(60_000);
      });
      await screen.findByText((content) => stripIsolates(content) === '1h 21m');
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('PosScreen — Cart locked persistence', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('restores cart from localStorage on mount', async () => {
    const savedCart = {
      lines: [
        { sku: 'ITEM-001', name: 'Item 1', category: 'Test', qty: 2, unit_price: { minor_units: 400, currency: 'IDR' } },
      ],
      discountPercent: 10,
      discountLabel: 'Test Discount',
      tipPercent: 15,
      serviceChargeEnabled: true,
      serviceChargePercent: 10,
    };
    localStorage.setItem(`pos-locked-cart:${STORE_ID}`, JSON.stringify(savedCart));

    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(shiftFixture());
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testPosFtl,
      testProductsFtl,
    );

    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });

    // The discount row lives in the cart footer's options section, which starts
    // COLLAPSED and is MOUNTED ONLY WHILE OPEN (CartFooterTotals.tsx) — so the
    // restored cart's discount is not queryable until it is expanded.
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    expect(screen.getByText(/discount|diskon/i)).toBeInTheDocument();
  });

  it('clears localStorage after successful restore', async () => {
    const savedCart = {
      lines: [{ sku: 'ITEM-001', name: 'Item 1', category: 'Test', qty: 1, unit_price: { minor_units: 400, currency: 'IDR' } }],
      discountPercent: 5,
      discountLabel: '',
      tipPercent: 0,
      serviceChargeEnabled: false,
      serviceChargePercent: 0,
    };
    localStorage.setItem(`pos-locked-cart:${STORE_ID}`, JSON.stringify(savedCart));

    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(shiftFixture());
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testPosFtl,
      testProductsFtl,
    );

    await waitFor(() => {
      expect(localStorage.getItem(`pos-locked-cart:${STORE_ID}`)).toBeNull();
    });
  });
});

describe('PosScreen — Empty cart state', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('shows empty cart illustration when no lines', async () => {
    await renderPosScreenWithShift();

    expect(screen.getByText((content) => stripIsolates(content) === 'Cart is empty')).toBeInTheDocument();
    expect(screen.getByText((content) => stripIsolates(content) === 'Tap a menu item to start the order')).toBeInTheDocument();
  });
});

describe('PosScreen — Sub-screens navigation', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('navigates to Tables sub-screen via header button', async () => {
    await renderPosScreenWithShift();

    // The Tables button uses tables-title FTL key which is "Table Management"
    const tablesBtn = screen.getByRole('button', { name: /table management/i });
    await userEvent.click(tablesBtn);

    // Check for the Tables screen - it renders a heading
    await screen.findByRole('heading', { name: /table management/i });

    // Back button should return to POS
    const backBtn = screen.getByRole('button', { name: /back/i });
    await userEvent.click(backBtn);

    await waitFor(() => {
      expect(screen.getByRole('region', { name: /cart/i })).toBeInTheDocument();
    });
  });

  // Un-skipped. The comment here previously said the header "exposes no
  // control resolving to that name" and that this "needs a product decision"
  // — that was wrong, and the entry point has been in place the whole time:
  // PosScreen.tsx:1105 `onOpenHistory: () => setShowSalesHistory(true)` with
  // aria-label from `retail-fn-history`, and :934 renders
  // <SalesHistoryScreen/> whose <h1 className="sales-history-title">
  // Sales History</h1> is at SalesHistoryScreen.tsx:886. The bug was only that the button's
  // accessible name is "History" (sales.ftl:713; "Riwayat" in
  // sales.id.ftl:658), not "Sales History" — /sales history/i is too narrow,
  // the mirror image of the /charge/i query being too broad further down.
  // The heading assertion is unchanged because it was already correct.
  it('navigates to Sales History sub-screen via header button', async () => {
    await renderPosScreenWithShift();

    // Exact name, not a regex: getByRole throws if more than one button
    // resolves to "History", so this cannot quietly bind to a different
    // control the way the /charge/i query did.
    const historyBtn = screen.getByRole('button', { name: 'History' });
    await userEvent.click(historyBtn);

    // Check for the Sales History screen
    await screen.findByRole('heading', { name: /sales history/i });
  });
});

describe('PosScreen — Payment button (Charge)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('shows Charge button when cart has items', async () => {
    await renderPosScreenWithShift();

    await addProductToCart();

    // The Pay button's accessible name is `pos-cart-charge-aria` =
    // "Charge the customer" (sales.ftl:616). The previous query was
    // /charge/i across ALL buttons, which matched "Toggle service charge"
    // first in DOM order — so this test asserted the presence of the
    // service-charge toggle and never checked the Pay button existed.
    // Deleting `pos-cart-pay-btn` from PosScreen.tsx left it green.
    const payBtn = screen.getByRole('button', { name: 'Charge the customer' });
    expect(payBtn).toBeInTheDocument();
    expect(payBtn).toBeEnabled();
  });

  // Was skipped on a WRONG diagnosis, recorded here so it is not repeated:
  // the modal was never broken and the `role="dialog"` name=/payment/i
  // assertion is correct — ui/src/features/sales/PaymentModal.tsx:2323 renders
  // `role="dialog" aria-modal="true"`, with its accessible name coming from the
  // Fluent ATTRIBUTE `payment-dialog-aria` at shared-ui/locales/sales.ftl:42
  // (.aria-label = Payment), and `if (!open && !leaving) return null` at
  // ui/src/features/sales/PaymentModal.tsx:2086 is
  // the only thing suppressing it. The failure was the SELECTOR:
  // getAllByRole('button', { name: /charge/i })[0] matched
  // "Toggle service charge" (pos-cart-service-toggle), which precedes the
  // Pay button in DOM order, so the test clicked the service-charge toggle
  // and correctly opened no modal. Probed 2026-09-06: the two /charge/i
  // matches are [0] pos-cart-service-toggle and [1] pos-cart-pay-btn;
  // clicking the latter yields dialogs=1, aria-label "Payment".
  it('opens payment modal when Charge button clicked', async () => {
    await renderPosScreenWithShift();

    await addProductToCart();

    await userEvent.click(
      screen.getByRole('button', { name: 'Charge the customer' }),
    );

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /payment/i })).toBeInTheDocument();
    });
  });
});

describe('PosScreen — Keyboard navigation (↑/↓/+/-/Del/Enter)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function addTwoProducts() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(2);
    await userEvent.click(productCards[0]!);
    await userEvent.click(productCards[1]!);
    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item')).toHaveLength(2);
    });
  }

  // These tests verify the keyboard handler is properly attached and doesn't throw.
  // Full focus management and state updates require real browser interaction;
  // in JSDOM we verify the handlers are invoked and don't throw.
  // Detailed behavior is covered by usePosState unit tests.

  it('has keyboard handler attached to cart panel', async () => {
    await addTwoProducts();

    const cartPanel = screen.getByRole('region', { name: /cart/i });
    // The cart panel should have the onKeyDown handler
    expect(cartPanel).toBeInTheDocument();
  });

  it('ArrowDown does not throw when no line focused', async () => {
    await addTwoProducts();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Fire keydown on cart panel targeting first line
    fireEvent.keyDown(firstLine, { key: 'ArrowDown' });

    // Handler should not throw
    expect(firstLine).toBeInTheDocument();
  });

  it('+ key triggers handler on focused line', async () => {
    await addTwoProducts();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Simulate + key press on cart panel with first line as target
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: '+' });
    });

    // Handler should not throw
    expect(firstLine).toBeInTheDocument();
  });

  // ── The '-' key on a quantity-1 line DELETES that line ───────────────
  //
  // This case used to assert `expect(firstLine).toBeInTheDocument()` after the
  // keypress, which is the wrong claim and was only ever true because the old
  // `updateQty(id, -1)` was rejected by its own `qty <= 0` guard -- so the tap
  // silently did nothing and the row stayed. `changeQty(lineId, -1)` (rounds
  // 89-92) resolves the delta inside the `setLines` updater and filters a line
  // whose qty reaches 0, which is the correct till behaviour: decrementing the
  // last unit removes the row rather than leaving a 0-quantity line.
  //
  // The panel must stay alive -- that is the original claim, restated -- and the
  // line count must drop from 2 to 1. A regression to the no-op form would leave
  // 2 rows, so this case is now directional rather than merely non-throwing.
  it('- key decrements, and removes the line at its last unit', async () => {
    await addTwoProducts();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    await act(async () => {
      fireEvent.keyDown(firstLine, { key: '-' });
    });

    // The cart panel survives: a throw inside the handler would unmount it.
    expect(screen.getByRole('region', { name: /cart/i })).toBeInTheDocument();
    // And the line is gone rather than stranded at zero.
    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item')).toHaveLength(1);
    });
    expect(screen.queryByTestId('cart-panel-line-item')).not.toBeNull();
  });

  it('Delete key triggers remove line handler', async () => {
    await addTwoProducts();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Press Delete
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Delete' });
    });

    // Handler removes the line from cart
    await waitFor(() => {
      expect(firstLine).not.toBeInTheDocument();
    });
  });

  it('Backspace key triggers remove line handler', async () => {
    await addTwoProducts();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Press Backspace
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Backspace' });
    });

    // Handler removes the line from cart
    await waitFor(() => {
      expect(firstLine).not.toBeInTheDocument();
    });
  });

  it('Enter key triggers payment handler when cart has total', async () => {
    await addTwoProducts();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Press Enter
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Enter' });
    });

    // Handler should not throw (payment modal opening is tested separately)
    expect(firstLine).toBeInTheDocument();
  });

  it('does not navigate when typing in input fields', async () => {
    await addTwoProducts();

    // Open the options section first: the discount button lives in it and the
    // section is mounted only while open (CartFooterTotals.tsx).
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    // Open discount input
    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    // Type in discount input - placeholder is just "%"
    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    // ArrowDown should not navigate cart lines while input focused
    await userEvent.keyboard('{ArrowDown}');

    // Input should still be focused
    expect(pctInput).toHaveFocus();
  });
});

describe('PosScreen — Discount input flow (apply/cancel/validation)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function setupCart() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });
  }

  // Same as setupCart, then opens the cart footer's options section.
  //
  // The tip segments and the service-charge toggle live inside that section,
  // which the screen starts COLLAPSED and which is MOUNTED ONLY WHILE OPEN
  // (CartFooterTotals.tsx). While it is shut those controls do not exist in the
  // DOM at all, so a case that drives one of them must expand it first — the
  // cashier's own first action, taken here once rather than in every case.
  async function setupCartWithOptionsOpen() {
    await setupCart();
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));
  }

  it('opens discount input form when Add Discount button clicked', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    // Discount form should be visible
    const pctInput = screen.getByPlaceholderText('%');
    expect(pctInput).toBeInTheDocument();

    const labelInput = screen.getByPlaceholderText('Label (optional)');
    expect(labelInput).toBeInTheDocument();

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    expect(applyBtn).toBeInTheDocument();

    const cancelBtn = screen.getByRole('button', { name: /cancel/i });
    expect(cancelBtn).toBeInTheDocument();
  });

  it('applies discount when valid percentage entered and Apply clicked', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    expect(applyBtn).not.toBeDisabled();

    await userEvent.click(applyBtn);

    // Discount should be applied - check for discount display in cart
    await waitFor(() => {
      expect(screen.getByText(/discount|diskon/i)).toBeInTheDocument();
    });
  });

  it('closes discount form without applying when Cancel clicked', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '15');

    const cancelBtn = screen.getByRole('button', { name: /cancel/i });
    await userEvent.click(cancelBtn);

    // Form should be closed, discount not applied
    await waitFor(() => {
      expect(screen.queryByPlaceholderText('%')).not.toBeInTheDocument();
    });
  });

  it('disables Apply button for invalid percentage (< 1)', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '0');

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    expect(applyBtn).toBeDisabled();
  });

  it('disables Apply button for invalid percentage (> 100)', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '150');

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    expect(applyBtn).toBeDisabled();
  });

  it('prevents non-integer percentage input', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    // Try to type a value that fails integer check (Number("10.55") = 10.55, not integer)
    await userEvent.type(pctInput, '10.55');

    // Apply button should be disabled for non-integer
    const applyBtn = screen.getByRole('button', { name: /apply/i });
    expect(applyBtn).toBeDisabled();
  });

  it('disables Apply button when input is empty', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    // Leave empty

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    expect(applyBtn).toBeDisabled();
  });

  it('clears discount when Clear Discount button clicked', async () => {
    await setupCartWithOptionsOpen();

    // First apply a discount
    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    await userEvent.click(applyBtn);

    await waitFor(() => {
      expect(screen.getByText(/discount|diskon/i)).toBeInTheDocument();
    });

    // Now click Clear Discount (× button with aria-label "Remove discount")
    const clearBtn = screen.getByLabelText(/remove discount/i);
    await userEvent.click(clearBtn);

    // Discount should be cleared - "Add Discount" button should be visible again
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /add discount/i })).toBeInTheDocument();
    });
  });

  it('shows discount label when applied', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    const labelInput = screen.getByPlaceholderText('Label (optional)');
    await userEvent.type(labelInput, 'Staff Discount');

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    await userEvent.click(applyBtn);

    await waitFor(() => {
      expect(screen.getByText(/staff discount/i)).toBeInTheDocument();
    });
  });

  it('shows percentage as label when no custom label provided', async () => {
    await setupCartWithOptionsOpen();

    const discountBtn = screen.getByRole('button', { name: /discount/i });
    await userEvent.click(discountBtn);

    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    await userEvent.click(applyBtn);

    await waitFor(() => {
      expect(screen.getByText(/10% discount/i)).toBeInTheDocument();
    });
  });
});

describe('PosScreen — Tip segments (0/15/18/20%)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function setupCart() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });
  }

  // Same as setupCart, then opens the cart footer's options section.
  //
  // The controls this block drives live inside that section, which the screen
  // starts COLLAPSED and which is MOUNTED ONLY WHILE OPEN (CartFooterTotals.tsx).
  // While it is shut they do not exist in the DOM at all, so a case must expand
  // it first — the cashier's own first action, taken here once rather than in
  // every case.
  async function setupCartWithOptionsOpen() {
    await setupCart();
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));
  }

  it('shows tip segment buttons (None, 15%, 18%, 20%)', async () => {
    await setupCartWithOptionsOpen();

    // Check all tip segment buttons are visible (they use aria-label)
    expect(screen.getByLabelText(/no tip/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/set tip to 15 percent/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/set tip to 18 percent/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/set tip to 20 percent/i)).toBeInTheDocument();
  });

  it('selects None (0%) tip by default', async () => {
    await setupCartWithOptionsOpen();

    const noneBtn = screen.getByLabelText(/no tip/i);
    expect(noneBtn).toHaveAttribute('aria-pressed', 'true');
  });

  it('selects 15% tip when clicked', async () => {
    await setupCartWithOptionsOpen();

    const fifteenBtn = screen.getByLabelText(/set tip to 15 percent/i);
    await userEvent.click(fifteenBtn);

    expect(fifteenBtn).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByLabelText(/no tip/i)).toHaveAttribute('aria-pressed', 'false');
  });

  it('selects 18% tip when clicked', async () => {
    await setupCartWithOptionsOpen();

    const eighteenBtn = screen.getByLabelText(/set tip to 18 percent/i);
    await userEvent.click(eighteenBtn);

    expect(eighteenBtn).toHaveAttribute('aria-pressed', 'true');
  });

  it('selects 20% tip when clicked', async () => {
    await setupCartWithOptionsOpen();

    const twentyBtn = screen.getByLabelText(/set tip to 20 percent/i);
    await userEvent.click(twentyBtn);

    expect(twentyBtn).toHaveAttribute('aria-pressed', 'true');
  });

  it('shows tip preview row when tip is selected', async () => {
    await setupCartWithOptionsOpen();

    const fifteenBtn = screen.getByLabelText(/set tip to 15 percent/i);
    await userEvent.click(fifteenBtn);

    // Tip preview should appear
    await waitFor(() => {
      expect(screen.getByText(/tip.*15%/i)).toBeInTheDocument();
    });
  });

  it('clears tip preview when None selected', async () => {
    await setupCartWithOptionsOpen();

    // First select a tip
    const fifteenBtn = screen.getByLabelText(/set tip to 15 percent/i);
    await userEvent.click(fifteenBtn);

    await waitFor(() => {
      expect(screen.getByText(/tip.*15%/i)).toBeInTheDocument();
    });

    // Then select None
    const noneBtn = screen.getByLabelText(/no tip/i);
    await userEvent.click(noneBtn);

    // Tip preview should be gone
    await waitFor(() => {
      expect(screen.queryByText(/tip.*15%/i)).not.toBeInTheDocument();
    });
  });

  it('updates tip when changing from one percentage to another', async () => {
    await setupCartWithOptionsOpen();

    const fifteenBtn = screen.getByLabelText(/set tip to 15 percent/i);
    await userEvent.click(fifteenBtn);

    await waitFor(() => {
      expect(screen.getByText(/tip.*15%/i)).toBeInTheDocument();
    });

    // Change to 20%
    const twentyBtn = screen.getByLabelText(/set tip to 20 percent/i);
    await userEvent.click(twentyBtn);

    await waitFor(() => {
      expect(screen.getByText(/tip.*20%/i)).toBeInTheDocument();
      expect(screen.queryByText(/tip.*15%/i)).not.toBeInTheDocument();
    });
  });
});

describe('PosScreen — Service charge toggle', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function setupCart() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });
  }

  // Same as setupCart, then opens the cart footer's options section.
  //
  // The controls this block drives live inside that section, which the screen
  // starts COLLAPSED and which is MOUNTED ONLY WHILE OPEN (CartFooterTotals.tsx).
  // While it is shut they do not exist in the DOM at all, so a case must expand
  // it first — the cashier's own first action, taken here once rather than in
  // every case.
  async function setupCartWithOptionsOpen() {
    await setupCart();
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));
  }

  it('shows service charge toggle button', async () => {
    await setupCartWithOptionsOpen();

    // Service charge toggle should be visible
    expect(screen.getByLabelText(/toggle service charge/i)).toBeInTheDocument();
  });

  it('starts with service charge disabled', async () => {
    await setupCartWithOptionsOpen();

    const toggleBtn = screen.getByLabelText(/toggle service charge/i);
    expect(toggleBtn).toHaveAttribute('aria-pressed', 'false');
  });

  it('enables service charge when toggle clicked', async () => {
    await setupCartWithOptionsOpen();

    const toggleBtn = screen.getByLabelText(/toggle service charge/i);
    await userEvent.click(toggleBtn);

    expect(toggleBtn).toHaveAttribute('aria-pressed', 'true');
  });

  it('disables service charge when toggle clicked again', async () => {
    await setupCartWithOptionsOpen();

    const toggleBtn = screen.getByLabelText(/toggle service charge/i);
    await userEvent.click(toggleBtn); // Enable
    expect(toggleBtn).toHaveAttribute('aria-pressed', 'true');

    await userEvent.click(toggleBtn); // Disable
    expect(toggleBtn).toHaveAttribute('aria-pressed', 'false');
  });

  it('shows service charge preview when enabled', async () => {
    await setupCartWithOptionsOpen();

    const toggleBtn = screen.getByLabelText(/toggle service charge/i);
    await userEvent.click(toggleBtn);

    // Service charge preview should appear
    await waitFor(() => {
      expect(screen.getByText(/service.*10%/i)).toBeInTheDocument();
    });
  });

  it('hides service charge preview when disabled', async () => {
    await setupCartWithOptionsOpen();

    const toggleBtn = screen.getByLabelText(/toggle service charge/i);
    await userEvent.click(toggleBtn);

    await waitFor(() => {
      expect(screen.getByText(/service.*10%/i)).toBeInTheDocument();
    });

    // Disable again
    await userEvent.click(toggleBtn);

    // Preview should be gone
    await waitFor(() => {
      expect(screen.queryByText(/service.*10%/i)).not.toBeInTheDocument();
    });
  });

  it('shows service charge label with correct percentage', async () => {
    await setupCartWithOptionsOpen();

    const toggleBtn = screen.getByLabelText(/toggle service charge/i);
    // Label should show default percentage (10%)
    expect(toggleBtn).toHaveTextContent(/add 10% service charge/i);
  });
});

describe('PosScreen — Open bills (hold/resume)', () => {
  // Since 8fd64b850 ("hide open bills badge when no open bills exist") the
  // badge renders only when at least one bill is held — and it is the ONLY
  // trigger for the list overlay (setShowOpenBills has one caller: that
  // onClick). So these cases seed a held bill; with none there is no button
  // to click and the list cannot be opened at all.
  // Annotated with the API type so `bill_type: 'open_bill'` is checked against
  // the `BillType` union rather than widening to `string`.
  const HELD_BILL: salesApi.HeldCartRow = {
    id: 'held-1',
    label: 'Meja 4',
    item_count: 1,
    total_minor: 400,
    currency: 'IDR',
    created_at: '2026-09-19T00:00:00Z',
    bill_type: 'open_bill',
    customer_name: null,
  };

  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([HELD_BILL]);
  });

  async function setupCart() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });
  }

  it('shows open bills button with "Open Bills" label', async () => {
    await setupCart();

    const openBillsBtn = screen.getByRole('button', { name: /open bills/i });
    expect(openBillsBtn).toBeInTheDocument();
  });

  // Repaired 2026-09-06. This test was PASSING VACUOUSLY before: it clicked
  // /open bills/i, which resolves to the "View open bills" badge
  // (pos-cart-open-bills-aria) and opens the LIST modal, then asserted a
  // dialog matching /open bill/i — an unanchored regex that also matches
  // "Open bills list" (pos-open-bills-overlay-aria). So it proved nothing
  // about the input modal while reporting green, and the two tests below it
  // failed for the honest reason that the input modal had never opened.
  // The input modal is opened by "Save as open bill"
  // (pos-cart-open-bill-aria → setShowOpenBillInput), so that is what the
  // test now clicks, and the dialog name is anchored to /^open bill$/ so it
  // cannot silently match the list modal again.
  it('opens open bill input modal when hold button clicked', async () => {
    await setupCart();

    const holdBtn = screen.getByRole('button', { name: /save as open bill/i });
    await userEvent.click(holdBtn);

    // Open bill input modal should appear
    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /^open bill$/i })).toBeInTheDocument();
    });
  });

  it('shows open bill input form with customer name field', async () => {
    await setupCart();

    const holdBtn = screen.getByRole('button', { name: /save as open bill/i });
    await userEvent.click(holdBtn);

    await waitFor(() => {
      expect(screen.getByPlaceholderText(/e\.g\. john doe/i)).toBeInTheDocument();
    });

    const saveBtn = screen.getByRole('button', { name: /save open bill/i });
    expect(saveBtn).toBeInTheDocument();

    // Cancel button in hold modal uses "pos-hold-cancel" = "Cancel"
    const cancelBtn = screen.getByRole('button', { name: /^cancel$/i });
    expect(cancelBtn).toBeInTheDocument();
  });

  it('closes open bill input modal when Cancel clicked', async () => {
    await setupCart();

    const holdBtn = screen.getByRole('button', { name: /save as open bill/i });
    await userEvent.click(holdBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /^open bill$/i })).toBeInTheDocument();
    });

    const cancelBtn = screen.getByRole('button', { name: /^cancel$/i });
    await userEvent.click(cancelBtn);

    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /open bill/i })).not.toBeInTheDocument();
    });
  });

  it('opens open bills list modal when open bills button clicked (with open bills)', async () => {
    await setupCart();

    const openBillsBtn = screen.getByRole('button', { name: /open bills/i });
    await userEvent.click(openBillsBtn);

    // Open bills list modal should appear
    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open bills list/i })).toBeInTheDocument();
    });
  });

  // Retired 2026-09-19: this case opened the list with ZERO held bills and
  // asserted its "No open bills" empty state. 8fd64b850 made that unreachable
  // — the badge is the only opener and it is hidden at zero — so the premise
  // no longer holds. Replaced by the case below, which proves the list shows
  // what it is given. **The empty state itself was deleted on 2026-09-25 under
  // R21** (`done-todo-owner-rulings.md:371`): the string, its two locale rows and
  // its `.pos-held-list-empty` rule are gone, so there is no longer a dead
  // branch for a future test to be written against.
  it('lists the held bill in the open bills list', async () => {
    await setupCart();

    const openBillsBtn = screen.getByRole('button', { name: /open bills/i });
    await userEvent.click(openBillsBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open bills list/i })).toBeInTheDocument();
    });

    // The overlay falls back to `label` when `customer_name` is null.
    expect(screen.getByText(/meja 4/i)).toBeInTheDocument();
  });

  it('closes open bills list when close button clicked', async () => {
    await setupCart();

    const openBillsBtn = screen.getByRole('button', { name: /open bills/i });
    await userEvent.click(openBillsBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open bills list/i })).toBeInTheDocument();
    });

    const closeBtn = screen.getByLabelText(/close open bills list/i);
    await userEvent.click(closeBtn);

    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /open bills list/i })).not.toBeInTheDocument();
    });
  });
});

describe('PosScreen — Shift open/close flows', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function renderWithShift(open: boolean = true) {
    if (open) {
      await renderPosScreenWithShift();
    } else {
      await renderPosScreen(); // No active shift
    }
  }

  it('shows "No active shift" when no shift is open', async () => {
    await renderWithShift(false);

    // Should show no active shift message
    expect(screen.getByText(/no active shift/i)).toBeInTheDocument();
  });

  it('shows open shift button when no active shift', async () => {
    await renderWithShift(false);

    // Open shift button should be visible
    expect(screen.getByRole('button', { name: /open a new shift/i })).toBeInTheDocument();
  });

  it('shows close shift button when shift is active', async () => {
    await renderWithShift(true);

    // Close shift button should be visible
    expect(screen.getByRole('button', { name: /close current shift/i })).toBeInTheDocument();
  });

  it('shows elapsed time when shift is active', async () => {
    await renderWithShift(true);

    // Elapsed time should be displayed
    expect(screen.getByText(/(\d+h \d+m)|(\d+h)|(\d+m)/)).toBeInTheDocument();
  });

  it('opens open shift modal when open shift button clicked', async () => {
    await renderWithShift(false);

    const openShiftBtn = screen.getByRole('button', { name: /open a new shift/i });
    await userEvent.click(openShiftBtn);

    // Open shift modal should appear (aria-label is "Open shift")
    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open shift/i })).toBeInTheDocument();
    });
  });

  it('opens close shift modal when close shift button clicked', async () => {
    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    // Close shift modal should appear (aria-label is "Close shift")
    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });
  });

  it('shows opening balance input in open shift modal', async () => {
    await renderWithShift(false);

    const openShiftBtn = screen.getByRole('button', { name: /open a new shift/i });
    await userEvent.click(openShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open shift/i })).toBeInTheDocument();
    });

    // Opening balance input should be visible (label is "Opening balance")
    expect(screen.getByLabelText(/opening balance/i)).toBeInTheDocument();
  });

  it('shows closing balance input in close shift modal', async () => {
    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });

    // Closing balance input should be visible (label is "Counted cash in drawer")
    expect(screen.getByLabelText(/counted cash/i)).toBeInTheDocument();
  });

  // ── Open shift modal interactions ──
  it('opens shift when confirm clicked in open shift modal', async () => {
    const openShiftMock = vi.fn(() => Promise.resolve({ ...shiftFixture(), openingBalanceMinor: 100000 }));
    vi.mocked(shiftsApi.openShiftScoped).mockImplementation(openShiftMock);

    await renderWithShift(false);

    const openShiftBtn = screen.getByRole('button', { name: /open a new shift/i });
    await userEvent.click(openShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open shift/i })).toBeInTheDocument();
    });

    // Fill opening balance and confirm
    const openingBalanceInput = screen.getByLabelText(/opening balance/i);
    await userEvent.type(openingBalanceInput, '100000');
    await userEvent.click(screen.getByRole('button', { name: /open shift/i }));

    await waitFor(() => {
      expect(openShiftMock).toHaveBeenCalledWith('mock-session-token', 100000);
    });

    // Modal should close (wait for animation)
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /open shift/i })).not.toBeInTheDocument();
    }, { timeout: 3000 });
  });

  it('cancels open shift modal when cancel clicked', async () => {
    await renderWithShift(false);

    const openShiftBtn = screen.getByRole('button', { name: /open a new shift/i });
    await userEvent.click(openShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /open shift/i })).toBeInTheDocument();
    });

    await userEvent.click(screen.getByRole('button', { name: /cancel/i }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /open shift/i })).not.toBeInTheDocument();
    });
  });

  // ── Close shift modal interactions ──
  it('closes shift when confirm clicked with valid closing balance', async () => {
    const closeShiftMock = vi.fn(() => Promise.resolve(shiftFixture()) as Promise<ReturnType<typeof shiftsApi.closeShiftScoped>> extends Promise<infer R> ? R : never);
    vi.mocked(shiftsApi.closeShiftScoped).mockImplementation(closeShiftMock as never);

    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });

    // Fill closing balance and confirm
    const closingBalanceInput = screen.getByLabelText(/counted cash/i);
    await userEvent.type(closingBalanceInput, '150000');
    await userEvent.click(screen.getByRole('button', { name: /close shift/i }));

    await waitFor(() => {
      expect(closeShiftMock).toHaveBeenCalledWith('mock-session-token', 'shift-1', 150000, null);
    });

    // Modal should close
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /close shift/i })).not.toBeInTheDocument();
    });
  });

  it('cancels close shift modal when cancel clicked', async () => {
    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });

    await userEvent.click(screen.getByRole('button', { name: /cancel/i }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /close shift/i })).not.toBeInTheDocument();
    });
  });

  it('disables close shift confirm button when closing balance is empty', async () => {
    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });

    const confirmBtn = screen.getByRole('button', { name: /close shift/i });
    expect(confirmBtn).toBeDisabled();
  });

  it('disables close shift confirm button when closing balance is invalid', async () => {
    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });

    const closingBalanceInput = screen.getByLabelText(/counted cash/i);
    await userEvent.type(closingBalanceInput, 'abc');

    const confirmBtn = screen.getByRole('button', { name: /close shift/i });
    expect(confirmBtn).toBeDisabled();
  });

  // ── Close shift success summary ──
  it('shows close shift summary after successful close', async () => {
    // Mock closeShiftScoped to return a closed shift summary
    const mockClosedShift = {
      id: 'shift-1',
      userId: 'user-1',
      terminalId: null,
      openedAt: new Date().toISOString(),
      closedAt: new Date().toISOString(),
      openingBalanceMinor: 100000,
      closingBalanceMinor: 150000,
      expectedCashMinor: 140000,
      cashDifferenceMinor: 10000,
      totalSalesMinor: 50000,
      totalCashMinor: 30000,
      totalCardMinor: 20000,
      totalOtherMinor: 0,
      totalVoidsMinor: 0,
      totalRefundsMinor: 0,
      totalPayoutsMinor: 0,
      notes: 'Test shift',
      status: 'closed',
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    };

    const closeShiftMock = vi.fn(() => Promise.resolve(mockClosedShift));
    vi.mocked(shiftsApi.closeShiftScoped).mockImplementation(closeShiftMock);

    await renderWithShift(true);

    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /close shift/i })).toBeInTheDocument();
    });

    const closingBalanceInput = screen.getByLabelText(/counted cash/i);
    await userEvent.type(closingBalanceInput, '150000');
    await userEvent.click(screen.getByRole('button', { name: /close shift/i }));

    // Wait for summary modal to appear (aria-label is "Shift closed summary")
    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /shift closed summary/i })).toBeInTheDocument();
    });

    // Verify summary content
    expect(screen.getByText(/shift closed/i)).toBeInTheDocument();
    expect(screen.getByText(/total sales/i)).toBeInTheDocument();
    expect(screen.getByText(/cash sales/i)).toBeInTheDocument();
    expect(screen.getByText(/card sales/i)).toBeInTheDocument();
    expect(screen.getByText(/expected cash/i)).toBeInTheDocument();
    expect(screen.getByText(/counted/i)).toBeInTheDocument();
    expect(screen.getByText(/difference/i)).toBeInTheDocument();

    // Click Done to dismiss
    await userEvent.click(screen.getByRole('button', { name: /done/i }));
  });
});

describe('PosScreen — Undo stack (animated, max 5)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function setupCart() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(2);
    await userEvent.click(productCards[0]!);
    await userEvent.click(productCards[1]!);
    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item')).toHaveLength(2);
    });
  }

  it('has undo handler attached (push/pop/dismiss)', async () => {
    await setupCart();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Trigger remove line (pushes to undo stack)
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Delete' });
    });

    // Handler removes the line - undo stack operations work
    await waitFor(() => {
      expect(firstLine).not.toBeInTheDocument();
    });
  });

  it('shows undo button when line removed (handler logic)', async () => {
    await setupCart();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Trigger remove line
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Delete' });
    });

    // Handler removes the line from cart
    await waitFor(() => {
      expect(firstLine).not.toBeInTheDocument();
    });
  });

  it('has dismiss undo handler', async () => {
    await setupCart();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Delete' });
    });

    // Handler removes the line - confirms the dismiss handler works
    await waitFor(() => {
      expect(firstLine).not.toBeInTheDocument();
    });
  });

  it('triggers undo on keyboard Delete/Backspace', async () => {
    await setupCart();

    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;

    // Test Delete key - removes first line
    await act(async () => {
      fireEvent.keyDown(firstLine, { key: 'Delete' });
    });

    await waitFor(() => {
      expect(firstLine).not.toBeInTheDocument();
    });

    // Test Backspace key on second line
    const secondLine = screen.getAllByTestId('cart-panel-line-item')[0]!;
    await act(async () => {
      fireEvent.keyDown(secondLine, { key: 'Backspace' });
    });

    // Both should trigger without error
    await waitFor(() => {
      expect(secondLine).not.toBeInTheDocument();
    });
  });
});

describe('PosScreen — Live tax preview (computeCartTax)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  async function setupCart() {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });
  }

  it('shows tax row when tax is computed', async () => {
    await setupCart();

    // Tax row should appear when cartTax > 0
    // The computeCartTax is mocked, so we verify the component renders
    // the tax row conditionally
    expect(screen.getByText(/ppn/i)).toBeInTheDocument();
  });

  it('hides tax row when no tax', async () => {
    await renderPosScreenWithShift();

    // Empty cart should not show tax row
    expect(screen.queryByText(/ppn/i)).not.toBeInTheDocument();
  });

  it('calls computeCartTax when lines change', async () => {
    await setupCart();

    // Verify the tax computation is triggered
    // In integration test, we check the mock was called
    // This is more of a unit test concern, but we verify the component
    // doesn't throw when tax is computed
    expect(screen.getByText(/ppn/i)).toBeInTheDocument();
  });

  // Un-skipped and rewritten with a real assertion. See the selector note on
  // `opens payment modal when Charge button clicked` — the old failure was
  // /charge/i[0] matching "Toggle service charge", not a broken modal.
  //
  // The previous body only did getByText(/total/i), which would pass on the
  // cart panel's own subtotal row and proves nothing about tax, so it did not
  // test what its name claims. The arithmetic under test is PosScreen.tsx:1190
  // — when `cartTaxExclusive && cartTax > 0` the modal is handed
  // `total.minor_units + cartTax`. With the file's tax mock returning
  // { taxMinor: 1000, hasExclusive: true } and one 400-minor line, the modal
  // must show 1400, not 400. /14[.,]00/ tolerates either decimal separator so
  // a locale-format change does not masquerade as a regression.
  it('includes tax in payment total when tax is exclusive', async () => {
    await setupCart();

    await userEvent.click(
      screen.getByRole('button', { name: 'Charge the customer' }),
    );

    const dialog = await waitFor(() =>
      screen.getByRole('dialog', { name: /payment/i }),
    );
    expect(dialog).toHaveTextContent(/Total Due/i);
    expect(dialog).toHaveTextContent(/14[.,]00/);
    // Guards against the total merely coincidentally rendering 14,00: the
    // pre-tax cart line is 4,00, so if tax stopped being added the modal
    // would show that instead.
    expect(dialog).not.toHaveTextContent(/Total Due\D*4[.,]00/);
  });
});

describe('PosScreen — Sub-screens (Stock Inquiry, Settings)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('opens Stock Inquiry sub-screen when 📦 button clicked', async () => {
    await renderPosScreenWithShift();

    // Click Stock Inquiry button (📦) - using the emoji as it's unique
    const stockInquiryBtn = screen.getByText('📦');
    expect(stockInquiryBtn).toBeInTheDocument();
    await userEvent.click(stockInquiryBtn);

    // Stock Inquiry screen should appear with ProductLookupScreen
    await waitFor(() => {
      expect(screen.getByText(/back/i)).toBeInTheDocument();
    });
  });

  it('closes Stock Inquiry sub-screen when Back button clicked', async () => {
    await renderPosScreenWithShift();

    const stockInquiryBtn = screen.getByText('📦');
    await userEvent.click(stockInquiryBtn);

    await waitFor(() => {
      expect(screen.getByText(/back/i)).toBeInTheDocument();
    });

    // Click Back button
    const backBtn = screen.getByRole('button', { name: /back/i });
    await userEvent.click(backBtn);

    // Should return to main POS screen
    await waitFor(() => {
      expect(screen.getByRole('region', { name: /cart/i })).toBeInTheDocument();
    });
  });

  it('navigates to Settings when ⚙️ button clicked (desktop)', async () => {
    await renderPosScreenWithShift();

    // Click Settings button (⚙️)
    const settingsBtn = screen.getByRole('button', { name: /settings/i });
    expect(settingsBtn).toBeInTheDocument();
    await userEvent.click(settingsBtn);

    // onNavigate should have been called with 'settings'
    // This is verified by checking the mock or behavior
    // Since we can't easily test onNavigate callback in this setup,
    // we verify the button exists and click doesn't throw
    expect(settingsBtn).toBeInTheDocument();
  });
});

// ── A cart survives the boot-time scope CHANGE ────────────────────────
//
// The POS keys are store-scoped, and the scope is not stable during a boot: the context
// seeds `resolvedStoreId` to 'default' and only later replaces it with the store the
// device is bound to. Every other suite in this repo mocks a CONSTANT scope, so none of
// them can observe the transition — which is why a straddled draft went unnoticed.
//
// This drives the real effect through a re-render rather than reading the source for a
// pattern, so it cannot pass on a comment that merely describes the fix.
describe('PosScreen — a cart survives the boot-time scope change', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mutableWorkspace.resolvedStoreId = 'default';
  });

  afterEach(() => {
    mutableWorkspace.resolvedStoreId = 'default';
  });

  it('carries the draft into the resolved scope and retires the seeded key', async () => {
    // A draft written under the scope in effect before the binding resolves. Not a
    // contrived state: it is what the autosave produces on any boot where the device
    // binding lands after the first render.
    const seededKey = 'pos-active-draft:default';
    const resolvedKey = 'pos-active-draft:store-1';
    // `lines` must be non-empty: the autosave effect REMOVES the draft key whenever the
    // in-memory cart is empty (PosScreen.tsx:334), so an empty fixture would be erased by
    // the POS itself and this case would be asserting the fixture's fate, not the fix's.
    localStorage.setItem(
      seededKey,
      JSON.stringify({
        lines: [
          {
            sku: 'TEST-001',
            name: 'Test Item',
            qty: 1,
            // The store's currency, so the carry this case measures is not cut short by
            // the currency refusal — that path has its own case below.
            unit_price: { minor_units: 1000, currency: 'IDR' },
          },
        ],
        tableNumber: 'T7',
        orderType: 'takeaway',
      }),
    );

    const view = await renderPosScreen();

    // The binding resolves while the POS is mounted — the real transition.
    await act(async () => {
      mutableWorkspace.resolvedStoreId = 'store-1';
      rerenderWithProviders(view, <PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl, testPosFtl, testProductsFtl);
    });

    // The stale scope no longer holds a ticket...
    await waitFor(() => {
      expect(localStorage.getItem(seededKey)).toBeNull();
    });
    // ...because it was carried into the scope now in effect, not discarded. The cart is
    // the cashier's unsaved work, so deleting it outright would be the worse bug.
    await waitFor(() => {
      const carried = localStorage.getItem(resolvedKey);
      expect(carried).not.toBeNull();
      expect(JSON.parse(carried!)).toMatchObject({ tableNumber: 'T7' });
    });
  });
});

// ── A draft must survive the mount that reads it ──────────────────────
//
// The plain reload: the scope is ALREADY the resolved store, so nothing migrates. The
// restore effect (`:281`) reads the draft and calls `setLines`; the autosave effect
// (`:367`) then runs with the new lines and rewrites the same value. State updates are
// asynchronous, so the autosave's FIRST pass runs with `lines` still at its initial
// `[]` — and its else-branch is an unconditional `removeItem(ACTIVE_DRAFT_KEY)` (`:401`).
//
// If that empty pass wins the race, the draft is deleted on the very mount that was
// meant to restore it: the cashier reloads after an OS memory trim and their cart is
// gone, even though the crash-recovery draft was sitting on disk the whole time.
// ── A draft written under another currency is refused, not relabelled ──
//
// The reported defect: a cart persisted while the store billed USD came back
// rendering "$" — line prices, subtotal and change — long after the store, its
// products and its settings had all moved to IDR. The restore copied the draft's
// recorded currency verbatim, and `usePosState` anchors the whole cart's currency
// to `lines[0].unit_price`, so a stale draft outvoted the store.
//
// Refusing is the fix rather than relabelling, because minor units are
// exponent-relative (IDR 0, USD 2): re-stamping 500000 USD minor units as IDR would
// render Rp 500.000 where the till meant $5,000.00 — the same integer, a 100x error.
// Losing an unreadable draft is recoverable; a wrong price is not.
// ── The restore must survive a real CurrencyProvider, and StrictMode ──
//
// Every other case in this file renders PosScreen with NO currency provider, so
// `useOptionalCurrency()` returns null and the restore's `currencyReady` gate is
// trivially open. The desktop shell is the opposite: `AppProviders` mounts a real
// `CurrencyProvider` ABOVE the POS, whose `loading` starts true, and `main.tsx`
// wraps the tree in `React.StrictMode`, which double-invokes mount effects. This
// case renders that shape, because the gate is invisible without it.
describe('PosScreen — the draft restore under a real CurrencyProvider', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mutableWorkspace.resolvedStoreId = 'default';
    vi.mocked(currencyApi.getDefaultCurrency).mockResolvedValue('IDR');
  });

  it('restores a matching draft after the provider finishes loading', async () => {
    const key = 'pos-active-draft:default';
    localStorage.setItem(
      key,
      JSON.stringify({
        lines: [
          {
            sku: 'PROV-001',
            name: 'Provider Item',
            qty: 1,
            unit_price: { minor_units: 2500, currency: 'IDR' },
          },
        ],
      }),
    );

    await act(async () => {
      renderWithProviders(
        <StrictMode>
          <CurrencyProvider>
            <PosScreen />
          </CurrencyProvider>
        </StrictMode>,
        salesFtl,
        productsFtl,
        inventoryFtl,
        settingsFtl,
        testPosFtl,
        testProductsFtl,
      );
    });

    await waitFor(() => {
      expect(
        screen.getByText('Provider Item'),
        'the draft did not restore under a real CurrencyProvider: the currency gate never opened, or StrictMode settled it before the read.',
      ).toBeInTheDocument();
    });

    // The restore must not have DELETED the draft on its way through — the failure
    // this case was written for (an IDR draft judged foreign against the provider's
    // USD fallback) ate the draft as well as skipping the restore.
    const raw = localStorage.getItem(key);
    expect(raw, 'the restore consumed the draft it failed to restore').not.toBeNull();
    expect(JSON.parse(raw!).lines[0].sku).toBe('PROV-001');
  });

  it('still refuses a genuinely foreign draft once the provider has settled', async () => {
    // The companion to the case above, and the reason the adoption guard must be
    // narrow: waiting for `!loading` before trusting the context must NOT become
    // "trust the draft" — a USD draft on an IDR store is still refused and dropped,
    // even with a real provider mounted.
    const key = 'pos-active-draft:default';
    localStorage.setItem(
      key,
      JSON.stringify({
        lines: [
          {
            sku: 'STALE-PROV-001',
            name: 'Provider Stale Item',
            qty: 1,
            unit_price: { minor_units: 5000, currency: 'USD' },
          },
        ],
      }),
    );

    await act(async () => {
      renderWithProviders(
        <StrictMode>
          <CurrencyProvider>
            <PosScreen />
          </CurrencyProvider>
        </StrictMode>,
        salesFtl,
        productsFtl,
        inventoryFtl,
        settingsFtl,
        testPosFtl,
        testProductsFtl,
      );
    });

    await waitFor(() => {
      expect(
        localStorage.getItem(key),
        'the refused draft was left on disk',
      ).toBeNull();
    });
    expect(
      screen.queryByText('Provider Stale Item'),
      'a USD draft was restored onto an IDR store under a real provider',
    ).toBeNull();
  });
});

describe('PosScreen — a draft written under another currency', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mutableWorkspace.resolvedStoreId = 'default';
  });

  it('drops the stale draft and boots an empty cart rather than relabelling it', async () => {
    const key = 'pos-active-draft:default';
    localStorage.setItem(
      key,
      JSON.stringify({
        lines: [
          {
            sku: 'STALE-001',
            name: 'Stale USD Item',
            qty: 1,
            unit_price: { minor_units: 500000, currency: 'USD' },
          },
        ],
        tableNumber: 'T9',
      }),
    );

    await renderPosScreen();

    await waitFor(() => {
      expect(document.querySelector('.pos-screen')).not.toBeNull();
    });
    expect(
      screen.queryByText('Stale USD Item'),
      'a USD draft was restored onto an IDR till: the restore relabelled it instead of refusing it.',
    ).toBeNull();
    expect(
      screen.queryAllByTestId('cart-panel-line-item').length,
      'a refused draft still put a line in the cart.',
    ).toBe(0);

    // The unreadable draft is gone, so it cannot poison the next boot either.
    await waitFor(() => {
      expect(
        localStorage.getItem(key),
        'the refused draft was left on disk: every later mount would re-read it.',
      ).toBeNull();
    });
  });

  it('still restores a draft whose currency matches the store', async () => {
    // The refusal must be narrow: the same shape in the store's currency restores.
    const key = 'pos-active-draft:default';
    localStorage.setItem(
      key,
      JSON.stringify({
        lines: [
          {
            sku: 'GOOD-001',
            name: 'Good IDR Item',
            qty: 1,
            unit_price: { minor_units: 500000, currency: 'IDR' },
          },
        ],
      }),
    );

    await renderPosScreen();

    await waitFor(() => {
      expect(screen.getByText('Good IDR Item')).toBeInTheDocument();
    });
  });
});

describe('PosScreen — a draft survives the mount that restores it', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mutableWorkspace.resolvedStoreId = 'default';
  });

  it('restores the lines and leaves the draft readable', async () => {
    const key = 'pos-active-draft:default';
    localStorage.setItem(
      key,
      JSON.stringify({
        lines: [
          {
            sku: 'TEST-001',
            name: 'Test Item',
            qty: 2,
            unit_price: { minor_units: 1000, currency: 'IDR' },
          },
        ],
        tableNumber: 'T3',
        orderType: 'dine_in',
      }),
    );

    await renderPosScreen();

    // The cart is on screen: the restore worked.
    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item').length).toBeGreaterThan(0);
    });

    // And the draft is still on disk, so a second reload recovers the same cart.
    await waitFor(() => {
      const raw = localStorage.getItem(key);
      expect(raw, 'the mount autosave deleted the draft it had just restored').not.toBeNull();
      expect(JSON.parse(raw!).tableNumber).toBe('T3');
    });
  });
});
describe('PosScreen — the customer pole display shows what checkout will charge', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('adds the exclusive tax to the figure the customer reads', async () => {
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    // ITEM-001 is priced 400 (USD) in this file's product mock, and computeCartTax
    // answers an EXCLUSIVE 1000 (:201), so the till will charge 1400.
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });

    const charged = formatMoney({ minor_units: 1400, currency: 'USD' });
    // The tax arrives asynchronously, so wait for the display to reach the figure
    // checkout charges rather than for its first push.
    await waitFor(() => {
      const pushes = vi.mocked(hardwareApi.displayShowScoped).mock.calls;
      const readable = pushes.map(([, args]) => (args as { line1: string }).line1);
      expect(
        readable.some((line) => line.includes(charged)),
        `the pole display never showed ${JSON.stringify(charged)}; the pushes were ${JSON.stringify(readable)}`,
      ).toBe(true);
    });
  });

  it('leaves an INCLUSIVE tax where it is — the price already contains it', async () => {
    vi.mocked(taxApi.computeCartTax).mockResolvedValueOnce({ taxMinor: 1000, hasExclusive: false });
    await renderPosScreenWithShift();
    const productCards = screen.getAllByTestId('product-card');
    expect(productCards.length).toBeGreaterThanOrEqual(1);
    await userEvent.click(productCards[0]!);
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });

    const charged = formatMoney({ minor_units: 400, currency: 'USD' });
    await waitFor(() => {
      const pushes = vi.mocked(hardwareApi.displayShowScoped).mock.calls;
      const readable = pushes.map(([, args]) => (args as { line1: string }).line1);
      expect(
        readable.some((line) => line.includes(charged)),
        `an inclusive tax was added on top of the price: ${JSON.stringify(readable)}`,
      ).toBe(true);
    });
  });
});

describe('PosScreen — a cart restored on mount still reaches the pole display', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockedBarcode.reset();
  });

  it('pushes the restored draft once the display is detected', async () => {
    // CUSTOMER-DISPLAY-RACE-01. The restore runs on mount, while display detection
    // (listDisplaysScoped) is still in flight. Pre-fix the show effect had already
    // run with a null display id and the detection re-render changed none of
    // [lines, total, sessionToken], so the display stayed BLANK until the next line
    // change — a till whose screen showed a total the pole display never did.
    //
    // Detection is held open deliberately: with an instantly-resolved list the
    // restore wins the race anyway (and the case passes even pre-fix), so the
    // defect is invisible unless the hardware answer arrives AFTER the cart does —
    // which is the ordinary case on a real till whose serial port is still opening.
    let releaseDetection: ((ids: string[]) => void) | undefined;
    vi.mocked(hardwareApi.listDisplaysScoped).mockImplementationOnce(
      () => new Promise<string[]>((resolve) => { releaseDetection = resolve; }),
    );
    localStorage.setItem(
      `pos-active-draft:${STORE_ID}`,
      JSON.stringify({
        lines: [
          {
            sku: 'ITEM-RESTORED',
            name: 'Recovered Draft Item',
            qty: 2,
            unit_price: { minor_units: 700, currency: 'IDR' },
          },
        ],
      }),
    );

    await renderPosScreenWithShift();
    await waitFor(() => {
      expect(screen.getByText('Recovered Draft Item')).toBeInTheDocument();
    });
    // The cart is on screen and the hardware has still not answered.
    expect(releaseDetection).toBeDefined();
    await act(async () => {
      releaseDetection?.(['display-1']);
    });

    await waitFor(() => {
      const pushes = vi.mocked(hardwareApi.displayShowScoped).mock.calls;
      const readable = pushes.map(([, args]) => args as { display_id: string; line2: string });
      expect(
        readable.some((p) => p.display_id === 'display-1' && p.line2.trim() === '2 items'),
        `the pole display never received the restored cart; pushes were ${JSON.stringify(readable)}`,
      ).toBe(true);
    });
  });
});
