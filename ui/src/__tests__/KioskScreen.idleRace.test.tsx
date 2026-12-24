/**
 * KioskScreen — the idle timeout races the sale it is supposed to discard.
 *
 * THE DEFECT UNDER TEST
 * ---------------------
 * `endSession()` (ui/src/features/kiosk/KioskScreen.tsx:70-78) is documented at
 * :66-68 as "Return the kiosk to the attract screen, DISCARDING any abandoned
 * order." It resets cart/checkout/success/table/modifier state — and that is
 * ALL it resets. There is no cancellation flag, no AbortController, no
 * "generation" token anywhere in the file (grep `cancelled`/`aborted` returns
 * nothing), even though the codebase's own idiom for exactly this exists at
 * ui/src/features/sales/PaymentModal.tsx:735 (`let cancelled = false;`) and
 * :753 (`return () => { cancelled = true; };`).
 *
 * `processOrder()` (:201-291) is an await chain — `startSaleScoped` → one
 * `addLineScoped` per cart line → `completeSaleScoped` → optional table
 * assignment → `createKdsOrderFromSaleScoped` → `setOrderSuccess(...)`. Once
 * the customer taps Pay, nothing can stop it. So:
 *
 *   1. Customer taps Pay at the counter. `startSaleScoped` is in flight.
 *   2. The customer walks away; 60 s of no touches fire `IDLE_TIMEOUT_MS`.
 *   3. `endSession()` runs: cart emptied, checkout closed, attract screen up.
 *      The in-flight IPC chain is NOT cancelled.
 *   4. Every remaining IPC still lands: `completeSaleScoped` records the sale,
 *      inventory is decremented, a KDS ticket is created, a receipt number is
 *      issued — for a customer who left before paying.
 *
 * That is the documented "DISCARDING any abandoned order" contract, violated.
 *
 * THE TEST SHAPE
 * --------------
 * `startSaleScoped` is the first awaited call in the chain, so making it a
 * deferred promise freezes `processOrder` between "the Pay button fired" and
 * "the sale is recorded". The 60 s idle timeout is then advanced across that
 * frozen window, and only afterwards is the deferred released. `completeSaleScoped`
 * must never be reached — if it is, the abandoned order became a real sale.
 *
 * FAKE TIMERS FROM THE START, `fireEvent` THROUGHOUT: the mount effect (:96-100)
 * and every `resetIdle()` install their timer with whatever `setTimeout` is
 * current at that moment. Enabling fake timers after the clicks leaves a real
 * timer pending and `advanceTimersByTime` has nothing of its own to fire.
 */

import { describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { fireEvent, screen } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import kioskFtl from '@/locales/kiosk.ftl?raw';

// ── Mock setup copied verbatim from KioskScreen.test.tsx ──────────────────
const {
  mockListProducts,
  mockListCategories,
  mockStartSaleScoped,
  mockAddLineScoped,
  mockCompleteSaleScoped,
  mockListTablesScoped,
  mockCreateTableScoped,
  mockAssignTableOrderScoped,
  mockCreateKdsOrderFromSaleScoped,
} = vi.hoisted(() => ({
  mockListProducts: vi.fn(),
  mockListCategories: vi.fn(),
  mockStartSaleScoped: vi.fn().mockResolvedValue({ cartId: 'cart-123' }),
  mockAddLineScoped: vi.fn().mockResolvedValue({ lineId: 'line-1' }),
  mockCompleteSaleScoped: vi.fn().mockResolvedValue({
    saleId: 'sale-kiosk-99',
    receiptNumber: 'RCP-KIOSK-001',
    lineCount: 1,
    total: { minor_units: 15000, currency: 'IDR' },
  }),
  mockListTablesScoped: vi.fn().mockResolvedValue([{ id: 'tbl-1', name: 'Table 4', capacity: 4, active: true }]),
  mockCreateTableScoped: vi.fn().mockResolvedValue({ id: 'tbl-created', name: 'Table 9', capacity: 4, active: true }),
  mockAssignTableOrderScoped: vi.fn().mockResolvedValue({}),
  mockCreateKdsOrderFromSaleScoped: vi.fn().mockResolvedValue([]),
}));

vi.mock('@/api/products', () => ({
  listProducts: () => mockListProducts(),
  listProductsScoped: () => mockListProducts(),
  listCategories: () => mockListCategories(),
  listCategoriesScoped: () => mockListCategories(),
}));

vi.mock('@/api/sales', () => ({
  startSaleScoped: (...args: unknown[]) => mockStartSaleScoped(...args),
  addLineScoped: (...args: unknown[]) => mockAddLineScoped(...args),
  completeSaleScoped: (...args: unknown[]) => mockCompleteSaleScoped(...args),
  // KIOSK-PRE-TAX-TOTAL-01: the kiosk now prices its cart through the
  // lines-based preview before naming a payable. These fixtures have no tax
  // configured, so the preview echoes the line sum and every total these cases
  // already asserted stays the same.
  previewPromotedTotalFromLinesScoped: (
    _token: unknown,
    args: { lines: Array<{ unitPriceMinor: number; qty: number }> },
  ) => {
    const sum = args.lines.reduce((s, l) => s + l.unitPriceMinor * l.qty, 0);
    return Promise.resolve({ baseTotalMinor: sum, totalMinor: sum, discounts: [] });
  },
}));

vi.mock('@/api/tables', () => ({
  listTablesScoped: (...args: unknown[]) => mockListTablesScoped(...args),
  createTableScoped: (...args: unknown[]) => mockCreateTableScoped(...args),
  assignTableOrderScoped: (...args: unknown[]) => mockAssignTableOrderScoped(...args),
}));

vi.mock('@/api/kds', () => ({
  createKdsOrderFromSaleScoped: (...args: unknown[]) => mockCreateKdsOrderFromSaleScoped(...args),
}));

// Kiosk renders prices/totals via the store default currency (IDR fixtures).
vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

import KioskScreen from '@/features/kiosk/KioskScreen';

// KioskScreen uses useToast — must wrap in ToastProvider via renderWithProviders.
const renderKiosk = (ftl: string) => renderWithProviders(<KioskScreen />, ftl);

const sampleProducts = [
  { sku: 'SKU-001', name: 'Indomie Goreng', category: 'cat-food', price: { minor_units: 3500, currency: 'IDR' }, barcode: '8991002100110', in_stock: true, stock_qty: 100, tax_rate_ids: [], created_at: '', price_updated_at: '' },
  { sku: 'SKU-002', name: 'Teh Botol Sosro', category: 'cat-drink', price: { minor_units: 5000, currency: 'IDR' }, barcode: '8991002100220', in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: '', price_updated_at: '' },
];

const sampleCategories = [
  { id: 'cat-food', name: 'Makanan', colour: '#e74c3c' },
  { id: 'cat-drink', name: 'Minuman', colour: '#3498db' },
];

/** Drain the promise queues without touching the (possibly faked) clock. */
const flushMicrotasks = async (ticks = 24) => {
  await act(async () => {
    for (let i = 0; i < ticks; i += 1) {
      await Promise.resolve();
    }
  });
};

describe('KioskScreen — idle timeout vs. in-flight sale', () => {
  // ── Harness sanity: this must be GREEN, so a failure below is the defect ──
  // Proves the mock setup, the FTL bundle, and the fireEvent clicks all work
  // before the race test depends on them.
  it('SANITY: loads the menu, adds a product to the cart and reaches the Pay button', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);

    await renderKiosk(kioskFtl);
    await flushMicrotasks();

    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    fireEvent.click(screen.getByText('Indomie Goreng'));
    await flushMicrotasks();

    fireEvent.click(screen.getByText('Checkout'));
    await flushMicrotasks();

    expect(screen.getByText('Pay')).toBeInTheDocument();
  });

  // ── THE RED CASE ───────────────────────────────────────────────────────
  it('does not complete a sale whose order was abandoned at the attract screen', async () => {
    vi.useFakeTimers();
    try {
      mockListProducts.mockResolvedValue(sampleProducts);
      mockListCategories.mockResolvedValue(sampleCategories);

      // The FIRST awaited IPC in processOrder never resolves until released.
      let releaseStartSale!: (value: { cartId: string }) => void;
      const startSaleDeferred = new Promise<{ cartId: string }>((resolve) => {
        releaseStartSale = resolve;
      });
      mockStartSaleScoped.mockReturnValue(startSaleDeferred);

      await renderKiosk(kioskFtl);
      await flushMicrotasks();

      // Customer builds an order and opens the checkout.
      fireEvent.click(screen.getByText('Indomie Goreng'));
      await flushMicrotasks();
      fireEvent.click(screen.getByText('Checkout'));
      await flushMicrotasks();
      expect(screen.getByText('Pay')).toBeInTheDocument();

      // Customer taps Pay. processOrder is now frozen on startSaleScoped.
      fireEvent.click(screen.getByText('Pay'));
      await flushMicrotasks();

      // The sale is genuinely IN FLIGHT — not disabled, not empty-cart.
      expect(mockStartSaleScoped).toHaveBeenCalledTimes(1);
      expect(mockCompleteSaleScoped).not.toHaveBeenCalled();

      // Customer walks away. 60 s of no touches fire the idle timeout
      // mid-flight, so endSession() resets the kiosk to the attract screen.
      await act(async () => {
        vi.advanceTimersByTime(60_000);
      });
      expect(
        screen.getByText('Tap to start'),
        'the kiosk must idle out while the sale is still in flight',
      ).toBeInTheDocument();
      expect(mockCompleteSaleScoped).not.toHaveBeenCalled();

      // The IPC chain now completes on a session that no longer exists.
      await act(async () => {
        releaseStartSale({ cartId: 'cart-idle-race' });
        for (let i = 0; i < 24; i += 1) {
          await Promise.resolve();
        }
      });

      // THE DEFECT: the abandoned order still became a completed, recorded sale.
      expect(
        mockCompleteSaleScoped,
        'the idle timeout discarded the cart on screen but NOT the sale: '
        + 'completeSaleScoped ran after the kiosk had already returned to the '
        + 'attract screen, so inventory was decremented, a KDS ticket was '
        + 'created and a receipt number was issued for a customer who walked away',
      ).not.toHaveBeenCalled();
    } finally {
      // IN A `finally`, so a failure cannot leave fake timers installed.
      vi.useRealTimers();
    }
  });
});