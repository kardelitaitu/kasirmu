// ── Dev-mock: the store catalog must carry a real retail assortment ─────
//
// The dev-mock catalog started as a hardware shop (18 PC-part rows) and a
// restaurant menu was appended to the SAME array so the Restaurant POS had
// something to sell. Nothing filtered the category list, so the Store POS
// category strip rendered Food, Snack, Hot Drinks, Cold Drinks and Dessert
// next to Processors (CPU) and sold a "course" on a computer.
//
// These tests pin the fix's data half:
//   - the retail assortment is larger than the original 18 rows and covers
//     the categories the Store POS now offers (monitors, peripherals,
//     laptops, accessories);
//   - a service product exists (product_type 'service'), which is the third
//     value of the closed product_type set and carries no stock;
//   - out-of-stock and low-stock states are represented so the stock badges
//     and the insufficient-stock guard have live examples in the preview;
//   - the restaurant rows other dev-mock tests depend on (LATTE, NASI-GORENG,
//     CROISS, Food category) are still there.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { invoke } from '@/dev-mock/tauri-api';

beforeEach(() => {
  vi.spyOn(console, 'log').mockImplementation(() => {});
});

interface ProductRow {
  sku: string;
  name: string;
  category: string | null;
  product_type: string;
  barcode: string | null;
  stock_qty?: number | null;
  price: { minor_units: number; currency: string };
}

interface CategoryRow {
  id: string;
  name: string;
}

async function catalogRows(): Promise<ProductRow[]> {
  return (await invoke('list_products_scoped', {
    sessionToken: 'mock-session-token',
  })) as unknown as ProductRow[];
}

async function categoryRows(): Promise<CategoryRow[]> {
  return (await invoke('list_categories_scoped', {
    sessionToken: 'mock-session-token',
  })) as unknown as CategoryRow[];
}

const RETAIL_CATEGORY_NAMES = [
  'Monitors & Displays',
  'Peripherals',
  'Laptops',
  'Accessories & Cables',
];

describe('dev-mock retail catalogue', () => {
  it('offers more retail goods than the original 18-row hardware list', async () => {
    const rows = await catalogRows();
    const retail = rows.filter((p) => p.product_type === 'retail');
    expect(retail.length).toBeGreaterThan(18);
    // The first hardware row stays first: the product management e2e expects
    // CPU-R7-7800X3D to be the first SKU cell.
    expect(rows[0]?.sku).toBe('CPU-R7-7800X3D');
  });

  it('files the new retail goods under retail categories', async () => {
    const rows = await catalogRows();
    const names = new Set(rows.filter((p) => p.product_type === 'retail').map((p) => p.category));
    for (const name of RETAIL_CATEGORY_NAMES) {
      expect(names.has(name), 'no retail product files under ' + name).toBe(true);
    }
    const categories = await categoryRows();
    for (const name of RETAIL_CATEGORY_NAMES) {
      expect(categories.some((c) => c.name === name), 'category missing: ' + name).toBe(true);
    }
  });

  it('includes a service item the stock guards handle as non-stock', async () => {
    const rows = await catalogRows();
    const services = rows.filter((p) => p.product_type === 'service');
    expect(services.length, 'a retail shop also sells labour, not only goods').toBeGreaterThan(0);
    const service = services[0]!;
    // A service is not barcoded: it is rung up from the grid or a SKU, never
    // scanned off a box. Its stock count is high enough that the retail POS
    // stock guard never blocks a sale of it.
    expect(service.barcode).toBeNull();
    expect(service.stock_qty ?? 0).toBeGreaterThan(1);
  });

  it('exercises out-of-stock and low-stock states', async () => {
    const rows = await catalogRows();
    expect(rows.some((p) => p.product_type === 'retail' && p.stock_qty === 0)).toBe(true);
    expect(rows.some((p) => p.product_type === 'retail' && p.stock_qty != null && p.stock_qty > 0 && p.stock_qty <= 5)).toBe(true);
  });

  it('keeps the restaurant menu and its categories the other suites expect', async () => {
    const rows = await catalogRows();
    const bySku = new Map(rows.map((p) => [p.sku, p]));
    for (const sku of ['LATTE', 'NASI-GORENG', 'CROISS']) {
      expect(bySku.get(sku), 'dev-mock restaurant fixture missing: ' + sku).toBeTruthy();
    }
    expect(bySku.get('LATTE')?.product_type).toBe('restaurant');
    const categories = await categoryRows();
    expect(categories.some((c) => c.name === 'Food')).toBe(true);
  });
});
