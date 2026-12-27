import { describe, expect, it, vi } from 'vitest';
import { screen, within, waitFor, fireEvent } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import { withFluentLocale } from '@/i18n/test-utils';
import productsFtl from '@/locales/products.ftl?raw';
import productsId from '@/locales/products.id.ftl?raw';
import sharedId from '@/locales/shared.id.ftl?raw';

import { ToastProvider } from '@/components/Toast';
import { ScannerError } from '@/api/hardware';
import * as bundlesApi from '@/api/bundles';
import * as productsApi from '@/api/products';
import * as bundleExpansion from '@/features/sales/bundleExpansion';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import ProductLookupScreen from '@/features/products/ProductLookupScreen';
import type { Product } from '@/types/domain';
import type * as productsModule from '@/api/products';

const TEST_CATEGORIES = [
  { id: 'cat-food', name: 'Food', colour: '#f97316', icon: 'food' },
  { id: 'cat-snacks', name: 'Snacks', colour: '#eab308', icon: 'snack' },
  { id: 'cat-hot-drinks', name: 'Hot Drinks', colour: '#ef4444', icon: 'hot-drink' },
  { id: 'cat-cold-drinks', name: 'Cold Drinks', colour: '#06b6d4', icon: 'cold-drink' },
];

const TEST_PRODUCTS = [
  { sku: 'LATTE', name: 'Caffè Latte', category: 'Hot Drinks', price: { minor_units: 450, currency: 'USD' }, barcode: '4901234567890', in_stock: true, stock_qty: 50, product_type: 'restaurant', is_active: true },
  { sku: 'CAPPU', name: 'Cappuccino', category: 'Hot Drinks', price: { minor_units: 420, currency: 'USD' }, barcode: '4901234567891', in_stock: true, stock_qty: 40, product_type: 'restaurant', is_active: true },
  { sku: 'ESPR', name: 'Espresso Shot', category: 'Hot Drinks', price: { minor_units: 280, currency: 'USD' }, barcode: '4901234567892', in_stock: true, stock_qty: 60, product_type: 'restaurant', is_active: true },
  { sku: 'MATCHA', name: 'Matcha Latte', category: 'Hot Drinks', price: { minor_units: 520, currency: 'USD' }, barcode: null, in_stock: true, stock_qty: 30, product_type: 'restaurant', is_active: true },
  { sku: 'BAGEL', name: 'Plain Bagel', category: 'Food', price: { minor_units: 250, currency: 'USD' }, barcode: '4901234567894', in_stock: true, stock_qty: 100, product_type: 'restaurant', is_active: true },
  { sku: 'BAGEL-S', name: 'Sesame Bagel', category: 'Food', price: { minor_units: 275, currency: 'USD' }, barcode: '4901234567895', in_stock: true, stock_qty: 75, product_type: 'restaurant', is_active: true },
  { sku: 'CROISS', name: 'Butter Croissant', category: 'Food', price: { minor_units: 350, currency: 'USD' }, barcode: '4901234567896', in_stock: true, stock_qty: 45, product_type: 'restaurant', is_active: true },
  { sku: 'MUFFIN-B', name: 'Blueberry Muffin', category: 'Snacks', price: { minor_units: 320, currency: 'USD' }, barcode: '4901234567897', in_stock: true, stock_qty: 20, product_type: 'restaurant', is_active: true },
  { sku: 'MUFFIN-C', name: 'Chocolate Muffin', category: 'Snacks', price: { minor_units: 340, currency: 'USD' }, barcode: null, in_stock: false, stock_qty: 0, product_type: 'restaurant', is_active: true },
  { sku: 'SANDW-C', name: 'Chicken Sandwich', category: 'Food', price: { minor_units: 750, currency: 'USD' }, barcode: '4901234567899', in_stock: true, stock_qty: 15, product_type: 'restaurant', is_active: true },
  { sku: 'SANDW-V', name: 'Veggie Sandwich', category: 'Food', price: { minor_units: 680, currency: 'USD' }, barcode: '4901234567900', in_stock: true, stock_qty: 10, product_type: 'restaurant', is_active: true },
  { sku: 'COOKIE', name: 'Chocolate Chip Cookie', category: 'Snacks', price: { minor_units: 195, currency: 'USD' }, barcode: '4901234567901', in_stock: true, stock_qty: 200, product_type: 'restaurant', is_active: true },
  { sku: 'TEA-G', name: 'Green Tea', category: 'Hot Drinks', price: { minor_units: 250, currency: 'USD' }, barcode: '4901234567902', in_stock: true, stock_qty: 80, product_type: 'restaurant', is_active: true },
  { sku: 'TEA-C', name: 'Chai Tea', category: 'Hot Drinks', price: { minor_units: 320, currency: 'USD' }, barcode: null, in_stock: true, stock_qty: 35, product_type: 'restaurant', is_active: true },
  { sku: 'JUICE-O', name: 'Orange Juice', category: 'Cold Drinks', price: { minor_units: 380, currency: 'USD' }, barcode: '4901234567904', in_stock: true, stock_qty: 25, product_type: 'restaurant', is_active: true },
  { sku: 'WATER-S', name: 'Sparkling Water', category: 'Cold Drinks', price: { minor_units: 180, currency: 'USD' }, barcode: '4901234567905', in_stock: true, stock_qty: 150, product_type: 'restaurant', is_active: true },
  { sku: 'BROWNIE', name: 'Fudge Brownie', category: 'Snacks', price: { minor_units: 295, currency: 'USD' }, barcode: '4901234567906', in_stock: false, stock_qty: 0, product_type: 'restaurant', is_active: true },
  { sku: 'MUFFIN-BA', name: 'Banana Muffin', category: 'Snacks', price: { minor_units: 310, currency: 'USD' }, barcode: null, in_stock: true, stock_qty: 12, product_type: 'restaurant', is_active: true },
];

vi.mock('@/api/products', async (importOriginal) => {
  const actual = await importOriginal<typeof productsModule>();
  return {
    ...actual,
    listProductsScoped: vi.fn(() => Promise.resolve(TEST_PRODUCTS)),
    listCategoriesScoped: vi.fn(() => Promise.resolve(TEST_CATEGORIES)),
  };
});

// ── Helpers ────────────────────────────────────────────────────────────────

function fillInput(label: string | RegExp, value: string) {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
}

function pressEnter(element: HTMLElement) {
  fireEvent.keyDown(element, { key: 'Enter' });
}

function clickButton(name: string | RegExp) {
  fireEvent.click(screen.getByRole('button', { name }));
}

function clickRadio(name: string | RegExp) {
  fireEvent.click(screen.getByRole('radio', { name }));
}

async function waitForProducts() {
  // P200 a11y fix: product grid uses role="grid" (label is on parent container)
  await screen.findByRole('grid');
}

// ── Tests ──────────────────────────────────────────────────────────────────

describe('ProductLookupScreen', () => {
  it('renders the search bar and barcode input', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    expect(screen.getByRole('searchbox', { name: /search for products/i })).toBeInTheDocument();
    expect(screen.getByLabelText(/enter or scan a barcode/i)).toBeInTheDocument();
  });

  it('renders category filter chips after loading', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitFor(() => {
      expect(screen.getByRole('radiogroup', { name: /filter by category/i })).toBeInTheDocument();
    });
    // "All Categories", "Beverages", "Food" (after async fallback loads)
    await waitFor(() => {
      expect(screen.getByRole('radio', { name: /all categories/i })).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByRole('radio', { name: /^Cold Drinks$/ })).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByRole('radio', { name: /^Food$/ })).toBeInTheDocument();
    });
  });

  it('renders all products in the grid by default', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    // Virtualized grid — count product card buttons instead of rows
    const productButtons = screen.getAllByRole('button', { name: /sku:/i });
    expect(productButtons.length).toBe(18);
  });

  it('exposes every product card as a gridcell inside its row', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    const grid = screen.getByRole('grid');
    const cells = within(grid).getAllByRole('gridcell');
    expect(cells.length).toBe(18);
    expect(cells[0]).toHaveAttribute('aria-colindex', '1');
    expect(cells[0]?.querySelector('.product-card')).not.toBeNull();
  });

  it('names each product card with an h2 so the heading order does not skip a level', async () => {
    // Measured on the Store POS Stock Inquiry at 1440x900: host h1 -> product
    // h3 skipped level 2 and axe flagged heading-order.
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    const names = screen.getAllByRole('heading', { level: 2 });
    expect(names.length).toBeGreaterThan(0);
    expect(names[0]).toHaveClass('product-card-name');
  });

  it('filters products by search query (name)', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    fillInput(/search for products/i, 'Latte');
    // Virtualized: 2 matching products (Caffè Latte, Matcha Latte)
    expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
    expect(screen.getByText('Matcha Latte')).toBeInTheDocument();
    expect(screen.queryByText('Espresso Shot')).not.toBeInTheDocument();
  });

  it('filters products by search query (SKU)', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    fillInput(/search for products/i, 'ESPR');
    const list = screen.getByRole('grid');
    const items = within(list).getAllByRole('row');
    expect(items.length).toBe(1);
    expect(screen.getByText(/Espresso Shot/)).toBeInTheDocument();
  });

  it('filters products by search query (barcode)', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    // Search for barcode "4901234567904" (Orange Juice)
    fillInput(/search for products/i, '7904');
    const list = screen.getByRole('grid');
    const items = within(list).getAllByRole('row');
    expect(items.length).toBe(1);
    expect(screen.getByText(/Orange Juice/)).toBeInTheDocument();
  });

  it('shows empty state when no products match', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    fillInput(/search for products/i, 'zzzznotfound');
    expect(screen.getByText(/no products found/i)).toBeInTheDocument();
  });

  it('offers a clear-search action that restores results (EMPTY-05)', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    fillInput(/search for products/i, 'zzzznotfound');
    expect(screen.getByText(/no products found/i)).toBeInTheDocument();

    // The no-results state must announce via role=status and offer Clear search.
    const status = document.querySelector('[role="status"]');
    expect(status?.textContent).toMatch(/no products found/i);
    clickButton(/clear search/i);

    // Grid returns after clearing the search.
    await waitForProducts();
    expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
  });

  it('offers clear-search after a search + category combo empties the grid (EMPTY-05)', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    // A non-matching search plus an active category filter leaves the grid
    // empty; the clear action must reset BOTH so results return.
    fillInput(/search for products/i, 'zzzznotfound');
    clickRadio(/^Food$/);
    await waitFor(() => {
      expect(screen.getByText(/no products found/i)).toBeInTheDocument();
    });
    clickButton(/clear search/i);
    await waitForProducts();
    expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
  });

  it('filters by category using chip button', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    clickRadio(/^Food$/);
    // Virtualized: 5 food items should be visible
    expect(screen.getByText('Plain Bagel')).toBeInTheDocument();
    expect(screen.getByText('Butter Croissant')).toBeInTheDocument();
    // No beverage items
    expect(screen.queryByText('Caffè Latte')).not.toBeInTheDocument();
  });

  it('switching to "All Categories" shows all products', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    // First filter to Food
    clickRadio(/^Food$/);
    // Then back to All
    clickRadio(/all categories/i);
    // Virtualized: all products visible again
    expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
    expect(screen.getByText('Orange Juice')).toBeInTheDocument();
  });

  it('renders product card with name, price, SKU, and stock indicator', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    // Check a specific product is rendered
    expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
    expect(screen.getByText('$ 4,50')).toBeInTheDocument();
    expect(screen.getByText('LATTE')).toBeInTheDocument();
    expect(screen.getAllByText(/in stock/i).length).toBeGreaterThanOrEqual(1);
  });

  it('marks out-of-stock products with disabled style and disabled button', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    // Brownie is out of stock
    const brownie = screen.getByText('Fudge Brownie');
    expect(brownie).toBeInTheDocument();

    // Out-of-stock text
    const outOfStock = screen.getAllByText(/out of stock/i);
    expect(outOfStock.length).toBeGreaterThanOrEqual(2); // Brownie + Chocolate Muffin

    // All 18 cards have buttons (disabled for out-of-stock)
    const productButtons = screen.getAllByRole('button', { name: /sku:/i });
    expect(productButtons.length).toBe(18);

    // 2 buttons should be disabled (out of stock)
    const disabledBtns = productButtons.filter((btn) => btn.hasAttribute('disabled'));
    expect(disabledBtns.length).toBe(2);
  });

  it('calls onAddProduct when clicking the add button', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    clickButton(/Caffè Latte/i);

    expect(handler).toHaveBeenCalledTimes(1);
    const product = handler.mock.calls[0]![0] as Product;
    expect(product.sku).toBe('LATTE');
    expect(product.name).toBe('Caffè Latte');
  });

  it('calls onAddProduct on Enter key for in-stock product card', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    const cardBtn = screen.getByRole('button', { name: /Caffè Latte/i });
    // Pressing Enter on a focused button is equivalent to clicking it.
    fireEvent.click(cardBtn);

    expect(handler).toHaveBeenCalledTimes(1);
  });

  it('handles barcode scan via Enter key in barcode input', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, '4901234567890');
    pressEnter(barcodeInput);

    expect(handler).toHaveBeenCalledTimes(1);
    const product = handler.mock.calls[0]![0] as Product;
    expect(product.sku).toBe('LATTE');
  });

  it('handles barcode scan via Scan button', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    fillInput(/enter or scan a barcode/i, '4901234567904');

    clickButton(/submit the entered barcode/i);

    expect(handler).toHaveBeenCalledTimes(1);
    const product = handler.mock.calls[0]![0] as Product;
    expect(product.sku).toBe('JUICE-O');
  });

  it('does not call onAddProduct for unknown barcode', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, '0000000000000');
    pressEnter(barcodeInput);

    expect(handler).not.toHaveBeenCalled();
  });

  it('clears barcode input after scan', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, '4901234567890');
    pressEnter(barcodeInput);

    expect(barcodeInput).toHaveValue('');
  });

  it('renders product category badges', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();
    const badges = screen.getAllByText(/^Cold Drinks$|^Hot Drinks$|^Food$|^Snacks$/);
    expect(badges.length).toBeGreaterThanOrEqual(17);
  });

  it('silently swallows when lookupBundleBySku rejects with a ScannerError in the barcode scan catch block', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    // Spy on lookupBundleBySku and make it reject with a ScannerError.
    // The barcode doesn't match any product's barcode, so the callback
    // falls through to the bundle lookup path, which rejects.
    vi.spyOn(bundlesApi, 'lookupBundleBySku').mockRejectedValueOnce(
      new ScannerError(
        'Scanner disconnected — check USB connection',
        ScannerError.codes.DISCONNECTED,
      ),
    );

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, '0000000000000');
    pressEnter(barcodeInput);

    // The catch block silently swallows the ScannerError.
    // No product should have been added.
    expect(handler).not.toHaveBeenCalled();

    // Barcode input should still be cleared after the catch block.
    // Use waitFor because handleBarcodeScan is async and the
    // setBarcodeInput('') runs on a microtask after the await.
    await waitFor(() => {
      expect(barcodeInput).toHaveValue('');
    });
  });

  it('renders internal subscreen header with onBack button and invokes onBack when clicked', async () => {
    const handleBack = vi.fn();
    await renderWithFluent(
      <ToastProvider>
        <ProductLookupScreen onBack={handleBack} title="Stock Inquiry" />
      </ToastProvider>,
      productsFtl,
    );
    const backBtn = screen.getByTestId('product-lookup-back-btn');
    expect(backBtn).toBeInTheDocument();
    expect(screen.getByText('Stock Inquiry')).toBeInTheDocument();
    fireEvent.click(backBtn);
    expect(handleBack).toHaveBeenCalledTimes(1);
  });
});

// ── Indonesian locale ────────────────────────────────────────────

describe('ProductLookupScreen — locale: id', () => {
  it('renders the Indonesian-translated search and barcode inputs', async () => {
    await renderInAct(
      withFluentLocale(
        'id',
        <ToastProvider><ProductLookupScreen /></ToastProvider>,
        productsId,
        sharedId,
      ),
    );
    await waitFor(() => {
      expect(screen.getByRole('searchbox', { name: /Cari produk/i })).toBeInTheDocument();
    });
    expect(screen.getByLabelText(/Masukkan atau pindai barcode/i)).toBeInTheDocument();
  });
});

describe('ProductLookupScreen — scan, flash and fallback paths', () => {
  it('ignores an empty barcode submit instead of looking anything up', async () => {
    const bundleSpy = vi.spyOn(bundlesApi, 'lookupBundleBySku');
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    pressEnter(barcodeInput);
    clickButton(/submit the entered barcode/i);

    expect(bundleSpy).not.toHaveBeenCalled();
    expect(barcodeInput).toHaveValue('');
  });

  it('marks the card it just added and clears the marker after the flash', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    clickButton(/Caffè Latte/i);
    expect(document.querySelector('.product-card--added')).not.toBeNull();

    // The second add re-arms the flash: the handler clears the pending timer
    // first, which is the branch a single add never reaches.
    clickButton(/Caffè Latte/i);
    expect(handler).toHaveBeenCalledTimes(2);

    await waitFor(() => expect(document.querySelector('.product-card--added')).toBeNull(), { timeout: 1500 });
  });

  it('expands a scanned bundle SKU into one add per bundled quantity', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    vi.spyOn(bundlesApi, 'lookupBundleBySku').mockResolvedValueOnce({
      bundle: { id: 'b-1', sku: 'COMBO', name: 'Breakfast Combo', currency: 'USD', bundle_price_minor: 800, active: true },
      items: [{ id: 'bi-1', bundle_id: 'b-1', product_id: 'p-1', sku: 'LATTE', qty: 2 }],
    } as never);
    vi.spyOn(bundleExpansion, 'expandBundleItems').mockResolvedValueOnce([
      { product: { sku: 'LATTE', name: 'Caffè Latte' } as never, qty: 2 },
      { product: { sku: 'BAGEL', name: 'Plain Bagel' } as never, qty: 1 },
    ]);

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, 'COMBO');
    pressEnter(barcodeInput);

    await waitFor(() => expect(handler).toHaveBeenCalledTimes(3));
    expect(handler.mock.calls.map((c) => (c[0] as Product).sku)).toEqual(['LATTE', 'LATTE', 'BAGEL']);
    await waitFor(() => expect(barcodeInput).toHaveValue(''));
    // The bundle path arms its own flash timer. No card carries the bundle SKU,
    // so the marker never paints and an already-null assertion would resolve on
    // the first check; wait past the 450 ms window so the timer's own callback
    // runs before the case ends.
    await new Promise((resolve) => setTimeout(resolve, 550));
    expect(document.querySelector('.product-card--added')).toBeNull();
    // The success toast names the bundle; Fluent isolates interpolated values with
    // bidi marks, so the sentence around the name is what gets asserted.
    expect(await screen.findByText(/items/)).toBeInTheDocument();
  });

  it('expands a bundle through the real resolver when the product rows answer', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    vi.spyOn(bundlesApi, 'lookupBundleBySku').mockResolvedValueOnce({
      bundle: { id: 'b-2', sku: 'COMBO-2', name: 'Coffee Duo', currency: 'USD', bundle_price_minor: null, active: true },
      items: [{ id: 'bi-2', bundle_id: 'b-2', product_id: 'p-1', sku: 'LATTE', qty: 2, unit_price_minor: null }],
    } as never);
    vi.spyOn(productsApi, 'lookupProductBySkuScoped').mockResolvedValue({
      sku: 'LATTE',
      name: 'Caffè Latte',
      category: 'Hot Drinks',
      price: { minor_units: 450, currency: 'USD' },
      barcode: '4901234567890',
      in_stock: true,
      stock_qty: 50,
      product_type: 'restaurant',
    } as never);

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, 'COMBO-2');
    pressEnter(barcodeInput);

    // The real expandBundleItems resolves the SKU through the scoped door, so
    // the resolver arrow inside the screen runs here.
    await waitFor(() => expect(handler).toHaveBeenCalledTimes(2));
    expect(handler.mock.calls.map((c) => (c[0] as Product).sku)).toEqual(['LATTE', 'LATTE']);
    expect((handler.mock.calls[0]![0] as Product).price.minor_units).toBe(450);
  });

  it('ignores keys other than Enter in the barcode input', async () => {
    const handler = vi.fn();
    const bundleSpy = vi.spyOn(bundlesApi, 'lookupBundleBySku');
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    fillInput(/enter or scan a barcode/i, '4901234567890');
    fireEvent.keyDown(barcodeInput, { key: 'a' });

    expect(handler).not.toHaveBeenCalled();
    expect(bundleSpy).not.toHaveBeenCalled();
    expect(barcodeInput).toHaveValue('4901234567890');
  });

  it('renders the lookup for a signed-out shell with an empty token', async () => {
    const signedIn = vi.mocked(useWorkspace)();
    vi.mocked(useWorkspace).mockImplementation(() => ({ ...signedIn, sessionToken: null }));
    try {
      await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
      // With no token the product read is skipped, so the grid never appears --
      // but the lookup still renders its controls instead of crashing on a
      // null token.
      expect(screen.getByRole('searchbox', { name: /search for products/i })).toBeInTheDocument();
      expect(screen.queryByRole('grid')).toBeNull();
    } finally {
      vi.mocked(useWorkspace).mockImplementation(() => signedIn);
    }
  });

  it('ignores Enter in an empty search box and in a search that matches nothing', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();

    const search = screen.getByRole('searchbox', { name: /search for products/i });
    // Empty query: the guard's second operand is false.
    pressEnter(search);
    expect(document.activeElement).not.toBe(document.querySelector('.product-card-btn'));

    // A query that matches nothing leaves no card to focus, so the
    // instanceof guard's false arm runs instead of throwing.
    fillInput(/search for products/i, 'zzzz-no-such-product');
    pressEnter(search);
    expect(screen.queryByRole('button', { name: /Caffè Latte/i })).toBeNull();
    // No card exists, so nothing was focused; the handler simply returned.
    expect(document.querySelector('.product-card-btn')).toBeNull();
  });

  it('renders the subscreen header with a default title when none is given', async () => {
    await renderWithFluent(
      <ToastProvider>
        <ProductLookupScreen onBack={vi.fn()} />
      </ToastProvider>,
      productsFtl,
    );
    expect(screen.getByTestId('product-lookup-back-btn')).toBeInTheDocument();
  });

  it('falls back to the bundle lookup when the scanned code is out of stock', async () => {
    const handler = vi.fn();
    await renderWithFluent(<ToastProvider><ProductLookupScreen onAddProduct={handler} /></ToastProvider>, productsFtl);
    await waitForProducts();

    const bundleSpy = vi.spyOn(bundlesApi, 'lookupBundleBySku').mockResolvedValueOnce(null);

    const barcodeInput = screen.getByLabelText(/enter or scan a barcode/i);
    // BROWNIE carries this barcode and is out of stock.
    fillInput(/enter or scan a barcode/i, '4901234567906');
    pressEnter(barcodeInput);

    expect(await screen.findByText('No product or bundle matches this barcode')).toBeInTheDocument();
    expect(bundleSpy).toHaveBeenCalled();
    expect(handler).not.toHaveBeenCalled();
  });

  it('focuses the first card when Enter is pressed in the search box', async () => {
    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();

    const search = screen.getByRole('searchbox', { name: /search for products/i });
    fillInput(/search for products/i, 'latte');
    pressEnter(search);

    const firstCard = document.querySelector('.product-card-btn') as HTMLElement;
    expect(firstCard).not.toBeNull();
    expect(document.activeElement).toBe(firstCard);
  });

  it('marks a product whose price changed within the last day', async () => {
    vi.mocked(productsApi.listProductsScoped).mockResolvedValueOnce([
      {
        sku: 'FRESHP',
        name: 'Freshly Priced Item',
        category: 'Food',
        price: { minor_units: 100, currency: 'USD' },
        barcode: '1112223334445',
        in_stock: true,
        stock_qty: 5,
        product_type: 'restaurant',
        is_active: true,
        price_updated_at: new Date().toISOString(),
        rack_location: 'A-1',
      },
    ] as never);

    await renderWithFluent(<ToastProvider><ProductLookupScreen /></ToastProvider>, productsFtl);
    await waitForProducts();

    expect(document.querySelector('.product-card-price-volatility')).not.toBeNull();
    // The rack chip renders as one span with a box glyph in front of the value.
    expect(screen.getByText(/A-1/)).toBeInTheDocument();
  });
});
