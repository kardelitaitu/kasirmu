import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import kioskFtl from '@/locales/kiosk.ftl?raw';

// ── KIOSK-PRE-TAX-TOTAL-01 ────────────────────────────────────────────────
//
// The kiosk totalled its own cart lines and asked the customer to pay that
// number. The sale it completes is priced by the backend, which adds the
// store's tax (crates/kasirmu-bridge/src/pos/checkout.rs:667 ->
// compute_sale_tax_for_location). On a taxed store the screen therefore named a
// figure the sale never records, and the QRIS prompt asked for (and matched bank
// notifications against) an amount short by the tax.
//
// The POS already keeps the two apart: ui/src/features/sales/components/
// CartFooterTotals.tsx:342 prints tax as its OWN row, so the total under it can
// never be the pre-tax sum. These cases hold the kiosk to the same contract.
const mocks = vi.hoisted(() => ({
  listProductsScoped: vi.fn(),
  listCategoriesScoped: vi.fn(),
  startSaleScoped: vi.fn().mockResolvedValue({ cartId: 'cart-kiosk-1' }),
  addLineScoped: vi.fn().mockResolvedValue({ lineId: 'line-1' }),
  completeSaleScoped: vi.fn(),
  previewPromotedTotalFromLinesScoped: vi.fn(),
  listTablesScoped: vi.fn().mockResolvedValue([]),
  createTableScoped: vi.fn(),
  assignTableOrderScoped: vi.fn().mockResolvedValue({}),
  createKdsOrderFromSaleScoped: vi.fn().mockResolvedValue([]),
}));

vi.mock('@/api/products', () => ({
  listProducts: () => mocks.listProductsScoped(),
  listProductsScoped: () => mocks.listProductsScoped(),
  listCategories: () => mocks.listCategoriesScoped(),
  listCategoriesScoped: () => mocks.listCategoriesScoped(),
}));

vi.mock('@/api/sales', () => ({
  startSaleScoped: (...args: unknown[]) => mocks.startSaleScoped(...args),
  addLineScoped: (...args: unknown[]) => mocks.addLineScoped(...args),
  completeSaleScoped: (...args: unknown[]) => mocks.completeSaleScoped(...args),
  previewPromotedTotalFromLinesScoped: (...args: unknown[]) =>
    mocks.previewPromotedTotalFromLinesScoped(...args),
}));

vi.mock('@/api/tables', () => ({
  listTablesScoped: (...args: unknown[]) => mocks.listTablesScoped(...args),
  createTableScoped: (...args: unknown[]) => mocks.createTableScoped(...args),
  assignTableOrderScoped: (...args: unknown[]) => mocks.assignTableOrderScoped(...args),
}));

vi.mock('@/api/kds', () => ({
  createKdsOrderFromSaleScoped: (...args: unknown[]) => mocks.createKdsOrderFromSaleScoped(...args),
}));

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

import KioskScreen from '@/features/kiosk/KioskScreen';

const product = {
  sku: 'SKU-TAX-1',
  name: 'Nasi Goreng Spesial',
  category: 'cat-food',
  price: { minor_units: 15000, currency: 'IDR' },
  barcode: null,
  in_stock: true,
  stock_qty: 20,
  tax_rate_ids: ['ppn'],
  created_at: '',
  price_updated_at: '',
};

const category = { id: 'cat-food', name: 'Makanan', colour: '#e74c3c' };

/** The rendered text of the money row whose label is `label`. */
function rowFor(label: string): string {
  const node = screen.getByText(label);
  return node.parentElement?.textContent ?? '';
}

/** Open the kiosk, put one line in the cart, and reach the checkout screen. */
async function seedCart(): Promise<void> {
  await renderWithProviders(<KioskScreen />, kioskFtl);
  await waitFor(() => expect(screen.getByText('Nasi Goreng Spesial')).toBeInTheDocument());
  await userEvent.click(screen.getByText('Nasi Goreng Spesial'));
  await userEvent.click(screen.getByText('Checkout'));
  await waitFor(() => expect(screen.getByText('Pay')).toBeInTheDocument());
}

describe('KioskScreen — the amount it asks the customer to pay', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listProductsScoped.mockResolvedValue([product]);
    mocks.listCategoriesScoped.mockResolvedValue([category]);
    mocks.startSaleScoped.mockResolvedValue({ cartId: 'cart-kiosk-1' });
    mocks.addLineScoped.mockResolvedValue({ lineId: 'line-1' });
    mocks.listTablesScoped.mockResolvedValue([]);
    mocks.assignTableOrderScoped.mockResolvedValue({});
    mocks.createKdsOrderFromSaleScoped.mockResolvedValue([]);
    // The store charges 10% tax: 15000 of goods are 16500 payable. This is the
    // figure complete_sale records, and the one the customer must be shown.
    mocks.previewPromotedTotalFromLinesScoped.mockResolvedValue({
      baseTotalMinor: 16500,
      totalMinor: 16500,
      discounts: [],
    });
    mocks.completeSaleScoped.mockResolvedValue({
      saleId: 'sale-tax-1',
      receiptNumber: 'RCP-TAX-1',
      lineCount: 1,
      total: { minor_units: 16500, currency: 'IDR' },
    });
  });

  it('totals the payable the backend will record, not the raw line sum', async () => {
    await seedCart();

    await waitFor(() => {
      expect(rowFor('Total')).toContain('Rp 16.500');
    });
    // The line row still shows the shelf price; the TOTAL row must not.
    expect(rowFor('Total')).not.toContain('Rp 15.000');
    expect(mocks.previewPromotedTotalFromLinesScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        lines: [expect.objectContaining({ sku: 'SKU-TAX-1', qty: 1, unitPriceMinor: 15000 })],
        promotionIds: [],
      }),
    );
  });

  it('asks QRIS for exactly that payable', async () => {
    await seedCart();

    await userEvent.click(screen.getByText('Pay with QRIS'));

    await waitFor(() => {
      expect(screen.getByText('I received the payment')).toBeInTheDocument();
    });
    expect(screen.getByText(/16500 IDR/)).toBeInTheDocument();
    expect(screen.queryByText(/15000 IDR/)).not.toBeInTheDocument();
  });

  it('says the total excludes tax when the payable cannot be priced', async () => {
    mocks.previewPromotedTotalFromLinesScoped.mockRejectedValue(new Error('ipc down'));
    await seedCart();

    await waitFor(() => {
      expect(rowFor('Total (before tax)')).toContain('Rp 15.000');
    });
  });

  it('refuses to open a QRIS amount it could not verify', async () => {
    mocks.previewPromotedTotalFromLinesScoped.mockRejectedValue(new Error('ipc down'));
    await seedCart();

    await userEvent.click(screen.getByText('Pay with QRIS'));

    await waitFor(() => {
      expect(screen.getByText(/amount.*not.*available/i)).toBeInTheDocument();
    });
    // The dialog never opened: nothing asks the customer to move an unverified amount.
    expect(screen.queryByText('I received the payment')).not.toBeInTheDocument();
    expect(screen.queryByText(/IDR/)).not.toBeInTheDocument();
  });
});
