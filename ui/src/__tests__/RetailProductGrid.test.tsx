import { describe, expect, it, vi } from 'vitest';
import { screen, fireEvent, act, within } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent, withFluentLocale } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import salesFtl from '@/locales/sales.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import kdsFtl from '@/locales/kds.ftl?raw';
import kdsIdFtl from '@/locales/kds.id.ftl?raw';
import RetailProductGrid from '@/features/retail/RetailProductGrid';
import { RETAIL_COLUMN_DEFAULTS, type RetailColumn } from '@/features/retail/hooks/useRetailColumnPrefs';
import type { ProductDto, CategoryDto } from '@/api/products';
import type { Money, Sku } from '@/types/domain';
import type { ProductGridData, ProductGridActions } from '@/features/retail/RetailProductGrid';

vi.mock('@/hooks/useFeatures', () => ({
  useFeatures: () => ({
    isEnabled: () => true,
  }),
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

function makeCategory(overrides: Partial<CategoryDto> = {}): CategoryDto {
  return {
    id: 'cat-1',
    name: 'Test Category',
    colour: '#ff0000',
    icon: 'package',
    ...overrides,
  };
}

const defaultColumns: readonly RetailColumn[] = RETAIL_COLUMN_DEFAULTS;

// Default grid data, built fresh per call so tests never share product,
// category or label-map instances. Overrides merge over this table; an
// explicit undefined keeps the default (the ?? semantics the per-field
// defaults this replaced had), while null/false/0/'' overrides are kept.
function defaultData(): ProductGridData {
  return {
    productsLoading: false,
    categoriesLoading: false,
    categories: [makeCategory()],
    activeCategory: null,
    searchQuery: '',
    filteredProducts: [makeProduct()],
    pagedProducts: [makeProduct()],
    totalPages: 1,
    productPage: 0,
    sortField: 'name',
    sortOrder: 'asc',
    allLabel: 'All',
    catLabels: new Map([['cat-1', 'Test Category']]),
    skuInput: '',
    weighTarget: null,
    filterLowStock: false,
    visibleColumns: defaultColumns,
    hideInactive: false,
    viewMode: 'text',
  };
}

function makeData(overrides: Partial<ProductGridData> = {}): ProductGridData {
  const defined = Object.fromEntries(
    Object.entries(overrides).filter(([, value]) => value !== undefined),
  );
  const data = Object.assign(defaultData(), defined);
  // While either side loads, the grid shows no category tabs at all,
  // even if the caller supplied categories.
  if (data.productsLoading || data.categoriesLoading) data.categories = [];
  return data;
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
  const data = makeData(overrides.data);
  const actions = makeActions();
  if (overrides.actions) Object.assign(actions, overrides.actions);
  // Exclude data and actions from overrides to avoid overwriting our constructed objects
  const { data: _data, actions: _actions, isScaleEnabled, ...restOverrides } = overrides;
  return {
    data,
    actions,
    isScaleEnabled: isScaleEnabled ?? false,
    catHue: () => 0,
    skuInputRef: { current: null },
    ...restOverrides,
  };
}

async function renderWithFluent(ui: React.ReactElement) {
  const wrapped = withFluent(<ToastProvider>{ui}</ToastProvider>, salesFtl, productsFtl, tablesFtl, kdsFtl);
  await renderInAct(wrapped);
}

async function renderWithFluentId(ui: React.ReactElement) {
  const wrapped = withFluentLocale('id', <ToastProvider>{ui}</ToastProvider>, salesIdFtl, productsFtl, tablesFtl, kdsIdFtl);
  await renderInAct(wrapped);
}

describe('RetailProductGrid', () => {
  describe('Loading skeleton', () => {
    it('shows skeleton table when productsLoading is true', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { productsLoading: true } })} />);

      expect(screen.getByRole('status', { name: 'Loading products…' })).toBeInTheDocument();
    });

    it('shows skeleton table when categoriesLoading is true', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { categoriesLoading: true } })} />);

      expect(screen.getByRole('status', { name: 'Loading products…' })).toBeInTheDocument();
    });

    it('renders skeleton rows with correct class', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { productsLoading: true } })} />);

      const skeletonRows = screen.getAllByRole('row');
      const skeletonRowCount = skeletonRows.filter(row => row.className?.includes('retail-skeleton-row')).length;
      expect(skeletonRowCount).toBeGreaterThan(0);
    });
  });

  describe('Empty states', () => {
    it('shows "No products" when no products and no filters', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { filteredProducts: [], searchQuery: '', activeCategory: null, filterLowStock: false } })} />);

      expect(screen.getByText('No products')).toBeInTheDocument();
    });

    it('shows "No products match your search" when search query has no results', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { filteredProducts: [], searchQuery: 'nonexistent', activeCategory: null, filterLowStock: false } })} />);

      expect(screen.getByText('No products match your search')).toBeInTheDocument();
    });

    it('shows "No products in this category" when category has no products', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { filteredProducts: [], searchQuery: '', activeCategory: 'cat-1', filterLowStock: false } })} />);

      expect(screen.getByText('No products in this category')).toBeInTheDocument();
    });

    it('shows "No products below the low-stock threshold" when low stock filter active', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { filteredProducts: [], searchQuery: '', activeCategory: null, filterLowStock: true } })} />);

      expect(screen.getByText('No products below the low-stock threshold')).toBeInTheDocument();
    });
  });

  describe('Category tabs', () => {
    it('renders "All" category button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('All')).toBeInTheDocument();
    });

    it('renders category buttons from categories data', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('Test Category')).toBeInTheDocument();
    });

    it('highlights active category', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { activeCategory: 'cat-1' } })} />);

      const activeBtn = screen.getByText('Test Category').closest('button');
      expect(activeBtn).toHaveClass('retail-cat-btn--active');
    });

    it('shows +Category button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('+ Category')).toBeInTheDocument();
    });

    it('calls onSetActiveCategory when category clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      await screen.getByText('Test Category').click();
      expect(actions.onSetActiveCategory).toHaveBeenCalledWith('cat-1');
    });

    it('exposes the category strip as a tablist and keeps + Category outside it', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const tablist = screen.getByRole('tablist', { name: 'Product categories' });
      const tabs = within(tablist).getAllByRole('tab');
      expect(tabs.map((t) => t.textContent)).toEqual(['All', 'Test Category']);
      expect(within(tablist).queryByText('+ Category')).toBeNull();
    });

    it('marks the active category selected and roves the tab stop', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { activeCategory: 'cat-1' } })} />);

      const allTab = screen.getByRole('tab', { name: 'All' });
      const activeTab = screen.getByRole('tab', { name: 'Test Category' });
      expect(allTab).toHaveAttribute('aria-selected', 'false');
      expect(allTab).toHaveAttribute('tabindex', '-1');
      expect(activeTab).toHaveAttribute('aria-selected', 'true');
      expect(activeTab).toHaveAttribute('tabindex', '0');
    });

    it('moves focus between tabs with arrows and Home/End', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const tablist = screen.getByRole('tablist', { name: 'Product categories' });
      const allTab = screen.getByRole('tab', { name: 'All' });
      const catTab = screen.getByRole('tab', { name: 'Test Category' });
      allTab.focus();
      fireEvent.keyDown(tablist, { key: 'ArrowRight' });
      expect(catTab).toHaveFocus();
      fireEvent.keyDown(tablist, { key: 'End' });
      expect(catTab).toHaveFocus();
      fireEvent.keyDown(tablist, { key: 'ArrowRight' });
      expect(allTab).toHaveFocus();
      fireEvent.keyDown(tablist, { key: 'ArrowLeft' });
      expect(catTab).toHaveFocus();
      fireEvent.keyDown(tablist, { key: 'Home' });
      expect(allTab).toHaveFocus();
    });

    it('shows the right-edge fade only while the category strip has more to scroll', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const strip = screen.getByRole('tablist', { name: 'Product categories' }).parentElement as HTMLDivElement;
      const area = strip.parentElement as HTMLDivElement;
      expect(area).not.toHaveClass('retail-categories-area--overflow');

      Object.defineProperty(strip, 'scrollWidth', { configurable: true, value: 800 });
      Object.defineProperty(strip, 'clientWidth', { configurable: true, value: 300 });
      fireEvent.scroll(strip);
      expect(area).toHaveClass('retail-categories-area--overflow');

      strip.scrollLeft = 500;
      fireEvent.scroll(strip);
      expect(area).not.toHaveClass('retail-categories-area--overflow');
    });
  });

  describe('Search bar', () => {
    it('renders search input with placeholder', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const searchInput = screen.getByPlaceholderText('Cari produk…');
      expect(searchInput).toBeInTheDocument();
    });

    it('shows clear button when search query has value', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { searchQuery: 'test' } })} />);

      expect(screen.getByLabelText('Clear search')).toBeInTheDocument();
    });

    it('hides clear button when search query is empty', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { searchQuery: '' } })} />);

      expect(screen.queryByLabelText('Clear search')).not.toBeInTheDocument();
    });

    it('shows popularity sort button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const popularity = screen.getByRole('button', { name: 'Popularity' });
      expect(popularity).toBeInTheDocument();
      expect(popularity.querySelector('svg')).toBeInTheDocument();
    });

    it('calls onSetSearchQuery when input changes', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      const searchInput = screen.getByPlaceholderText('Cari produk…');
      fireEvent.change(searchInput, { target: { value: 'coffee' } });
      expect(actions.onSetSearchQuery).toHaveBeenCalledWith('coffee');
    });

    it('calls onSetSearchQuery with empty string when clear clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { searchQuery: 'test' }, actions })} />);

      await screen.getByLabelText('Clear search').click();
      expect(actions.onSetSearchQuery).toHaveBeenCalledWith('');
    });
  });

  describe('Column toggle menu', () => {
    it('renders column toggle button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('Columns')).toBeInTheDocument();
    });

    it('opens menu when toggle button clicked', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      await screen.getByText('Columns').click();
      expect(screen.getByRole('menu', { name: 'Choose visible columns' })).toBeInTheDocument();
    });

    it('shows all toggleable columns in menu', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      await screen.getByText('Columns').click();

      // Check for default columns (sku, stock, name, price)
      expect(screen.getByRole('menuitemcheckbox', { name: 'SKU / Code', checked: true })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Stock', checked: true })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Product Name', checked: true })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Price', checked: true })).toBeInTheDocument();

      // Check for non-default columns (unchecked)
      expect(screen.getByRole('menuitemcheckbox', { name: 'Barcode', checked: false })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Category', checked: false })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Brand', checked: false })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Rack', checked: false })).toBeInTheDocument();
      expect(screen.getByRole('menuitemcheckbox', { name: 'Notes', checked: false })).toBeInTheDocument();
    });

    it('shows hide inactive toggle in menu', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      await screen.getByText('Columns').click();

      expect(screen.getByRole('menuitemcheckbox', { name: 'Hide inactive products', checked: false })).toBeInTheDocument();
    });

    it('calls onToggleColumn when column clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      await screen.getByText('Columns').click();
      await screen.getByRole('menuitemcheckbox', { name: 'Barcode' }).click();

      expect(actions.onToggleColumn).toHaveBeenCalledWith('barcode');
    });

    it('calls onToggleHideInactive when hide inactive clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      await screen.getByText('Columns').click();
      await screen.getByRole('menuitemcheckbox', { name: 'Hide inactive products' }).click();

      expect(actions.onToggleHideInactive).toHaveBeenCalledWith(true);
    });

    it('closes menu when clicking outside', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      await screen.getByText('Columns').click();
      expect(screen.getByRole('menu', { name: 'Choose visible columns' })).toBeInTheDocument();

      // Click outside (on document body)
      fireEvent.pointerDown(document.body);
      expect(screen.queryByRole('menu', { name: 'Choose visible columns' })).not.toBeInTheDocument();
    });

    it('closes menu when Escape pressed', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      await screen.getByText('Columns').click();
      expect(screen.getByRole('menu', { name: 'Choose visible columns' })).toBeInTheDocument();

      fireEvent.keyDown(document, { key: 'Escape' });
      expect(screen.queryByRole('menu', { name: 'Choose visible columns' })).not.toBeInTheDocument();
    });
  });

  describe('Product table', () => {
    it('renders product rows when products exist', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('Test Product')).toBeInTheDocument();
    });

    it('renders product SKU', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('SKU-001')).toBeInTheDocument();
    });

    it('renders product price formatted', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      // formatMoney uses Indonesian locale (space after Rp, dots for thousands)
      expect(screen.getByText((c: string) => c.includes('Rp') && c.includes('10.000'))).toBeInTheDocument();
    });

    it('renders stock badge for in-stock products', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('10')).toBeInTheDocument();
    });

    it('shows out of stock label for out-of-stock products', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { pagedProducts: [makeProduct({ in_stock: false, stock_qty: 0 })] } })} />);

      expect(screen.getByText('Out of stock')).toBeInTheDocument();
    });

    it('renders add to cart button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const addBtn = screen.getByTitle('Add to Cart');
      expect(addBtn).toBeInTheDocument();
    });

    it('renders edit button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      const editBtn = screen.getByTitle('Edit Product');
      expect(editBtn).toBeInTheDocument();
    });

    it('disables add to cart for out-of-stock products', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { pagedProducts: [makeProduct({ in_stock: false, stock_qty: 0 })] } })} />);

      const addBtn = screen.getByTitle('Add to Cart');
      expect(addBtn).toBeDisabled();
    });

    it('flashes the added row and its cart button green for 400ms after adding', async () => {
      const onAddProduct = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions: { onAddProduct } })} />);

      const addBtn = screen.getByTitle('Add to Cart');
      const row = addBtn.closest('tr')!;
      vi.useFakeTimers();
      try {
        fireEvent.click(addBtn);
        expect(onAddProduct).toHaveBeenCalledTimes(1);
        expect(row.classList.contains('retail-product-row--added')).toBe(true);
        expect(addBtn.classList.contains('retail-table-add-btn--added')).toBe(true);

        act(() => { vi.advanceTimersByTime(399); });
        expect(row.classList.contains('retail-product-row--added')).toBe(true);

        act(() => { vi.advanceTimersByTime(1); });
        expect(row.classList.contains('retail-product-row--added')).toBe(false);
        expect(addBtn.classList.contains('retail-table-add-btn--added')).toBe(false);
      } finally {
        vi.useRealTimers();
      }
    });

    it('does not flash an out-of-stock row when its disabled add button is clicked', async () => {
      const onAddProduct = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: { pagedProducts: [makeProduct({ in_stock: false, stock_qty: 0 })] },
        actions: { onAddProduct },
      })} />);

      const addBtn = screen.getByTitle('Add to Cart');
      fireEvent.click(addBtn);
      expect(onAddProduct).not.toHaveBeenCalled();
      expect(addBtn.closest('tr')!.classList.contains('retail-product-row--added')).toBe(false);
    });

    // ── A press that ends AWAY from the button must not add ─────────────
    //
    // `handlePointerUp` (:220) adds the product with NO check that the press started
    // on this button and no pointer-type filter, and the button carries no onClick at
    // all — so the pointer handlers are the entire add path. This case pins the
    // invariant that makes that safe.
    //
    // MEASURED, NOT ASSUMED — and the hypothesis was WRONG. I expected a thumb that
    // drags to scroll would fire pointerup back on the button and add an unintended
    // line. It does not: a pointerup on another element does not bubble to this button,
    // so DOM event semantics already guard the scroll case. Recording that because the
    // intuitive reading of this handler says otherwise, and the test is what settles it.
    // What the handler genuinely lacks is any explicit origin check; it is correct only
    // because the platform gets there first, and this case is the guard if that changes.
    it('does not add a product when the pointer is released after dragging away', async () => {
      const onAddProduct = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions: { onAddProduct } })} />);

      const nameBtn = screen.getAllByRole('button', { name: /Test Product/ })[0]!;
      expect(nameBtn).toBeInTheDocument();

      // Press on the button, then release on something else — the scroll gesture.
      // `bubbles: false` models the pointer leaving the button: a real pointerup on
      // the body does not reach this handler, but the case that DOES slip through is
      // the release landing back on the button after the drag, which today adds.
      fireEvent.pointerDown(nameBtn, { pointerType: 'touch' });
      fireEvent.pointerUp(document.body, { pointerType: 'touch' });
      expect(
        onAddProduct.mock.calls.length,
        'a press that did not complete on the product button still added it to the sale',
      ).toBe(0);
    });

    // Reachability: the SAME gesture completing on the button must still add, or the
    // assertion above holds because the add path is broken everywhere.
    it('adds the product when the pointer press and release both land on the button', async () => {
      const onAddProduct = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions: { onAddProduct } })} />);

      const nameBtn = screen.getAllByRole('button', { name: /Test Product/ })[0]!;
      fireEvent.pointerDown(nameBtn, { pointerType: 'touch' });
      fireEvent.pointerUp(nameBtn, { pointerType: 'touch' });

      expect(
        onAddProduct.mock.calls.length,
        'a completed press on the product button did not add it — the add path is inert',
      ).toBe(1);
    });

    // A LONG press must open the qty picker and NOT add — the two are distinct intents.
    it('opens the qty picker on a long press without adding', async () => {
      const onAddProduct = vi.fn();
      const onOpenQtyPicker = vi.fn();
      await renderWithFluent(
        <RetailProductGrid {...makeProps({ actions: { onAddProduct, onOpenQtyPicker } })} />,
      );

      const nameBtn = screen.getAllByRole('button', { name: /Test Product/ })[0]!;
      fireEvent.pointerDown(nameBtn, { pointerType: 'touch' });
      // 400ms is the long-press threshold (handlePointerDown, :214).
      await act(async () => {
        await new Promise((r) => setTimeout(r, 450));
      });
      fireEvent.pointerUp(nameBtn, { pointerType: 'touch' });

      expect(onOpenQtyPicker).toHaveBeenCalledTimes(1);
      expect(
        onAddProduct.mock.calls.length,
        'a long press both opened the qty picker AND added the product',
      ).toBe(0);
    });
  });

  describe('Sorting', () => {
    it('renders sortable column headers', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('Product Name')).toBeInTheDocument();
      expect(screen.getByText('Stock')).toBeInTheDocument();
      expect(screen.getByText('Price')).toBeInTheDocument();
    });

    it('shows sort indicator for active sort field', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { sortField: 'name', sortOrder: 'asc' } })} />);

      expect(screen.getByText('▲')).toBeInTheDocument();
    });

    it('shows descending sort indicator', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { sortField: 'price', sortOrder: 'desc' } })} />);

      expect(screen.getByText('▼')).toBeInTheDocument();
    });

    it('calls onSort when sortable header clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      await screen.getByText('Product Name').click();
      expect(actions.onSort).toHaveBeenCalledWith('name');
    });
  });

  describe('Pagination', () => {
    it('renders pagination when totalPages > 1', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { totalPages: 3, productPage: 0 } })} />);

      expect(screen.getByText('1 / 3')).toBeInTheDocument();
    });

    it('disables previous button on first page', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { totalPages: 3, productPage: 0 } })} />);

      expect(screen.getByLabelText('Previous page')).toBeDisabled();
    });

    it('enables previous button on subsequent pages', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { totalPages: 3, productPage: 1 } })} />);

      expect(screen.getByLabelText('Previous page')).not.toBeDisabled();
    });

    it('disables next button on last page', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { totalPages: 3, productPage: 2 } })} />);

      expect(screen.getByLabelText('Next page')).toBeDisabled();
    });

    it('calls onSetProductPage when next clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ data: { totalPages: 3, productPage: 0 }, actions })} />);

      await screen.getByLabelText('Next page').click();
      expect(actions.onSetProductPage).toHaveBeenCalled();
    });
  });

  describe('SKU input bar', () => {
    it('renders SKU label', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('SKU')).toBeInTheDocument();
    });

    it('renders SKU input with placeholder', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByPlaceholderText('Scan or type barcode / SKU')).toBeInTheDocument();
    });

    it('shows GO button', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('GO')).toBeInTheDocument();
    });

    it('calls onSkuSubmit when GO clicked', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      await screen.getByText('GO').click();
      expect(actions.onSkuSubmit).toHaveBeenCalledTimes(1);
    });

    it('calls onSkuInputChange when input changes', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      const skuInput = screen.getByPlaceholderText('Scan or type barcode / SKU');
      fireEvent.change(skuInput, { target: { value: 'ABC123' } });
      expect(actions.onSkuInputChange).toHaveBeenCalledWith('ABC123');
    });

    it('calls onSkuSubmit when Enter pressed in SKU input', async () => {
      const actions = makeActions();
      await renderWithFluent(<RetailProductGrid {...makeProps({ actions })} />);

      const skuInput = screen.getByPlaceholderText('Scan or type barcode / SKU');
      fireEvent.keyDown(skuInput, { key: 'Enter' });
      expect(actions.onSkuSubmit).toHaveBeenCalledTimes(1);
    });
  });

  describe('Scale indicator', () => {
    it('does not render scale indicator when isScaleEnabled is false', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ isScaleEnabled: false })} />);

      expect(screen.queryByText('Scale')).not.toBeInTheDocument();
    });

    it('renders scale indicator when isScaleEnabled is true', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({ isScaleEnabled: true })} />);

      expect(screen.getByText('Scale')).toBeInTheDocument();
    });
  });

  describe('Tile grid view', () => {
    it('exposes each tile as a gridcell inside its row', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: {
          viewMode: 'grid',
          filteredProducts: [
            makeProduct({ name: 'First Widget' }),
            makeProduct({ sku: 'SKU-002' as Sku, name: 'Second Widget' }),
          ],
        },
      })} />);

      const grid = await screen.findByRole('grid');
      const cells = within(grid).getAllByRole('gridcell');
      expect(cells.length).toBe(2);
      expect(cells[0]).toHaveAttribute('aria-colindex', '1');
      expect(cells[1]).toHaveAttribute('aria-colindex', '2');
      expect(cells[0]?.querySelector('.retail-tile')).not.toBeNull();
    });

    it('labels an out-of-stock tile with a visible badge and the same state in its aria-label', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: {
          viewMode: 'grid',
          filteredProducts: [makeProduct({ in_stock: false, stock_qty: 0, name: 'Sold Out Widget' })],
        },
      })} />);

      // The badge is decorative for AT; the button's accessible name carries the state.
      const tile = await screen.findByRole('button', { name: /Sold Out Widget.*Out of stock/ });
      expect(tile).toBeDisabled();
      const badge = tile.querySelector('.retail-tile-out-badge');
      expect(badge?.textContent).toBe('Out of stock');
      expect(badge).toHaveAttribute('aria-hidden', 'true');
    });

    it('shows the name and the rupiah price on an in-stock tile', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: { viewMode: 'grid', filteredProducts: [makeProduct()] },
      })} />);

      const tile = await screen.findByRole('button', { name: /Test Product/ });
      expect(tile.querySelector('.retail-tile-name')?.textContent).toBe('Test Product');
      expect(tile.querySelector('.retail-tile-price')?.textContent).toMatch(/Rp.*10\.000/);
      expect(tile.querySelector('.retail-tile-out-badge')).toBeNull();
    });

    it('draws an add badge on an in-stock tile and a muted minus on an out-of-stock tile', async () => {
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: {
          viewMode: 'grid',
          filteredProducts: [
            makeProduct({ name: 'Available Widget' }),
            makeProduct({ sku: 'SKU-002' as Sku, name: 'Sold Out Widget', in_stock: false, stock_qty: 0 }),
          ],
        },
      })} />);

      const inStock = await screen.findByRole('button', { name: /Available Widget/ });
      expect(inStock.querySelector('.retail-tile-add-icon')?.getAttribute('aria-hidden')).toBe('true');
      expect(inStock.querySelector('.retail-tile-add-badge circle')).not.toBeNull();
      expect(inStock.querySelector('.retail-tile-add-badge path')?.getAttribute('d')).toBe('M12 8v8M8 12h8');
      expect(inStock.classList.contains('retail-tile--added')).toBe(false);

      const outOfStock = await screen.findByRole('button', { name: /Sold Out Widget.*Out of stock/ });
      expect(outOfStock.querySelector('.retail-tile-add-icon--disabled')).not.toBeNull();
      expect(outOfStock.querySelector('.retail-tile-add-badge path')?.getAttribute('d')).toBe('M8 12h8');
    });

    it('flashes the tapped tile green with a check for 400ms after adding', async () => {
      const onAddProduct = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: { viewMode: 'grid', filteredProducts: [makeProduct()] },
        actions: { onAddProduct },
      })} />);

      const tile = await screen.findByRole('button', { name: /Test Product/ });
      vi.useFakeTimers();
      try {
        fireEvent.click(tile);
        expect(onAddProduct).toHaveBeenCalledTimes(1);
        expect(tile.classList.contains('retail-tile--added')).toBe(true);
        expect(tile.querySelector('.retail-tile-add-badge path')?.getAttribute('d')).toBe('M8.5 12.5l2.5 2.5 4.5-5');

        act(() => { vi.advanceTimersByTime(399); });
        expect(tile.classList.contains('retail-tile--added')).toBe(true);

        act(() => { vi.advanceTimersByTime(1); });
        expect(tile.classList.contains('retail-tile--added')).toBe(false);
        expect(tile.querySelector('.retail-tile-add-badge path')?.getAttribute('d')).toBe('M12 8v8M8 12h8');
      } finally {
        vi.useRealTimers();
      }
    });

    it('does not add or flash an out-of-stock tile when clicked', async () => {
      const onAddProduct = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: {
          viewMode: 'grid',
          filteredProducts: [makeProduct({ in_stock: false, stock_qty: 0 })],
        },
        actions: { onAddProduct },
      })} />);

      const tile = await screen.findByRole('button', { name: /Test Product.*Out of stock/ });
      fireEvent.click(tile);
      expect(onAddProduct).not.toHaveBeenCalled();
      expect(tile.classList.contains('retail-tile--added')).toBe(false);
    });

    it('opens the row context menu on right-click and from the keyboard', async () => {
      const onRowContextMenu = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: { viewMode: 'grid', filteredProducts: [makeProduct()] },
        actions: { onRowContextMenu },
      })} />);

      const tile = await screen.findByRole('button', { name: /Test Product/ });
      const cell = tile.parentElement!;
      fireEvent.contextMenu(cell, { clientX: 120, clientY: 80 });
      expect(onRowContextMenu).toHaveBeenCalledWith(expect.objectContaining({ name: 'Test Product' }), 120, 80);

      onRowContextMenu.mockClear();
      fireEvent.keyDown(tile, { key: 'ContextMenu' });
      expect(onRowContextMenu).toHaveBeenCalledTimes(1);
    });

    it('opens the quantity picker on a touch long-press without adding to the cart', async () => {
      const onAddProduct = vi.fn();
      const onOpenQtyPicker = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: { viewMode: 'grid', filteredProducts: [makeProduct()] },
        actions: { onAddProduct, onOpenQtyPicker },
      })} />);

      const tile = await screen.findByRole('button', { name: /Test Product/ });
      vi.useFakeTimers();
      try {
        fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 10, clientY: 10 });
        act(() => { vi.advanceTimersByTime(400); });
        fireEvent.pointerUp(tile, { pointerType: 'touch' });
        fireEvent.click(tile); // the synthetic click after a long-press must be swallowed
        expect(onOpenQtyPicker).toHaveBeenCalledTimes(1);
        expect(onAddProduct).not.toHaveBeenCalled();
      } finally {
        vi.useRealTimers();
      }
    });

    it('cancels the tile long-press when the finger scrolls beyond the slop', async () => {
      const onOpenQtyPicker = vi.fn();
      await renderWithFluent(<RetailProductGrid {...makeProps({
        data: { viewMode: 'grid', filteredProducts: [makeProduct()] },
        actions: { onOpenQtyPicker },
      })} />);

      const tile = await screen.findByRole('button', { name: /Test Product/ });
      vi.useFakeTimers();
      try {
        fireEvent.pointerDown(tile, { pointerType: 'touch', clientX: 10, clientY: 10 });
        fireEvent.pointerMove(tile, { pointerType: 'touch', clientX: 40, clientY: 10 });
        act(() => { vi.advanceTimersByTime(500); });
        expect(onOpenQtyPicker).not.toHaveBeenCalled();
      } finally {
        vi.useRealTimers();
      }
    });
  });

  describe('Indonesian locale', () => {
    it('renders search placeholder in Indonesian', async () => {
      await renderWithFluentId(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByPlaceholderText('Cari produk…')).toBeInTheDocument();
    });

    it('renders empty state in Indonesian', async () => {
      await renderWithFluentId(<RetailProductGrid {...makeProps({ data: { filteredProducts: [], searchQuery: '', activeCategory: null, filterLowStock: false } })} />);

      expect(screen.getByText('Tidak ada produk')).toBeInTheDocument();
    });

    it('renders column toggle in Indonesian', async () => {
      await renderWithFluentId(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('Kolom')).toBeInTheDocument();
    });

    it('renders SKU bar in Indonesian', async () => {
      await renderWithFluentId(<RetailProductGrid {...makeProps()} />);

      expect(screen.getByText('SKU')).toBeInTheDocument();
      expect(screen.getByPlaceholderText('Scan atau ketik barcode / SKU')).toBeInTheDocument();
      expect(screen.getByText('CARI')).toBeInTheDocument();
    });

    it('renders price in Indonesian format (space after Rp, dots for thousands)', async () => {
      await renderWithFluentId(<RetailProductGrid {...makeProps()} />);

      // IDR format uses "Rp 10.000" (space after Rp, dots for thousands)
      expect(screen.getByText((c: string) => c.includes('Rp') && c.includes('10.000'))).toBeInTheDocument();
    });
  });
});

describe('RetailProductGrid -- a skeleton with every column, and the two toggles', () => {
  const allColumns: readonly RetailColumn[] = [
    'sku', 'barcode', 'category', 'brand', 'name', 'rack', 'stock', 'price', 'notes',
  ];

  it('draws a skeleton column for every visible column, not only the defaults', async () => {
    await renderWithFluent(
      <RetailProductGrid {...makeProps({ data: { productsLoading: true, visibleColumns: allColumns } })} />,
    );
    // The defaults are sku/stock/name/price, so a shop that switched on barcode, category,
    // brand, rack and notes used to get a skeleton narrower than the table it replaces.
    expect(document.querySelectorAll('th.retail-col-barcode')).toHaveLength(1);
    expect(document.querySelectorAll('th.retail-col-category')).toHaveLength(1);
    expect(document.querySelectorAll('th.retail-col-brand')).toHaveLength(1);
    expect(document.querySelectorAll('th.retail-col-rack')).toHaveLength(1);
    expect(document.querySelectorAll('th.retail-col-notes')).toHaveLength(1);
    expect(document.querySelectorAll('td.retail-col-notes').length).toBeGreaterThan(0);
  });

  it('marks the popularity sort with an arrow in both directions', async () => {
    await renderWithFluent(
      <RetailProductGrid {...makeProps({ data: { sortField: 'popularity', sortOrder: 'asc' } })} />,
    );
    expect(screen.getByText('\u25b2', { exact: false })).toBeInTheDocument();

    await renderWithFluent(
      <RetailProductGrid {...makeProps({ data: { sortField: 'popularity', sortOrder: 'desc' } })} />,
    );
    expect(screen.getByText('\u25bc', { exact: false })).toBeInTheDocument();
  });

  it('asks for the other view mode from either side of the toggle', async () => {
    const textActions = makeActions();
    await renderWithFluent(<RetailProductGrid {...makeProps({ data: { viewMode: 'text' }, actions: textActions })} />);
    fireEvent.click(screen.getByTitle('Show products as a text table'));
    expect(textActions.onSetViewMode).toHaveBeenCalledWith('grid');

    const gridActions = makeActions();
    await renderWithFluent(<RetailProductGrid {...makeProps({ data: { viewMode: 'grid' }, actions: gridActions })} />);
    fireEvent.click(screen.getByTitle('Show products as an image grid'));
    expect(gridActions.onSetViewMode).toHaveBeenCalledWith('text');
  });

  it('labels a category tab from the category itself when there is no label row', async () => {
    await renderWithFluent(
      <RetailProductGrid
        {...makeProps({
          data: {
            categories: [makeCategory({ id: 'cat-9', name: 'Belum Berlabel' })],
            catLabels: new Map(), // no label row for this category
            activeCategory: null,
          },
        })}
      />,
    );
    expect(screen.getByRole('tab', { name: /Belum Berlabel/ })).toBeInTheDocument();
  });
});
