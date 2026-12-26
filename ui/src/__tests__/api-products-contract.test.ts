/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...args),
}));

import {
  createProductScoped,
  updateProductScoped,
  deleteProductScoped,
  listProductsScoped,
  listCategoriesScoped,
  adjustStockScoped,
  listWarehouseProductsAtLocation,
  lookupByBarcodeScoped,
  lookupProductBySkuScoped,
  getProductTrackSerialScoped,
  recordProductSearchScoped,
  createCategoryScoped,
  updateCategoryScoped,
  deleteCategoryScoped,
  productsSetImageScoped,
  productsClearImageScoped,
  productsListImagesScoped,
  getRecipeScoped,
  setRecipeScoped,
  deleteRecipeScoped,
} from '@/api/products';

// tauri-specta rc.29 generated commands forward an optional InvokeOptions
// argument, so loggedInvoke now receives a trailing undefined options arg.
// Assert the exact call tuple strictly: toHaveBeenCalledWith would treat a
// trailing undefined as redundant, while toStrictEqual pins the arity.
const expectSingleInvoke = (expected: unknown[]) => {
  expect(mockInvoke.mock.calls).toStrictEqual([expected]);
};

describe('products.ts API contract', () => {
  const TOKEN = 'tok_prod';

  beforeEach(() => {
    vi.clearAllMocks();
  });


  it('createProductScoped calls correct command', async () => {
    const args = {
      sku: 'SKU-002',
      name: 'Scoped Product',
      priceMinor: 5000,
      currency: 'IDR',
      initialStock: 5,
      taxRateIds: [],
    };
    mockInvoke.mockResolvedValue({ sku: 'SKU-002' });
    await createProductScoped(TOKEN, args);
    expectSingleInvoke(['create_product_scoped', {
      sessionToken: TOKEN,
      args,
    }, undefined]);
  });


  it('updateProductScoped calls correct command', async () => {
    const args = { sku: 'SKU-001', name: 'Updated', priceMinor: 15000, currency: 'IDR', taxRateIds: [] };
    mockInvoke.mockResolvedValue({ sku: 'SKU-001' });
    await updateProductScoped(TOKEN, args);
    expectSingleInvoke(['update_product_scoped', {
      sessionToken: TOKEN,
      args,
    }, undefined]);
  });


  it('deleteProductScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await deleteProductScoped(TOKEN, 'SKU-001');
    expectSingleInvoke(['delete_product_scoped', {
      sessionToken: TOKEN,
      args: { sku: 'SKU-001' },
    }, undefined]);
  });

  // Moved rather than dropped, and this was the ONLY wire-shape pin on barcode lookup: the suite
  // had no `lookupByBarcodeScoped` case at all, so the command both shells register went unwired
  // in tests while the one no shell registers had one. The `barcode` key name is the point --
  // Tauri converts the command's outer name and nothing inside the payload.
  it('lookupByBarcodeScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(null);
    await lookupByBarcodeScoped(TOKEN, '123456');
    expectSingleInvoke(['lookup_by_barcode_scoped', {
      sessionToken: TOKEN,
      barcode: '123456',
    }, undefined]);
  });

  it('recordProductSearchScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await recordProductSearchScoped(TOKEN, 'SKU-001');
    expectSingleInvoke(['record_product_search_scoped', {
      sessionToken: TOKEN,
      sku: 'SKU-001',
    }, undefined]);
  });

  it('propagates errors', async () => {
    mockInvoke.mockRejectedValue(new Error('sku duplicate'));
    await expect(
      createProductScoped(TOKEN, {
                sku: 'DUP',
        name: 'Dup',
        priceMinor: 0,
        currency: 'IDR',
        initialStock: 0,
        taxRateIds: [],
      })
    ).rejects.toThrow('sku duplicate');
  });

  it('passes return type through', async () => {
    mockInvoke.mockResolvedValue({ sku: 'SKU-NEW' });
    const result = await createProductScoped(TOKEN, {
            sku: 'SKU-NEW',
      name: 'Product',
      priceMinor: 10000,
      currency: 'IDR',
      initialStock: 10,
      taxRateIds: [],
    });
    expect(result.sku).toBe('SKU-NEW');
  });

  // api/products.ts carried 14 dark statements, and two of them were not
  // "another door" at all:
  //
  //  * listWarehouseProductsAtLocation is the one wrapper that routes to the
  //    DESKTOP bindings (the tablet registers a scoped twin with no location
  //    id). Calling the tablet twin here would typecheck — both exist — and
  //    would silently answer the wrong question.
  //  * recordProductSearchScoped is fire-and-forget (ADR #37 D3): its .catch
  //    is the whole promise that a tracking failure never fails an
  //    add-to-cart. A wrapper that rethrew would break the till for a
  //    popularity stat.
  it('defaults the paging pair to null and passes them through when given', async () => {
    mockInvoke.mockResolvedValue([]);
    await listProductsScoped(TOKEN);
    expectSingleInvoke([
      'list_products_scoped',
      { sessionToken: TOKEN, limit: null, offset: null },
      undefined,
    ]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue([]);
    await listProductsScoped(TOKEN, 50, 100);
    expectSingleInvoke([
      'list_products_scoped',
      { sessionToken: TOKEN, limit: 50, offset: 100 },
      undefined,
    ]);
  });

  it('passes the stock adjustment result and the category list through', async () => {
    const adjustArgs = { sku: 'SKU-1', delta: -2, reason: 'wastage' } as unknown as Parameters<
      typeof adjustStockScoped
    >[1];
    mockInvoke.mockResolvedValue(8);
    await expect(adjustStockScoped(TOKEN, adjustArgs)).resolves.toBe(8);
    expectSingleInvoke(['adjust_stock_scoped', { sessionToken: TOKEN, args: adjustArgs }, undefined]);

    mockInvoke.mockReset();
    const categories = [{ id: 'cat-1', name: 'Drinks' }];
    mockInvoke.mockResolvedValue(categories);
    await expect(listCategoriesScoped(TOKEN)).resolves.toBe(categories);
    expectSingleInvoke(['list_categories_scoped', { sessionToken: TOKEN }, undefined]);
  });

  it('routes the warehouse read to the desktop-only door', async () => {
    mockInvoke.mockResolvedValue([]);
    await listWarehouseProductsAtLocation(TOKEN, 'loc-1');
    expectSingleInvoke([
      'list_warehouse_products_at_location',
      { sessionToken: TOKEN, locationId: 'loc-1' },
      undefined,
    ]);
  });

  it('swallows a failed search-tracking write and warns instead', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const err = new Error('tracking offline');
    mockInvoke.mockRejectedValueOnce(err);
    await expect(recordProductSearchScoped(TOKEN, 'SKU-1')).resolves.toBeUndefined();
    expect(warn).toHaveBeenCalledWith('record_product_search_scoped failed (ignored)', err);
    warn.mockRestore();
  });

  it('passes the serial-number flag and the SKU lookup through', async () => {
    mockInvoke.mockResolvedValue(true);
    await expect(getProductTrackSerialScoped(TOKEN, 'SKU-1')).resolves.toBe(true);
    expectSingleInvoke([
      'get_product_track_serial_scoped',
      { sessionToken: TOKEN, sku: 'SKU-1' },
      undefined,
    ]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue(null);
    await expect(lookupProductBySkuScoped(TOKEN, 'SKU-2')).resolves.toBeNull();
    expectSingleInvoke([
      'lookup_product_by_sku_scoped',
      { sessionToken: TOKEN, sku: 'SKU-2' },
      undefined,
    ]);
  });

  it('drives the category doors', async () => {
    const createArgs = { name: 'Drinks', colour: '#112233' } as unknown as Parameters<
      typeof createCategoryScoped
    >[1];
    mockInvoke.mockResolvedValue({ id: 'cat-1' });
    await expect(createCategoryScoped(TOKEN, createArgs)).resolves.toEqual({ id: 'cat-1' });
    expectSingleInvoke(['create_category_scoped', { sessionToken: TOKEN, args: createArgs }, undefined]);

    mockInvoke.mockReset();
    const updateArgs = { id: 'cat-1', name: 'Beverages' } as unknown as Parameters<
      typeof updateCategoryScoped
    >[1];
    mockInvoke.mockResolvedValue({ id: 'cat-1' });
    await expect(updateCategoryScoped(TOKEN, updateArgs)).resolves.toEqual({ id: 'cat-1' });
    expectSingleInvoke([
      'update_category_scoped',
      { sessionToken: TOKEN, args: updateArgs },
      undefined,
    ]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue({ affected_products: 3 });
    await expect(deleteCategoryScoped(TOKEN, 'cat-1')).resolves.toEqual({ affected_products: 3 });
    expectSingleInvoke([
      'delete_category_scoped',
      { sessionToken: TOKEN, args: { id: 'cat-1' } },
      undefined,
    ]);
  });

  it('drives the image doors', async () => {
    mockInvoke.mockResolvedValue('0123456789abcdef');
    await expect(productsSetImageScoped(TOKEN, 'SKU-1', 2, '/tmp/p.png')).resolves.toBe(
      '0123456789abcdef',
    );
    expectSingleInvoke([
      'products_set_image_scoped',
      { sessionToken: TOKEN, productId: 'SKU-1', slot: 2, sourcePath: '/tmp/p.png' },
      undefined,
    ]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue(null);
    await expect(productsClearImageScoped(TOKEN, 'SKU-1', 2)).resolves.toBeUndefined();
    expectSingleInvoke([
      'products_clear_image_scoped',
      { sessionToken: TOKEN, productId: 'SKU-1', slot: 2 },
      undefined,
    ]);

    mockInvoke.mockReset();
    const images = [{ product_id: 'SKU-1', slot: 1, hash: 'abcdef' }];
    mockInvoke.mockResolvedValue(images);
    await expect(productsListImagesScoped(TOKEN, 'SKU-1')).resolves.toBe(images);
    expectSingleInvoke([
      'products_list_images_scoped',
      { sessionToken: TOKEN, productId: 'SKU-1' },
      undefined,
    ]);
  });

  it('drives the recipe doors', async () => {
    const recipe = [{ ingredient_sku: 'SKU-MILK', quantity: 2 }];
    mockInvoke.mockResolvedValue(recipe);
    await expect(getRecipeScoped(TOKEN, 'SKU-LATTE')).resolves.toBe(recipe);
    expectSingleInvoke([
      'get_recipe_scoped',
      { sessionToken: TOKEN, parentProductId: 'SKU-LATTE' },
      undefined,
    ]);

    mockInvoke.mockReset();
    const setArgs = { parentProductId: 'SKU-LATTE', ingredients: [] } as unknown as Parameters<
      typeof setRecipeScoped
    >[1];
    mockInvoke.mockResolvedValue(recipe);
    await expect(setRecipeScoped(TOKEN, setArgs)).resolves.toBe(recipe);
    expectSingleInvoke(['set_recipe_scoped', { sessionToken: TOKEN, args: setArgs }, undefined]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue(2);
    await expect(deleteRecipeScoped(TOKEN, 'SKU-LATTE')).resolves.toBe(2);
    expectSingleInvoke([
      'delete_recipe_scoped',
      { sessionToken: TOKEN, parentProductId: 'SKU-LATTE' },
      undefined,
    ]);
  });
});
