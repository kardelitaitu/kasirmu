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
  lookupByBarcodeScoped,
  recordProductSearchScoped,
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
});
