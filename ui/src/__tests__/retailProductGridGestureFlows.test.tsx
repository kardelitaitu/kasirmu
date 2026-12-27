import { describe, expect, it, vi } from 'vitest';
import { screen, fireEvent, act } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import kdsFtl from '@/locales/kds.ftl?raw';
import RetailProductGrid, { isProductActive } from '@/features/retail/RetailProductGrid';
import { RETAIL_COLUMN_DEFAULTS } from '@/features/retail/hooks/useRetailColumnPrefs';
import type { ProductDto } from '@/api/products';
import type { Money, Sku } from '@/types/domain';
import type { ProductGridActions, ProductGridData } from '@/features/retail/RetailProductGrid';

vi.mock('@/hooks/useFeatures', () => ({
  useFeatures: () => ({ isEnabled: () => true }),
}));

function makeMoney(minor: number): Money {
  return { minor_units: minor, currency: 'IDR' };
}

function makeProduct(overrides: Partial<ProductDto> = {}): ProductDto {
  return {
    sku: 'SKU-001' as Sku,
    name: 'Test Product',
    category: 'cat-1',
    price: makeMoney(10000),
    barcode: '123456789',
    in_stock: true,
    stock_qty: 10,
    tax_rate_ids: [],
    created_at: new Date().toISOString(),
    price_updated_at: new Date().toISOString(),
    product_type: 'retail',
    ...overrides,
  };
}

function makeData(overrides: Partial<ProductGridData> = {}): ProductGridData {
  return {
    productsLoading: false,
    categoriesLoading: false,
    categories: [{ id: 'cat-1', name: 'Test Category', colour: '#ff0000', icon: 'package' }],
    activeCategory: overrides.activeCategory ?? null,
    searchQuery: overrides.searchQuery ?? '',
    filteredProducts: overrides.filteredProducts ?? [makeProduct()],
    pagedProducts: overrides.pagedProducts ?? [makeProduct()],
    totalPages: overrides.totalPages ?? 1,
    productPage: overrides.productPage ?? 0,
    sortField: overrides.sortField ?? 'name',
    sortOrder: overrides.sortOrder ?? 'asc',
    allLabel: overrides.allLabel ?? 'All',
    catLabels: overrides.catLabels ?? new Map([['cat-1', 'Test Category']]),
    skuInput: overrides.skuInput ?? '',
    weighTarget: overrides.weighTarget ?? null,
    filterLowStock: overrides.filterLowStock ?? false,
    visibleColumns: overrides.visibleColumns ?? RETAIL_COLUMN_DEFAULTS,
    hideInactive: overrides.hideInactive ?? false,
    viewMode: overrides.viewMode ?? 'text',
  };
}

function makeActions(): ProductGridActions {
  return {
    onSetActiveCategory: vi.fn(),
    onSetSearchQuery: vi.fn(),
    onSort: vi.fn(),
    onSetProductPage: vi.fn(),
    onAddProduct: vi.fn(),
    onEditProduct: vi.fn(),
    onOpenQtyPicker: vi.fn(),
    onSetWeighTarget: vi.fn(),
    onClearWeighTarget: vi.fn(),
    onAddCategory: vi.fn(),
    onAddNewProduct: vi.fn(),
    onSkuInputChange: vi.fn(),
    onSkuSubmit: vi.fn(),
    onWeighAdd: vi.fn(),
    onToggleColumn: vi.fn(),
    onToggleHideInactive: vi.fn(),
    onRowContextMenu: vi.fn(),
    onSetViewMode: vi.fn(),
  };
}

function makeProps(overrides: { data?: Partial<ProductGridData>; actions?: Partial<ProductGridActions>; isScaleEnabled?: boolean } = {}) {
  const actions = makeActions();
  if (overrides.actions) Object.assign(actions, overrides.actions);
  return {
    data: makeData(overrides.data),
    actions,
    isScaleEnabled: overrides.isScaleEnabled ?? false,
    catHue: () => 0,
    skuInputRef: { current: null },
  };
}

async function renderGrid(props: ReturnType<typeof makeProps>) {
  await renderInAct(withFluent(<ToastProvider><RetailProductGrid {...props} /></ToastProvider>, salesFtl, productsFtl, tablesFtl, kdsFtl));
}

describe('RetailProductGrid — gestures and chrome the sibling suite leaves dark', () => {
  it('treats a product with no is_active flag as active', () => {
    expect(isProductActive(makeProduct())).toBe(true);
    expect(isProductActive(makeProduct({ is_active: false }))).toBe(false);
  });

  it('opens the row context menu from the Menu key at the row centre', async () => {
    const props = makeProps();
    await renderGrid(props);

    const addBtn = screen.getByTitle('Add to Cart');
    const row = addBtn.closest('tr')!;
    fireEvent.keyDown(row, { key: 'Menu' });

    expect(props.actions.onRowContextMenu).toHaveBeenCalledTimes(1);
    const [product, x, y] = vi.mocked(props.actions.onRowContextMenu).mock.calls[0]!;
    expect(product.sku).toBe('SKU-001');
    expect(x).toBe(0);
    expect(y).toBe(0);
    fireEvent.keyDown(row, { key: 'ContextMenu' });
    expect(props.actions.onRowContextMenu).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(row, { key: 'a' });
    expect(props.actions.onRowContextMenu).toHaveBeenCalledTimes(2);
  });

  it('adds from the keyboard on the product name button, which has no click handler', async () => {
    const props = makeProps({ actions: { onAddProduct: vi.fn() } });
    await renderGrid(props);

    const nameBtn = screen.getAllByRole('button', { name: /Test Product/ })[0]!;
    fireEvent.keyDown(nameBtn, { key: 'Enter' });
    expect(props.actions.onAddProduct).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(nameBtn, { key: ' ' });
    expect(props.actions.onAddProduct).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(nameBtn, { key: 'a' });
    expect(props.actions.onAddProduct).toHaveBeenCalledTimes(2);
  });

  it('cancels a pending long press when the pointer leaves the name button', async () => {
    const props = makeProps({ actions: { onAddProduct: vi.fn(), onOpenQtyPicker: vi.fn() } });
    await renderGrid(props);

    const nameBtn = screen.getAllByRole('button', { name: /Test Product/ })[0]!;
    vi.useFakeTimers();
    try {
      fireEvent.pointerDown(nameBtn, { pointerType: 'touch' });
      fireEvent.pointerLeave(nameBtn);
      act(() => { vi.advanceTimersByTime(500); });
      expect(props.actions.onOpenQtyPicker).not.toHaveBeenCalled();
      fireEvent.pointerUp(nameBtn, { pointerType: 'touch' });
      expect(props.actions.onAddProduct).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('ignores a mouse press on a tile for the long-press gesture', async () => {
    const props = makeProps({ data: { viewMode: 'grid' }, actions: { onOpenQtyPicker: vi.fn() } });
    await renderGrid(props);

    const tile = await screen.findByRole('button', { name: /Test Product/ });
    vi.useFakeTimers();
    try {
      fireEvent.pointerDown(tile, { pointerType: 'mouse', clientX: 5, clientY: 5 });
      act(() => { vi.advanceTimersByTime(600); });
      expect(props.actions.onOpenQtyPicker).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps the long press alive for a finger that stays inside the slop', async () => {
    const props = makeProps({ data: { viewMode: 'grid' }, actions: { onOpenQtyPicker: vi.fn() } });
    await renderGrid(props);

    const tile = await screen.findByRole('button', { name: /Test Product/ });
    vi.useFakeTimers();
    try {
      fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 10, clientY: 10 });
      fireEvent.pointerMove(tile, { pointerType: 'touch', clientX: 13, clientY: 12 });
      act(() => { vi.advanceTimersByTime(400); });
      expect(props.actions.onOpenQtyPicker).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('re-arms the tap after a long press so a keyboard activation still adds', async () => {
    const props = makeProps({ data: { viewMode: 'grid' }, actions: { onAddProduct: vi.fn(), onOpenQtyPicker: vi.fn() } });
    await renderGrid(props);

    const tile = await screen.findByRole('button', { name: /Test Product/ });
    vi.useFakeTimers();
    try {
      fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 10, clientY: 10 });
      act(() => { vi.advanceTimersByTime(400); });
      expect(props.actions.onOpenQtyPicker).toHaveBeenCalledTimes(1);
      fireEvent.pointerUp(tile, { pointerType: 'touch' });
      fireEvent.click(tile);
      expect(props.actions.onAddProduct, 'the synthetic click after a long press must be swallowed').not.toHaveBeenCalled();
      fireEvent.keyDown(tile, { key: 'Enter' });
      fireEvent.click(tile);
      expect(props.actions.onAddProduct).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('scrolls the category strip horizontally from a wheel delta', async () => {
    await renderGrid(makeProps());

    const strip = document.querySelector('.retail-categories') as HTMLDivElement;
    expect(strip.scrollLeft).toBe(0);
    fireEvent.wheel(strip, { deltaY: 60 });
    expect(strip.scrollLeft).toBe(60);
    fireEvent.wheel(strip, { deltaX: 25 });
    expect(strip.scrollLeft).toBe(85);
    fireEvent.wheel(strip, { deltaX: 0, deltaY: 0 });
    expect(strip.scrollLeft).toBe(85);
  });

  it('switches the view mode from the toggle button', async () => {
    const props = makeProps({ data: { viewMode: 'text' }, actions: { onSetViewMode: vi.fn() } });
    await renderGrid(props);

    const toggle = document.querySelector('.retail-view-toggle-btn') as HTMLButtonElement;
    fireEvent.click(toggle);
    expect(props.actions.onSetViewMode).toHaveBeenCalledWith('grid');
  });

  it('steps the page with prev on page two and next on the first page', async () => {
    const props = makeProps({ data: { totalPages: 3, productPage: 1 } });
    await renderGrid(props);

    fireEvent.click(screen.getByLabelText('Previous page'));
    const dec = vi.mocked(props.actions.onSetProductPage).mock.calls[0]![0];
    expect(typeof dec).toBe('function');
    expect((dec as (p: number) => number)(1)).toBe(0);

    vi.mocked(props.actions.onSetProductPage).mockClear();
    fireEvent.click(screen.getByLabelText('Next page'));
    const inc = vi.mocked(props.actions.onSetProductPage).mock.calls[0]![0];
    expect(typeof inc).toBe('function');
    expect((inc as (p: number) => number)(1)).toBe(2);
  });

  it('prints an em-dash for an empty optional cell and the value when present', async () => {
    const cols = [...RETAIL_COLUMN_DEFAULTS, 'barcode', 'brand', 'category', 'rack', 'notes'] as const;
    const product = makeProduct({ barcode: null, brand: null, rack_location: null, notes: null });
    await renderGrid(makeProps({ data: { filteredProducts: [product], pagedProducts: [product], visibleColumns: cols } }));

    const row = screen.getAllByRole('row').find((r) => r.textContent?.includes('Test Product'))!;
    const cells = row.querySelectorAll('td');
    const dashes = Array.from(cells).filter((c) => c.textContent === '—');
    expect(dashes.length).toBe(4);
    expect(row.querySelector('.retail-col-category')?.textContent).toBe('cat-1');
  });

  it('routes the row edit button to onEditProduct without also adding to the cart', async () => {
    const props = makeProps({ actions: { onEditProduct: vi.fn(), onAddProduct: vi.fn() } });
    await renderGrid(props);

    fireEvent.click(screen.getByTitle('Edit Product'));
    expect(props.actions.onEditProduct).toHaveBeenCalledTimes(1);
    expect(vi.mocked(props.actions.onEditProduct).mock.calls[0]![0].sku).toBe('SKU-001');
    expect(props.actions.onAddProduct).not.toHaveBeenCalled();
  });

  it('routes the weigh button to onSetWeighTarget only when a scale is enabled', async () => {
    const props = makeProps({ isScaleEnabled: true, actions: { onSetWeighTarget: vi.fn() } });
    await renderGrid(props);

    const weigh = document.querySelector('.retail-product-weigh-btn') as HTMLButtonElement;
    expect(weigh).not.toBeNull();
    fireEvent.click(weigh);
    expect(props.actions.onSetWeighTarget).toHaveBeenCalledTimes(1);
    expect(vi.mocked(props.actions.onSetWeighTarget).mock.calls[0]![0].sku).toBe('SKU-001');
  });

  it('leaves a touch long press running when a mouse-move event arrives', async () => {
    const props = makeProps({ data: { viewMode: 'grid' }, actions: { onOpenQtyPicker: vi.fn() } });
    await renderGrid(props);

    const tile = await screen.findByRole('button', { name: /Test Product/ });
    vi.useFakeTimers();
    try {
      fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 10, clientY: 10 });
      fireEvent.pointerMove(tile, { pointerType: 'mouse', clientX: 400, clientY: 400 });
      act(() => { vi.advanceTimersByTime(400); });
      expect(props.actions.onOpenQtyPicker).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('ignores an unbound key on the category strip and keeps focus where it was', async () => {
    await renderGrid(makeProps());

    const tablist = screen.getByRole('tablist');
    const all = screen.getAllByRole('tab')[0]!;
    all.focus();
    fireEvent.keyDown(tablist, { key: 'a' });
    expect(document.activeElement).toBe(all);
  });

  it('clears the category filter from the All tab', async () => {
    const props = makeProps({ data: { activeCategory: 'cat-1' }, actions: { onSetActiveCategory: vi.fn() } });
    await renderGrid(props);

    fireEvent.click(screen.getByText('All'));
    expect(props.actions.onSetActiveCategory).toHaveBeenCalledWith(null);
  });

  it('sorts by popularity from the flame button', async () => {
    const props = makeProps({ actions: { onSort: vi.fn() } });
    await renderGrid(props);

    fireEvent.click(document.querySelector('.retail-sort-popularity-btn') as HTMLButtonElement);
    expect(props.actions.onSort).toHaveBeenCalledWith('popularity');
  });
});
