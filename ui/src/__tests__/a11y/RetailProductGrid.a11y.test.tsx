//! A11y regression tests for the Store POS tile grid.
//!
//! The tile grid is a react-window Grid: role="grid" > role="row" > cells.
//! react-window hands each cell its grid role and aria-colindex through the
//! ariaAttributes prop; the tile cell used to discard it, which left every
//! row without gridcell children and made axe reject the whole grid with
//! aria-required-children (critical). Axe is asked here, not assumed, so a
//! future cell refactor cannot silently drop the attributes again.

import { describe, it, expect, vi } from 'vitest';
import type { ComponentProps } from 'react';
import { renderWithProviders, checkA11y } from './axe-helper';
import RetailProductGrid from '@/features/retail/RetailProductGrid';
import productsFtl from '@/locales/products.ftl?raw';
import salesFtl from '@/locales/sales.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import kdsFtl from '@/locales/kds.ftl?raw';
import type { ProductDto } from '@/api/products';

const FTL = [salesFtl, productsFtl, tablesFtl, kdsFtl];

function product(sku: string, name: string): ProductDto {
  return {
    sku,
    name,
    category: 'cat-1',
    price: { minor_units: 10000, currency: 'IDR' },
    barcode: null,
    in_stock: true,
    stock_qty: 10,
    product_type: 'retail',
    is_active: true,
    image_hash: null,
  } as unknown as ProductDto;
}

function makeProps() {
  return {
    sessionToken: null,
    isScaleEnabled: false,
    catHue: () => 0,
    skuInputRef: { current: null },
    data: {
      productsLoading: false,
      categoriesLoading: false,
      categories: [{ id: 'cat-1', name: 'Test Category', product_count: 2 }],
      activeCategory: null,
      searchQuery: '',
      filteredProducts: [product('SKU-1', 'First Widget'), product('SKU-2', 'Second Widget')],
      pagedProducts: [product('SKU-1', 'First Widget'), product('SKU-2', 'Second Widget')],
      totalPages: 1,
      productPage: 0,
      sortField: 'name',
      sortOrder: 'asc',
      allLabel: 'All',
      catLabels: new Map([['cat-1', 'Test Category']]),
      skuInput: '',
      weighTarget: null,
      filterLowStock: false,
      visibleColumns: ['sku', 'name', 'stock', 'price'],
      hideInactive: false,
      viewMode: 'grid',
    },
    actions: {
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
    },
  } as unknown as ComponentProps<typeof RetailProductGrid>;
}

describe('RetailProductGrid tile view a11y', () => {
  it('has no axe violations and renders each tile as a gridcell', async () => {
    const { container } = renderWithProviders(<RetailProductGrid {...makeProps()} />, ...FTL);
    await checkA11y(container);

    expect(container.querySelector('[role="grid"]')).toBeTruthy();
    const cells = container.querySelectorAll('[role="gridcell"]');
    expect(cells.length).toBe(2);
    expect(cells[0]?.getAttribute('aria-colindex')).toBe('1');
    expect(cells[0]?.querySelector('.retail-tile')).toBeTruthy();
  });
});
