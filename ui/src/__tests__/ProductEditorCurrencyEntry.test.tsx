// ── The product editors speak the store's currency, not IDR minor units ──
//
// The repo's UX rule (ui/src/__tests__/noMinorUnitsInUxCompliance.test.ts, and the
// contract comment in PurchaseOrderForm.tsx:20-36) is that an editable amount is
// entered the way a human reads money and converted at the boundary with
// parseMoneyInput / formatMoneyInput. The retail product editors were the
// exception: both bound their Price and Cost fields to raw minor-unit integers,
// refused fractional input, and labelled them "(IDR)" in the Fluent bundle.
//
// Measured on a USD product priced at $15.00 (1500 minor units):
//   field shows .......... 1500
//   label reads .......... Price (IDR)
//   typing "15" (dollars)  records 15 minor units = $0.15
// so the label named the wrong currency AND the number was in a different unit
// from every other money field on the screen.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import type { ProductDto } from '@/api/products';

const mockCurrency = vi.hoisted(() => ({ code: 'USD' as string }));

vi.mock('@/contexts/CurrencyContext', () => ({
  useOptionalCurrency: () => ({ currency: mockCurrency.code, setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
  useCurrency: () => ({ currency: mockCurrency.code, setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
}));

vi.mock('@/api/products', () => ({
  productsSetImageScoped: vi.fn(),
  productsClearImageScoped: vi.fn(),
  productsListImagesScoped: vi.fn().mockResolvedValue([]),
}));

import { EditProductModal } from '@/features/retail/EditProductModal';
import { AddProductModal } from '@/features/retail/AddProductModal';

function usdProduct(overrides: Partial<ProductDto> = {}): ProductDto {
  return {
    id: 'p-1',
    sku: 'SKU-1',
    name: 'Widget',
    category: null,
    price: { minor_units: 1500, currency: 'USD' },
    barcode: null,
    in_stock: true,
    stock_qty: 10,
    tax_rate_ids: [],
    created_at: '2026-12-01T00:00:00Z',
    price_updated_at: '2026-12-01T00:00:00Z',
    product_type: 'retail',
    cost_minor: 900,
    ...overrides,
  };
}

describe('product editors — money entry follows the currency', () => {
  beforeEach(() => {
    mockCurrency.code = 'USD';
  });

  it('labels the price with the product currency and shows the amount in it', () => {
    render(
      withFluent(
        <EditProductModal product={usdProduct()} isOpen onClose={vi.fn()} onSave={vi.fn()} />,
        salesFtl,
      ),
    );
    // The product is denominated in USD, so the label must say USD...
    expect(screen.getByText('Price (USD)')).toBeInTheDocument();
    // ...and $15.00 is entered as 15, not as 1500 minor units.
    expect((screen.getByLabelText('Price (USD)') as HTMLInputElement).value).toBe('15');
  });

  it('saves the price the operator typed in the currency units', () => {
    const onSave = vi.fn();
    render(
      withFluent(
        <EditProductModal product={usdProduct()} isOpen onClose={vi.fn()} onSave={onSave} />,
        salesFtl,
      ),
    );
    fireEvent.change(screen.getByLabelText('Price (USD)'), { target: { value: '12.50' } });
    fireEvent.click(screen.getByText('Save Changes'));
    const saved = onSave.mock.calls[0]![0] as ProductDto;
    expect(saved.price.minor_units).toBe(1250);
    expect(saved.price.currency).toBe('USD');
  });

  it('saves the cost the operator typed in the store currency', () => {
    const onSave = vi.fn();
    render(
      withFluent(
        <EditProductModal product={usdProduct()} isOpen onClose={vi.fn()} onSave={onSave} />,
        salesFtl,
      ),
    );
    fireEvent.change(screen.getByLabelText('Cost (USD)'), { target: { value: '9.99' } });
    fireEvent.click(screen.getByText('Save Changes'));
    const saved = onSave.mock.calls[0]![0] as ProductDto;
    expect(saved.cost_minor).toBe(999);
  });

  it('creates a product in the STORE currency, not a hardcoded IDR', () => {
    const onSave = vi.fn();
    render(
      withFluent(
        <AddProductModal categories={[]} isOpen onClose={vi.fn()} onSave={onSave} />,
        salesFtl,
      ),
    );
    fireEvent.change(screen.getByLabelText('SKU / Code'), { target: { value: 'NEW-1' } });
    fireEvent.change(screen.getByLabelText('Product Name'), { target: { value: 'New Thing' } });
    fireEvent.change(screen.getByLabelText('Price (USD)'), { target: { value: '7.50' } });
    fireEvent.click(screen.getByText('Save Changes'));
    const saved = onSave.mock.calls[0]![0] as ProductDto;
    expect(saved.price.currency).toBe('USD');
    expect(saved.price.minor_units).toBe(750);
  });
});
