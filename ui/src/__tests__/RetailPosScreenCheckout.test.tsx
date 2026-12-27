// ── RetailPosScreen checkout + navigation tests ───────────────────
//
// Covers: payment modal, full checkout flow with cash payment, F6
// Sales History, F8 Stock Inquiry. These tests involve heavier
// component loading (PaymentModal) and are the most time-consuming.
// Split from RetailPosScreen.test.tsx to enable parallel execution. 8 tests.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import { createUsePosStateMock } from '@/__tests__/test-utils/mocks/usePosState';
import { mockedBarcode } from '@/__tests__/test-utils/mocks/barcodeScanner';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import RetailPosScreen from '@/features/retail/RetailPosScreen';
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
    getActiveShift: vi.fn(() => Promise.reject(new Error('no shift'))),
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

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { createWorkspaceContextMock } = await import('@/__tests__/test-utils/mocks/contexts');
  return createWorkspaceContextMock();
});

const catFtl = `
  category-cat-food = Makanan
  category-cat-drink = Minuman
`;

// ── Tests ─────────────────────────────────────────────────────────

describe('RetailPosScreen — checkout & navigation', () => {
  beforeEach(async () => {
    mockedBarcode.reset();
    const sp = await import('@/features/sales/usePosState');
    vi.mocked(sp.usePosState).mockReset();
    vi.mocked(sp.usePosState).mockReturnValue(createUsePosStateMock());
  });

  // ── Payment modal ────────────────────────────────────────────

  it('opens payment modal when Pay is clicked with items and active shift', async () => {
    const posState = await import('@/features/sales/usePosState');
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce({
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
    const payBtn = await screen.findByRole('button', { name: /^pay$/i });
    await userEvent.click(payBtn);
    await waitFor(() => expect(screen.getByText(/Payment/)).toBeInTheDocument());
  });

  // ── Round 188: the swipe door, and a hold with no figure to park ─────────
  it('opens payment from a cart swipe only when a shift is on and the cart has a total', async () => {
    const posState = await import('@/features/sales/usePosState');
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    // No shift on this till: the read answers null, which is the gate the swipe shares
    // with F1 (RetailPosScreen.tsx:1592).
    const shiftsApi0 = await import('@/api/shifts');
    vi.mocked(shiftsApi0.getActiveShiftScoped).mockResolvedValue(null);
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());

    const swipeLeft = async () => {
      const cart = document.querySelector('.retail-cart') as HTMLElement;
      fireEvent.touchStart(cart, { touches: [{ clientX: 320, clientY: 120 }] });
      fireEvent.touchEnd(cart, { changedTouches: [{ clientX: 120, clientY: 120 }] });
      await act(async () => { await Promise.resolve(); });
    };

    // No shift on the till: the tablet swipe must not open a tender surface
    // (RetailPosScreen.tsx:1592), exactly like the F1 handler refuses without one.
    await swipeLeft();
    // The payment screen REPLACES the sale view, so the cart panel is the marker.
    expect(document.querySelector('.retail-cart')).not.toBeNull();
    cleanup();

    // A shift, and a cart with a total: the same gesture now opens payment (:1594).
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValue({
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: '2026-07-05T08:00:00Z', closedAt: null,
      openingBalanceMinor: 100000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: '2026-07-05T08:00:00Z', updatedAt: '2026-07-05T08:00:00Z',
    });
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await swipeLeft();
    await waitFor(() => expect(document.querySelector('.retail-cart')).toBeNull());
  });

  it('does not park a hold whose cart has no figure to park', async () => {
    const posState = await import('@/features/sales/usePosState');
    // A line exists, so F4 takes the HOLD branch; but the cart quotes no subtotal,
    // so the parked total would be a lie and the handler refuses (:1635).
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 0, currency: 'IDR' } }],
      total: null as never,
      subtotal: null as never,
    }));
    const salesApi = await import('@/api/sales');
    const hold = salesApi.holdCartScoped as unknown as ReturnType<typeof vi.fn>;
    hold.mockClear();
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());

    fireEvent.keyDown(document.body, { key: 'F4' });
    await act(async () => { await Promise.resolve(); });
    expect(hold, 'a hold was parked from a cart with no subtotal').not.toHaveBeenCalled();
  });

  // ── Round 181: the tender presets a cashier's own shelf carries ───────────
  it('fills the quick-tender row from the presets stored on this terminal', async () => {
    // The memo parses this key on mount; the shared test environment clears
    // localStorage between files, so no other suite can leak it in.
    localStorage.setItem('retail-tender-presets', JSON.stringify([50000, 100000, 0]));
    const posState = await import('@/features/sales/usePosState');
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: '', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
    }));
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce({
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: '2026-07-05T08:00:00Z', closedAt: null,
      openingBalanceMinor: 100000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: '2026-07-05T08:00:00Z', updatedAt: '2026-07-05T08:00:00Z',
    });

    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await userEvent.click(await screen.findByRole('button', { name: /^pay$/i }));
    await waitFor(() => expect(screen.getByText(/^Complete$/)).toBeInTheDocument());

    const quick = Array.from(document.querySelectorAll('.payment-quick-btn')).map((b) => b.textContent ?? '');
    // Exact + the two positive presets. The stored 0 is filtered out by the memo,
    // which is the arm this case exists to drive.
    expect(quick).toHaveLength(3);
    expect(quick.some((t) => /50\.000/.test(t))).toBe(true);
    expect(quick.some((t) => /100\.000/.test(t))).toBe(true);
    localStorage.removeItem('retail-tender-presets');
  });

  it('completes full checkout flow with cash payment: add items → pay → tender → complete sale', async () => {
    const posState = await import('@/features/sales/usePosState');
    const addProduct = vi.fn();
    const resetCart = vi.fn();
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: 'cat-food', qty: 1, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 3500, currency: 'IDR' },
      subtotal: { minor_units: 3500, currency: 'IDR' },
      addProduct, resetCart,
    }));
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce({
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: '2026-07-06T08:00:00Z', closedAt: null,
      openingBalanceMinor: 100000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: '2026-07-06T08:00:00Z', updatedAt: '2026-07-06T08:00:00Z',
    });
    const salesApi = await import('@/api/sales');
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    const payBtn = await screen.findByRole('button', { name: /^pay$/i });
    await userEvent.click(payBtn);
    await waitFor(() => expect(screen.getByText(/^Complete$/)).toBeInTheDocument());
    const exactBtn = Array.from(document.querySelectorAll('.payment-quick-btn')).find(
      (btn) => btn.textContent?.includes('Exact'),
    )!;
    await userEvent.click(exactBtn);
    await waitFor(() => expect(screen.getByText(/Change/)).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^Complete$/i }));
    // ReceiptPreview shows after sale completes — verify it rendered
    await waitFor(() => expect(screen.getByText('Print Receipt')).toBeInTheDocument(), { timeout: 5000 });
    await userEvent.click(screen.getByText('Print Receipt'));
    // LOWERCASE, and load-bearing: the `sales.payment_method` CHECK constraint accepts
    // only the lowercase enum, which is why `bbc530642` lowercased the stored value
    // (it was `method.toUpperCase()` before). That commit changed production and left
    // this assertion on the old spelling, so this test was RED at HEAD — not from the
    // receipt-label fix that happened to be running when it surfaced. The printed
    // tender is a SEPARATE value (`methodLabel`) and is still human-readable; see the
    // case in PaymentModalSaleFlow.test.tsx that pins the two apart.
    expect(salesApi.completeSaleScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({ paymentMethod: 'cash', tenderedMinor: 3500 }),
    );
    expect(salesApi.printSalesReceipt).toHaveBeenCalled();
  });

  // ── F6 Sales History shortcut ─────────────────────────────────

  it('opens SalesHistoryScreen when F6 is pressed', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{F6}');
    await waitFor(() => expect(screen.getByTestId('sales-history-screen')).toBeInTheDocument());
    expect(screen.getByText('Sales History')).toBeInTheDocument();
  });

  it('opens SalesHistoryScreen when the F6 button is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /F6/i }));
    await waitFor(() => expect(screen.getByTestId('sales-history-screen')).toBeInTheDocument());
  });

  it('dismisses SalesHistoryScreen when the back button is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{F6}');
    await waitFor(() => expect(screen.getByTestId('sales-history-screen')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /back/i }));
    await waitFor(() => expect(screen.queryByTestId('sales-history-screen')).not.toBeInTheDocument());
    expect(screen.getByText('F1')).toBeInTheDocument();
  });

  // ── F8 Stock Inquiry shortcut ─────────────────────────────────

  it('opens ProductLookupScreen when F8 is pressed', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{F8}');
    await waitFor(() => expect(screen.getByTestId('stock-inquiry-screen')).toBeInTheDocument());
    expect(screen.getByText('Stock Inquiry')).toBeInTheDocument();
  });

  it('opens ProductLookupScreen when the F8 button is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /F8/i }));
    await waitFor(() => expect(screen.getByTestId('stock-inquiry-screen')).toBeInTheDocument());
  });

  it('dismisses ProductLookupScreen when the back button is clicked', async () => {
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    await waitFor(() => expect(screen.getByText('F1')).toBeInTheDocument());
    await userEvent.keyboard('{F8}');
    await waitFor(() => expect(screen.getByTestId('stock-inquiry-screen')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /back/i }));
    await waitFor(() => expect(screen.queryByTestId('stock-inquiry-screen')).not.toBeInTheDocument());
    expect(screen.getByText('F1')).toBeInTheDocument();
  });

  // ── Discount flow ──────────────────────────────────────────────

  it('completes checkout with a percentage discount applied', async () => {
    const posState = await import('@/features/sales/usePosState');
    const addProduct = vi.fn();
    const resetCart = vi.fn();
    vi.mocked(posState.usePosState).mockReturnValue(createUsePosStateMock({
      lines: [{ id: 'line-1' as LineId, sku: 'SKU-001' as Sku, name: 'Indomie Goreng', category: 'cat-food', qty: 2, unit_price: { minor_units: 3500, currency: 'IDR' } }],
      total: { minor_units: 6300, currency: 'IDR' },
      subtotal: { minor_units: 7000, currency: 'IDR' },
      discountPercent: 10,
      discountLabel: 'Staff meal',
      discountAmount: { minor_units: 700, currency: 'IDR' },
      addProduct, resetCart,
    }));
    const shiftsApi = await import('@/api/shifts');
    vi.mocked(shiftsApi.getActiveShiftScoped).mockResolvedValueOnce({
      id: 'shift-1', userId: 'user-1', terminalId: null,
      openedAt: '2026-07-06T08:00:00Z', closedAt: null,
      openingBalanceMinor: 100000, closingBalanceMinor: null,
      expectedCashMinor: null, cashDifferenceMinor: null,
      totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
      totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
      totalPayoutsMinor: 0, notes: '', status: 'open',
      createdAt: '2026-07-06T08:00:00Z', updatedAt: '2026-07-06T08:00:00Z',
    });
    await renderWithProviders(<RetailPosScreen />, salesFtl, productsFtl, tablesFtl, catFtl);
    const payBtn = await screen.findByRole('button', { name: /^pay$/i });
    await userEvent.click(payBtn);
    await waitFor(() => expect(screen.getByText(/^Complete$/)).toBeInTheDocument());
    // Click Rp10.000 quick-tender button (over-tender by 6500)
    const tenKBtn = Array.from(document.querySelectorAll('.payment-quick-btn')).find(
      (btn) => btn.textContent?.includes('10.000'),
    )!;
    await userEvent.click(tenKBtn);
    // Change is rendered by a useEffect after the tender state updates, so
    // wait for it rather than asserting synchronously — this avoids a known
    // cross-file flake when retail+theme tests share a vitest worker.
    await waitFor(() => expect(screen.getByText(/Change/)).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^Complete$/i }));
    // ReceiptPreview shows after sale completes — verify it rendered
    await waitFor(() => expect(screen.getByText('Print Receipt')).toBeInTheDocument(), { timeout: 5000 });
    await userEvent.click(screen.getByText('Print Receipt'));
  });
});
