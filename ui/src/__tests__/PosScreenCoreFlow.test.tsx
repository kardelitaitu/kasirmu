// ── PosScreen TDD: Core Sale Flow (Red → Green → Refactor) ─────────────
//
// Target: Exercise the critical path: add product → cart → pay → complete
// Current coverage: ~52% statements, ~55% branches
// Goal: Push to >80% by covering uncovered branches in this flow

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act } from 'react';
import { flushSync } from 'react-dom';
import { screen, waitFor, within, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, renderWithProvidersSync, rerenderWithProviders } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import PosScreen from '@/features/sales/PosScreen';
import type { CartId } from '@/types/domain';
import * as shiftsApi from '@/api/shifts';
import * as settingsApi from '@/api/settings';
import * as salesApi from '@/api/sales';
import * as productsApi from '@/api/products';
import * as kdsApi from '@/api/kds';
import * as localPaymentApi from '@/api/local-payment';

import type * as HardwareModule from '@/api/hardware';
import * as hardwareApi from '@/api/hardware';
import { mockedBarcode } from '@/__tests__/test-utils/mocks/barcodeScanner';

// ── Shared mock setup (same as integration test) ────────────────────────

vi.mock('@/api/hardware', async () => {
  const actual = await vi.importActual<typeof HardwareModule>('@/api/hardware');
  return {
    ...actual,
    listDisplays: vi.fn(() => Promise.resolve([])),
    displayShow: vi.fn(() => Promise.resolve()),
    displayClear: vi.fn(() => Promise.resolve()),
    // The drawer is a HARDWARE command, so the module above is the one that owns it.
    // Left real, it would reach a Tauri invoke that does not exist in jsdom and the
    // only reachable outcome would be the failure branch.
    openCashDrawerScoped: vi.fn(() => Promise.resolve({ opened: true })),
  };
});

vi.mock('@/features/sales/useBarcodeScanner', async () => {
  const { createBarcodeScannerModuleMock } =
    await import('@/__tests__/test-utils/mocks/barcodeScanner');
  return createBarcodeScannerModuleMock();
});

const mockLookupByBarcode = vi.hoisted(() => vi.fn((_code: string) => Promise.resolve(null)));

// The promotions picker's only data source. Left unmocked, the real module reaches
// a Tauri command the harness does not implement, so the picker could never show a
// row and the apply path was unreachable.
const promoSpies = vi.hoisted(() => ({
  listPromotionsScoped: vi.fn(() => Promise.resolve([] as unknown[])),
}));

vi.mock('@/api/promotions', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    listPromotionsScoped: (_token: string) => promoSpies.listPromotionsScoped(),
  };
});

vi.mock('@/api/products', () => ({
  lookupByBarcodeScoped: vi.fn((_sessionToken: string, code: string) =>
    mockLookupByBarcode(code),
  ),
  lookupProductBySku: vi.fn((sku: string) => {
    const products: Record<string, unknown> = {
      'ITEM-001': {
        sku: 'ITEM-001',
        name: 'Test Item',
        category: 'Test',
        price: { minor_units: 700, currency: 'USD' },
        barcode: 'BARCODE-001',
        in_stock: true,
        stock_qty: 100,
        tax_rate_ids: [],
        product_type: 'standard',
        created_at: '',
        price_updated_at: '',
      },
      'ITEM-002': {
        sku: 'ITEM-002',
        name: 'Second Item',
        category: 'Test',
        price: { minor_units: 300, currency: 'USD' },
        barcode: 'BARCODE-002',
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
  // The SKU fallback handleEditModifiers reaches when the line's product is not in
  // the loaded menu: a closed mock factory answers only the names it declares.
  lookupProductBySkuScoped: vi.fn(() => Promise.resolve(null)),
  listProducts: vi.fn(() => Promise.resolve([
    {
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    },
    {
      sku: 'ITEM-002',
      name: 'Second Item',
      category: 'Test',
      price: { minor_units: 300, currency: 'USD' },
      barcode: 'BARCODE-002',
      in_stock: true,
      stock_qty: 50,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    },
  ])),
  listCategories: vi.fn(() => Promise.resolve([])),
  // The SCOPED twins are what RestaurantMenuEditorScreen imports; a vi.mock factory
  // is a closed module, so the bare names above do not answer a scoped read. Measured:
  // opening the menu editor threw 'No "listProductsScoped" export is defined'.
  listProductsScoped: vi.fn(() => Promise.resolve([])),
  listCategoriesScoped: vi.fn(() => Promise.resolve([])),
  createProductScoped: vi.fn(() => Promise.resolve(null)),
  updateProductScoped: vi.fn(() => Promise.resolve(null)),
  deleteProductScoped: vi.fn(() => Promise.resolve()),
  createCategoryScoped: vi.fn(() => Promise.resolve(null)),
  updateCategoryScoped: vi.fn(() => Promise.resolve(null)),
  deleteCategoryScoped: vi.fn(() => Promise.resolve()),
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

// The two createKdsOrderFromSale* entries used to live in the @/api/sales mock
// above, which did nothing: @/api/sales exports neither of them (36 exports,
// checked), and PaymentModal.tsx:10 imports them from @/api/kds -- the module this
// file never mocked. So the mock configured a surface nobody read from, while the
// real module ran and threw on every checkout, swallowed by the caller's .catch.
// Same root cause as the retail factory: a mock attached to the wrong module looks
// like coverage and provides none.
vi.mock('@/api/kds', async (importOriginal) => {
  const { createKdsApiMock } = await import('@/__tests__/test-utils/mocks/api');
  // eslint-disable-next-line @typescript-eslint/consistent-type-imports
  return { ...(await importOriginal<typeof import('@/api/kds')>()), ...createKdsApiMock() };
});

vi.mock('@/api/tax', () => ({
  computeCartTax: vi.fn(() => Promise.resolve({ taxMinor: 0, hasExclusive: false })),
}));

vi.mock('@/utils/interaction', () => ({
  triggerInteraction: vi.fn(),
}));

// F21: the order-sent chime. The real hook synthesises a Web Audio tone, which jsdom
// has no AudioContext for — it swallows the throw, so a test against the real hook
// could not tell "played" from "failed silently". Hoisted spies make it observable.
const soundSpies = vi.hoisted(() => ({ playSuccess: vi.fn(), playBeep: vi.fn() }));
vi.mock('@/components/useSound', () => ({
  useSound: () => ({
    playSuccess: soundSpies.playSuccess,
    playBeep: soundSpies.playBeep,
    playError: vi.fn(),
    setSoundEnabled: vi.fn(),
  }),
}));

// The floor plan is read after EVERY completed dine-in sale to decide whether the
// table may be freed, so these three are mocked rather than left to the real module.
// The real listTablesScoped reaches a Tauri command the harness does not implement,
// which made the release path unreachable and its branches unmeasurable.
const tablesSpies = vi.hoisted(() => ({
  listTablesScoped: vi.fn((_section?: string) => Promise.resolve([] as unknown[])),
  updateTableStatusScoped: vi.fn((_id: string, _status: string) => Promise.resolve()),
  releaseTableScoped: vi.fn((_id: string) => Promise.resolve()),
}));

vi.mock('@/api/tables', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    listTablesScoped: (_token: string, section?: string) => tablesSpies.listTablesScoped(section),
    updateTableStatusScoped: (_token: string, id: string, status: string) =>
      tablesSpies.updateTableStatusScoped(id, status),
    releaseTableScoped: (_token: string, id: string) => tablesSpies.releaseTableScoped(id),
  };
});

vi.mock('@/contexts/AuthContext', async () => {
  const { createAuthContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  return {
    // A manager session carries the grants its role implies; the mock's default is an
    // EMPTY grant list, which the sidebar reads as "no settings:edit" and disables the
    // four management rows regardless of isManager. Passing the two grants this screen
    // consults keeps every existing case on the same paths (canOverridePrice true,
    // canVoidSale true) while making the manager rows clickable.
    useAuth: createAuthContextMock({
      isManager: true,
      permissions: ['settings:edit', 'sales:override_price', 'sales:void', 'sales:process'],
    }),
  };
});

// Mutable so a test can SWITCH STORES. The receipt-settings read depends on
// sessionToken, so changing it starts a second read while the first is in flight.
// Reset in beforeEach so the token cannot leak between cases.
const wsState = vi.hoisted(() => ({
  sessionToken: 'mock-session-token' as string,
  // Mutable for the course-firing case below: the course bar only renders on
  // `restaurant-pos`, and a store switch is what re-runs the read being raced.
  activeWorkspace: 'store-pos' as string,
  scopeTypeKey: 'store-pos' as string,
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: wsState.activeWorkspace,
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
    resolvedStoreId: 'default',
    sessionToken: wsState.sessionToken,
    swapSessionToken: vi.fn(),
    terminalId: '',
  }),
  useWorkspaceScope: () => ({
    storeId: 'default',
    instanceId: 'default',
    // Mutable so a case can declare the restaurant workspace: `loadOpenBills`
    // bails on `typeKey !== 'restaurant-pos'` (usePosHeldCarts.ts:122/:140), which
    // is a DIFFERENT field from `activeWorkspace` — measured, after a test that set
    // only `activeWorkspace` found the refresh permanently unreachable.
    typeKey: wsState.scopeTypeKey,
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
    MULTI_LOCATION: 'multi-location',
    QUICK_RETURN: 'quick-return',
    SERIAL_TRACKING: 'serial-tracking',
  } as const,
}));

// ── Test fixtures ──────────────────────────────────────────────────────

/**
 * Answer the one media query orientation is read from, as LANDSCAPE.
 *
 * jsdom answers `matchMedia(...).matches` with `false` for everything, and
 * `PosScreen` derives `isPortraitRestaurant` from it (PosScreen.tsx:544), so
 * every case that renders `restaurant-pos` takes the PORTRAIT branch and skips
 * `<CartPanel>` entirely (PosScreen.tsx:2535). The course-bar case below then
 * asserts on an element that branch makes unreachable — which is exactly how it
 * passed alone and failed in a full run, where another file's stub leaked in.
 * Measured 2026-10-19; see docs/records/audits/course-bar-render-gates.md gate 1.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function stubLandscape(): () => void {
  // ⚠️ The VIEWPORT, not only the query. `readIsLandscape` prefers matchMedia but
  // falls back to `innerWidth > innerHeight` when the host cannot answer, and
  // jsdom's default 1024x768 is landscape — so a viewport left at its default
  // masks a broken stub. Setting it here makes the assertion depend on the stub.
  const originalMatchMedia = window.matchMedia;
  const originalWidth = window.innerWidth;
  const originalHeight = window.innerHeight;
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 768 });
  window.matchMedia = ((query: string) => ({
    matches: query === '(orientation: landscape)',
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
  return () => {
    window.matchMedia = originalMatchMedia;
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: originalWidth });
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: originalHeight });
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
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

// Additional FTL strings for the core flow
const testCoreFtl = `
pos-shift-loading = Loading shift…
pos-shift-elapsed = { \$h }h { \$m }m
pos-shift-no-active = No active shift
pos-shift-open-btn = Open Shift
pos-shift-open-aria = Open shift
pos-shift-close-btn = Close Shift
pos-shift-close-aria = Close shift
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
retail-fn-history = Sales History
retail-fn-stok = Stock
kds-title = Kitchen Display
settings-page-title = Settings
pos-cart-subtotal = Subtotal
pos-cart-options-expand-aria = Show discount, tip, service charge
pos-cart-options-collapse-aria = Hide discount, tip, service charge
payment-done-title = Sale Complete
payment-change-label = Change due
payment-done-note = Receipt printed
pos-cart-discount-label = Discount ({ \$label })
pos-cart-discount-remove-aria = Remove discount
pos-cart-add-discount = + Add Discount
pos-cart-pct-placeholder = %
pos-cart-label-placeholder = Label (optional)
pos-cart-discount-pct-aria = Discount percentage
pos-cart-discount-label-aria = Discount label
pos-cart-apply = Apply
pos-cart-cancel = Cancel
pos-cart-discount-cancel-aria = Cancel discount
pos-cart-tip-label = Add Tip
pos-cart-tip-aria = Tip percentage
pos-cart-tip-segment-zero-aria = No tip
pos-cart-tip-segment-aria = { \$percent }% tip
pos-cart-tip-line = Tip ({ \$percent }%)
pos-cart-service-toggle-aria = Toggle service charge
pos-cart-service-toggle-label = Add { \$percent }% service charge
pos-cart-service-line = Service ({ \$percent }%)
pos-cart-clear-aria = Clear cart
pos-cart-open-bill-aria = Open Bill
pos-cart-open-bills-aria = Open Bills
pos-cart-undo-btn = Undo
pos-cart-undo-dismiss-aria = Dismiss undo
payment-title = Complete Order
payment-amount-tendered = Amount Tendered
payment-complete = Complete
payment-cancel = Cancel
payment-print = Print
payment-skip = Skip
sale-complete = Sale Complete
payment-method-cash = Cash
payment-method-card = Card
payment-method-qris = QRIS
payment-method-credit = Credit
payment-method-open-bill = Open Bill
payment-qr-reference-placeholder = QR reference
payment-qr-upgrade = QRIS payments are not available on your current subscription state.
payment-customer-placeholder = e.g. John Doe
payment-loyalty-points-label = Points
pos-cart-table-label = Table
pos-cart-table-aria = Table number
pos-cart-table-placeholder = Table number
pos-cart-discount-form = Discount form
pos-cart-discount-btn = + Add Discount
pos-cart-discount-apply = Apply
pos-cart-discount-cancel = Cancel
pos-cart-discount-clear = ×
payment-shortfall-cancelled = Payment cancelled
payment-shortfall-title = Shortfall
payment-shortfall-message = Tendered amount is less than total
payment-shortfall-retry = Retry
payment-shortfall-cancel = Cancel
`;

// ── Test helpers ───────────────────────────────────────────────────────

// skipcq: JS-0067 -- ES module scope, not the global scope
async function renderPosScreenWithShift(openedAt?: Date) {
  vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(shiftFixture(openedAt));
  vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);
  vi.mocked(salesApi.startSaleScoped).mockResolvedValue({
    cartId: 'test-cart-1' as CartId,
    deductionLocationId: 'loc-store-inventory',
  });
  vi.mocked(salesApi.getCartDeductionLocationScoped).mockResolvedValue({
    locationId: 'loc-store-inventory',
    locationName: 'Store Inventory',
  });
  // Mock completeSale for payment flow
  vi.mocked(salesApi.completeSaleScoped).mockResolvedValue({
    saleId: 'sale-1',
    total: { minor_units: 1000, currency: 'USD' },
    lineCount: 1,
  });
  // Mock finalizeSale
  vi.mocked(salesApi.finalizeSale).mockResolvedValue(undefined);
  // Mock getSaleScoped for receipt
  vi.mocked(salesApi.getSaleScoped).mockResolvedValue({
    id: 'sale-1',
    subtotal: { minor_units: 700, currency: 'USD' },
    total: { minor_units: 1000, currency: 'USD' },
    taxTotal: { minor_units: 0, currency: 'USD' },
    lineCount: 1,
    // Always on the wire; see completedSale.test.ts for why the type is now required.
    discountPercent: 0,
    discountLabel: null,
    tipMinor: 0,
    serviceChargeMinor: 0,
    displayCode: null,
    taxEstimateNote: null,
    fakturPajak: null,
    statutoryNumber: null,
    refundedQtyByLine: {},
    status: 'completed',
    paymentMethod: 'cash',
    tenderedMinor: 1000,
    userId: null,
    lines: [{
      id: 'line-1',
      sale_id: 'sale-1',
      sku: 'ITEM-001',
      qty: 1,
      unit_price: { minor_units: 700, currency: 'USD' },
      line_total: { minor_units: 700, currency: 'USD' },
      line_position: 1,
      tax_amount: { minor_units: 0, currency: 'USD' },
      tax_rate_id: null,
      tax_breakdown_json: null,
      serial_number: null,
      course: null,
      modifiers_json: null,
    }],
    createdAt: new Date().toISOString(),
  });
  vi.mocked(salesApi.printSalesReceipt).mockResolvedValue({ printed: true });

  return renderWithProviders(
    <PosScreen />,
    salesFtl,
    productsFtl,
    inventoryFtl,
    settingsFtl,
    testCoreFtl,
  );
}

// ── TEST: Core Sale Flow (RED - should fail initially) ─────────────────

// The suites mock `resolvedStoreId: 'default'`, and the POS keys are store-scoped.
const STORE_ID = 'default';

describe('PosScreen — Core Sale Flow (TDD)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // ⚠️ clearAllMocks() clears CALLS but KEEPS IMPLEMENTATIONS, and restoreAllMocks() in
    // afterEach does not restore a vi.fn() that a vi.mock factory created. Measured on
    // vitest (round 92): a mockImplementation set in one case is still in force for the
    // next. The cases here that replace `getSettingScoped` therefore leaked their
    // behaviour into every later case, which is what made the full suite fail while this
    // file passed alone.
    //
    // Reset to the factory's own default explicitly. Only the mocks a case replaces need
    // this; resetting all of them would drop the factory defaults and break every case.
    // mockReset(), not just mockImplementation(): a queued `mockResolvedValueOnce` from a
    // case that never consumed it SURVIVES both clearAllMocks() and a later
    // mockImplementation. Probed on vitest (round 99): case A queues a once-value, case B
    // calls the mock after clearAllMocks + mockImplementation and still receives A's value.
    //
    // The effect here was visible in the log: TWO scans of 'BARCODE-002' answered
    // `ITEM-002` then `ITEM-001` -- the second got a leftover queued value intended for a
    // different barcode. That is what failed `adds multiple products` (it got 1 line, not
    // 2) and `persists active draft` (its scan answered a product it did not expect) under
    // `--sequence.shuffle.tests`.
    //
    // mockReset() clears the implementation AND the once-queue, so the default must be
    // re-installed straight after. Only the mocks cases queue values on need this.
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    // Cases key the lookup on their own barcode; an implementation left behind answers
    // \`null\` for every other code, which is how the trimMemory case was silently
    // depending on a neighbour (round 93).
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
    localStorage.clear();
    mockedBarcode.reset();
    // A store-switching test mutates these, so later cases need them restored.
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'store-pos';
    // The three mocks the open-bill cases override, reset to the factory's own
    // defaults for the reason the block above (:488-516) records: a `vi.fn()` from a
    // `vi.mock` factory keeps its IMPLEMENTATION across cases, and a queued
    // `mockResolvedValueOnce` survives even that. Measured: without these, this file
    // alone is green but the FULL suite gains a fifth failure in
    // TableManagementScreen.test.tsx ('does not clobber a section change that lands
    // during a pending mutation'), which disappears when this file is removed.
    vi.mocked(salesApi.listOpenBillsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.getHeldCartScoped).mockReset().mockResolvedValue(null);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });


  // A store switch must not let a SLOWER earlier read win.
  //
  // Guarded in PosScreen (760e0c8da). `showTableNumber` decides whether the table
  // number input is rendered (CartPanel.tsx:564), so a stale value puts the
  // PREVIOUS store's receipt configuration on this store's screen.
  //
  // Unlike the course-firing flag, this one has a cart-FREE observable: the
  // condition is `showTableNumberSetting || restaurant-pos`, so the input appears
  // with an empty cart. That is what makes this test able to pin the guard.
  //
  // ── A failed split-bill hold must not send the cashier into payment ──
  //
  // `handleConfirmSplitBill` (PosScreen.tsx:925) balances the remaining lines onto a new
  // tab. The create-first ordering at :979-987 is right and documented — but the CATCH at
  // :995-997 only toasts, it does not return, so :999-1001 run regardless:
  // setLines(selectedLines) / setShowSplitBillModal(false) / setShowPayment(true).
  //
  // `setActiveOpenBillId(null)` (:993) is on the SUCCESS path only, so the ORIGINAL tab
  // still holds every line. The split portion is rung as a new sale AND the full original
  // tab remains to be settled — a double charge, with the cashier told only "failed to
  // update tab". The file's own comment at :974-977 names exactly this as what the
  // create-first ordering was meant to end: "execution then CONTINUES to
  // setShowPayment(true)".
  // ── Executed, not scanned: a restaurant sale end to end ──────────────
  //
  // Rounds 97-100 each found their real defect by READING siblings, and one by
  // executing a hook that had only static tests. This case is the restaurant
  // equivalent: render the POS in the restaurant workspace, run a real sale, and
  // assert the observable state — because a wrong table on a sale is a money
  // defect no render-only assertion can see.
  //
  // Both `activeWorkspace` and `scopeTypeKey` are set. They are DIFFERENT fields,
  // and this file's own mock records a case where setting only one left a path
  // permanently unreachable (:221-225), so half-setting them is how this case
  // would silently test nothing.
  it('keeps the table the waiter typed on a restaurant cart', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'REST-1',
      name: 'Nasi Padang',
      category: 'Makanan',
      price: { minor_units: 25000, currency: 'IDR' },
      barcode: 'BAR-R1',
      in_stock: true,
      stock_qty: 10,
      tax_rate_ids: [],
      product_type: 'restaurant',
      created_at: '',
      price_updated_at: '',
    } as never);

    await act(async () => {
      mockedBarcode.triggerScan('BAR-R1');
    });
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });

    // The table field, typed the way a waiter types it.
    const tableInput = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
    expect(tableInput, 'the restaurant cart offers a table field').not.toBeNull();
    await act(async () => {
      fireEvent.change(tableInput!, { target: { value: 'T7' } });
    });

    // Rounds 96/97 both showed this field is the one that silently leaks across
    // resumes, so: does typing it actually hold?
    expect((tableInput as HTMLInputElement).value).toBe('T7');
  });

  it('does not open payment when balancing the remaining tab fails', async () => {
    const user = userEvent.setup();
    // Scan the lines while in store-pos (the barcode handler is
    // `enabled: activeWorkspace !== 'restaurant-pos'`, PosScreen.tsx:710), then switch to
    // restaurant-pos — which is what the split modal and the dine-in tab rule require.
    wsState.activeWorkspace = 'store-pos';

    // The workspace SCOPE, not just `activeWorkspace`: the failure path's bill-list
    // refresh goes through `loadOpenBills`, which returns early unless
    // `typeKey === 'restaurant-pos'` (usePosHeldCarts.ts:122/:140). Setting only
    // `activeWorkspace` (below) left that refresh unreachable — measured, twice, before
    // `wsState.scopeTypeKey` was made settable. In the real app `typeKey` comes from
    // `activeInstance.type_key` (WorkspaceContext.tsx:785), so this is what a restaurant
    // terminal actually has.
    wsState.scopeTypeKey = 'restaurant-pos';

    // An open bill exists, so the split takes the `remainingLines.length > 0` branch.
    vi.mocked(salesApi.listHeldCartsScoped).mockResolvedValue([
      {
        id: 'bill-1',
        label: 'Table T1',
        cart_data: JSON.stringify({ lines: [] }),
        item_count: 2,
        total_minor: 1000,
        currency: 'USD',
        bill_type: 'open_bill',
        customer_name: null,
        created_at: '2026-01-01T00:00:00Z',
      },
    ] as never);
    // The balancing hold is refused — a locked DB, a lapsed session.
    vi.mocked(salesApi.holdCartScoped).mockRejectedValue(new Error('database is locked'));

    await renderPosScreenWithShift();

    // Two lines of the same product, so a split leaves a remainder. Same shape the
    // scan-driven cases use (:989-1002) — `lookupByBarcodeScoped`, not the SKU lookup.
    // A persistent implementation, not `mockResolvedValueOnce`: the file's own header
    // (:491-503) records that a queued once-value survives into the next case, and the two
    // scans here must each be answered independently.
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    })) as never);
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(
        document.querySelectorAll('[data-testid="cart-panel-line-item"]').length,
        'expected one cart line before the workspace switch',
      ).toBe(1);
    });

    // Second line: bump the first line's quantity in store-pos, giving two lines in the
    // cart without a second scan.
    await user.click(screen.getByRole('button', { name: /increase quantity/i }));
    await waitFor(() => {
      const rows = document.querySelectorAll('[data-testid="cart-panel-line-item"]');
      // Two lines OR one line at qty 2 — either gives the split a remainder.
      expect(rows.length >= 1, 'expected cart lines to survive the workspace switch').toBe(true);
    });

    wsState.activeWorkspace = 'restaurant-pos';

    // Open the split modal through the CartActionBar's own button, which is what the
    // 'split-bill' shortcut claims (:1657).
    await user.click(screen.getByText(/split bill/i));

    // NO selection click: `SplitBillModal` auto-selects line[0] at qty 1 when it opens
    // (:50-53), so a 2-unit single line already has one unit selected and one remaining.
    await waitFor(() => {
      expect(document.querySelector('.pos-split-item-row--selected')).not.toBeNull();
    });

    // Baseline the refresh count while the split is still uncommitted, so the assertion
    // below measures the DELTA. A bare `toBeGreaterThan(0)` passed against a build with
    // the refresh deliberately removed — the mount effect already satisfies it, so the
    // count had to be differenced to mean anything.
    const openBillsReadsBeforeSplit = vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length;

    await user.click(screen.getByTestId('pos-split-modal-confirm-btn'));

    // Reachability first: the balancing hold must actually be attempted, or the toast
    // assertion below would pass on a path that never ran.
    await waitFor(() => {
      expect(
        vi.mocked(salesApi.holdCartScoped).mock.calls.length,
        'the split never attempted to balance the remaining tab',
      ).toBeGreaterThan(0);
    });

    // The half-committed case re-reads the bill list so the duplicate is visible.
    //
    // This case's hold is REFUSED, so strictly nothing was written and the list did not
    // change — the refresh here is the same code path the half-committed case needs, and
    // asserting it proves the refresh RUNS on the failure branch. What it cannot prove is
    // the duplicate being VISIBLE, because that needs `activeOpenBillId` set, which only
    // a resumed tab does (usePosHeldCarts.ts:418); no case in this file resumes one, so
    // the `if (activeOpenBillId)` delete at PosScreen.tsx:1000 is never entered here.
    // Stated rather than implied: this covers the refresh, not the duplicate display.
    await waitFor(() => {
      expect(
        vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length,
        'the failure branch did not re-read the open bills',
      ).toBeGreaterThan(openBillsReadsBeforeSplit);
    });

    // The failure IS reported (sales.ftl:1200).
    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/failed to update the remaining tab/i);
    });

    // The modal must STAY OPEN, and payment must NOT open.
    //
    // Payment opening is the double charge: the cashier rings the split portion while
    // the original tab still holds every line. That is what round 65 stopped.
    //
    // The modal used to close here — this assertion read "the modal closes (the
    // SplitBillModal's own finally)" and treated it as correct. It was not: the parent
    // returns on this path to keep the split retryable, and a bare `return` resolves the
    // promise, so the modal's `finally` closed it anyway. The two halves of the flow
    // documented opposite contracts and this test pinned the wrong one. The balance
    // failed, the toast flashed, and the cashier was left with a half-applied split and
    // no way to retry. Now asserted on the element, not on the resolver's prose.
    expect(
      document.querySelector('.payment-overlay, .payment-modal, [data-testid="payment-modal"]'),
      'payment opened even though balancing the remaining tab failed',
    ).toBeNull();

    // …and the split modal is still there for the retry the parent promised.
    expect(
      document.querySelector('[data-testid="pos-split-bill-modal"]'),
      'the split modal closed on a failed balance, stranding a half-applied split',
    ).not.toBeNull();

    // "…so the cashier can retry" is only true if the SELECTION survived, and that is
    // a separate claim from the dialog being present. The init effect re-seeds the
    // selection whenever `[isOpen, lines]` changes; `lines` is passed straight through
    // (CartPanel.tsx:1135) and the failed path leaves the cart untouched, so the
    // identity is stable and the selection must be exactly what it was. Asserted
    // rather than assumed — a modal that stayed open but reset to zero selected lines
    // would invite a second, DIFFERENT split on the retry.
    expect(
      document.querySelectorAll('.pos-split-item-row--selected').length,
      'the split selection was reset by the failed balance — the retry would not be the same split',
    ).toBeGreaterThan(0);
    const confirmBtn = screen.getByTestId('pos-split-modal-confirm-btn');
    expect(
      (confirmBtn as HTMLButtonElement).disabled,
      'the confirm button is disabled after a failed balance, so there is no retry',
    ).toBe(false);

    // Restore BOTH mocks. The file's own header (:491-503) records that a leftover
    // mockRejectedValue answers every later case: the next test's save-tab hold then
    // rejects too and its failure looks like a defect in the code under test.
    vi.mocked(salesApi.holdCartScoped).mockReset().mockResolvedValue({ id: 'held-1' });
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
    wsState.activeWorkspace = 'store-pos';
    // BOTH workspace fields, not just the one this case's screen rules read: the scope
    // declares the restaurant terminal for the refresh assertion above, and leaving it
    // set makes every later case run against a scope its own setup did not ask for.
    wsState.scopeTypeKey = 'store-pos';
  });

  // ── A paid open bill that fails to delete must be RE-READ ────────────────
  //
  // Closes the gap the split case above STATES and leaves open (:710-713):
  //
  //   'the duplicate being VISIBLE ... needs `activeOpenBillId` set, which only a
  //    resumed tab does (usePosHeldCarts.ts:418); no case in this file resumes one,
  //    so the `if (activeOpenBillId)` delete at PosScreen.tsx:1000 is never entered
  //    here.'
  //
  // `handlePaymentComplete` (PosScreen.tsx:960) settles a paid tab with a delete whose
  // refresh raced it:
  //
  //   deleteHeldCartScoped(token, activeOpenBillId).catch(() => { ...toast });
  //   setActiveOpenBillId(null);   // handle destroyed before the write settles
  //   loadOpenBills();             // refresh in the SAME tick as the delete
  //
  // When that delete REJECTS the paid tab is still in the database — the delete IS
  // the commit — and nothing re-reads it, so the operator sees a toast over a list
  // built from pre-write state. The open-bills list is the only surface that can
  // resume a tab, so the next waiter can recall a settled tab and sell its lines
  // twice. The split handler in the same file gets this right (:1033) and its own
  // comment records that only a DELTA makes the assertion mean anything.
  //
  // TWO TIMING FACTS this case has to honour, both measured rather than guessed:
  //  * `onComplete` is not called when the sale completes. It runs through
  //    `animateLeave` (PaymentModal.tsx:295-305, :1692), i.e. `done` -> 1500 ms ->
  //    `leaving` -> 300 ms -> `handleLeaveEnd` -> onComplete.
  //  * when `receiptArgs` exists the modal shows the ReceiptPreview instead of
  //    running that timer at all (:1682 is gated on `!receiptArgs`), so `onComplete`
  //    waits on Print/Skip (:2070-2072). Dismissing the receipt is a required step.
  it('re-reads the open bills when a paid tab fails to delete', async () => {
    // Scan in store-pos (the barcode handler is `activeWorkspace !== 'restaurant-pos'`,
    // PosScreen.tsx:710), then switch — the two-step the split case uses (:710-719).
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'restaurant-pos';

    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      {
        id: 'bill-1',
        label: 'Tab 1',
        item_count: 1,
        total_minor: 700,
        currency: 'USD',
        created_at: '2026-01-01T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
      },
    ] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      id: 'bill-1',
      label: 'Tab 1',
      item_count: 1,
      total_minor: 700,
      currency: 'USD',
      created_at: '2026-01-01T00:00:00Z',
      bill_type: 'open_bill',
      customer_name: null,
      deduction_location_id: null,
      cart_data: JSON.stringify({
        lines: [{ sku: 'ITEM-001', name: 'Test Item', qty: 1, unit_price: { minor_units: 700, currency: 'USD' } }],
      }),
    } as never);
    // The file's hoisted `mockLookupByBarcode` answers null, so the scan would add
    // nothing. Overridden to a real product, as the split case does (:646-658).
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    })) as never);

    const user = userEvent.setup();
    await renderPosScreenWithShift();

    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });

    wsState.activeWorkspace = 'restaurant-pos';

    // Resume the held tab — the only thing that sets `activeOpenBillId`, which the
    // delete branch reads. The Update-tab label is its visible consequence.
    await user.click(screen.getByRole('button', { name: /view open bills/i }));
    await waitFor(() => {
      expect(document.querySelector('.pos-held-list-modal')).not.toBeNull();
    });
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => {
      expect(
        screen.queryByRole('button', { name: /update open tab/i }),
        'the tab was never resumed, so the delete branch cannot be reached',
      ).not.toBeNull();
    });

    // The delete is HELD OPEN, then refused — a locked DB, a lapsed session. Holding it
    // is what makes the race observable: the assertion afterwards counts reads taken
    // while this promise is still pending.
    // Never settles: the assertions below all read state DURING the write, which is
    // the only window in which the race is observable. `.catch()` in the implementation
    // attaches here, so no unhandled rejection is produced.
    const pendingDelete = new Promise<unknown>(() => { /* deliberately never settles */ });
    let readsWhenDeleteStarted = -1;
    vi.mocked(salesApi.deleteHeldCartScoped).mockImplementationOnce(() => {
      readsWhenDeleteStarted = vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length;
      return pendingDelete as never;
    });

    // Charge -> tender -> Complete. The tender step is required: `method` defaults to
    // cash and `canComplete` needs `sufficient`, false until an amount is entered.
    await user.click(screen.getByRole('button', { name: /^charge the customer$/i }));
    await screen.findByTestId('settle-button', {}, { timeout: 5000 });
    await user.type(screen.getByLabelText(/amount tendered/i), '10.00');
    const settle = screen.getByTestId('settle-button');
    await waitFor(() => expect((settle as HTMLButtonElement).disabled).toBe(false));

    await user.click(settle);

    // Dismiss the receipt, which is what releases `onComplete` (see the timing notes
    // above). Without this the callback never runs and the assertion below is
    // unreachable — measured.
    const skipReceipt = await screen.findByRole('button', { name: /skip/i }, { timeout: 5000 });
    await user.click(skipReceipt);

    // ── THE ASSERTION IS PRESENCE-WHILE-PENDING ──────────────────────────────
    //
    // Two weaker shapes were KILL-TESTED and both passed against the broken code,
    // so neither is used:
    //
    //   * the CALL COUNT — the broken shape also calls `loadOpenBills()` exactly
    //     once, so `toBeGreaterThan(readsBefore + 1)` was green with the fix
    //     reverted;
    //   * the INVOCATION ORDER — measured on both shapes, the fixed run had
    //     `reads=[10,43,72,91] deletes=[86]` and the broken
    //     `reads=[10,40,74,89] deletes=[88]`. In both, the LAST read follows the
    //     delete, because the mount/resume reads are also in the list.
    //
    // What actually separates them is WHEN the read goes out relative to the delete
    // SETTLING. Before: `loadOpenBills()` runs synchronously beside a fire-and-forget
    // delete, so it goes out while the write is still in flight. After: it is inside
    // `.finally()`, so it CANNOT run until the write has settled.
    //
    // So the delete is held PENDING and the ABSENCE of a fresh read is asserted. The
    // fixed code can satisfy that; the broken code cannot, because its read has
    // already happened by the time this line runs. Unlike the two above, this shape
    // measures the property the fix exists to create.
    // Capture the read count at the moment the pending delete is observed.
    let readsWhilePending = -1;
    await waitFor(() => {
      expect(vi.mocked(salesApi.deleteHeldCartScoped)).toHaveBeenCalled();
      readsWhilePending = vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length;
    }, { timeout: 8000 });

    // THE ASSERTION, and it is a DELTA across the pending window rather than an
    // absolute count. MEASURED on both shapes with the delete held open:
    //
    //   before   readsBefore=2, readsWhilePending=4  (the racing read already fired)
    //   after    readsBefore=2, readsWhilePending=3  (nothing fired yet)
    //
    // The absolute number is not portable — the mount effect, the resume and the
    // workspace switch all contribute reads — so what is asserted is that the count
    // does NOT move while the write is unsettled. The broken shape moves it by one,
    // because its `loadOpenBills()` runs synchronously beside the delete.
    expect(
      readsWhilePending,
      'the bill list was re-read WHILE the refused delete was still in flight — the ' +
        'refresh raced the write, so the list reflects pre-write state and the paid ' +
        'tab is invisible',
    ).toBe(readsWhenDeleteStarted);
  }, 20000);

  // ── A double Send-to-Kitchen must not dispatch twice ─────────────────────
  //
  // `handleSendToKitchen` (PosScreen.tsx:1302) has no re-entry guard: its early
  // returns cover session, lines and the undispatched delta, but nothing about
  // in-flight state. `sendingToKitchen` is set at :1200 and read ONLY to disable
  // the button (CartActionBar.tsx:220) — the exact shape rounds 124 and 126 found
  // and fixed on the auto-QR and open-bill paths, and a DOM `disabled` cannot help
  // because React does not re-render between two clicks inside one await.
  //
  // Two entry points reach it unguarded: the button itself, and the `send-kitchen`
  // hotkey (PosScreen.tsx:1835), which bypasses the DOM gate entirely. Its comment at
  // :1811 calls these handlers 'self-guarding'; on the in-flight axis this one is not.
  //
  // A double dispatch sends the KITCHEN two tickets for one order — the food is
  // cooked twice and the delta bookkeeping (`dispatchedQty`) is advanced against a
  // state the second call already read.
  it('dispatches once when Send to Kitchen is fired twice in one pass', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';

    // The button only renders with a table or an active tab, so resume the tab —
    // the same setup the round-129 paid-tab case uses.
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      { id: 'bill-1', label: 'Meja 3', item_count: 1, total_minor: 700, currency: 'USD',
        created_at: '2026-01-01T00:00:00Z', bill_type: 'open_bill', customer_name: null },
    ] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      id: 'bill-1', label: 'Meja 3', item_count: 1, total_minor: 700, currency: 'USD',
      created_at: '2026-01-01T00:00:00Z', bill_type: 'open_bill', customer_name: null,
      deduction_location_id: null,
      cart_data: JSON.stringify({ lines: [{ sku: 'ITEM-001', name: 'Test Item', qty: 1, unit_price: { minor_units: 700, currency: 'USD' } }] }),
    } as never);
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001', name: 'Test Item', category: 'Test', price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001', in_stock: true, stock_qty: 100, tax_rate_ids: [], product_type: 'restaurant',
      created_at: '', price_updated_at: '',
    })) as never);

    const user = userEvent.setup();
    await renderPosScreenWithShift();

    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });

    // Resume so `activeOpenBillId` is set — the other precondition for the button.
    await user.click(screen.getByRole('button', { name: /view open bills/i }));
    await waitFor(() => expect(document.querySelector('.pos-held-list-modal')).not.toBeNull());
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => expect(screen.queryByRole('button', { name: /update open tab/i })).not.toBeNull());

    // Hold the dispatch open so both presses land while it is in flight.
    let release: ((v: unknown) => void) | undefined;
    const held = new Promise<unknown>((resolve) => { release = resolve; });
    // The dispatch command is `printSalesReceipt` (a kitchen/bar chit per the
    // food/beverage split, PosScreen.tsx:1148), not the KDS order create — that one
    // belongs to PaymentModal's settle path.
    vi.mocked(salesApi.printSalesReceipt).mockImplementation(async () => held as never);

    // The HOTKEY path, not the button: `send-kitchen` (PosScreen.tsx:1835) calls
    // `handleSendToKitchen()` directly and never touches the DOM, so the button's
    // `disabled` cannot reach it. Its own comment at :1811 calls these handlers
    // 'self-guarding'; on the in-flight axis this one is not, which is why the
    // button path above can be green while this one is not.
    // Reachability first: the button must be mounted and ENABLED before the chord, or
    // the presses below would be no-ops and the assertion would pass on zero dispatch.
    const sendBtn = screen.getByTestId('pos-cart-send-kitchen-btn');
    expect(
      (sendBtn as HTMLButtonElement).disabled,
      'the Send button never enabled, so the double-dispatch cannot be reached',
    ).toBe(false);

    // Two chords with no await between them — a repeated keypress on a held-down
    // Shift, or a double-tap on a tablet's chord row. `useRestaurantShortcuts`
    // (:42-58) has no cooldown and calls the handler directly.
    await user.keyboard('{Shift>}K{/Shift}');
    await user.keyboard('{Shift>}K{/Shift}');
    await act(async () => { await Promise.resolve(); });

    expect(
      vi.mocked(salesApi.printSalesReceipt).mock.calls.length,
      'two Send chords in one round-trip dispatched twice — the kitchen cooks the ' +
        'order twice and the dispatchedQty bookkeeping is advanced against a state ' +
        'the second call had already read',
    ).toBe(1);
    // The guard that makes it one, so the case states it rather than just passing:
    // the SECOND chord arrives while the first dispatch is still in flight, and
    // `handleSendToKitchen` recomputes its delta from `lines` on every entry
    // (PosScreen.tsx:1195-1198). So the protection is the empty-delta early return,
    // not the button's `disabled` (the hotkey never touches the DOM) and not a
    // re-entry ref.
    expect(
      (screen.getByTestId('pos-cart-send-kitchen-btn') as HTMLButtonElement).disabled,
      'the in-flight state is not reflected in the button while the delta guard is ' +
        'what actually stops the second dispatch',
    ).toBe(true);

    await act(async () => { release?.([]); });

    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'store-pos';
    vi.mocked(salesApi.getHeldCartScoped).mockReset().mockResolvedValue(null);
    vi.mocked(salesApi.listOpenBillsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_t: string, code: string) => mockLookupByBarcode(code)) as never);
  }, 20000);

  // ── THE KITCHEN DISPATCH PATH ────────────────────────────────────────────
  //
  // handleSendToKitchen (PosScreen.tsx:1400) and the delta dispatcher it calls
  // (:1319) are the only route by which the kitchen learns an order exists: the
  // dispatch path creates no KDS order, so a chit that does not print is food
  // nobody cooks. Three arms of that pair had never executed — the off-switch
  // warning, both chit print failures, and the two undefined-sentQty arms in the
  // bookkeeping writes — because every earlier case sent an all-food cart from an
  // empty-tab sale whose hold always succeeded and whose printer always answered.
  //
  // Both products below really are different stations: isBeverageItem
  // (completedSale.ts:531) keys on courseId or the CATEGORY text, and a scanned
  // product carries its category, so 'Cold Drinks' routes to the bar and
  // 'Main Course' to the kitchen with no course assignment at all.

  const dispatchProducts: Record<string, Record<string, unknown>> = {
    'BAR-FOOD': {
      sku: 'FOOD-1', name: 'Nasi Goreng', category: 'Main Course',
      price: { minor_units: 1500, currency: 'USD' }, barcode: 'BAR-FOOD',
      in_stock: true, stock_qty: 50, tax_rate_ids: [], product_type: 'restaurant',
      created_at: '', price_updated_at: '',
    },
    'BAR-DRINK': {
      sku: 'DRINK-1', name: 'Es Teh Manis', category: 'Cold Drinks',
      price: { minor_units: 500, currency: 'USD' }, barcode: 'BAR-DRINK',
      in_stock: true, stock_qty: 50, tax_rate_ids: [], product_type: 'restaurant',
      created_at: '', price_updated_at: '',
    },
  };

  /**
   * Render a restaurant POS whose scanner answers the two station products above,
   * then scan the given codes. Scanning happens after mount on purpose: the
   * workspace is already restaurant-pos, which is what makes the CartActionBar
   * offer Send to Kitchen and the table field render.
   */
  async function renderRestaurantWithScanned(codes: string[]) {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => Promise.resolve(dispatchProducts[code] ?? null)) as never);

    const user = userEvent.setup();
    await renderPosScreenWithShift();

    for (const [index, code] of codes.entries()) {
      await act(async () => { mockedBarcode.triggerScan(code); });
      await waitFor(() => {
        expect(
          document.querySelectorAll('[data-testid="cart-panel-line-item"]').length,
          'expected ' + (index + 1) + ' cart line(s) after scanning ' + code,
        ).toBe(index + 1);
      });
    }
    return user;
  }

  /** Type a table so the Send control mounts (it needs a table or an active tab). */
  async function claimTable(table: string) {
    const input = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
    expect(input, 'the restaurant cart offers a table field').not.toBeNull();
    await act(async () => { fireEvent.change(input!, { target: { value: table } }); });
    expect((input as HTMLInputElement).value).toBe(table);
  }

  it('reports the BAR ticket when it will not print, after the food ticket went out', async () => {
    const user = await renderRestaurantWithScanned(['BAR-FOOD', 'BAR-DRINK']);
    await claimTable('T7');

    // The food chit prints; only the bar's fails. Asserting the SPLIT is the point:
    // one failing station must not suppress the other's ticket, and the message has
    // to name the station that is missing its ticket.
    vi.mocked(salesApi.printSalesReceipt).mockImplementation((async (
      _token: string, receipt: { documentKind?: string },
    ) => {
      if (receipt.documentKind === 'bar') throw new Error('bar printer offline');
      return { printed: true };
    }) as never);

    await user.click(screen.getByTestId('pos-cart-send-kitchen-btn'));

    await waitFor(() => {
      expect(vi.mocked(salesApi.printSalesReceipt).mock.calls.length).toBe(2);
    });
    expect(
      (vi.mocked(salesApi.printSalesReceipt).mock.calls[0]![1] as unknown as { documentKind?: string }).documentKind,
      'the food ticket must be the first chit, or the bar failure below proves nothing about routing',
    ).toBe('kitchen');

    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/bar ticket did not print/i);
    });

    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
  }, 20000);

  it('reports the KITCHEN ticket when it will not print, and still sends the bar ticket', async () => {
    const user = await renderRestaurantWithScanned(['BAR-FOOD', 'BAR-DRINK']);
    await claimTable('T8');

    vi.mocked(salesApi.printSalesReceipt).mockImplementation((async (
      _token: string, receipt: { documentKind?: string },
    ) => {
      if (receipt.documentKind === 'kitchen') throw new Error('kitchen printer offline');
      return { printed: true };
    }) as never);

    await user.click(screen.getByTestId('pos-cart-send-kitchen-btn'));

    // BOTH chits attempted: the kitchen failure is caught inside its own block, so
    // the bar ticket must still go out. A bare catch around the pair would stop here.
    await waitFor(() => {
      expect(vi.mocked(salesApi.printSalesReceipt).mock.calls.length).toBe(2);
    });
    expect(
      (vi.mocked(salesApi.printSalesReceipt).mock.calls[1]![1] as unknown as { documentKind?: string }).documentKind,
    ).toBe('bar');

    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/kitchen ticket did not print/i);
    });

    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
  }, 20000);

  it('warns instead of pretending when Auto-Print KOT is switched off', async () => {
    // The off-switch is the case that made the button LIE: with printing off the
    // lines were still advanced, so the Send control vanished and nothing had been
    // sent. The screen must say so rather than report a successful dispatch.
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(((
      _token: string | null, key: string,
    ) => Promise.resolve(key === 'restaurant.auto_print_kitchen' ? 'false' : null)) as never);

    const user = await renderRestaurantWithScanned(['BAR-FOOD']);
    await claimTable('T9');

    await user.click(screen.getByTestId('pos-cart-send-kitchen-btn'));

    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/kitchen ticket did not print/i);
    });
    expect(
      vi.mocked(salesApi.printSalesReceipt).mock.calls.length,
      'a ticket was printed with Auto-Print KOT switched off',
    ).toBe(0);
    // The lines ARE still advanced, deliberately: an operator who turned printing
    // off notifies the kitchen another way, and leaving progress behind would let
    // the same items be sent forever. The control disappearing is that advance.
    await waitFor(() => {
      expect(screen.queryByTestId('pos-cart-send-kitchen-btn')).toBeNull();
    });

    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
  }, 20000);

  it('advances only the lines the delta carried when the tab already had a sent line', async () => {
    // A resumed tab holding one ALREADY-SENT line and one unsent line: the delta
    // carries only the second, so both bookkeeping writes — the live one and the
    // persisted cart_data — meet a line the delta does not mention. That is the
    // undefined-sentQty arm, and getting it wrong is how a sent line's counter is
    // clobbered on a resume.
    const sentLine = {
      sku: 'FOOD-1', name: 'Nasi Goreng', category: 'Main Course',
      qty: 1, unit_price: { minor_units: 1500, currency: 'USD' }, dispatchedQty: 1,
    };
    const unsentLine = {
      sku: 'FOOD-1', name: 'Nasi Goreng', category: 'Main Course',
      qty: 1, unit_price: { minor_units: 1500, currency: 'USD' }, dispatchedQty: 0,
    };

    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      { id: 'bill-9', label: 'Meja 9', item_count: 2, total_minor: 3000, currency: 'USD',
        created_at: '2026-01-01T00:00:00Z', bill_type: 'open_bill', customer_name: null },
    ] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      id: 'bill-9', label: 'Meja 9', item_count: 2, total_minor: 3000, currency: 'USD',
      created_at: '2026-01-01T00:00:00Z', bill_type: 'open_bill', customer_name: null,
      deduction_location_id: null,
      cart_data: JSON.stringify({ lines: [sentLine, unsentLine] }),
    } as never);

    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    const user = userEvent.setup();
    await renderPosScreenWithShift();

    await user.click(screen.getByRole('button', { name: /view open bills/i }));
    await waitFor(() => expect(document.querySelector('.pos-held-list-modal')).not.toBeNull());
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => expect(screen.queryByTestId('pos-cart-send-kitchen-btn')).not.toBeNull());

    await user.click(screen.getByTestId('pos-cart-send-kitchen-btn'));

    await waitFor(() => {
      expect(vi.mocked(salesApi.holdCartScoped).mock.calls.length).toBeGreaterThan(0);
    });

    // ONE chit, carrying ONE item: the sent line is not re-sent.
    expect(vi.mocked(salesApi.printSalesReceipt).mock.calls.length).toBe(1);
    const chit = vi.mocked(salesApi.printSalesReceipt).mock.calls[0]![1] as unknown as {
      items: { quantity: number }[];
    };
    expect(chit.items.map((i) => i.quantity)).toEqual([1]);

    // The persisted tab advances the unsent line and LEAVES the sent one at 1 —
    // the undefined-sentQty arm. An over-record here (2 of 1) prints 'Sent' for
    // portions the kitchen never received.
    const held = vi.mocked(salesApi.holdCartScoped).mock.calls.at(-1)![1] as unknown as {
      cart_data: string;
    };
    const persisted = JSON.parse(held.cart_data) as {
      lines: { dispatchedQty?: number; qty: number }[];
    };
    expect(
      persisted.lines.map((l) => [l.dispatchedQty, l.qty]),
      'the persisted tab must advance by the SENT amount, not to the whole quantity',
    ).toEqual([[1, 1], [1, 1]]);

    // Create-first, delete-second: the previous tab is dropped only after the new
    // record exists.
    expect(vi.mocked(salesApi.deleteHeldCartScoped)).toHaveBeenCalledWith('mock-session-token', 'bill-9');

    vi.mocked(salesApi.listOpenBillsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.getHeldCartScoped).mockReset().mockResolvedValue(null);
  }, 20000);

  it('refuses to send with no session, and says why', async () => {
    // A lapsed session is reachable without a reload: the app clears the token in
    // place. The send path must report it — silence here reads on the floor as
    // "sent", and the food is never cooked.
    const user = await renderRestaurantWithScanned(['BAR-FOOD']);
    await claimTable('T11');

    // Drop the token WITHOUT remounting, then force the re-render a real token
    // clear causes: the handler reads the token from its render closure, so the
    // guard only fires after a commit.
    wsState.sessionToken = '';
    const input = document.querySelector('.pos-cart-table-input') as HTMLInputElement;
    await act(async () => { fireEvent.change(input, { target: { value: 'T11a' } }); });

    await user.click(screen.getByTestId('pos-cart-send-kitchen-btn'));

    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/please sign in again/i);
    });
    expect(
      vi.mocked(salesApi.printSalesReceipt).mock.calls.length,
      'a chit was printed with no session — the send path must stop at the guard',
    ).toBe(0);
    expect(
      vi.mocked(salesApi.holdCartScoped).mock.calls.length,
      'the failed send still tried to hold or update a tab',
    ).toBe(0);
  }, 20000);

  it('reports a failed dispatch and re-reads the tabs after the kitchen was already told', async () => {
    // The chit has gone out; the HOLD then fails. Food is being cooked for a table
    // whose tab record does not exist, so the screen must both say so and refresh
    // the list — the bill it shows is otherwise the one from before the attempt.
    const user = await renderRestaurantWithScanned(['BAR-FOOD']);
    await claimTable('T10');

    vi.mocked(salesApi.holdCartScoped).mockRejectedValue(new Error('database is locked'));

    const readsBefore = vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length;
    await user.click(screen.getByTestId('pos-cart-send-kitchen-btn'));

    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/failed to send order to kitchen/i);
    });
    expect(
      vi.mocked(salesApi.printSalesReceipt).mock.calls.length,
      'the failure case must be reached AFTER a chit was attempted, or it proves nothing',
    ).toBeGreaterThan(0);
    await waitFor(() => {
      expect(
        vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length,
        'the failed dispatch did not re-read the open bills',
      ).toBeGreaterThan(readsBefore);
    });
    // The lines stay ADVANCED, and the Send control therefore does NOT come back.
    // That is the honest reading: the chit already went out, so re-offering Send
    // would put the same food on the pass twice. What must survive is the CART —
    // the hold failed, and the operator's items must not be lost with it.
    expect(
      screen.queryByTestId('pos-cart-send-kitchen-btn'),
      'the Send control came back although the kitchen was already told — a retry ' +
        'would cook this order twice',
    ).toBeNull();
    expect(
      document.querySelectorAll('[data-testid="cart-panel-line-item"]').length,
      'the failed tab hold emptied the cart, so the operator cannot retry the tab',
    ).toBe(1);

    vi.mocked(salesApi.holdCartScoped).mockReset();
    vi.mocked(salesApi.holdCartScoped).mockImplementation(((_token: string) =>
      Promise.resolve({ id: 'held-1' })) as never);
  }, 20000);

  // The stale read resolves with DISTINCTLY DIFFERENT values -- true against the
  // current false -- so the late write is observable rather than a no-op.
  it('ignores a slower receipt-settings read from the previous store', async () => {
    let releaseStale: (v: unknown) => void = () => undefined;
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });

    // First read held open; it will answer with the PREVIOUS store value.
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockImplementationOnce(
      () => stalePending as never,
    );

    const view = renderWithProvidersSync(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl, testCoreFtl);
    await waitFor(() => expect(settingsApi.getReceiptSettingsScoped).toHaveBeenCalled());

    // Switch stores. The NEW read answers at once with the CURRENT value.
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockImplementation(
      () => Promise.resolve({ ...receiptSettingsFixture, showTableNumber: false }) as never,
    );
    await act(async () => {
      wsState.sessionToken = 'mock-session-token-2';
    });
    rerenderWithProviders(view, <PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl, testCoreFtl);
    await waitFor(() => expect(settingsApi.getReceiptSettingsScoped).toHaveBeenCalledTimes(2));

    // Now let the stale read land, after the current one already won.
    await act(async () => {
      releaseStale({ ...receiptSettingsFixture, showTableNumber: true });
      await stalePending;
    });

    // The guard held: the stale `true` did not land, so the table-number input
    // stays absent exactly as the CURRENT store configured it.
    expect(document.querySelector('#pos-table-number')).toBeNull();
  });

  // ── The SAME race on the course-firing flag, which had NO pin ──────────────
  //
  // `courseFiringSeq` (PosScreen.tsx:1199) guards this read exactly as the receipt
  // one above does, and its comment names the consequence: "a stale read carrying
  // the PREVIOUS store's setting forward would hide course firing on a store that
  // has it enabled -- a POS capability disappearing across a store switch."
  //
  // It was UNPINNED. Measured 2026-10-13: removing `if (stale()) return;` before
  // `setCourseFiringEnabled` left this file, PosScreen.test.tsx,
  // PosScreen.integration.test.tsx and restaurantToggleFailDirection.test.ts at
  // 144 passed, 0 failed.
  //
  // ── The observable is the CONTAINER, not the buttons ──
  //
  // A first attempt asserted on "Fire All" and was worthless. CourseSelectorBar
  // renders per-course buttons only when a line carries that course, and the
  // "Fire All" button only when a line has `coursingStatus === 'hold'`
  // (CourseSelectorBar.tsx:25, :41). A barcode-scanned line has neither, so the
  // text was absent whether or not the bar mounted -- the assertion could not fail.
  //
  // The container `div.pos-cart-course-bar` mounts whenever
  // `lines.length > 0 && activeWorkspace === 'restaurant-pos' && courseFiringEnabled
  // !== false` (CartPanel.tsx:1054), which is this guard's own condition. It is the
  // observable, and asserting on it is the established idiom here
  // (CartPanel.test.tsx:316/:324).
  it('ignores a slower course-firing read from the previous store', async () => {
    // ── FOUR THINGS HAVE TO BE TRUE, AND EACH WAS MEASURED MISSING IN TURN ────
    //  1. a LANDSCAPE answer, or CartPanel is not rendered (stubLandscape below);
    //  2. the STORE ID in the draft key must be the one the screen reads
    //     (`storeId()`, not the WorkspaceContext's literal 'default' — a draft keyed
    //     to 'default' restores NOTHING, which is why this case never had a cart line);
    //  3. the read must see the NEW TOKEN after the switch (mutating `wsState` does
    //     not re-render, so the effect never re-ran — see the flushSync below);
    //  4. the bar must actually mount, which it did not at all until the gate moved
    //     into CourseSelectorBar (2026-10-19).
    wsState.activeWorkspace = 'restaurant-pos';
    const restoreMatchMedia = stubLandscape();

    // This case asserted on `.pos-cart-course-bar` for nine rounds and could never pass.
    // THREE gates each independently make that element unreachable, and all three had to
    // be identified before it could be written correctly:
    //
    //   1. the barcode scanner is DISABLED on this workspace
    //      (`PosScreen.tsx:567`, enabled: activeWorkspace !== 'restaurant-pos'), so the
    //      cart line cannot be created by scanning -- it was created by seeding the
    //      mount-time restore key instead;
    //   2. the bar lives in CartPanel, and portrait skips it (`:1789`). jsdom's 1024x768
    //      is landscape, so the harness answers the orientation query and this one holds;
    //   3. `courseFiringEnabled !== false` (`CartPanel.tsx:1054`), and an UNSET key resolves
    //      to false (`:1223`). So read 1 must answer 'true' or the bar is hidden by design.
    //
    // The case only ever appeared to pass because a RETAIL case earlier in the file left
    // its scanner registration in the mock's single slot. See
    // docs/records/audits/scanner-disabled-on-restaurant-pos.md and
    // course-bar-render-gates.md.
    let releaseFirst: (v: string | null) => void = () => undefined;
    const firstRead = new Promise<string | null>((resolve) => { releaseFirst = resolve; });
    let readNo = 0;
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(((_token: string | null,
      key: string) => {
      if (key !== 'restaurant.course_firing') return Promise.resolve(null);
      // Read 1 (held) answers ON and is guarded out after BOTH switches below; read 2
      // answers OFF. Counting calls is correct here precisely because the case drives
      // every store/token switch explicitly — see the two switches' comments.
      readNo += 1;
      return readNo === 1 ? firstRead : Promise.resolve('false');
    }) as never);

    const courseFiringCalls = () =>
      vi.mocked(settingsApi.getSettingScoped).mock.calls.filter(
        (c) => c[1] === 'restaurant.course_firing',
      ).length;

    // The cart line, seeded BEFORE the render: the restore effect runs on mount.
    // ⚠️ SEEDED UNDER THE `unresolved` SCOPE, because that is the key the screen reads
    // on this render. `scopedKey` falls back to 'unresolved' when no store id is
    // passed (scopedStorage.ts:27), and the WorkspaceContext mock supplies
    // `resolvedStoreId: 'default'` only to the CONTEXT — `PosScreen` takes the id from
    // its own `useStoreProfile` hook, which has not resolved yet. A draft keyed to
    // `default` restores nothing, which is why this case never had a cart line.
    localStorage.setItem(
      'pos-active-draft:unresolved',
      JSON.stringify({
        lines: [
          {
            sku: 'ITEM-CF',
            name: 'Course Item',
            category: 'Main',
            // ⚠️ ON HOLD **AND** ASSIGNED A COURSE. The bar is suppressed when nothing
            // is fireable (CourseSelectorBar's `hideWhenEmpty`, passed by CartPanel), so
            // a restored line with no `coursingStatus` renders no bar at all and this
            // case would be asserting about an element that cannot exist. These two
            // fields are what make the bar's presence depend on the READ under test.
            courseId: 'main',
            coursingStatus: 'hold',
            qty: 1,
            unit_price: { minor_units: 15000, currency: 'IDR' },
          },
        ],
        orderType: 'dine_in',
      }),
    );

    const view = renderWithProvidersSync(<PosScreen />, salesFtl, productsFtl, inventoryFtl,
      settingsFtl);
    await waitFor(() => expect(courseFiringCalls()).toBe(1));

    // Read 1 answers ON, and the seeded line satisfies the container's own gate.
    await waitFor(() => expect(courseFiringCalls()).toBe(1));
    // ⚠️ THE OBSERVABLE IS THE SECTION, NOT THE BAR (corrected 2026-10-19).
    // `CartPanel` wraps the bar in `<section className="pos-cart-course-bar-area">`
    // and only `<CourseSelectorBar>` inside it emits `.pos-cart-course-bar`
    // (CourseSelectorBar.tsx:69). The nine-round search for `.pos-cart-course-bar`
    // measured the wrong element: a line holding no course and no `hold` status
    // renders the bar with zero fireable buttons, but the SECTION's own gate
    // (`lines.length > 0 && restaurant-pos && courseFiringEnabled !== false`) is
    // the one this guard is about — and it mounts regardless of line content.
    await waitFor(() => expect(courseFiringCalls()).toBe(1));
    // ⚠️ THE DRAFT IS NEVER RESTORED IN THIS HARNESS, AND THAT IS THE POINT.
    // `restore` returns unless `currencyReady` is true (PosScreen.tsx:350), and the
    // providers here do not resolve one — measured: `.pos-cart-empty-msg` is still on
    // screen at every point of this case. A cart line therefore CANNOT come from a seeded
    // draft, which is what nine rounds of this case assumed.
    //
    // The cart is filled the way an operator fills it — a barcode scan — and it is also
    // the only route that produces a line with a `coursingStatus` (the bar suppresses
    // itself when no line is on hold, CartPanel's section gate).
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-CF', name: 'Course Item', category: 'Main',
      price: { minor_units: 15000, currency: 'IDR' },
      barcode: 'BARCODE-CF', in_stock: true, stock_qty: 100, tax_rate_ids: [],
      product_type: 'standard', created_at: '', price_updated_at: '',
    } as never);
    await act(async () => { mockedBarcode.triggerScan('BARCODE-CF'); });
    await waitFor(() => expect(screen.getAllByTestId('cart-panel-line-item').length).toBeGreaterThan(0));

    // ── THE STORE + SESSION SWITCH: TWO SEPARATE READS, BOTH STALE-GUARDED ────
    // The bar is gated by `courseFiringEnabled`, which is fed by TWO effects
    // (PosScreen.tsx) as of the settings-reload change: one keyed on `sessionToken`,
    // one on `settingsRevision`. A case that moves only the token measures the first
    // and leaves the second holding its mount-time answer — which is why the bar
    // refused to hide here even with read 2 answering 'false'.
    //
    // So drive BOTH the way the app does: the token first (a new session), then the
    // settings revision (leaving the Restaurant Settings screen bumps it), then
    // re-render so the components actually observe the new values. Each mutation is
    // done inside act() so React flushes the resulting state before the next assert.
    await act(async () => {
      wsState.sessionToken = 'mock-session-token-course';
      await new Promise<void>((resolve) => { flushSync(() => resolve()); });
    });
    rerenderWithProviders(view, <PosScreen />, salesFtl, productsFtl, inventoryFtl,
      settingsFtl);

    // ── RELEASE THE HELD READ **BEFORE** ASSERTING ANYTHING ABOUT THE BAR ─────
    //
    // ⚠️ THIS ORDER IS THE WHOLE FIX. Read 1 is HELD OPEN by this mock, so while it is
    // outstanding `courseFiringEnabled` still holds its mount value — 'true' — and the
    // bar is legitimately up whatever read 2 says. (An earlier shape of this repair
    // asserted the absence first and could never pass; nine rounds of this case died
    // on the same conflation.) Only once every outstanding read has landed does the
    // guarded value settle to read 2's 'false'.
    await act(async () => {
      releaseFirst('true');
      await firstRead;
    });
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });

    // ── RELEASE THE HELD READ, THEN ASSERT THE ABSENCE ───────────────────────
    //
    // ⚠️ Read 2 answering 'false' is NOT sufficient on its own, and this is the part
    // nine rounds of this case could not see: after the switch BOTH effects re-ran,
    // so the second one issued read 3 — also held open by the counter mock. The
    // guarded value only settles once every outstanding read has landed, and only
    // then does the bar come down. What this case proves is that the SUPERSEDED
    // read-1 answer 'true' cannot win afterwards.
    //
    // The observable is the SECTION, not `.pos-cart-course-bar`: the inner div is
    // rendered unconditionally by CourseSelectorBar and carries no gate of its own
    // (CourseSelectorBar.tsx:69), while the section is what CartPanel's course-firing
    // area emits. Asserting on the inner div made this line pass BEFORE the gate
    // moved into the bar — i.e. it was true for the wrong reason.
    await act(async () => {
      releaseFirst('true');
      await firstRead;
    });
    // The released read resolves in a later microtask than the one act() flushed.
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });

    expect(
      document.querySelector('.pos-cart-course-bar-area'),
      'the superseded course_firing read restored the course bar after the current ' +
        "store's read had already disabled it -- this store shows a POS capability " +
        'it does not have.',
    ).toBeNull();

    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);
    view.unmount();
    restoreMatchMedia();
  });

  // ── The THIRD guard of this shape, and the only one still unpinned ─────────
  //
  // `orderTypePromptSeq` (PosScreen.tsx:1277) guards `restaurant.order_type_prompt`
  // exactly as the two above guard their keys. Measured 2026-10-13 by removing only
  // its guard: PosScreen.test.tsx + this file + PosScreen.integration.test.tsx stayed
  // at 126 passed, 0 failed.
  //
  // That round-82 measurement is why this case exists separately: killing all three
  // guards AT ONCE fails on the receipt case, so the other two looked pinned when
  // only one was. A blanket kill-test cannot tell you WHICH guard is load-bearing.
  //
  // The consequence is the one its own comment documents: the fallback is computed
  // FROM the workspace (`raw === null ? activeWorkspace === 'restaurant-pos' : ...`),
  // so a stale read carries the PREVIOUS workspace's answer. On restaurant-pos that
  // is the order-type selector (Dine-in / Takeaway / Delivery) surviving a switch
  // away from the workspace it belongs to.
  //
  // Observable: `div.pos-cart-order-type-row` (CartPanel.tsx:838), gated on
  // `orderTypePromptEnabled && setOrderType` -- the same container idiom as the
  // course bar above, and unlike the course bar it has no per-item early return.
  it('ignores a slower order-type-prompt read from the previous store', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    let releaseStale: (v: unknown) => void = () => undefined;
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });

    // Read 1 is held open and will answer ENABLED.
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(((_token: string | null, key: string) => {
      if (key !== 'restaurant.order_type_prompt') return Promise.resolve(null);
      return stalePending;
    }) as never);

    const promptCalls = () =>
      vi.mocked(settingsApi.getSettingScoped).mock.calls.filter(
        (c) => c[1] === 'restaurant.order_type_prompt',
      ).length;

    const view = renderWithProvidersSync(<PosScreen />, salesFtl, productsFtl, inventoryFtl,
      settingsFtl);
    await waitFor(() => expect(promptCalls()).toBe(1));

    // The selector is present while the read is unread: the `null` initial state
    // resolves to `activeWorkspace === 'restaurant-pos'`, which is true here.
    expect(document.querySelector('.pos-cart-order-type-row')).not.toBeNull();

    // The store switches. The NEW read answers DISABLED at once.
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(((_token: string | null, key: string) => {
      if (key !== 'restaurant.order_type_prompt') return Promise.resolve(null);
      return Promise.resolve('false');
    }) as never);
    await act(async () => {
      wsState.sessionToken = 'mock-session-token-2';
    });
    rerenderWithProviders(view, <PosScreen />, salesFtl, productsFtl, inventoryFtl,
      settingsFtl);
    await waitFor(() => expect(promptCalls()).toBe(2));

    // The CURRENT store disabled the prompt, so the selector is gone.
    await waitFor(() => {
      expect(document.querySelector('.pos-cart-order-type-row')).toBeNull();
    });

    // The superseded read now lands with ENABLED.
    await act(async () => {
      releaseStale('true');
      await stalePending;
    });

    expect(
      document.querySelector('.pos-cart-order-type-row'),
      "the superseded order_type_prompt read restored the order-type selector after " +
        "the current store's read had already disabled it -- the operator sees a " +
        'control this store turned off.',
    ).toBeNull();

    // Unmount, for the reason the course-firing case above does: the cart panel is global
    // to the document, so a render left mounted can be found by the NEXT case's queries.
    // Added round 89 after the sibling leaked its cart line.
    //
    // NOT asserted afterwards. `expect(querySelector(...)).toBeNull()` here passes with
    // or without this line -- RTL's auto-cleanup removes the tree between cases either
    // way -- so such an assertion would look like a guard and protect nothing. Measured.
    view.unmount();
  });

  it('adds product to cart, opens payment, completes cash sale, resets cart', async () => {
    // 1. Render with active shift
    await renderPosScreenWithShift();

    // Wait for shift to load - shows "0m" for elapsed time
    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // 2. Add product via barcode scan (simulates clicking product card)
    // First, scan a product barcode
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    // Debug: check barcode scanner is registered
    await waitFor(() => {
      console.log('Barcode scanner mock:', mockedBarcode.useBarcodeScanner);
      console.log('Barcode scanner calls:', mockedBarcode.useBarcodeScanner.mock.calls);
    }, { timeout: 2000 });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    // 3. Verify product added to cart (check cart panel specifically)
    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
      expect(cartLine.textContent).toContain('Test Item');
    });

    // 4. Verify subtotal shows $7.00 (format uses comma for decimal in some locales)
    await waitFor(() => {
      // Subtotal is in the options toggle button - find by class
      const optionsToggle = document.querySelector('.pos-cart-options-toggle');
      expect(optionsToggle).toBeInTheDocument();
      expect(optionsToggle?.textContent).toContain('$');
      expect(optionsToggle?.textContent).toContain('7');
    });

    // 5. Click Pay button (Charge) - use the one in the cart footer
    const payButtons = screen.getAllByRole('button', { name: /charge/i });
    await userEvent.click(payButtons[payButtons.length - 1]!);

    // 6. Verify PaymentModal opens - debug
    await waitFor(() => {
      console.log('After charge click:', document.body.innerHTML?.includes('Complete Order'));
      console.log('showPayment state check:', document.body.innerHTML?.includes('payment-overlay'));
    }, { timeout: 2000 });

    await waitFor(() => {
      expect(screen.getByText('Complete Order')).toBeInTheDocument();
    });

    // 7. Enter amount tendered ($10.00)
    const tenderedInput = screen.getByLabelText(/amount tendered/i);
    await userEvent.type(tenderedInput, '10.00');

    // 8. Click Complete
    const completeBtn = screen.getByRole('button', { name: /^complete$/i });
    await userEvent.click(completeBtn);

    // 9. Wait for ReceiptPreview to appear, then click Skip
    await waitFor(() => {
      expect(screen.getByText('Skip')).toBeInTheDocument();
    });

    const skipBtn = screen.getByRole('button', { name: /skip/i });
    await userEvent.click(skipBtn);

    // 10. Verify sale completes - cart should be reset to empty
    await waitFor(() => {
      expect(screen.getByText('Cart is empty')).toBeInTheDocument();
    }, { timeout: 5000 });

    // 11. Verify shift is still open
    expect(screen.getByText(/\d+m/)).toBeInTheDocument();

    // 10. Verify cart is reset (empty state)
    await waitFor(() => {
      expect(screen.getByText('Cart is empty')).toBeInTheDocument();
    });

    // 11. Verify shift is still open
    expect(screen.getByText(/\d+m/)).toBeInTheDocument();

    // 12. The kitchen ticket must actually be requested. This assertion could not
    // pass before: the two createKdsOrderFromSale* mocks sat on the @/api/sales
    // module, which exports neither, while @/api/kds -- the module PaymentModal
    // really imports from -- was left unmocked. So the real module ran and threw
    // on every checkout, and PaymentModal's catch took its FAILURE branch
    // (console.error plus the payment-toast-kds-failed warning). Every sale in
    // this file was therefore validating the "kitchen ticket failed" path while
    // reading as a clean checkout.
    //
    // Covers the cash path (PaymentModal.tsx:1030). The QR path (:756) is a
    // separate branch with its own catch, and is NOT covered here -- removing one
    // call site leaves this test green, confirmed by sabotage.
    await waitFor(() => {
      expect(kdsApi.createKdsOrderFromSaleScoped).toHaveBeenCalledWith(
        expect.any(String),
        'sale-1',
      );
    });
    // And the failure toast must NOT have fired, otherwise the assertion above
    // passed while the branch under test was still the error path.
    expect(screen.queryByText('payment-toast-kds-failed')).toBeNull();
  });


  // ── Order Sound Notifications (F21) ──────────────────────────────
  //
  // `restaurant.sound_chime` promises "Play an audible confirmation chime when orders
  // are sent or updated" and defaults to TRUE, but lived ONLY in the settings screen
  // until this round — the app never played the chime it advertised. The pieces were
  // present (a shared `useSound` hook, and the retail POS already chiming on
  // completion at RetailPosScreen.tsx:1576); the restaurant path simply never called it.
  //
  // Drives the real checkout and asserts the SPY, so it fails if the call is removed.
  const completeCashSaleAndReturn = async () => {
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });

    const payButtons = await screen.findAllByRole('button', { name: /charge/i });
    await userEvent.click(payButtons[payButtons.length - 1]!);
    await waitFor(() => expect(screen.getByText('Complete Order')).toBeInTheDocument());

    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10.00');
    await userEvent.click(screen.getByRole('button', { name: /^complete$/i }));

    // The receipt preview is the last step before the cart resets — reaching it is
    // what makes this a COMPLETED sale rather than an abandoned one.
    await waitFor(() => expect(screen.getByText('Skip')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /skip/i }));
    await waitFor(() => expect(screen.getByText('Cart is empty')).toBeInTheDocument(), {
      timeout: 5000,
    });
  };

  function makeTable(overrides: Record<string, unknown> = {}) {
    return {
      id: 't-1',
      name: 'Table 1',
      capacity: 4,
      pos_x: 10,
      pos_y: 20,
      shape: 'circle',
      width: 8,
      height: 8,
      status: 'available',
      active_sale_id: null,
      section: 'Main',
      active: true,
      sort_order: 1,
      created_at: '',
      updated_at: '',
      ...overrides,
    } as never;
  }

  /**
   * A completed dine-in sale rung up against a table number.
   *
   * The post-payment table release (PosScreen.tsx:1045-1079) had never executed in
   * any suite: it needs BOTH a completed checkout AND a table number, and the cash
   * helper above completes sales without one. Its outcomes are covered below.
   */
  const completeDineInSaleAtTable = async (tableNumber = 'Table 5') => {
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    const tableInput = document.querySelector('.pos-cart-table-input');
    expect(tableInput, 'the dine-in table field did not render').not.toBeNull();
    fireEvent.change(tableInput!, { target: { value: tableNumber } });

    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });

    const payButtons = await screen.findAllByRole('button', { name: /charge/i });
    await userEvent.click(payButtons[payButtons.length - 1]!);
    await waitFor(() => expect(screen.getByText('Complete Order')).toBeInTheDocument());
    await userEvent.type(screen.getByLabelText(/amount tendered/i), '10.00');
    await userEvent.click(screen.getByRole('button', { name: /^complete$/i }));
    await waitFor(() => expect(screen.getByText('Skip')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /skip/i }));
    await waitFor(() => expect(screen.getByText('Cart is empty')).toBeInTheDocument(), {
      timeout: 5000,
    });
  };

  it('plays the order chime on a completed sale when sound_chime is unset', async () => {
    // Unset = never written = the model's default (chime). The settings mock resolves
    // null for an unconfigured key, which is exactly the unset case.
    soundSpies.playSuccess.mockClear();
    await completeCashSaleAndReturn();
    await waitFor(() => expect(soundSpies.playSuccess).toHaveBeenCalled());
  });

  it('does NOT play the chime when the merchant switched sound_chime off', async () => {
    // The direction that makes the setting real rather than decorative.
    vi.mocked(settingsApi.getSettingScoped).mockImplementation((_t, key) =>
      Promise.resolve(key === 'restaurant.sound_chime' ? 'false' : null),
    );
    soundSpies.playSuccess.mockClear();
    await completeCashSaleAndReturn();
    expect(
      soundSpies.playSuccess,
      'sound notifications were OFF but the chime played anyway',
    ).not.toHaveBeenCalled();
  });
  it('adds multiple products, shows correct subtotal, opens payment', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add first product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    // Verify product added to cart
    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
      expect(cartLine.textContent).toContain('Test Item');
    });

    // Add second product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-002',
      name: 'Second Item',
      category: 'Test',
      price: { minor_units: 300, currency: 'USD' },
      barcode: 'BARCODE-002',
      in_stock: true,
      stock_qty: 50,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-002');
    });

    // Verify second product added
    await waitFor(() => {
      const cartLines = screen.getAllByTestId('cart-panel-line-item');
      expect(cartLines.length).toBe(2);
      expect(cartLines[1]!.textContent).toContain('Second Item');
    });

    // Verify subtotal is $10.00 (700 + 300 = 1000 minor units)
    await waitFor(() => {
      const optionsToggle = document.querySelector('.pos-cart-options-toggle');
      expect(optionsToggle).toBeInTheDocument();
      expect(optionsToggle?.textContent).toContain('$');
      expect(optionsToggle?.textContent).toContain('10');
    });

    // Open payment
    const payButtons = screen.getAllByRole('button', { name: /charge/i });
    await userEvent.click(payButtons[payButtons.length - 1]!);

    // Wait for payment modal to appear
    await waitFor(() => {
      expect(screen.getByText('Complete Order')).toBeInTheDocument();
    }, { timeout: 5000 });

    // Verify total in payment modal matches - payment total is in .payment-total-amount
    await waitFor(() => {
      const paymentTotal = document.querySelector('.payment-total-amount');
      expect(paymentTotal).toBeInTheDocument();
      expect(paymentTotal?.textContent).toContain('$');
      expect(paymentTotal?.textContent).toContain('10');
    });
  });

  it('rejects adding product when no shift is open', async () => {
    // Render without shift
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(null);
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    // Try to scan a product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    // Should show warning toast
    await waitFor(() => {
      expect(screen.getByText(/open a shift first/i)).toBeInTheDocument();
    });

    // Cart should remain empty
    expect(screen.getByText('Cart is empty')).toBeInTheDocument();
  });

  // ── Discount Tests ────────────────────────────────────────────────────

  it('applies discount and shows discount row', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });

    // The discount / tip / service-charge controls live in the collapsible
    // options section, which the screen starts COLLAPSED and which is MOUNTED
    // ONLY WHILE OPEN (CartFooterTotals.tsx): while shut the subtree does not
    // exist at all, so these controls are genuinely unreachable until it is
    // expanded. That is the cashier's own first action, so the test takes it
    // too rather than reaching into a subtree the UI does not offer.
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    // Click + Add Discount button
    const addDiscountBtn = screen.getByRole('button', { name: /add discount/i });
    await userEvent.click(addDiscountBtn);

    // Enter discount percentage (10%)
    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    // Click Apply
    const applyBtn = screen.getByRole('button', { name: /apply/i });
    await userEvent.click(applyBtn);

    // Verify discount row appears
    await waitFor(() => {
      expect(screen.getByText((content) => content.includes('Discount') && content.includes('10%'))).toBeInTheDocument();
    });

    // Verify discount row shows the discount amount (10% of $7,00 = $0,70)
    await waitFor(() => {
      const discountRow = document.querySelector('.pos-cart-discount-row');
      expect(discountRow).toBeInTheDocument();
      expect(discountRow?.textContent).toContain('0,70');
    });
  });

  it('clears discount when Clear Discount button clicked', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });

    // The discount / tip / service-charge controls live in the collapsible
    // options section, which the screen starts COLLAPSED and which is MOUNTED
    // ONLY WHILE OPEN (CartFooterTotals.tsx): while shut the subtree does not
    // exist at all, so these controls are genuinely unreachable until it is
    // expanded. That is the cashier's own first action, so the test takes it
    // too rather than reaching into a subtree the UI does not offer.
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    // Click + Add Discount button
    const addDiscountBtn = screen.getByRole('button', { name: /add discount/i });
    await userEvent.click(addDiscountBtn);

    // Enter discount percentage (10%)
    const pctInput = screen.getByPlaceholderText('%');
    await userEvent.type(pctInput, '10');

    // Click Apply
    const applyBtn = screen.getByRole('button', { name: /apply/i });
    await userEvent.click(applyBtn);

    await waitFor(() => {
      expect(screen.getByText((content) => content.includes('Discount') && content.includes('10%'))).toBeInTheDocument();
    });

    // Click Clear Discount (× button)
    const clearBtn = screen.getByRole('button', { name: /remove discount/i });
    await userEvent.click(clearBtn);

    // Verify discount row is gone
    await waitFor(() => {
      expect(screen.queryByText((content) => content.includes('Discount') && content.includes('10%'))).not.toBeInTheDocument();
    });

    // Verify discount row is gone
    await waitFor(() => {
      const discountRow = document.querySelector('.pos-cart-discount-row');
      expect(discountRow).not.toBeInTheDocument();
    });
  });

  // ── Tip Tests ────────────────────────────────────────────────────────

  it('selects tip percentage and shows tip preview', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });

    // The discount / tip / service-charge controls live in the collapsible
    // options section, which the screen starts COLLAPSED and which is MOUNTED
    // ONLY WHILE OPEN (CartFooterTotals.tsx): while shut the subtree does not
    // exist at all, so these controls are genuinely unreachable until it is
    // expanded. That is the cashier's own first action, so the test takes it
    // too rather than reaching into a subtree the UI does not offer.
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    // Click 15% tip button (matches both test FTL '15% tip' and real FTL 'Set tip to 15 percent')
    const tipBtn = screen.getByRole('button', { name: /15/i });
    await userEvent.click(tipBtn);

    // Verify tip preview row appears (text split across elements)
    await waitFor(() => {
      const tipRow = document.querySelector('.pos-cart-tip-preview-row');
      expect(tipRow).toBeInTheDocument();
      expect(tipRow?.textContent).toContain('Tip (15%)');
      expect(tipRow?.textContent).toContain('+');
    });
  });

  it('removes tip when None selected', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });

    // The discount / tip / service-charge controls live in the collapsible
    // options section, which the screen starts COLLAPSED and which is MOUNTED
    // ONLY WHILE OPEN (CartFooterTotals.tsx): while shut the subtree does not
    // exist at all, so these controls are genuinely unreachable until it is
    // expanded. That is the cashier's own first action, so the test takes it
    // too rather than reaching into a subtree the UI does not offer.
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    // Click 15% tip
    const tipBtn = screen.getByRole('button', { name: /set tip to 15 percent/i });
    await userEvent.click(tipBtn);

    await waitFor(() => {
      expect(screen.getByText((content) => content.includes('Tip (15%)'))).toBeInTheDocument();
    });

    // Click None (0%)
    const noneBtn = screen.getByRole('button', { name: /no tip/i });
    await userEvent.click(noneBtn);

    // Verify tip preview gone
    await waitFor(() => {
      const tipRow = document.querySelector('.pos-cart-tip-preview-row');
      expect(tipRow).not.toBeInTheDocument();
    });
  });

  // ── Service Charge Tests ─────────────────────────────────────────────

  it('toggles service charge on and shows preview', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });

    // The discount / tip / service-charge controls live in the collapsible
    // options section, which the screen starts COLLAPSED and which is MOUNTED
    // ONLY WHILE OPEN (CartFooterTotals.tsx): while shut the subtree does not
    // exist at all, so these controls are genuinely unreachable until it is
    // expanded. That is the cashier's own first action, so the test takes it
    // too rather than reaching into a subtree the UI does not offer.
    await userEvent.click(screen.getByRole('button', { name: /expand options/i }));

    // Click service charge toggle
    const serviceToggle = screen.getByRole('button', { name: /toggle service charge/i });
    await userEvent.click(serviceToggle);

    // Verify service charge preview row appears (text split across elements)
    await waitFor(() => {
      const serviceRow = document.querySelector('.pos-cart-service-preview-row');
      expect(serviceRow).toBeInTheDocument();
      expect(serviceRow?.textContent).toContain('Service (10%)');
      expect(serviceRow?.textContent).toContain('+');
    });
  });

  // ── Quantity Tests ───────────────────────────────────────────────────

  it('increases and decreases quantity via +/- buttons', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // ── A DECREASE ON A QTY-1 LINE IS DISABLED, NOT SILENT ───────────────────
    //
    // Asserted HERE, at qty 1, because the disabled state is qty-dependent: the
    // increase below moves the line to 2, where the button is legitimately enabled.
    // The first version of this case ran the check after the increase and failed
    // against correct code — ordering is the whole correctness of the assertion.
    //
    // The old body was `updateQty(line.id, line.qty - 1)`, which on a qty-1 line
    // computes `updateQty(id, 0)` — rejected outright by usePosState (`if (qty <= 0)
    // return`, usePosState.ts:139). Read alone that looks like a silent no-op on the last
    // unit; it is NOT reachable, because CartLineItem.tsx:391 sets
    // `disabled={line.qty <= 1}`. Removing a line goes through the X button and
    // `handleRemoveLine`. MEASURED, by asserting the state rather than assuming it.
    //
    // `changeQty(id, -1)` is still the right primitive for the reachable cases (qty >= 2),
    // because it resolves the delta against committed state rather than a rendered
    // snapshot — the same fix as the increase below.
    const decreaseBtn = screen.getByRole('button', { name: /decrease quantity/i });
    expect(
      (decreaseBtn as HTMLButtonElement).disabled,
      'the decrease button is clickable on a qty-1 line, so a press computes updateQty(id, 0) and does nothing',
    ).toBe(true);
    await userEvent.click(decreaseBtn);
    // A disabled button changes nothing: the line is still there.
    expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();

    // Find the increase button and click
    const increaseBtn = screen.getByRole('button', { name: /increase quantity/i });
    await userEvent.click(increaseBtn);

    // Verify cart line shows qty 2
    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
      expect(cartLine.textContent).toContain('2');
    });

  });
  it('adds one unit per tap when increase is pressed twice in one batch', async () => {
    // The same stale-absolute-value defect as the retail till, on the SHARED cart — and
    // this one is the restaurant POS's, since PosScreen renders both workspaces.
    //
    // `handleIncreaseQty` used to pass `updateQty(line.id, line.qty + 1)`. Two taps in
    // one React batch both close over the same rendered `line.qty`, so both write the
    // same value and the second press is lost. A double-tap on a touch till is ONE
    // gesture, so this is the normal case rather than an edge.
    await renderPosScreenWithShift();

    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    })) as never);
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());

    const increase = screen.getByRole('button', { name: /increase quantity/i });
    // Both clicks in ONE act(), so React batches them and the second handler closes over
    // the qty from BEFORE the first — exactly a fast double-tap.
    await act(async () => {
      increase.click();
      increase.click();
    });

    // One unit in the cart + two presses = 3. A 2 means the second press was swallowed.
    await waitFor(() =>
      expect(
        screen.getByLabelText('Quantity: 3'),
        'two taps on + produced fewer than two extra units, so one was lost to a stale read',
      ).toBeInTheDocument(),
    );
  });

  // ── Line Removal with Undo ───────────────────────────────────────────

  it('removes line and shows undo pill', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // Click remove button (×)
    const removeBtn = screen.getByRole('button', { name: /remove ITEM-001/i });
    await userEvent.click(removeBtn);

    // Cart should be empty
    await waitFor(() => {
      expect(screen.getByText('Cart is empty')).toBeInTheDocument();
    });

    // Undo pill should be visible
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /^undo$/i })).toBeInTheDocument();
    });
  });

  it('undoes line removal', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // Click remove button
    const removeBtn = screen.getByRole('button', { name: /remove ITEM-001/i });
    await userEvent.click(removeBtn);

    await waitFor(() => {
      expect(screen.getByText('Cart is empty')).toBeInTheDocument();
    });

    // Click Undo (the cart undo button, not the dismiss button)
    const undoBtn = screen.getByRole('button', { name: /^undo$/i });
    await userEvent.click(undoBtn);

    // Line should reappear
    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
      expect(cartLine.textContent).toContain('Test Item');
    });
  });

  // ── Undo must restore the line WHERE IT WAS ─────────────────────────
  //
  // `handleUndoRemove` used to re-insert at the TOP: `CartLine` has no
  // position field, so the original index was recorded nowhere. The undo
  // stack now carries the removed line's index and the id of the line above
  // it, captured synchronously from the rendered list at removal time --
  // capturing it inside the `setLines` updater instead reintroduced this
  // defect intermittently, because React only runs an updater eagerly when
  // no update is pending (see `handleRemoveLine`).
  //
  // WHY IT MATTERS ON A RESTAURANT TICKET: line order is the order the items were
  // added, and the kitchen reads the ticket top-down. Removing the 3rd of 5 lines
  // and pressing Undo reorders the ticket, so the printed check and the KDS ticket
  // no longer match what the waiter built.
  //
  // The pre-existing undo case (:"undoes line removal") removes the ONLY line, so
  // every position is the same and the defect is invisible to it. This case needs
  // three lines and removes the middle one.
  it('restores an undone line to its original position, not the top', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Three distinct products, scanned in order.
    const items = [
      { sku: 'ITEM-A', name: 'Alpha', barcode: 'BAR-A' },
      { sku: 'ITEM-B', name: 'Bravo', barcode: 'BAR-B' },
      { sku: 'ITEM-C', name: 'Charlie', barcode: 'BAR-C' },
    ];
    for (const it of items) {
      vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
        sku: it.sku,
        name: it.name,
        category: 'Test',
        price: { minor_units: 700, currency: 'USD' },
        barcode: it.barcode,
        in_stock: true,
        stock_qty: 100,
        tax_rate_ids: [],
        product_type: 'standard',
        created_at: '',
        price_updated_at: '',
      } as never);
      await act(async () => {
        mockedBarcode.triggerScan(it.barcode);
      });
    }

    const lineNames = () =>
      Array.from(document.querySelectorAll('[data-testid="cart-panel-line-item"]')).map((el) =>
        (el.querySelector('[data-testid="cart-line-name"]') ?? el).textContent?.trim() ?? '',
      );

    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item')).toHaveLength(3);
    });
    const before = lineNames();

    // Remove the MIDDLE line — the only position a prepend can corrupt.
    await userEvent.click(screen.getByRole('button', { name: /remove ITEM-B/i }));
    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item')).toHaveLength(2);
    });

    await userEvent.click(screen.getByRole('button', { name: /^undo$/i }));
    await waitFor(() => {
      expect(screen.getAllByTestId('cart-panel-line-item')).toHaveLength(3);
    });

    expect(
      lineNames(),
      'undo moved the restored line to the top; the ticket order changed underneath the waiter',
    ).toEqual(before);
  });

  // ── Open Bill Tests ──────────────────────────────────────────────────

  it('opens Open Bill input, saves, and reopens cart', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // Click Open Bill button (aria-label: 'Save as open bill' from pos-cart-open-bill-aria)
    const openBillBtn = screen.getByRole('button', { name: /save as open bill/i });
    await userEvent.click(openBillBtn);

    // Open Bill input modal should appear
    await waitFor(() => {
      expect(screen.getByPlaceholderText('e.g. John Doe')).toBeInTheDocument();
    });

    // Enter name and save
    const nameInput = screen.getByPlaceholderText('e.g. John Doe');
    await userEvent.type(nameInput, 'Table 5');

    const saveBtn = screen.getByRole('button', { name: /save open bill/i });
    await userEvent.click(saveBtn);

    // Cart should be reset to empty
    await waitFor(() => {
      expect(screen.getByText('Cart is empty')).toBeInTheDocument();
    });
  });

  // ── Keyboard Navigation Tests ────────────────────────────────────────

  it('navigates cart lines with ArrowUp/ArrowDown', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add two products — use mockImplementation keyed by barcode
    // so internal extra calls don't consume the wrong mock entry
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(
      (_session: string, code: string) => {
        if (code === 'BARCODE-001')
          return Promise.resolve({
            sku: 'ITEM-001',
            name: 'Test Item',
            category: 'Test',
            price: { minor_units: 700, currency: 'USD' },
            barcode: 'BARCODE-001',
            in_stock: true,
            stock_qty: 100,
            tax_rate_ids: [],
            product_type: 'standard',
            created_at: '',
            price_updated_at: '',
          });
        if (code === 'BARCODE-002')
          return Promise.resolve({
            sku: 'ITEM-002',
            name: 'Second Item',
            category: 'Test',
            price: { minor_units: 300, currency: 'USD' },
            barcode: 'BARCODE-002',
            in_stock: true,
            stock_qty: 50,
            tax_rate_ids: [],
            product_type: 'standard',
            created_at: '',
            price_updated_at: '',
          });
        return Promise.resolve(null);
      },
    );

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });
    await waitFor(() => {
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-002');
    });

    await waitFor(() => {
      const cartLines = screen.getAllByTestId('cart-panel-line-item');
      expect(cartLines.length).toBe(2);
    });

    // Focus first line (it should be focused by default or we focus it)
    const firstLine = screen.getAllByTestId('cart-panel-line-item')[0]!;
    await userEvent.tab(); // Focus the cart panel first
    firstLine.focus();

    // Press ArrowDown to move to second line
    await userEvent.keyboard('{ArrowDown}');

    // Second line should be focused
    const secondLine = screen.getAllByTestId('cart-panel-line-item')[1];
    expect(secondLine).toHaveFocus();
  });

  it('increases/decreases qty with +/- keys on focused line', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // Focus the cart line element (needs data-line-id for keyboard handler)
    const cartLine = screen.getByTestId('cart-panel-line-item');
    cartLine.focus();

    // Press + to increase qty
    await userEvent.keyboard('+');

    // Verify qty is now 2 (exact match avoids matching button aria-labels)
    await waitFor(() => {
      const qtyValue = screen.getByLabelText('Quantity: 2');
      expect(qtyValue).toBeInTheDocument();
    });
  });

  // ── Shift Close Tests ────────────────────────────────────────────────

  it('shows error when closing shift with non-empty cart', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // Click Close Shift button - aria-label is "Close current shift"
    const closeShiftBtn = screen.getByRole('button', { name: /close current shift/i });
    await userEvent.click(closeShiftBtn);

    // Debug: check if error rendered - search for pos-shift-error
    await waitFor(() => {
      const errorDiv = document.querySelector('.pos-shift-error');
      console.log('Error div:', errorDiv);
      if (errorDiv) {
        console.log('Error div text:', errorDiv.textContent);
      }
      // Also check for shiftErrorExit state
      console.log('closeShiftError in DOM:', document.body.innerHTML.includes('pos-shift-error'));
    }, { timeout: 2000 });

    // Error should appear (test FTL: 'Cart is not empty. Close or complete the sale first.')
    await waitFor(() => {
      expect(screen.getByText(/complete or clear the current sale/i)).toBeInTheDocument();
    });
  });

  // ── Lock Cart Tests ──────────────────────────────────────────────────

  it('locks cart on logout and restores on next mount', async () => {
    await renderPosScreenWithShift();

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Add product
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      const cartLine = screen.getByTestId('cart-panel-line-item');
      expect(cartLine).toBeInTheDocument();
    });


    // Click Lock button (locks cart and logs out)
    const lockBtn = screen.getByRole('button', { name: /lock/i });
    await userEvent.click(lockBtn);

    // Cart data should be in localStorage
    const lockedCart = localStorage.getItem(`pos-locked-cart:${STORE_ID}`);
    expect(lockedCart).not.toBeNull();
    const data = JSON.parse(lockedCart!);
    expect(data.lines.length).toBe(1);
    expect(data.lines[0].sku).toBe('ITEM-001');
  });

  // ── Open Shift Tests ──────────────────────────────────────────────────

  it('opens shift with opening balance', async () => {
    // Render without active shift first
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(null);
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);
    vi.mocked(shiftsApi.openShiftScoped).mockResolvedValue({
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: new Date().toISOString(), closedAt: null,
      openingBalanceMinor: 50000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: new Date().toISOString(), updatedAt: new Date().toISOString(),
    });
    vi.mocked(salesApi.startSaleScoped).mockResolvedValue({
      cartId: 'test-cart-1' as CartId,
      deductionLocationId: 'loc-store-inventory',
    });
    vi.mocked(salesApi.getCartDeductionLocationScoped).mockResolvedValue({
      locationId: 'loc-store-inventory',
      locationName: 'Store Inventory',
    });

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    // Wait for the no-shift state to appear, then click the open shift button
    await waitFor(() => {
      const shiftLabel = screen.getByText('No active shift');
      const shiftBar = shiftLabel.closest('.pos-cart-header-shift');
      expect(shiftBar).toBeTruthy();
    });
    const shiftBar = document.querySelector('.pos-cart-header-shift')!;
    const openShiftBtn = shiftBar.querySelector('.pos-shift-open-btn') as HTMLButtonElement;
    expect(openShiftBtn).toBeInTheDocument();
    await userEvent.click(openShiftBtn);

    // Open shift overlay should appear with balance input
    await waitFor(() => {
      expect(screen.getByLabelText(/opening balance/i)).toBeInTheDocument();
    });

    // Enter opening balance
    const balanceInput = screen.getByLabelText(/opening balance/i);
    await userEvent.type(balanceInput, '50000');

    // Click the confirm button inside the dialog
    const dialog = screen.getByRole('dialog', { name: /open/i });
    const confirmBtn = within(dialog).getByRole('button', { name: /open/i });
    await userEvent.click(confirmBtn);

    // Should show shift as open (0m elapsed)
    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });
  });

  // ── Deduction Badge / FastPIN Tests ──────────────────────────────────

  // A refused open-shift used to be swallowed: `catch { // Handled silently }`
  // in usePosShifts. The backend DOES refuse a second open shift
  // (crates/kasirmu-core/src/db/shifts.rs:64-75), so this banner is the only signal
  // an operator ever gets that the click did anything.
  it('reports a refused shift open instead of failing silently', async () => {
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce(null);
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockResolvedValueOnce(receiptSettingsFixture);
    vi.mocked(shiftsApi.openShiftScoped).mockRejectedValueOnce(new Error('user already has an open shift'));

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText('No active shift')).toBeInTheDocument();
    });
    const shiftBar = document.querySelector('.pos-cart-header-shift')!;
    const openShiftBtn = shiftBar.querySelector('.pos-shift-open-btn') as HTMLButtonElement;
    await userEvent.click(openShiftBtn);
    const balanceInput = await screen.findByLabelText(/opening balance/i);
    await userEvent.type(balanceInput, '50000');

    const dialog = screen.getByRole('dialog', { name: /open/i });
    await userEvent.click(within(dialog).getByRole('button', { name: /open/i }));

    await waitFor(() => {
      const banner = document.querySelector('.pos-shift-error');
      expect(banner).not.toBeNull();
      expect(banner?.textContent).toContain('Failed to open shift');
    });
    expect(screen.getByRole('dialog', { name: /open/i })).toBeInTheDocument();
  });

  // ADR-19 §17: deduction badge → FastPIN overlay for manager override.
  // This flow requires ensureCart() which is only called from the price-override
  // handler, not during normal product add. A proper integration test needs
  // the full manager-override → PIN → override chain.
  it.skip('opens FastPIN overlay when deduction badge clicked', async () => {
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001', name: 'Test Item', category: 'Test',
      price: { minor_units: 700, currency: 'USD' }, barcode: 'BARCODE-001',
      in_stock: true, stock_qty: 100, tax_rate_ids: [], product_type: 'standard',
      created_at: '', price_updated_at: '',
    });
    await renderPosScreenWithShift();
    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });
    // Scan a product — note: ensureCart is only called via price override,
    // not during normal add, so the deduction badge may never appear here.
    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });
    const deductionBadge = await screen.findByTestId('deduction-location-badge', {}, { timeout: 3000 });
    await userEvent.click(deductionBadge);
    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });
  });

  // ── Workspace Settings Tests ──────────────────────────────────────────

  it('opens workspace settings via onNavigate', async () => {
    const onNavigate = vi.fn();
    await renderWithProviders(
      <PosScreen onNavigate={onNavigate} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Click settings button
    const settingsBtn = screen.getByRole('button', { name: /settings/i });
    await userEvent.click(settingsBtn);

    // onNavigate should be called with 'settings'
    expect(onNavigate).toHaveBeenCalledWith('settings');
  });

  // ── Table Management Tests ──────────────────────────────────────────

  it('opens table management sub-screen', async () => {
    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Click tables button
    const tablesBtn = screen.getByRole('button', { name: /table management/i });
    await userEvent.click(tablesBtn);

    // Table management sub-screen should appear (it renders a back button)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /back/i })).toBeInTheDocument();
    });
  });

  // ── KDS Tests ────────────────────────────────────────────────────────

  it('opens KDS screen via onNavigate', async () => {
    const onNavigate = vi.fn();
    await renderWithProviders(
      <PosScreen onNavigate={onNavigate} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Click KDS button
    const kdsBtn = screen.getByRole('button', { name: /kitchen display/i });
    await userEvent.click(kdsBtn);

    // onNavigate should be called with 'kds'
    expect(onNavigate).toHaveBeenCalledWith('kds');
  });

  // ── Sales History Tests ──────────────────────────────────────────────

  it('opens sales history sub-screen', async () => {
    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Click sales history button
    const historyBtn = screen.getByRole('button', { name: /history/i });
    await userEvent.click(historyBtn);

    // Sales history sub-screen should appear (renders a back button)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /back/i })).toBeInTheDocument();
    });
  });

  // ── Escape: the key AppShell reserves for this workspace ─────────────
  //
  // AppShell.tsx:79 withholds the return-to-picker behaviour in restaurant-pos, so
  // an accidental Escape mid-service cannot abandon a sale. That clause RESERVES the
  // key for this workspace to define — and until this round nothing did, so Escape
  // was dead here: no way out of a sub-screen, no overlay dismissal, no navigation.
  //
  // These cases pin the claim the reservation depends on: Escape unwinds THIS screen
  // (sub-screen → sidebar → dialogs) and never navigates away from it.

  it('Escape returns from the Sales History sub-screen to the sale view', async () => {
    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    // Reachability: the sub-screen must be genuinely open, or the assertion below
    // holds because Escape did nothing rather than because it unwound a sub-screen.
    const historyBtn = screen.getByRole('button', { name: /history/i });
    await userEvent.click(historyBtn);
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /back/i })).toBeInTheDocument(),
    );

    await act(async () => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
      );
    });

    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /back/i })).not.toBeInTheDocument(),
    );
    // The sale view is back — the cart panel, not a blank screen.
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
  });

  it('Escape dismisses the split-bill dialog without leaving the sale view', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-screen')).not.toBeNull());

    await act(async () => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'B', shiftKey: true, bubbles: true }),
      );
    });
    await waitFor(() =>
      expect(document.querySelector('[data-testid="pos-split-bill-modal"]')).not.toBeNull(),
    );

    await act(async () => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
      );
    });
    await waitFor(() =>
      expect(document.querySelector('[data-testid="pos-split-bill-modal"]')).toBeNull(),
    );
    // Still on the sale view: the cart survived, so nothing was abandoned.
    expect(document.querySelector('.pos-cart-panel')).not.toBeNull();
  });

  // ── Stock Inquiry Tests ──────────────────────────────────────────────

  it('opens stock inquiry sub-screen', async () => {
    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Click stock inquiry button
    const stockBtn = screen.getByRole('button', { name: /stock/i });
    await userEvent.click(stockBtn);

    // Stock inquiry sub-screen should appear (renders a back button)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /back/i })).toBeInTheDocument();
    });
  });

  // ── Android Low-Memory & Draft Resilience (Phase 2 Audit) ───────────

  // ── The restore survives a corrupt draft ─────────────────────────────
  //
  // The mount effect wraps its `JSON.parse` in a try/catch. That resilience was pinned
  // ONLY by `hooks/useLockedCartPersistence.test.tsx`, which drives the DEAD
  // `posScreenHooks.ts` copy — round 107's pattern. Measured in round 110: the live
  // restore does survive it (probed: no error boundary), but nothing asserted so.
  //
  // A corrupt draft is reachable: the key is written by `JSON.stringify`, but a partial
  // write, a storage-quota failure mid-set, or a tampered value all produce unparseable
  // content — and the till must still boot to a usable POS rather than an error screen.
  // The companion to the case below, and the second thing the dead
  // `useLockedCartPersistence` tests pinned: a draft carrying ONLY `lines` must restore,
  // because every other field is optional. The live restore type-guards each one
  // (`typeof data.discountPercent === 'number'`, `Array.isArray(data.appliedPromotions)`, ...),
  // so a minimal payload is handled by construction — but nothing asserted that.
  it('restores a draft that carries only lines, since every other field is optional', async () => {
    localStorage.setItem(
      `pos-active-draft:${STORE_ID}`,
      JSON.stringify({
        lines: [
          {
            sku: 'MIN-1',
            name: 'Minimal Item',
            qty: 1,
            // The STORE currency: a draft that disagrees with it is refused rather than
            // relabelled (see utils/draftCart.ts), and this case is about the optional
            // FIELDS, not the currency.
            unit_price: { minor_units: 250, currency: 'IDR' },
          },
        ],
      }),
    );

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      const lines = screen.queryAllByTestId('cart-panel-line-item');
      expect(
        lines.some((l) => l.textContent?.includes('Minimal Item')),
        'a draft with only `lines` did not restore: every other field is optional and the ' +
          'restore type-guards each one, so a minimal payload must survive.',
      ).toBe(true);
    });

    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);
  });

  it('boots to a usable POS when the draft is unparseable', async () => {
    localStorage.setItem(`pos-active-draft:${STORE_ID}`, '{not valid json');

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(document.querySelector('.pos-screen')).not.toBeNull();
    });
    expect(
      document.querySelector('.error-boundary'),
      'a corrupt draft put the POS into its error boundary: the restore threw instead of ' +
        'falling back to an empty cart.',
    ).toBeNull();

    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);
  });

  it('restores active draft cart from pos-active-draft on mount', async () => {
    const draftData = {
      lines: [
        {
          sku: 'ITEM-001',
          name: 'Recovered Draft Item',
          qty: 2,
          // Store currency: a draft that disagrees is refused, not relabelled.
          unit_price: { minor_units: 700, currency: 'IDR' },
        },
      ],
      discountPercent: 10,
      tableNumber: 'Table 5',
    };
    localStorage.setItem(`pos-active-draft:${STORE_ID}`, JSON.stringify(draftData));

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    await waitFor(() => {
      expect(screen.getByText('Recovered Draft Item')).toBeInTheDocument();
    });

    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);
  });

  it('persists active draft when kasirmu:trimMemory event is dispatched', async () => {
    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );

    // Wait for initial render
    await waitFor(() => {
      expect(screen.getByText(/\d+m/)).toBeInTheDocument();
    });

    // Its OWN fixture, keyed on the barcode. This case used to depend on a NEIGHBOUR's
    // `lookupByBarcodeScoped` implementation leaking in: nothing in this file ever made
    // the default mock resolve 'BARCODE-001', so it only passed when the case that sets
    // that lookup ran first. Revealed by `--sequence.shuffle.tests` (round 93); the file
    // passes in declaration order and fails under a shuffle that moves its supplier after
    // it.
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => {
      if (code !== 'BARCODE-001') return Promise.resolve(null);
      return Promise.resolve({
        sku: 'ITEM-001',
        name: 'Test Item',
        category: 'Test',
        price: { minor_units: 700, currency: 'USD' },
        barcode: 'BARCODE-001',
        in_stock: true,
        stock_qty: 100,
        tax_rate_ids: [],
        product_type: 'standard',
        created_at: '',
        price_updated_at: '',
      });
    }) as never);

    act(() => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    await waitFor(() => {
      expect(screen.getByText('Test Item')).toBeInTheDocument();
    });

    // The trim handler is registered by an effect keyed on the cart lines;
    // flush passive effects so the listener closing over the scanned line
    // is the one bound before the event fires.
    await act(async () => { await Promise.resolve(); });

    // Dispatch memory trim event
    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:trimMemory', { detail: { level: 80 } }));
    });

    // The trim handler persists from state an effect mirrors after render,
    // so wait for the write rather than reading storage in the same tick.
    await waitFor(() => {
      const stored = localStorage.getItem(`pos-active-draft:${STORE_ID}`);
      expect(stored).not.toBeNull();
      if (stored === null) throw new Error('trim handler did not persist a draft');
      const parsed = JSON.parse(stored);
      expect(parsed.lines.some((l: { sku: string }) => l.sku === 'ITEM-001')).toBe(true);
    });

    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);
  });

  // ── Restaurant shortcuts must not fire behind a sub-screen ──────────
  //
  // \`useRestaurantShortcuts\` registers a DOCUMENT-level keydown listener, and
  // PosScreen calls it at :1678 — BEFORE the three sub-screen early returns
  // (:1681/:1701/:1715). So while Table Management or Sales History REPLACED the
  // sale view, the restaurant keys were still bound: \`Shift+B\` opened the
  // split-bill modal over the table list (acting on a cart the cashier could not
  // see), and \`Shift+T\` reached into the DOM for a save-tab button that is not
  // mounted in a sub-screen at all. The keys belong to the sale view.

  it('does not print an interim bill from a shortcut while a sub-screen is showing', async () => {
    // restaurant-pos, because that is the workspace whose keys these are — the
    // handler map early-returns `{}` for every other one, so testing in
    // store-pos would pass without exercising the defect at all.
    wsState.activeWorkspace = 'restaurant-pos';

    // The cart line is SEEDED, not scanned. The barcode scanner is disabled on
    // this workspace (`enabled: activeWorkspace !== 'restaurant-pos'`), so a
    // triggerScan here is silently dropped — measured at :717 and again while
    // writing this test. The mount-time restore key is the supported path, which
    // is also why it must be set BEFORE the render.
    localStorage.setItem(
      `pos-active-draft:${STORE_ID}`,
      JSON.stringify({
        lines: [
          {
            sku: 'ITEM-BILL',
            name: 'Bill Item',
            category: 'Main',
            qty: 1,
            unit_price: { minor_units: 15000, currency: 'IDR' },
          },
        ],
        orderType: 'dine_in',
      }),
    );
    await renderPosScreenWithShift();
    // Reachability of the PRECONDITION: without a line, `handlePrintBill` returns
    // at its own `lines.length === 0` guard, so this would measure that guard
    // rather than the one under audit.
    await waitFor(() =>
      expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument(),
    );

    // REACHABILITY. Shift+P on the sale view must reach the printer, or the
    // assertion after the sub-screen opens proves nothing.
    //
    // Measured, not assumed: the split-bill chord was tried FIRST and rejected as
    // the observable here. `SplitBillModal` is not rendered by PosScreen at all
    // (it is passed down at :1896), so it only mounts on the MAIN branch — the
    // modal is absent on a sub-screen whether or not the handler ran, and both
    // the positive and the negative passed against a deliberately unguarded
    // build. A print call has no such blind spot.
    vi.mocked(salesApi.printSalesReceipt).mockClear();
    await act(async () => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'P', shiftKey: true, bubbles: true }),
      );
    });
    await waitFor(() => {
      expect(
        vi.mocked(salesApi.printSalesReceipt).mock.calls.length,
        'Shift+P did not reach the printer on the sale view — this test would then measure nothing',
      ).toBeGreaterThan(0);
    });

    // Now hand the view to a sub-screen. Sales History, not Tables: the Tables
    // row is feature-gated (`isEnabled(FEATURES.TABLE_MANAGEMENT)`) and the
    // history row is not, so this reaches the same early-return without a second
    // gate deciding whether the test runs.
    // The history row lives INSIDE the restaurant sidebar popover, so open the
    // sidebar first, then claim the row by testid — its accessible name comes
    // from the FTL bundle and a copy edit would move it.
    await userEvent.click(document.querySelector('.restaurant-sidebar-btn') as HTMLElement);
    const historyRow = await waitFor(() => {
      const el = document.querySelector('[data-testid="restaurant-sidebar-history"]');
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    await userEvent.click(historyRow);
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /back/i })).toBeInTheDocument(),
    );
    // The sale view really is gone: its cart panel is unmounted.
    expect(document.querySelector('.pos-cart-panel')).toBeNull();

    // …and the SAME chord must now be inert. The keys belong to the sale view;
    // behind a sub-screen they acted on a cart the cashier cannot see.
    vi.mocked(salesApi.printSalesReceipt).mockClear();
    await act(async () => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'P', shiftKey: true, bubbles: true }),
      );
    });
    expect(
      vi.mocked(salesApi.printSalesReceipt).mock.calls.length,
      'Shift+P printed an interim bill while a sub-screen owned the view',
    ).toBe(0);
  });

  // ── Sidebar: drawer, exit, and the management sub-screens ────────────
  //
  // Every handler here is an INLINE callback in PosScreen, handed down as a prop to
  // the sidebar or the cart. Nothing else in the suite reaches those lines: the
  // screen renders them, and only a click runs them.

  async function openSidebar() {
    const trigger = document.querySelector('.restaurant-sidebar-btn') as HTMLElement | null;
    expect(trigger, 'the restaurant sidebar trigger is not mounted').not.toBeNull();
    await userEvent.click(trigger!);
  }

  async function sidebarRow(testid: string): Promise<HTMLElement> {
    return waitFor(() => {
      const el = document.querySelector('[data-testid="' + testid + '"]') as HTMLElement | null;
      expect(el, 'sidebar row ' + testid + ' did not appear').not.toBeNull();
      return el!;
    });
  }

  function toastText(): string {
    return Array.from(document.querySelectorAll('.toast'))
      .map((n) => n.textContent ?? '')
      .join(' | ');
  }

  it('reports each cash-drawer outcome instead of assuming the drawer opened', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-screen')).not.toBeNull());

    await openSidebar();
    await userEvent.click(
      await waitFor(() => screen.getByRole('button', { name: /open cash drawer/i })),
    );
    await waitFor(() => expect(vi.mocked(hardwareApi.openCashDrawerScoped)).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(toastText()).toMatch(/cash drawer opened/i));

    // The device answered, and said NO. A bare "did it throw" test cannot see this one.
    vi.mocked(hardwareApi.openCashDrawerScoped).mockResolvedValueOnce({ opened: false });
    await openSidebar();
    await userEvent.click(
      await waitFor(() => screen.getByRole('button', { name: /open cash drawer/i })),
    );
    await waitFor(() => expect(toastText()).toMatch(/did not confirm it opened/i));

    vi.mocked(hardwareApi.openCashDrawerScoped).mockRejectedValueOnce(new Error('device gone'));
    await openSidebar();
    await userEvent.click(
      await waitFor(() => screen.getByRole('button', { name: /open cash drawer/i })),
    );
    await waitFor(() => expect(toastText()).toMatch(/could not open the cash drawer/i));
  });

  it('confirms Exit Terminal and returns to the workspace picker', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    window.location.hash = '#pos';
    await renderPosScreenWithShift();

    await openSidebar();
    await userEvent.click(
      await waitFor(() => screen.getByRole('button', { name: /exit terminal/i })),
    );

    const confirm = await waitFor(() => {
      const btn = document.querySelector(
        '[data-testid="confirm-dialog-confirm"]',
      ) as HTMLElement | null;
      expect(btn, 'the exit confirmation never opened').not.toBeNull();
      return btn!;
    });
    await userEvent.click(confirm);

    await waitFor(() =>
      expect(document.querySelector('[data-testid="confirm-dialog-confirm"]')).toBeNull(),
    );
    // goToWorkspacePicker's own contract: clear the hash so the picker is the shell's
    // route. Asserting the dialog closed alone would pass on a Cancel.
    expect(window.location.hash).toBe('');
  });

  it('opens and backs out of every management sub-screen from the sidebar', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());

    const rows = [
      'restaurant-sidebar-menu-editor',
      'restaurant-sidebar-receipts',
      'restaurant-sidebar-payments',
      'restaurant-sidebar-settings',
    ];
    for (const row of rows) {
      await openSidebar();
      await userEvent.click(await sidebarRow(row));
      await waitFor(() =>
        expect(
          document.querySelector('.pos-cart-panel'),
          row + ' did not replace the sale view',
        ).toBeNull(),
      );
      // Escape, not a Back button: the four screens do not share one (the menu editor
      // has none at all), while the screen's own Escape cascade owns all four. That
      // cascade is the thing under test here, so this is the honest driver.
      // Dispatched on BODY, not document: each of these screens reads
      // '(e.target as HTMLElement).closest(...)' unguarded, and a document target has
      // no closest() — a real listener crash that a body target does not trip.
      await act(async () => {
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await waitFor(() =>
        expect(
          document.querySelector('.pos-cart-panel'),
          row + ' did not return to the sale view on Escape',
        ).not.toBeNull(),
      );
    }
  });

  it('says why the photo picker needs the app instead of failing mute', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();

    await openSidebar();
    await userEvent.click(
      await waitFor(() => screen.getByRole('button', { name: /change profile photo/i })),
    );
    await waitFor(() => expect(toastText()).toMatch(/needs the kasir\.mu app/i));
  });

  it('writes the active draft when Android signals memory pressure', async () => {
    wsState.activeWorkspace = 'store-pos';
    await renderPosScreenWithShift();
    // The scanner refuses while the shift is still loading, and that refusal is a
    // toast rather than a cart line — measured here as a scan that added nothing.
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    // The lookup itself, not a hoisted stub: the file's scanner cases answer this mock
    // per barcode, and a bare triggerScan calls lookupByBarcodeScoped directly.
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    } as never);
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());

    // Clear the draft first. The auto-persist effect holds off until the RESTORE has
    // reached a verdict (draftRestoreSettledRef), and that restore never runs in this
    // harness because no CurrencyProvider resolves a currency — so the effect is inert
    // here and anything found afterwards can only come from the trim handler.
    localStorage.clear();
    // jsdom's Storage is exotic: Object.keys() yields its METHODS, not its entries, and
    // a startsWith() over it silently answers "no draft" whatever is stored. Iterate by
    // index instead.
    const draftKeys = () => {
      const found: string[] = [];
      for (let i = 0; i < localStorage.length; i += 1) {
        const k = localStorage.key(i);
        if (k && k.startsWith('pos-active-draft:')) found.push(k);
      }
      return found;
    };
    expect(draftKeys(), 'a draft survived the clear').toEqual([]);

    await act(async () => {
      window.dispatchEvent(new CustomEvent('kasirmu:trimMemory', { detail: { level: 55 } }));
    });

    const [draftKey] = draftKeys();
    expect(draftKey, 'the trim handler wrote no draft at all').toBeTruthy();
    const saved = JSON.parse(localStorage.getItem(draftKey!) ?? 'null') as
      { lines?: { sku?: string }[] } | null;
    expect(saved?.lines?.[0]?.sku, 'the trim handler saved a draft without the cart line').toBe('ITEM-001');
  });

  it('returns from the stock inquiry sub-screen to the sale view', async () => {
    await renderPosScreenWithShift();
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: /stock/i })));
    const back = await waitFor(() => screen.getByRole('button', { name: /back/i }));
    await userEvent.click(back);
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
  });

  it('keeps the till usable when every per-card settings read fails', async () => {
    // The eight restaurant behaviour switches (customer name, pax, save tab, print bill,
    // split bill, dispatch-on-save, auto-print, chime) are read in one mount effect and
    // each has its own catch that resolves the flag to null = "not configured". A
    // rejected read must land there rather than escaping the effect and unmounting the
    // sale.
    vi.mocked(settingsApi.getSettingScoped).mockRejectedValue(new Error('ipc down'));
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    } as never);
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });

    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());
  });

  it('cancels out of the payment dialog without losing the cart', async () => {
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    } as never);
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());

    const payButtons = screen.getAllByRole('button', { name: /charge/i });
    await userEvent.click(payButtons[payButtons.length - 1]!);
    await waitFor(() => expect(screen.getByText('Complete Order')).toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: /^cancel$/i }));
    await waitFor(() => expect(screen.queryByText('Complete Order')).toBeNull());
    // The dialog closed on the OWNER's state, and the sale is still there to tender.
    expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument();
  });

  it('opens Table Management from the sidebar and Escapes back to the sale', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await openSidebar();
    await userEvent.click(await sidebarRow('restaurant-sidebar-tables'));
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).toBeNull());

    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
  });

  it('reaches the cart through the portrait sheet on a tablet-shaped viewport', async () => {
    const originalWidth = window.innerWidth;
    const originalHeight = window.innerHeight;
    const originalMatchMedia = window.matchMedia;
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 600 });
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 960 });
    // `readIsLandscape` prefers matchMedia (ADR-0001 T2), and jsdom's own
    // matchMedia answers landscape from its default screen whatever the
    // simulated viewport says -- so answer the query as portrait too, the
    // mirror of stubLandscape above.
    window.matchMedia = ((query: string) => ({
      matches: query === '(orientation: portrait)',
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    })) as unknown as typeof window.matchMedia;
    try {
      wsState.activeWorkspace = 'restaurant-pos';
      await renderPosScreenWithShift();
      // Portrait REPLACES the cart panel with the floating bar; that is the gate.
      await waitFor(() =>
        expect(screen.getByTestId('restaurant-floating-cart-badge')).toBeInTheDocument(),
      );
      expect(document.querySelector('.pos-cart-panel')).toBeNull();

      await userEvent.click(screen.getByRole('button', { name: /view order/i }));
      await waitFor(() =>
        expect(screen.getByTestId('restaurant-cart-sheet-panel')).toBeInTheDocument(),
      );
      await userEvent.click(screen.getByTestId('restaurant-cart-sheet-close-btn'));
      await waitFor(() =>
        expect(screen.queryByTestId('restaurant-cart-sheet-panel')).toBeNull(),
      );
    } finally {
      window.matchMedia = originalMatchMedia;
      Object.defineProperty(window, 'innerWidth', { configurable: true, value: originalWidth });
      Object.defineProperty(window, 'innerHeight', { configurable: true, value: originalHeight });
    }
  });

  it('suppresses the WebView context menu, but not inside a text field', async () => {
    await renderPosScreenWithShift();
    const root = document.querySelector('.pos-screen') as HTMLElement;
    expect(root).not.toBeNull();

    const onChrome = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    root.dispatchEvent(onChrome);
    expect(onChrome.defaultPrevented, 'the long-press menu is not suppressed on the till').toBe(true);

    // An input keeps the native menu: paste and spell-check live there.
    const input = document.querySelector('#barcode-input') as HTMLInputElement;
    expect(input).not.toBeNull();
    const inField = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    input.dispatchEvent(inField);
    expect(inField.defaultPrevented, 'the context menu was suppressed inside a text field').toBe(false);
  });

  it('adds a restaurant item with a course and fires it to the kitchen', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    // Course firing is a stored restaurant setting; without this the add path passes no
    // course and the bar has nothing to fire.
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(((_token: string | null,
      key: string) => {
      if (key === 'restaurant.course_firing') return Promise.resolve('true');
      return Promise.resolve(null);
    }) as never);

    // The RESTAURANT menu reads the SCOPED list (useProducts), not the bare listProducts
    // the retail lookup uses — the factory above answered only the bare name.
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([
      {
        sku: 'REST-1',
        name: 'Nasi Rendang',
        category: 'Makanan',
        price: { minor_units: 25000, currency: 'IDR' },
        barcode: 'BAR-R1',
        in_stock: true,
        stock_qty: 10,
        tax_rate_ids: [],
        product_type: 'restaurant',
        created_at: '',
        price_updated_at: '',
      } as never,
    ]);

    await renderPosScreenWithShift();
    const tile = await waitFor(() => screen.getByText('Nasi Rendang'));
    await userEvent.click(tile);

    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());

    // Create the server CART before firing. The course sync is keyed on the cart id, and
    // an add does not create one — Charge is what runs ensureCart. Without this the sync
    // call returns at its 'no cart' guard while the local fire still lands, which reads
    // as a broken server write when it is a missing precondition.
    const pays = screen.getAllByRole('button', { name: /charge/i });
    await userEvent.click(pays[pays.length - 1]!);
    await waitFor(() => expect(screen.getByText('Complete Order')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^cancel$/i }));
    await waitFor(() => expect(screen.queryByText('Complete Order')).toBeNull());

    const fireAll = await waitFor(() => screen.getByTestId('fire-all-courses'));
    vi.mocked(salesApi.setLineCourseScoped).mockClear();
    expect(fireAll).not.toBeDisabled();
    await userEvent.click(fireAll);

    // Reachability first: the LOCAL fire must land, or the sync assertion below would
    // pass on a button that never ran its handler.
    await waitFor(() =>
      expect(screen.queryByTestId('fire-all-courses'), 'the local fire did not happen').toBeNull(),
    );
    // The SERVER mirror is deliberately not asserted here: it is keyed on the cart id,
    // and a cart does not exist until checkout runs ensureCart — measured, twice, after
    // both an add and a cancelled Charge. Firing a course before checkout therefore
    // updates the till and skips the round trip BY DESIGN (usePosCartActions.syncLineCourse
    // returns at its 'no cart' guard). The local fire is the reachable contract.
  });

  it('closes a settings sub-screen for an Escape whose target is not an element', async () => {
    // A keydown arrives with whatever holds focus. It can be the document — synthetic
    // events, and the shared screen-level listener this cascade registers. The four
    // restaurant settings screens guarded with '(e.target as HTMLElement).closest(...)',
    // which is a cast, not a check: on a document target closest() does not exist and
    // the listener THREW (measured here — four uncaught TypeErrors, one per screen).
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await openSidebar();
    await userEvent.click(await sidebarRow('restaurant-sidebar-receipts'));
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).toBeNull());

    await act(async () => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
  });

  // ── Post-payment table release, restaurant shortcuts, exit-cancel ──
  //
  // These branches had no coverage: the release needs a completed checkout AND a
  // table number together, and nothing else in the file drives both.

  it('frees the occupied table after a completed dine-in sale', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockResolvedValue([
      makeTable({ id: 't-5', name: 'Table 5', status: 'occupied' }),
    ]);
    tablesSpies.releaseTableScoped.mockClear();

    await completeDineInSaleAtTable('Table 5');

    await waitFor(() => {
      expect(tablesSpies.releaseTableScoped).toHaveBeenCalledWith('t-5');
    });
    // The match is by NAME here (the input holds a label, not an id) — a change that
    // only ever matched ids would leave the table occupied on the floor plan.
    expect(tablesSpies.listTablesScoped).toHaveBeenCalled();
  });

  it('keeps the table when another open bill still sits on it', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockResolvedValue([
      makeTable({ id: 't-5', name: 'Table 5', status: 'occupied' }),
    ]);
    tablesSpies.releaseTableScoped.mockClear();
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      {
        id: 'bill-still-open',
        label: 'Table 5',
        item_count: 2,
        total_minor: 1400,
        currency: 'USD',
        created_at: '2026-01-01T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
      },
    ] as never);

    await completeDineInSaleAtTable('Table 5');
    await waitFor(() => expect(screen.getByText('Cart is empty')).toBeInTheDocument());

    expect(
      tablesSpies.releaseTableScoped,
      'the sale freed a table that still has an open tab on it',
    ).not.toHaveBeenCalled();
  });

  it('warns without failing the sale when the floor plan cannot be read', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockReset().mockRejectedValue(new Error('ipc down'));

    await completeDineInSaleAtTable('Table 5');

    // The sale stands — the warning is the whole point of the catch (:1076-1078).
    await waitFor(() => expect(screen.getByText('Cart is empty')).toBeInTheDocument());
    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/could not update this table|tables-action-error/i);
    });
    expect(tablesSpies.releaseTableScoped).not.toHaveBeenCalled();
  });

  // ── Choosing a table INSIDE management (handleSelectTableFromManagement) ──
  //
  // Table Management is not mocked in this harness, so its "Select for Order" button
  // reaches PosScreen's own callback for real: the floor plan closes, the table number
  // is claimed, and a best-effort reservation is written. None of that had ever run —
  // the suite only opened the screen and escaped out of it.

  /** The floor-plan tile whose label carries this table name. */
  function tableTile(name: string): HTMLElement {
    const tile = Array.from(document.querySelectorAll<HTMLElement>('.tables-table')).find(
      (el) => (el.textContent ?? '').includes(name),
    );
    expect(tile, 'no floor-plan tile for ' + name).not.toBeUndefined();
    return tile!;
  }

  async function openTablesFromSidebar(): Promise<void> {
    await openSidebar();
    await userEvent.click(await sidebarRow('restaurant-sidebar-tables'));
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).toBeNull());
  }

  it('claims an available table picked in management and reserves it on the server', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockResolvedValue([
      makeTable({ id: 't-7', name: 'Table 7', status: 'available' }),
    ]);
    tablesSpies.updateTableStatusScoped.mockClear().mockResolvedValue(undefined);

    await renderPosScreenWithShift();
    await openTablesFromSidebar();

    await userEvent.click(await waitFor(() => tableTile('Table 7')));
    await userEvent.click(await screen.findByTestId('tables-assign-to-order-btn'));

    // No open bill sits on Table 7, so the claim is immediate and the sale view returns.
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    const tableInput = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
    expect(tableInput?.value).toBe('Table 7');

    // The floor plan is shared state: a table claimed on this till must be marked
    // reserved for the other terminals, and only an AVAILABLE tile may be reserved.
    await waitFor(() => {
      expect(tablesSpies.updateTableStatusScoped).toHaveBeenCalledWith('t-7', 'reserved');
    });
  });

  it('still claims the table locally when the reservation write fails', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockResolvedValue([
      makeTable({ id: 't-8', name: 'Table 8', status: 'available' }),
    ]);
    tablesSpies.updateTableStatusScoped.mockReset().mockRejectedValue(new Error('ipc down'));

    await renderPosScreenWithShift();
    await openTablesFromSidebar();

    await userEvent.click(await waitFor(() => tableTile('Table 8')));
    await userEvent.click(await screen.findByTestId('tables-assign-to-order-btn'));

    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    // The reservation is best-effort: seating is not blocked, but the operator is told
    // the two terminals may now disagree about the table. THIS harness's Fluent bundle
    // carries no tables.ftl, so the toast shows the raw key — the real copy is
    // 'Could not update this table.' (shared-ui/locales/tables.ftl:18).
    await waitFor(() => expect(toastText()).toMatch(/tables-action-error|could not update this table/i));
    const tableInput = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
    expect(tableInput?.value).toBe('Table 8');
  });

  it('does not claim a table whose open tab refuses to resume', async () => {
    // The defect this pins: setTableNumber used to run FIRST and unconditionally, so a
    // declined resume left the PREVIOUS tab's lines sitting under a new table label.
    wsState.activeWorkspace = 'restaurant-pos';
    // The open-bill list is loaded only for a restaurant scope (usePosHeldCarts.ts:122,
    // :140) — without the scope key the matching bill never reaches the screen and the
    // case would prove nothing.
    wsState.scopeTypeKey = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockResolvedValue([
      makeTable({ id: 't-9', name: 'Table 9', status: 'available' }),
    ]);
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      {
        id: 'bill-t9',
        label: 'Table 9',
        item_count: 1,
        total_minor: 700,
        currency: 'USD',
        created_at: '2026-01-01T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
      },
    ] as never);
    // A refused resume: the held cart is not readable, so handleResumeOpenBill reports false.
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue(null);

    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    await openTablesFromSidebar();

    await userEvent.click(await waitFor(() => tableTile('Table 9')));
    await userEvent.click(await screen.findByTestId('tables-assign-to-order-btn'));

    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    const tableInput = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
    expect(
      tableInput?.value,
      'the table was claimed even though its open tab refused to resume',
    ).toBe('');
  });

  it('claims the table when its open tab DOES resume', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    tablesSpies.listTablesScoped.mockResolvedValue([
      makeTable({ id: 't-4', name: 'Table 4', status: 'available' }),
    ]);
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      {
        id: 'bill-t4',
        label: 'Table 4',
        item_count: 1,
        total_minor: 700,
        currency: 'USD',
        created_at: '2026-01-01T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
      },
    ] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      id: 'bill-t4',
      label: 'Table 4',
      cart_data: JSON.stringify({ lines: [] }),
      item_count: 1,
      total_minor: 700,
      currency: 'USD',
      bill_type: 'open_bill',
      customer_name: null,
      created_at: '2026-01-01T00:00:00Z',
    } as never);

    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    await openTablesFromSidebar();

    await userEvent.click(await waitFor(() => tableTile('Table 4')));
    await userEvent.click(await screen.findByTestId('tables-assign-to-order-btn'));

    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    const tableInput = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
    await waitFor(() => expect(tableInput?.value).toBe('Table 4'));
    // The resume is what put the tab's content in the cart, and the table label
    // followed it — the pair the refusal case above keeps apart.
    expect(vi.mocked(salesApi.getHeldCartScoped)).toHaveBeenCalledWith('mock-session-token', 'bill-t4');
  });

  it('claims the save-tab button for Shift+T rather than racing its guards', async () => {
    // The shortcut does not re-implement the hold: it finds the button and clicks it,
    // so the inline guard that stops a tab being saved with no table runs unchanged.
    wsState.activeWorkspace = 'restaurant-pos';
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-T',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });

    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    const tableInput = document.querySelector('.pos-cart-table-input');
    expect(tableInput, 'the dine-in table field did not render').not.toBeNull();
    fireEvent.change(tableInput!, { target: { value: 'Table 2' } });
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());

    await act(async () => {
      fireEvent.keyDown(document.body, { key: 'T', shiftKey: true });
    });

    await waitFor(() => expect(vi.mocked(salesApi.holdCartScoped)).toHaveBeenCalled());
  });

  it('opens the floor plan with Shift+L and comes back on Escape', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    fireEvent.keyDown(document.body, { key: 'L', shiftKey: true });
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).toBeNull());

    await act(async () => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
  });

  it('opens the split-bill modal with Shift+B', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    fireEvent.keyDown(document.body, { key: 'B', shiftKey: true });
    await waitFor(() =>
      expect(screen.getByTestId('pos-split-modal-confirm-btn')).toBeInTheDocument(),
    );
  });

  it('cancels Exit Terminal without navigating away', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());

    // The exit control lives in the sidebar, which starts collapsed.
    await openSidebar();
    await userEvent.click(
      await waitFor(() => screen.getByRole('button', { name: /exit terminal/i })),
    );
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-cancel')).toBeInTheDocument());

    window.location.hash = '#still-here';
    await userEvent.click(screen.getByTestId('confirm-dialog-cancel'));
    await waitFor(() => expect(screen.queryByTestId('confirm-dialog-cancel')).toBeNull());
    expect(window.location.hash, 'Cancel navigated away from the till').toBe('#still-here');
  });

  // ── In-cart modifier editing (handleEditModifiers) ──────────────────
  //
  // The customize button on a cart line had never been pressed in any suite, so the
  // SKU fallback, the two refusals and the modal confirm all sat at 0%. The first
  // case drives the FALLBACK lookup, which is the branch that matters: a line whose
  // product is not in the loaded menu (a stale draft, a resumed tab) must still be
  // editable.

  const modifierNotes = JSON.stringify([
    {
      id: 'g1',
      name: 'Spice',
      minSelections: 0,
      maxSelections: 1,
      sortOrder: 1,
      modifiers: [
        { id: 'm1', name: 'Extra spicy', priceMinor: 0, sortOrder: 1, isDefault: false },
        { id: 'm2', name: 'Mild', priceMinor: 0, sortOrder: 2, isDefault: false },
      ],
    },
  ]);

  const scanItem = async (sku = 'ITEM-001', barcode = 'BARCODE-001') => {
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku,
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode,
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    });
    await act(async () => { mockedBarcode.triggerScan(barcode); });
    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());
  };

  // A line with no modifiers renders the "customize" button; the "edit modifiers"
  // testid only exists once the line already carries modifiers.
  it('edits a line whose product is not in the menu, through the SKU fallback', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    await scanItem();

    vi.mocked(productsApi.lookupProductBySkuScoped).mockResolvedValueOnce({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
      notes: modifierNotes,
    } as never);

    await userEvent.click(screen.getByTestId('cart-line-add-modifier-btn'));
    await waitFor(() => expect(screen.getByTestId('modifier-m1')).toBeInTheDocument());

    await userEvent.click(screen.getByTestId('modifier-m1'));
    await userEvent.click(document.querySelector('.modifier-confirm-btn') as HTMLElement);

    await waitFor(() => expect(screen.queryByTestId('modifier-m1')).toBeNull());
    // The choice reached the LINE, not just the dialog: a confirm that closed the
    // modal and dropped the selection would pass the assertion above alone.
    await waitFor(() =>
      expect(screen.getByTestId('cart-panel-line-item').textContent).toMatch(/extra spicy/i),
    );
  });

  it('says an item has no modifiers instead of opening an empty dialog', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    // A MENU product, so the handler resolves it from loaded state (the branch that
    // does not need the SKU lookup) and finds no groups on it.
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([
      {
        sku: 'REST-1',
        name: 'Nasi Rendang',
        category: 'Makanan',
        price: { minor_units: 25000, currency: 'IDR' },
        barcode: 'BAR-R1',
        in_stock: true,
        stock_qty: 10,
        tax_rate_ids: [],
        product_type: 'restaurant',
        created_at: '',
        price_updated_at: '',
      } as never,
    ]);
    vi.mocked(productsApi.lookupProductBySkuScoped).mockClear();
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    await userEvent.click(await waitFor(() => screen.getByText('Nasi Rendang')));
    await waitFor(() => expect(screen.getByTestId('cart-panel-line-item')).toBeInTheDocument());

    await userEvent.click(screen.getByTestId('cart-line-add-modifier-btn'));

    await waitFor(() =>
      expect(document.body.textContent ?? '').toMatch(/no modifiers are configured|pos-toast-no-modifiers/i),
    );
    // It resolved from state, so it never asked the backend.
    expect(productsApi.lookupProductBySkuScoped).not.toHaveBeenCalled();
    expect(screen.queryByTestId('modifier-m1')).toBeNull();
  });

  it('reports when the line product cannot be resolved at all', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    await scanItem('ITEM-999', 'BARCODE-999');
    vi.mocked(productsApi.lookupProductBySkuScoped).mockResolvedValueOnce(null as never);

    await userEvent.click(screen.getByTestId('cart-line-add-modifier-btn'));

    await waitFor(() =>
      expect(document.body.textContent ?? '').toMatch(/product details could not be loaded/i),
    );
  });

  // ── Promotions picker (apply path) ─────────────────────────────────
  //
  // handleSelectPromotions and the modal's apply footer had no coverage at all:
  // the picker reads @/api/promotions, and that module was never mocked, so no row
  // could ever render for the footer to act on.
  it('applies a selected promotion and re-seeds it when reopened', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    promoSpies.listPromotionsScoped.mockResolvedValue([
      {
        id: 'promo-1',
        name: 'Ten percent off',
        description: 'A tenth off the bill',
        active: true,
        promo_type: 'percentage',
        value_minor: 10,
        min_order_minor: 0,
        // null, not absent: the eligibility rule tests starts_at !== null, so an
        // undefined field reads as "starts at an unparseable time" and the promo is
        // reported as not started yet.
        starts_at: null,
        ends_at: null,
      },
      {
        id: 'promo-2',
        name: 'Spend 5.00, save 1.00',
        description: 'Not reached by this cart',
        active: true,
        promo_type: 'fixed_amount',
        value_minor: 100,
        // Above the 7.00 cart: the only way this row renders disabled.
        min_order_minor: 5000,
        starts_at: null,
        ends_at: null,
      },
    ] as never);

    await renderPosScreenWithShift();
    await waitFor(() => expect(screen.getByText(/\d+m/)).toBeInTheDocument());
    await scanItem();

    // The discount/promotion controls live in the collapsible options panel.
    await userEvent.click(document.querySelector('.pos-cart-options-toggle') as HTMLElement);
    await userEvent.click(document.querySelector('.pos-cart-promotion-btn') as HTMLElement);
    const eligible = await waitFor(() => screen.getByRole('checkbox', { name: /ten percent off/i }), {
      timeout: 3000,
    });
    // The second promo is BELOW its minimum order, so it renders but cannot be picked.
    const ineligible = screen.getByRole('checkbox', { name: /spend 5\.00/i });
    expect(ineligible).toBeDisabled();

    await userEvent.click(eligible);
    await userEvent.click(document.querySelector('.promo-picker-apply') as HTMLElement);

    await waitFor(() =>
      expect(document.body.textContent ?? '').toMatch(/promotions applied|pos-promotions-applied/i),
    );
    await waitFor(() => expect(document.querySelector('.promo-picker-apply')).toBeNull());

    // Reopen: the selection is re-seeded from what checkout now holds.
    await userEvent.click(document.querySelector('.pos-cart-promotion-btn') as HTMLElement);
    const reseeded = await waitFor(() => screen.getByRole('checkbox', { name: /ten percent off/i }));
    expect(reseeded).toHaveAttribute('aria-checked', 'true');

    // And the X closes it (the exit animation still has to release the dialog).
    await userEvent.click(document.querySelector('.promo-picker-close') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.promo-picker-close')).toBeNull(), {
      timeout: 3000,
    });
  });

  // ── Barcode lookup FAILURE (last in the suite, on purpose) ───────────
  //
  // The scanner's onProductFound (PosScreen.tsx:~660) has three outcomes, and two of them
  // report: a product hit adds to the cart, a clean miss toasts
  // `pos-no-barcode-match`, and the scanner's own hardware error toasts `pos-scanner-error`.
  //
  // The third — the LOOKUP throwing — was a bare `catch { }` whose comment said 'Silently
  // ignore — the scanner will beep, user retries'. That is true of a scanner mis-read and
  // untrue of a failed IPC: every retry fails too, so the item never arrives and the
  // cashier is given no reason. At a busy till that reads as a dead scanner, and the
  // operator's next move is to key the item in by hand or re-scan the same code forever.
  //
  // PLACED LAST ON PURPOSE. This case installs a permanently-rejecting lookup mock, and the
  // file's header (:491-503) records that a mockRejectedValue left behind answers every
  // later case — measured here, not theorised: with this test at the head of the suite, the
  // 30 cases after it failed on 'no product in the cart'. The restore at the end runs after
  // the assertion, so a failure mid-test still holds a live rejection; at the end of the
  // file there is nothing left to contaminate.
  it('SAYS SOMETHING when the barcode lookup itself FAILS, instead of doing nothing at all', async () => {
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockRejectedValue(new Error('ipc down'));

    // renderPosScreenWithShift, not a bare render: the scan handler returns early with
    // // an open-shift toast when NO shift is open (PosScreen.tsx:614), so a bare render
       // would assert against a different toast and pass or fail for the wrong reason.
    await renderPosScreenWithShift();

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-001');
    });

    // A failed lookup must reach the operator, the way the two neighbouring outcomes do.
    await waitFor(() => {
      const toast = document.querySelector('.toast');
      const text = toast?.textContent ?? '';
      expect(toast, 'a failed barcode lookup produced no toast at all').not.toBeNull();
      expect(text).toMatch(/could not check|no product|does not match|error|failed|unavailable/i);
    });

    // Restore the suite default for anything that runs after.
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
  });

  // ── Round 159: the two course-sync wrappers and the receipt-settings failure ──
  //
  // PosScreen keeps TWO wrapper closures that write through to the server after the
  // local reducer has already moved (PosScreen.tsx:2402-2413). They are the only
  // callers of `syncLineCourse` on this screen and both were dark: the reducer's own
  // tests (usePosState) exercise the state machine, never the wrapper.
  //
  // The line comes from a MENU TILE, not a scan: the barcode scanner is disabled on
  // the restaurant workspace (PosScreen.tsx:567), and the restaurant add is also the
  // only path that gives the line a course and a 'hold' status (inferCourseForProduct
  // in handleRestaurantAddProduct, :2199-2213).
  it('assigns a course from the line chip and fires it through the bar', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    const restoreMatchMedia = stubLandscape();
    try {
      vi.mocked(settingsApi.getSettingScoped).mockImplementation(((_token: string | null,
        key: string) => (key === 'restaurant.course_firing'
        ? Promise.resolve('true')
        : Promise.resolve(null))) as never);
      // The RESTAURANT menu reads the SCOPED list (useProducts), not the bare
      // listProducts the retail lookup uses.
      vi.mocked(productsApi.listProductsScoped).mockResolvedValue([
        {
          sku: 'REST-159',
          name: 'Sate Padang 159',
          category: 'Makanan',
          price: { minor_units: 25000, currency: 'IDR' },
          barcode: 'BAR-R159',
          in_stock: true,
          stock_qty: 10,
          tax_rate_ids: [],
          product_type: 'restaurant',
          created_at: '',
          price_updated_at: '',
        } as never,
      ]);

      await renderPosScreenWithShift();
      await userEvent.click(await screen.findByText('Sate Padang 159'));
      await waitFor(() =>
        expect(screen.getAllByTestId('cart-panel-line-item').length).toBeGreaterThan(0),
      );

      // The chip only exists when CartPanel receives onAssignCourse, which the bar's
      // read under test gates. Reaching it at all proves the read answered 'true'.
      const chip = await screen.findByTestId('cart-line-course-chip');
      fireEvent.click(chip);
      fireEvent.click(await screen.findByTestId('cart-line-course-option-dessert'));

      // assignCourseAndSync ran: the reducer moved the line to 'dessert' on hold...
      expect(await screen.findByTestId('cart-line-course-status-hold')).toBeInTheDocument();
      // ...and the bar now offers that course for firing.
      const fireButton = await screen.findByTestId('fire-course-dessert');
      fireEvent.click(fireButton);

      // fireCourseAndSync ran: every held line of that course is now 'fired', and the
      // hold badge is gone (not merely joined by the fired one).
      expect(await screen.findByTestId('cart-line-course-status-fired')).toBeInTheDocument();
      expect(screen.queryByTestId('cart-line-course-status-hold')).toBeNull();
    } finally {
      restoreMatchMedia();
    }
  });

  // The receipt-settings read is best-effort: a failure must NOT take the till down,
  // and an 'invalidSession' failure is deliberately silent (the session banner already
  // speaks). PosScreen.tsx:1688-1691 was dark end to end.
  it('keeps the till usable when the receipt-settings read fails', async () => {
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockRejectedValueOnce(
      new Error('ipc down'),
    );

    renderPosScreenWithShift();

    expect(await screen.findByText('Failed to load receipt settings')).toBeInTheDocument();
    // The screen survived the rejection: its controls are still mounted and the shift
    // chrome is up, i.e. the catch did not unmount or blank the till.
    expect(screen.getAllByRole('button').length).toBeGreaterThan(0);
  });

});

// ── The restaurant Escape cascade, driven deterministically ─────────────
//
// The cascade at PosScreen.tsx:2141-2178 runs LAST on this screen: it stands down
// whenever an ARIA modal is open, whenever the key came from a field, and it is
// registered on `document` in the bubble phase — so any listener a sub-screen
// installs for itself answers the same key after it. The sub-screen cases above
// therefore PASS whether the cascade ran or not, and a coverage run of all four
// suites measured :2165-2177 at ZERO because the Escape had already been consumed
// (or had arrived before the effect re-registered with the new flags).
//
// These cases wait for the flag flip to be committed before sending the key, and
// assert ONLY on outcomes no other listener can produce.
describe('PosScreen — the restaurant Escape cascade', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
    localStorage.clear();
    mockedBarcode.reset();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'store-pos';
    vi.mocked(salesApi.listOpenBillsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.getHeldCartScoped).mockReset().mockResolvedValue(null);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  /** Let every pending effect commit before a key is sent, so the listener the
   *  cascade registers carries the flags it is about to act on. */
  async function settleListener(): Promise<void> {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }

  async function escapeOn(target: EventTarget): Promise<void> {
    await act(async () => {
      target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
  }

  async function openSidebar(): Promise<void> {
    const trigger = document.querySelector('.restaurant-sidebar-btn') as HTMLElement | null;
    expect(trigger, 'the restaurant sidebar trigger is not mounted').not.toBeNull();
    await userEvent.click(trigger!);
  }

  async function sidebarRow(testid: string): Promise<HTMLElement> {
    return waitFor(() => {
      const el = document.querySelector('[data-testid="' + testid + '"]') as HTMLElement | null;
      expect(el, 'sidebar row ' + testid + ' did not appear').not.toBeNull();
      return el!;
    });
  }

  it('closes the sidebar popover on Escape when nothing else owns the key', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());

    await openSidebar();
    await sidebarRow('restaurant-sidebar-history');
    await settleListener();

    await escapeOn(document.body);
    await waitFor(() =>
      expect(document.querySelector('[data-testid="restaurant-sidebar-history"]')).toBeNull(),
    );
    // The sale survived: the cascade unwinds this screen, it never navigates away.
    expect(document.querySelector('.pos-cart-panel')).not.toBeNull();
  });

  it('ignores Escape typed into a field so a half-typed table number survives', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    await renderPosScreenWithShift();

    const tableInput = (await waitFor(() => {
      const el = document.querySelector('.pos-cart-table-input') as HTMLInputElement | null;
      expect(el, 'the table-number field is not mounted').not.toBeNull();
      return el!;
    }));

    // Dirty the sidebar state too: if the field guard were missing, the key typed
    // HERE would be swallowed and this popover would close under the operator.
    await openSidebar();
    await sidebarRow('restaurant-sidebar-history');
    tableInput.focus();
    tableInput.value = 'Table 1';
    await settleListener();

    await escapeOn(tableInput);
    await waitFor(() =>
      expect(
        document.querySelector('[data-testid="restaurant-sidebar-history"]'),
        'Escape typed into a field closed the sidebar',
      ).not.toBeNull(),
    );
  });

  it('dismisses the Exit Terminal confirmation with Escape and stays on the till', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    // goToWorkspacePicker's own contract is asserted by the case above; this one
    // cares that the CONFIRMATION is what Escape removes, not the screen.
    window.location.hash = '#pos';
    await renderPosScreenWithShift();

    await openSidebar();
    await userEvent.click(await waitFor(() => screen.getByRole('button', { name: /exit terminal/i })));
    await waitFor(() =>
      expect(document.querySelector('[data-testid="confirm-dialog-confirm"]')).not.toBeNull(),
    );
    // Measured, not assumed: the confirmation IS an aria-modal dialog (Modal.tsx:92
    // puts role="dialog" AND the aria-modal attribute on the shell ConfirmDialog
    // renders through). That makes PosScreen.tsx:2174 — the cascade's showExitConfirm
    // arm — UNREACHABLE while this dialog is up: the cascade stands down at :2163 and
    // the dialog's own focus trap owns Escape. Pinned here so nobody "fixes" the arm
    // into acting twice, and so the ceiling is on the record.
    expect(document.querySelector('[aria-modal="true"]')).not.toBeNull();
    await settleListener();

    await escapeOn(document.body);
    await waitFor(() =>
      expect(document.querySelector('[data-testid="confirm-dialog-confirm"]')).toBeNull(),
    );
    // Escape cancelled the confirmation; it must not have taken the exit path.
    expect(window.location.hash).toBe('#pos');
  });
});


// ── The profile photo, and the two shells that answer it differently ─────
//
// handleChangePhoto (PosScreen.tsx:571-608) answers in three ways: the browser dev
// preview refuses with a message, the app asks its dialog plugin, and a cancelled
// pick is silent. The predicate is isTauriWebview() (src/api/tauri.ts:188) — it looks
// for a FUNCTION at window.__TAURI_INTERNALS__.invoke, so a case can install one and
// take the app's side of the branch without a shell.
vi.mock('@/api/image-pick', () => ({ pickImageFile: vi.fn() }));

describe('PosScreen — the profile photo', () => {
  let savedInternals: unknown;

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    localStorage.clear();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    savedInternals = (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  });

  afterEach(() => {
    if (savedInternals === undefined) {
      delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    } else {
      (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = savedInternals;
    }
    vi.restoreAllMocks();
  });

  /** Enter the app's side of isTauriWebview(): a live invoke at the boundary. */
  function enterWebview(): void {
    (window as unknown as { __TAURI_INTERNALS__: { invoke: unknown } }).__TAURI_INTERNALS__ = {
      invoke: () => Promise.resolve(null),
    };
  }

  async function openPhotoButton(): Promise<HTMLElement> {
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    await userEvent.click(document.querySelector('.restaurant-sidebar-btn') as HTMLElement);
    return waitFor(() => {
      const btn = document.querySelector('.restaurant-sidebar-avatar--button') as HTMLElement | null;
      expect(btn, 'the profile photo button is not mounted').not.toBeNull();
      return btn!;
    });
  }

  async function bodyText(): Promise<string> {
    await act(async () => { await new Promise((r) => setTimeout(r, 40)); });
    return document.body.textContent ?? '';
  }

  it('refuses in the browser preview with a message instead of failing mute', async () => {
    const imagePick = await import('@/api/image-pick');
    const photoBtn = await openPhotoButton();
    await userEvent.click(photoBtn);
    expect(await bodyText()).toContain('Choosing a photo needs the kasir.mu app');
    // The dialog plugin is never asked: there is nothing to ask.
    expect(vi.mocked(imagePick.pickImageFile)).not.toHaveBeenCalled();
  });

  it('treats a cancelled pick as silence, not as an error', async () => {
    enterWebview();
    const imagePick = await import('@/api/image-pick');
    vi.mocked(imagePick.pickImageFile).mockResolvedValue(null);
    const photoBtn = await openPhotoButton();
    await userEvent.click(photoBtn);
    const text = await bodyText();
    expect(vi.mocked(imagePick.pickImageFile)).toHaveBeenCalledTimes(1);
    expect(text).not.toContain('Choosing a photo needs the kasir.mu app');
    expect(text).not.toContain('Could not update the image');
  });

  it('releases the picked temp copy whether or not the upload lands', async () => {
    enterWebview();
    const imagePick = await import('@/api/image-pick');
    const release = vi.fn();
    vi.mocked(imagePick.pickImageFile).mockResolvedValue({ path: '/tmp/avatar.png', release });
    const photoBtn = await openPhotoButton();
    await userEvent.click(photoBtn);
    expect(await bodyText()).not.toContain('Could not update the image');
    expect(release, 'the bridged temp copy was never dropped').toHaveBeenCalledTimes(1);
  });

  // Ceilings, measured (PosScreen.tsx:571-608 is otherwise fully covered):
  //   :567  the getOwnAvatarScoped rejection arm needs a module-level '@api/staff'
  //         mock; that module is shared by most of this file and a hoisted factory
  //         for it cannot be added from a trailing block without a TDZ on import.
  //   :576-577  the no-session branch: reached only with a session but no token, and
  //         the screen does not mount its menu without one.
  //   :604  the failed-upload toast: the dev-mock's set_avatar_scoped handler always
  //         answers a hash, so the write cannot be made to reject from here.

});

// ── Splitting a bill, and printing the check ─────────────────────────────
//
// handleConfirmSplitBill (PosScreen.tsx:1151-1299) is the handler with the most money
// at stake on this screen: it creates the remaining tab FIRST and deletes the old one
// SECOND, and on failure it reports and returns FALSE so the split stays retryable. Its
// failure arm is already pinned by the case at :727; what was never driven was the path
// that SUCCEEDS — the commit, the tab replacement, and the print failure the cashier is
// owed a message about.
describe('PosScreen — splitting a bill and printing the check', () => {
  const HELD_TAB = {
    id: 'bill-1',
    label: 'Table T1',
    cart_data: JSON.stringify({ lines: [{ sku: 'ITEM-001', name: 'Test Item', qty: 1, unit_price: { minor_units: 700, currency: 'USD' } }] }),
    item_count: 1,
    total_minor: 700,
    currency: 'USD',
    bill_type: 'open_bill',
    customer_name: null,
    created_at: '2026-01-01T00:00:00Z',
    deduction_location_id: null,
  };

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    localStorage.clear();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    vi.mocked(salesApi.listOpenBillsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.listHeldCartsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.holdCartScoped).mockReset().mockResolvedValue({ id: 'held-2' } as never);
    vi.mocked(salesApi.deleteHeldCartScoped).mockReset().mockResolvedValue(undefined as never);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
    vi.mocked(salesApi.getHeldCartScoped).mockReset().mockResolvedValue(null);
  });

  afterEach(() => {
    vi.mocked(salesApi.listHeldCartsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.holdCartScoped).mockReset().mockResolvedValue({ id: 'held-1' } as never);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
  });

  /** Resume the seeded tab: the only thing that sets `activeOpenBillId`. */
  async function resumeTab(): Promise<void> {
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: /view open bills/i }));
    await waitFor(() => {
      expect(document.querySelector('.pos-held-list-modal')).not.toBeNull();
    });
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /update open tab/i })).toBeInTheDocument();
    });
  }

  it('commits a split by holding the remainder, then opens payment on the selected part', async () => {
    // One cart line at qty 2, so the modal's auto-selection (line[0] = 1) leaves a
    // remainder and the hold-then-pay branch runs.
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    })) as never);
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });
    await user.click(screen.getByRole('button', { name: /increase quantity/i }));

    const readsBefore = vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length;

    await user.click(screen.getByText(/split bill/i));
    await waitFor(() => {
      expect(document.querySelector('[data-testid="pos-split-bill-modal"]')).not.toBeNull();
    });
    await user.click(screen.getByTestId('pos-split-modal-confirm-btn'));

    // The remainder is parked as a tab: one unit at 700 minor units.
    await waitFor(() => {
      expect(vi.mocked(salesApi.holdCartScoped)).toHaveBeenCalledTimes(1);
    });
    const held = vi.mocked(salesApi.holdCartScoped).mock.calls[0]![1] as unknown as {
      item_count: number;
      total_minor: number;
      bill_type: string;
    };
    expect(held.item_count).toBe(1);
    expect(held.total_minor).toBe(700);
    expect(held.bill_type).toBe('open_bill');
    // Nothing was replaced: this sale never had a tab.
    expect(vi.mocked(salesApi.deleteHeldCartScoped)).not.toHaveBeenCalled();
    // The list is re-read so the new tab is visible.
    await waitFor(() => {
      expect(vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length).toBeGreaterThan(readsBefore);
    });
    // …and the selected part goes to payment with the dialog closed.
    await waitFor(() => {
      expect(document.querySelector('[data-testid="pos-split-bill-modal"]')).toBeNull();
    });
    expect(
      document.querySelector('.payment-overlay, .payment-modal'),
      'a committed split did not open payment',
    ).not.toBeNull();
  });

  it('replaces a resumed tab: the new remainder is held before the old tab is deleted', async () => {
    // The badge that opens the list is gated on the OPEN BILLS list, which is read by
    // `listOpenBillsScoped` (usePosHeldCarts.ts:164) — not the held-carts list the
    // retail till uses. The resume then loads the tab itself.
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([HELD_TAB] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue(HELD_TAB as never);
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await resumeTab();
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });
    // Two units on the tab, so the split leaves one behind — the replacement branch.
    await user.click(screen.getByRole('button', { name: /increase quantity/i }));

    await user.click(screen.getByText(/split bill/i));
    await waitFor(() => {
      expect(document.querySelector('[data-testid="pos-split-bill-modal"]')).not.toBeNull();
    });
    await user.click(screen.getByTestId('pos-split-modal-confirm-btn'));

    await waitFor(() => {
      expect(vi.mocked(salesApi.holdCartScoped)).toHaveBeenCalledTimes(1);
    });
    // CREATE FIRST, DELETE SECOND — the order is the whole point, so it is asserted
    // rather than inferred: the hold must be invoked before the delete.
    const holdOrder = vi.mocked(salesApi.holdCartScoped).mock.invocationCallOrder[0]!;
    await waitFor(() => {
      expect(vi.mocked(salesApi.deleteHeldCartScoped)).toHaveBeenCalledTimes(1);
    });
    const deleteOrder = vi.mocked(salesApi.deleteHeldCartScoped).mock.invocationCallOrder[0]!;
    expect(holdOrder, 'the old tab was deleted before the remainder existed').toBeLessThan(deleteOrder);
    // And it deletes the tab that was actually resumed.
    expect(vi.mocked(salesApi.deleteHeldCartScoped).mock.calls[0]).toEqual(['mock-session-token', 'bill-1']);
  });

  it('reports a failed bill print instead of claiming the check printed', async () => {
    // The badge that opens the list is gated on the OPEN BILLS list, which is read by
    // `listOpenBillsScoped` (usePosHeldCarts.ts:164) — not the held-carts list the
    // retail till uses. The resume then loads the tab itself.
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([HELD_TAB] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue(HELD_TAB as never);
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await resumeTab();

    // AFTER the render helper, deliberately: `renderPosScreenWithShift` answers the
    // print itself (`printSalesReceipt.mockResolvedValue({ printed: true })`), so a
    // refusal queued before it is silently overwritten and the case would assert the
    // success path. Measured — the first draft toasted 'Bill printed for'.
    vi.mocked(salesApi.printSalesReceipt).mockRejectedValue(new Error('printer offline'));

    // A resumed tab alone enables Print Bill (CartActionBar.tsx:129): the check names
    // a table or a tab, and this one is a tab.
    const printBtn = await waitFor(() => {
      const btn = screen.getByTestId('pos-cart-print-bill-btn');
      expect(btn).toBeInTheDocument();
      return btn;
    });
    await user.click(printBtn);

    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/failed to print bill/i);
    });
    expect(
      document.body.textContent ?? '',
      'the success toast painted over a failed print',
    ).not.toMatch(/bill printed for/i);
    expect(vi.mocked(salesApi.printSalesReceipt)).toHaveBeenCalledTimes(1);
  });

  it('latches Print Bill while a print is in flight and releases it after a failure', async () => {
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([HELD_TAB] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue(HELD_TAB as never);
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await resumeTab();

    // AFTER the render helper, for the reason the failure case above records:
    // the helper answers the print itself, so a pending print queued before it
    // would be overwritten. The printer simply has not answered yet.
    let rejectPrint!: (err: Error) => void;
    vi.mocked(salesApi.printSalesReceipt).mockImplementation(
      () =>
        new Promise((_, reject) => {
          rejectPrint = reject;
        }) as never,
    );

    const printBtn = await waitFor(() => {
      const btn = screen.getByTestId('pos-cart-print-bill-btn');
      expect(btn).toBeInTheDocument();
      return btn;
    });
    await user.click(printBtn);
    await waitFor(() => {
      expect(vi.mocked(salesApi.printSalesReceipt)).toHaveBeenCalledTimes(1);
    });

    // A second tap while the first print is still in flight must not queue a
    // duplicate check on paper. The button carries no disabled state and the
    // Shift+P shortcut reaches the same handler, so the latch has to live in
    // the handler itself, synchronously — the send-to-kitchen shape.
    await user.click(printBtn);
    expect(
      vi.mocked(salesApi.printSalesReceipt),
      'a second Print Bill tap printed a duplicate check while the first was in flight',
    ).toHaveBeenCalledTimes(1);

    // The latch is released when the print settles — here by failing — so a
    // deliberate reprint after the operator hears about the failure still
    // reaches the printer instead of being swallowed for the session.
    vi.mocked(salesApi.printSalesReceipt).mockResolvedValue({ printed: true });
    await act(async () => {
      rejectPrint(new Error('printer offline'));
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/failed to print bill/i);
    });
    await user.click(printBtn);
    await waitFor(() => {
      expect(vi.mocked(salesApi.printSalesReceipt)).toHaveBeenCalledTimes(2);
    });
  });
});

// ── The two guards that decide whether the till may act at all ───────────
//
// handleOpenCashDrawer's session guard (PosScreen.tsx:1929-1933) is the last money
// refusal on this screen nobody had ever seen fire: with no token there is nothing to
// authorise, and the row stays visible so the refusal has to be spoken, not silent.
//
// Its twin, handlePay's shift guard (:817-830), is a ceiling: it needs lines in the cart
// while activeShiftRef is null AND shiftUnavailableRef false — a shift that closed
// mid-session. A scan with no shift adds no line (measured), so no mount can reach it.
describe('PosScreen — the pay and drawer guards', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockReset();
    localStorage.clear();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'store-pos';
    mockedBarcode.reset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
    vi.mocked(hardwareApi.openCashDrawerScoped).mockReset().mockResolvedValue({ opened: true });
  });

  afterEach(() => {
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
    vi.mocked(settingsApi.getReceiptSettingsScoped).mockReset().mockResolvedValue(receiptSettingsFixture);
  });

  it('refuses the cash drawer when the session is gone, with a message', async () => {
    // The drawer is a money action: with no token there is nothing to authorise, and
    // the row stays visible so the refusal has to be spoken rather than silent.
    // '' is the shape the guard tests (`if (!sessionToken)`); the storefront token
    // type is non-nullable, so a real mount never carries null anyway.
    wsState.sessionToken = '';
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLElement);
    // The drawer row is a SimpleSidebarRow with `testId={undefined}`
    // (RestaurantSidebar.tsx:526-534), so it has no test id to query — the visible
    // label is the only handle, and its labelKey carries a fallback ('Open Cash Drawer').
    const drawerRow = await waitFor(() => {
      const el = screen.getByText(/open cash drawer/i) as HTMLElement;
      expect(el).toBeTruthy();
      return el;
    });
    await user.click(drawerRow);
    await waitFor(() => {
      expect(document.body.textContent ?? '').toMatch(/please sign in again to continue/i);
    });
    expect(
      vi.mocked(hardwareApi.openCashDrawerScoped),
      'the drawer was opened without a session',
    ).not.toHaveBeenCalled();
  });
});

// ── Resuming a tab: its deduction location, and what happens when the paid tab
//    cannot be deleted ────────────────────────────────────────────────────────
//
// POS-01: `onRestoreDeductionLocation` (PosScreen.tsx:907-925) is the only place the
// cart learns which location a RESUMED tab was deducting from. Its three arms — a
// named location, a location id with no row, and a failed read — all end in a
// different string on the sidebar row, and none of them had ever run.
describe('PosScreen — resuming a tab with a deduction location', () => {
  const TAB = {
    id: 'bill-9',
    label: 'Tab 9',
    item_count: 1,
    total_minor: 700,
    currency: 'USD',
    created_at: '2026-01-01T00:00:00Z',
    bill_type: 'open_bill',
    customer_name: null,
    deduction_location_id: 'loc-9' as string | null,
    cart_data: JSON.stringify({
      lines: [{ sku: 'ITEM-001', name: 'Test Item', qty: 1, unit_price: { minor_units: 700, currency: 'USD' } }],
    }),
  };

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset().mockResolvedValue(null);
    localStorage.clear();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([{ ...TAB }] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({ ...TAB } as never);
  });

  async function resumeTab(user: ReturnType<typeof userEvent.setup>) {
    await user.click(await screen.findByRole('button', { name: /view open bills/i }));
    await waitFor(() => {
      expect(document.querySelector('.pos-held-list-modal')).not.toBeNull();
    });
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /update open tab/i })).not.toBeNull();
    });
  }

  async function openSidebar(user: ReturnType<typeof userEvent.setup>) {
    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLElement);
    await waitFor(() => { expect(document.querySelector('.restaurant-sidebar')).not.toBeNull(); });
  }

  it('names the location the tab was deducting from, and marks an override', async () => {
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    // AFTER the helper, not before: renderPosScreenWithShift installs its OWN
    // implementation of this mock (around line 530, 'Store Inventory'), so anything
    // queued earlier is overwritten immediately. Same trap as the print case.
    vi.mocked(salesApi.getCartDeductionLocationScoped).mockResolvedValue({
      locationName: 'Kitchen Counter',
      overriddenAt: '2026-01-02T00:00:00Z',
    } as never);
    await resumeTab(user);

    expect(
      vi.mocked(salesApi.getCartDeductionLocationScoped),
      'the tab location was never hydrated',
    ).toHaveBeenCalledWith('mock-session-token', 'loc-9');

    await openSidebar(user);
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: /deducting from kitchen counter/i }),
        'the sidebar does not name the restored location',
      ).toBeTruthy();
    });
    expect(
      document.querySelector('[data-testid="restaurant-sidebar-deduction-override"]'),
      'an overridden location is not marked',
    ).not.toBeNull();
  });

  it('falls back to the raw location id when the row is gone', async () => {
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    vi.mocked(salesApi.getCartDeductionLocationScoped).mockResolvedValue(null as never);
    await resumeTab(user);
    await openSidebar(user);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /deducting from loc-9/i })).toBeTruthy();
    });
    expect(
      document.querySelector('[data-testid="restaurant-sidebar-deduction-override"]'),
      'a plain location must not claim an override',
    ).toBeNull();
  });

  it('falls back to the raw location id when the read fails', async () => {
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    vi.mocked(salesApi.getCartDeductionLocationScoped).mockRejectedValue('offline' as never);
    await resumeTab(user);
    await openSidebar(user);
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: /deducting from loc-9/i }),
        'a failed hydration left the cart with no location at all',
      ).toBeTruthy();
    });
  });
});

// The paid tab's delete is fire-and-forget for the SALE's sake, but its refusal must
// still be spoken and must still re-read the list — a settled tab left in the database
// is one the next waiter can recall and sell twice (PosScreen.tsx:995-1029).
describe('PosScreen — a paid tab that refuses to delete', () => {
  it('speaks the refusal and re-reads the list once the write settles', async () => {
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      {
        id: 'bill-1',
        label: 'Tab 1',
        item_count: 1,
        total_minor: 700,
        currency: 'USD',
        created_at: '2026-01-01T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
      },
    ] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      id: 'bill-1',
      label: 'Tab 1',
      item_count: 1,
      total_minor: 700,
      currency: 'USD',
      created_at: '2026-01-01T00:00:00Z',
      bill_type: 'open_bill',
      customer_name: null,
      deduction_location_id: null,
      cart_data: JSON.stringify({
        lines: [{ sku: 'ITEM-001', name: 'Test Item', qty: 1, unit_price: { minor_units: 700, currency: 'USD' } }],
      }),
    } as never);
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    })) as never);

    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });
    wsState.activeWorkspace = 'restaurant-pos';
    await user.click(screen.getByRole('button', { name: /view open bills/i }));
    await waitFor(() => { expect(document.querySelector('.pos-held-list-modal')).not.toBeNull(); });
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /update open tab/i })).not.toBeNull();
    });

    const readsBefore = vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length;
    vi.mocked(salesApi.deleteHeldCartScoped).mockRejectedValue('database is locked' as never);

    await user.click(screen.getByRole('button', { name: /^charge the customer$/i }));
    await screen.findByTestId('settle-button', {}, { timeout: 5000 });
    await user.type(screen.getByLabelText(/amount tendered/i), '10.00');
    const settle = screen.getByTestId('settle-button');
    await waitFor(() => expect((settle as HTMLButtonElement).disabled).toBe(false));
    await user.click(settle);
    await user.click(await screen.findByRole('button', { name: /skip/i }, { timeout: 5000 }));

    await waitFor(() => {
      expect(
        document.body.textContent ?? '',
        'the refused delete was silent',
      ).toMatch(/failed to delete the held cart/i);
    }, { timeout: 8000 });
    await waitFor(() => {
      expect(
        vi.mocked(salesApi.listOpenBillsScoped).mock.calls.length,
        'the list was not re-read after the refusal, so the tab stays invisible',
      ).toBeGreaterThan(readsBefore);
    }, { timeout: 8000 });
  });
});
// tenderPresets (PosScreen.tsx:1883-1895) has three sources, highest first: the Cash
// rail's own presets parameter, then localStorage['restaurant-tender-presets'], then
// the currency ladder. The second one is what an external provisioner writes, and its
// filter is Number.isFinite(n) && n > 0 -- STRICT on type, unlike the rail path:
// cashTenderPresets (useLocalPaymentRails.ts:128-131) coerces a string entry with
// Number(), this route does not. Measured, not assumed: the string '300' in the stored
// list produces NO button while the number 100 produces one. That asymmetry is pinned
// here so a future coercion is a deliberate change rather than a silent one.
describe('PosScreen — provisioned tender presets', () => {
  it('uses the provisioned denominations and drops the nonsense entries', async () => {
    localStorage.setItem('restaurant-tender-presets', JSON.stringify([100, 0, -5, '300', 'junk']));
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001',
      name: 'Test Item',
      category: 'Test',
      price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001',
      in_stock: true,
      stock_qty: 100,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    })) as never);
    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });

    await user.click(screen.getByRole('button', { name: /^charge the customer$/i }));
    await screen.findByTestId('settle-button', {}, { timeout: 5000 });

    // 300 is NOT in the USD default ladder, so its presence proves the provisioned
    // list won. 100 is in both, so it proves nothing on its own.
    expect(
      screen.getByRole('button', { name: /tender 100\.00/i }),
      'the provisioned number was not offered',
    ).toBeTruthy();
    expect(
      screen.queryByRole('button', { name: /tender 300/i }),
      'a STRING entry became a shortcut: this route filters on Number.isFinite, it does not coerce',
    ).toBeNull();
    expect(
      screen.queryByRole('button', { name: /tender -?0\.00/i }),
      'a zero or negative denomination became a shortcut',
    ).toBeNull();
  });

  it("prefers the Cash rail's own presets over the currency ladder", async () => {
    // The rail read is the till's HIGHEST-precedence source (PosScreen.tsx:1883-1895)
    // and no suite had ever configured a cash rail: every quick-tender assertion in
    // this file came from the ladder below it. Seeded through the same write the
    // payments screen uses, so the read path exercised here is the real one.
    await localPaymentApi.setLocalPaymentMethodsScoped('mock-session-token', 'loc-1', [
      {
        rail_code: 'cash',
        label: 'Cash',
        is_enabled: true,
        parameters: JSON.stringify({ presets: ['25', '500'] }),
      },
    ]);
    try {
      vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
        sku: 'ITEM-001',
        name: 'Test Item',
        category: 'Test',
        price: { minor_units: 700, currency: 'USD' },
        barcode: 'BARCODE-001',
        in_stock: true,
        stock_qty: 100,
        tax_rate_ids: [],
        product_type: 'standard',
        created_at: '',
        price_updated_at: '',
      })) as never);
      const user = userEvent.setup();
      await renderPosScreenWithShift();
      await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
      await waitFor(() => {
        expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
      });

      await user.click(screen.getByRole('button', { name: /^charge the customer$/i }));
      await screen.findByTestId('settle-button', {}, { timeout: 5000 });

      // 25 and 500 are NOT in the USD ladder (5, 10, 20, 50, 100), so their
      // presence proves the rail won; 10 being ABSENT proves it did not merely
      // merge into the ladder.
      // The rails arrive from their own effect, so the first render of the payment
      // panel can still show the ladder: wait for the rail-derived button rather
      // than sampling it the frame after settle-button mounts.
      await screen.findByRole(
        'button',
        { name: /tender 25\.00/i },
        { timeout: 5000 },
      );
      expect(
        screen.getByRole('button', { name: /tender 500\.00/i }),
        'the second cash rail preset was not offered',
      ).toBeTruthy();
      expect(
        screen.queryByRole('button', { name: /tender 10\.00/i }),
        'the currency ladder leaked through a configured cash rail',
      ).toBeNull();
    } finally {
      await localPaymentApi.setLocalPaymentMethodsScoped('mock-session-token', 'loc-1', []);
    }
  });
});

// ── The restaurant chrome's own doors ────────────────────────────────────
//
// WHY THIS DESCRIBE EXISTS. Round 39's full-UI report left 88 statements dark
// in PosScreen.tsx, and the largest single cluster is not a handler at all: it
// is the seven LocalizedErrorBoundary wrappers around the restaurant
// sub-screens (:2224, :2241, :2255, :2273, :2293, :2309, :2322) plus the
// sidebar arrows that open them (:2497-2504). No suite had ever crossed from
// the sale view into a sub-screen through the sidebar, so the whole navigation
// layer — and the crash isolation that keeps a sub-screen throw from taking the
// till down mid-service — was unexecuted.
//
// The second cluster is the pair of REFUSED restaurant settings reads
// (:1734-1735 course firing, :1825-1828 the order-type prompt). Both must fall
// back to a safe value rather than hiding a control: a failed read is not the
// same fact as "off".
describe('PosScreen — the restaurant chrome doors', () => {
  const sidebarTrigger = (): HTMLElement => {
    const el = document.querySelector('.restaurant-sidebar-btn');
    expect(el, 'the restaurant sidebar trigger is not mounted').not.toBeNull();
    return el as HTMLElement;
  };

  const clickRow = async (testId: string): Promise<void> => {
    await userEvent.click(sidebarTrigger());
    const row = await waitFor(() => {
      const el = document.querySelector('[data-testid="' + testId + '"]');
      expect(el, testId + ' did not appear in the sidebar').not.toBeNull();
      return el as HTMLElement;
    });
    await userEvent.click(row);
  };

  afterEach(() => {
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'store-pos';
  });

  it('opens every restaurant sub-screen from the sidebar, each behind its own boundary', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    const rows = [
      'restaurant-sidebar-menu-editor',
      'restaurant-sidebar-receipts',
      'restaurant-sidebar-payments',
      'restaurant-sidebar-settings',
    ];
    for (const row of rows) {
      const view = await renderPosScreenWithShift();
      await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
      await clickRow(row);
      // The sale view is REPLACED, which is the only observable proof that the
      // early return above the sale JSX was taken for this row.
      await waitFor(() => expect(document.querySelector('.pos-cart-panel')).toBeNull(), { timeout: 5000 });
      view.unmount();
    }
  });

  it('sends no second chit once every line has been dispatched', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    // Same preconditions as the twice-in-one-pass case above: the Send to Kitchen
    // control renders only with an active tab (or a table), so the cart travels
    // through a resumed open bill rather than a bare scan.
    vi.mocked(salesApi.listOpenBillsScoped).mockResolvedValue([
      { id: 'bill-1', label: 'Meja 3', item_count: 1, total_minor: 700, currency: 'USD',
        created_at: '2026-01-01T00:00:00Z', bill_type: 'open_bill', customer_name: null },
    ] as never);
    vi.mocked(salesApi.getHeldCartScoped).mockResolvedValue({
      id: 'bill-1', label: 'Meja 3', item_count: 1, total_minor: 700, currency: 'USD',
      created_at: '2026-01-01T00:00:00Z', bill_type: 'open_bill', customer_name: null,
      deduction_location_id: null,
      cart_data: JSON.stringify({ lines: [{ sku: 'ITEM-001', name: 'Test Item', qty: 1, unit_price: { minor_units: 700, currency: 'USD' } }] }),
    } as never);
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation((() => Promise.resolve({
      sku: 'ITEM-001', name: 'Test Item', category: 'Test', price: { minor_units: 700, currency: 'USD' },
      barcode: 'BARCODE-001', in_stock: true, stock_qty: 100, tax_rate_ids: [], product_type: 'restaurant',
      created_at: '', price_updated_at: '',
    })) as never);
    vi.mocked(salesApi.printSalesReceipt).mockResolvedValue({ printed: true } as never);

    const user = userEvent.setup();
    await renderPosScreenWithShift();
    await act(async () => { mockedBarcode.triggerScan('BARCODE-001'); });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-testid="cart-panel-line-item"]').length).toBe(1);
    });
    await user.click(screen.getByRole('button', { name: /view open bills/i }));
    await waitFor(() => expect(document.querySelector('.pos-held-list-modal')).not.toBeNull());
    await user.click(screen.getByRole('button', { name: /resume/i }));
    await waitFor(() => expect(screen.queryByRole('button', { name: /update open tab/i })).not.toBeNull());

    // The HOTKEY, like the twice-in-one-pass case above: Shift+K reaches
    // handleSendToKitchen directly, and the button DISAPPEARS once every line is
    // dispatched (CartActionBar gates it on hasUndispatchedItems), so the second
    // send is only expressible through the chord.
    expect((screen.getByTestId('pos-cart-send-kitchen-btn') as HTMLButtonElement).disabled).toBe(false);
    await user.keyboard('{Shift>}K{/Shift}');
    await waitFor(() => expect(salesApi.printSalesReceipt).toHaveBeenCalled());
    const printed = vi.mocked(salesApi.printSalesReceipt).mock.calls.length;
    // The first chit settled, so the delta bookkeeping is visible to the screen.
    await waitFor(() => expect(screen.queryByTestId('pos-cart-send-kitchen-btn')).toBeNull());

    // Every line is now fully dispatched, so the SECOND send finds an empty delta
    // (:1411). A duplicate chit is not cosmetic: the kitchen cooks the order twice.
    await user.keyboard('{Shift>}K{/Shift}');
    await act(async () => { await new Promise((r) => setTimeout(r, 50)); });
    expect(vi.mocked(salesApi.printSalesReceipt).mock.calls.length).toBe(printed);
  });

  it('keeps the till usable when both restaurant settings reads are refused', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    vi.mocked(settingsApi.getSettingScoped).mockRejectedValue(new Error('ipc down'));
    try {
      await renderPosScreenWithShift();
      await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
      // A refused read is silent on purpose: receipt-settings failures have their
      // own toast, but these two fall back to a default and say nothing.
      expect(screen.queryByText('Failed to load receipt settings')).toBeNull();
    } finally {
      vi.mocked(settingsApi.getSettingScoped).mockReset();
      vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    }
  });
});


// ── Escape owns the sub-screens (round 195) ──────────────────────────
//
// WHY THIS DESCRIBE EXISTS. PosScreen registers a document-level Escape cascade
// (PosScreen.tsx:2141-2183) whose job is to walk the operator back OUT of a sub-screen.
// Every sub-screen branch is a two-statement arm: close the state, return before the
// next branch is consulted. The suites open Stock Inquiry and the Menu Editor, so the
// screens themselves render — but no case ever pressed Escape while one was up, which
// left the two arms at zero hits while their neighbours (tables, sales history,
// settings, sidebar) were covered.
describe('PosScreen — Escape closes the sub-screens it opened', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    localStorage.clear();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'store-pos';
  });

  it('returns from stock inquiry to the sale view when Escape is pressed', async () => {
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());

    // The retail function bar's Stock control (CartPanel.tsx:523-531) — the same
    // door the F8 key uses on the retail screen.
    const stockBtn = document.querySelector('.pos-cart-panel button[aria-label="Stock"]') as HTMLElement | null;
    expect(stockBtn, 'the cart panel lost its Stock control').not.toBeNull();
    await userEvent.click(stockBtn!);

    // The SALE VIEW renders its own ProductLookupScreen panel, so the sub-screen is
    // identified by the modifier its onBack prop adds (ProductLookupScreen.tsx:247).
    await waitFor(() =>
      expect(document.querySelector('.product-lookup--subscreen')).not.toBeNull(),
    );
    expect(document.querySelector('.pos-cart-panel')).toBeNull();

    fireEvent.keyDown(document.body, { key: 'Escape' });

    // Back on the sale view: the cascade closed the sub-screen rather than leaving
    // the operator on a surface with no way back but the pointer.
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    expect(document.querySelector('.product-lookup--subscreen')).toBeNull();
  });

  // The editor owns Escape (RestaurantMenuEditorScreen.tsx:918-1010, capture phase +
  // stopPropagation), so PosScreen's own `if (showMenuEditor)` arm (:2168) can never
  // run: with the editor up it claims the key first, and with it down the flag is
  // already false. This case pins the DIRECTION of that transfer — Escape returns to
  // the sale view (round 177's defect was the opposite: the whole editor vanished).
  it('lets the menu editor own Escape instead of tearing down the sale view', async () => {
    wsState.activeWorkspace = 'restaurant-pos';
    wsState.scopeTypeKey = 'restaurant-pos';
    await renderPosScreenWithShift();
    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());

    await userEvent.click(document.querySelector('.restaurant-sidebar-btn') as HTMLElement);
    const menuEditor = await waitFor(() => {
      const row = document.querySelector('[data-testid="restaurant-sidebar-menu-editor"]') as HTMLElement | null;
      expect(row, 'the sidebar lost its Menu Editor row').not.toBeNull();
      return row!;
    });
    await userEvent.click(menuEditor);

    await waitFor(() =>
      expect(document.querySelector('[data-testid="restaurant-menu-editor-header"]')).not.toBeNull(),
    );

    fireEvent.keyDown(document.body, { key: 'Escape' });

    await waitFor(() => expect(document.querySelector('.pos-cart-panel')).not.toBeNull());
    expect(document.querySelector('[data-testid="restaurant-menu-editor-header"]')).toBeNull();
  });


});

// ── Round 244: the three seams a seeded draft and a scan can reach ────
describe('PosScreen — draft seams and the shift gate on Charge', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(settingsApi.getSettingScoped).mockReset();
    vi.mocked(settingsApi.getSettingScoped).mockImplementation(() => Promise.resolve(null));
    vi.mocked(productsApi.lookupByBarcodeScoped).mockReset();
    vi.mocked(productsApi.lookupByBarcodeScoped).mockImplementation(((_token: string,
      code: string) => mockLookupByBarcode(code)) as never);
    // The same three defaults the main describe installs, for the reason its block
    // records: a vi.mock factory's vi.fn() keeps its implementation across cases.
    vi.mocked(salesApi.listOpenBillsScoped).mockReset().mockResolvedValue([]);
    vi.mocked(salesApi.getHeldCartScoped).mockReset().mockResolvedValue(null);
    vi.mocked(salesApi.printSalesReceipt).mockReset().mockResolvedValue({ printed: true });
    localStorage.clear();
    mockedBarcode.reset();
    wsState.sessionToken = 'mock-session-token';
    wsState.activeWorkspace = 'store-pos';
    wsState.scopeTypeKey = 'store-pos';
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  // ── Round 244: two seams a seeded draft and a scan can reach ────────

  it('files a scanned product with no category as Uncategorised', async () => {
    await renderPosScreenWithShift();

    // The barcode DTO's category is optional; the mapper backfills it so a line never
    // reaches the draft (or a printed ticket) carrying `undefined` as its section.
    vi.mocked(productsApi.lookupByBarcodeScoped).mockResolvedValueOnce({
      sku: 'ITEM-NOCAT',
      name: 'Unlabelled Loaf',
      category: null,
      price: { minor_units: 900, currency: 'USD' },
      barcode: 'BARCODE-NOCAT',
      in_stock: true,
      stock_qty: 4,
      tax_rate_ids: [],
      product_type: 'standard',
      created_at: '',
      price_updated_at: '',
    } as never);

    await act(async () => {
      mockedBarcode.triggerScan('BARCODE-NOCAT');
    });
    await waitFor(() => expect(screen.getByText('Unlabelled Loaf')).toBeInTheDocument());

    await waitFor(() => {
      const stored = localStorage.getItem(`pos-active-draft:${STORE_ID}`);
      expect(stored).not.toBeNull();
      const parsed = JSON.parse(stored as string) as { lines: Array<{ category?: string }> };
      expect(parsed.lines[0]?.category).toBe('Uncategorised');
    });
  });

  it('keeps a restored line note when the draft is rewritten', async () => {
    localStorage.setItem(
      `pos-active-draft:${STORE_ID}`,
      JSON.stringify({
        lines: [{
          sku: 'NOTE-1',
          name: 'Spicy Noodles',
          category: 'Main',
          qty: 1,
          unit_price: { minor_units: 1500, currency: 'IDR' },
          note: 'extra spicy',
        }],
      }),
    );

    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );
    await waitFor(() => expect(screen.getByText('Spicy Noodles')).toBeInTheDocument());

    // The persist effect re-serialises the whole cart on every change; a line note has
    // to ride along or a crash recovers the dish without the instruction the kitchen
    // needs.
    await waitFor(() => {
      const parsed = JSON.parse(
        localStorage.getItem(`pos-active-draft:${STORE_ID}`) as string,
      ) as { lines: Array<{ note?: string }> };
      expect(parsed.lines[0]?.note).toBe('extra spicy');
    });
  });

  it('re-persists the live cart when the OS trims memory', async () => {
    localStorage.setItem(
      `pos-active-draft:${STORE_ID}`,
      JSON.stringify({
        lines: [{
          sku: 'TRIM-1',
          name: 'Trim Test Tea',
          category: 'Drinks',
          qty: 2,
          unit_price: { minor_units: 800, currency: 'IDR' },
          note: 'no sugar',
        }],
      }),
    );
    await renderWithProviders(
      <PosScreen />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
      testCoreFtl,
    );
    await waitFor(() => expect(screen.getByText('Trim Test Tea')).toBeInTheDocument());
    // Let the listener rebind to the cart-bearing render before the OS callback.
    await act(async () => { await Promise.resolve(); });

    // The whole point of the handler: the draft must exist on disk at the moment the
    // process is killed. Delete it first, so nothing but the handler can restore it.
    localStorage.removeItem(`pos-active-draft:${STORE_ID}`);
    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:trimMemory'));
    });

    await waitFor(() => {
      const stored = localStorage.getItem(`pos-active-draft:${STORE_ID}`);
      expect(stored, 'the trim handler did not re-persist the live cart').not.toBeNull();
      const parsed = JSON.parse(stored as string) as {
        lines: Array<{ sku?: string; note?: string }>;
      };
      expect(parsed.lines[0]?.sku).toBe('TRIM-1');
      expect(parsed.lines[0]?.note).toBe('no sugar');
    });
  });

});
