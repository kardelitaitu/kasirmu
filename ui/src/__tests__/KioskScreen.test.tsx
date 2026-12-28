import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act } from 'react';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import kioskFtl from '@/locales/kiosk.ftl?raw';

const {
  mockListProducts,
  mockListCategories,
  mockStartSaleScoped,
  mockAddLineScoped,
  mockCompleteSaleScoped,
  mockListTablesScoped,
  mockCreateTableScoped,
  mockAssignTableOrderScoped,
  mockCreateKdsOrderFromSaleScoped,
} = vi.hoisted(() => ({
  mockListProducts: vi.fn(),
  mockListCategories: vi.fn(),
  mockStartSaleScoped: vi.fn().mockResolvedValue({ cartId: 'cart-123' }),
  mockAddLineScoped: vi.fn().mockResolvedValue({ lineId: 'line-1' }),
  mockCompleteSaleScoped: vi.fn().mockResolvedValue({
    saleId: 'sale-kiosk-99',
    receiptNumber: 'RCP-KIOSK-001',
    lineCount: 1,
    total: { minor_units: 15000, currency: 'IDR' },
  }),
  mockListTablesScoped: vi.fn().mockResolvedValue([{ id: 'tbl-1', name: 'Table 4', capacity: 4, active: true }]),
  mockCreateTableScoped: vi.fn().mockResolvedValue({ id: 'tbl-created', name: 'Table 9', capacity: 4, active: true }),
  mockAssignTableOrderScoped: vi.fn().mockResolvedValue({}),
  mockCreateKdsOrderFromSaleScoped: vi.fn().mockResolvedValue([]),
}));

vi.mock('@/api/products', () => ({
  listProducts: () => mockListProducts(),
  listProductsScoped: () => mockListProducts(),
  listCategories: () => mockListCategories(),
  listCategoriesScoped: () => mockListCategories(),
}));

vi.mock('@/api/sales', () => ({
  startSaleScoped: (...args: unknown[]) => mockStartSaleScoped(...args),
  addLineScoped: (...args: unknown[]) => mockAddLineScoped(...args),
  completeSaleScoped: (...args: unknown[]) => mockCompleteSaleScoped(...args),
  // KIOSK-PRE-TAX-TOTAL-01: the kiosk now prices its cart through the
  // lines-based preview before naming a payable. These fixtures have no tax
  // configured, so the preview echoes the line sum and every total these cases
  // already asserted stays the same.
  previewPromotedTotalFromLinesScoped: (
    _token: unknown,
    args: { lines: Array<{ unitPriceMinor: number; qty: number }> },
  ) => {
    const sum = args.lines.reduce((s, l) => s + l.unitPriceMinor * l.qty, 0);
    return Promise.resolve({ baseTotalMinor: sum, totalMinor: sum, discounts: [] });
  },
}));

vi.mock('@/api/tables', () => ({
  listTablesScoped: (...args: unknown[]) => mockListTablesScoped(...args),
  createTableScoped: (...args: unknown[]) => mockCreateTableScoped(...args),
  assignTableOrderScoped: (...args: unknown[]) => mockAssignTableOrderScoped(...args),
}));

vi.mock('@/api/kds', () => ({
  createKdsOrderFromSaleScoped: (...args: unknown[]) => mockCreateKdsOrderFromSaleScoped(...args),
}));

// Kiosk renders prices/totals via the store default currency (IDR fixtures).
vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

import KioskScreen from '@/features/kiosk/KioskScreen';

// KioskScreen uses useToast — must wrap in ToastProvider via renderWithProviders.
const renderKiosk = (ftl: string) => renderWithProviders(<KioskScreen />, ftl);

const sampleProducts = [
  { sku: 'SKU-001', name: 'Indomie Goreng', category: 'cat-food', price: { minor_units: 3500, currency: 'IDR' }, barcode: '8991002100110', in_stock: true, stock_qty: 100, tax_rate_ids: [], created_at: '', price_updated_at: '' },
  { sku: 'SKU-002', name: 'Teh Botol Sosro', category: 'cat-drink', price: { minor_units: 5000, currency: 'IDR' }, barcode: '8991002100220', in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: '', price_updated_at: '' },
  { sku: 'SKU-003', name: 'Nasi Goreng Spesial', category: 'cat-food', price: { minor_units: 15000, currency: 'IDR' }, barcode: null, in_stock: true, stock_qty: 20, tax_rate_ids: [], created_at: '', price_updated_at: '' },
  { sku: 'SKU-004', name: 'Aqua 600ml', category: 'cat-drink', price: { minor_units: 3000, currency: 'IDR' }, barcode: '8991002100330', in_stock: true, stock_qty: 3, tax_rate_ids: [], created_at: '', price_updated_at: '' },
];

const sampleCategories = [
  { id: 'cat-food', name: 'Makanan', colour: '#e74c3c' },
  { id: 'cat-drink', name: 'Minuman', colour: '#3498db' },
];



describe('KioskScreen', () => {
  it('loads and displays products', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
    expect(screen.getByText('Nasi Goreng Spesial')).toBeInTheDocument();
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();
  });

  it('renders category filter buttons', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('All')).toBeInTheDocument();
    });
    expect(screen.getByText('Makanan')).toBeInTheDocument();
    expect(screen.getByText('Minuman')).toBeInTheDocument();
  });

  it('filters products by category', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Minuman'));

    expect(screen.queryByText('Indomie Goreng')).not.toBeInTheDocument();
    expect(screen.queryByText('Nasi Goreng Spesial')).not.toBeInTheDocument();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
    expect(screen.getByText('Aqua 600ml')).toBeInTheDocument();
  });

  it('shows all products when All category is selected', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Makanan'));
    expect(screen.queryByText('Teh Botol Sosro')).not.toBeInTheDocument();

    await userEvent.click(screen.getByText('All'));
    expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
  });

  it('adds product to cart when clicked', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Indomie Goreng'));

    await waitFor(() => {
      expect(screen.getByText('Checkout')).toBeInTheDocument();
    });
  });

  it('shows cart items after adding products', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Teh Botol Sosro'));

    await waitFor(() => {
      const indomieItems = screen.getAllByText(/Indomie/);
      expect(indomieItems.length).toBeGreaterThanOrEqual(2);
    });
    expect(screen.getAllByText(/Teh Botol/).length).toBeGreaterThanOrEqual(1);
  });

  it('shows attract screen after idle timeout', async () => {
    vi.useFakeTimers();
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await act(async () => {
      vi.advanceTimersByTime(61000);
    });
    vi.useRealTimers();

    expect(screen.getByText('Tap to start')).toBeInTheDocument();
  });

  it('exits attract screen on click', async () => {
    vi.useFakeTimers();
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await act(async () => {
      vi.advanceTimersByTime(61000);
    });
    vi.useRealTimers();

    expect(screen.getByText('Tap to start')).toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(screen.getByText('Tap to start'));

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });
  });

  // ── "Payment processed!" must be a claim the code can support ──────────
  //
  // The Pay button (:164-168) toasts `kiosk-pay-success` — "Payment processed!" /
  // "Pembayaran berhasil!" — and clears local state. It calls NO sales API: the file
  // imports nothing from `@/api/sales` (`listProductsScoped` and
  // `listCategoriesScoped` are the only API imports) and contains no dynamic import.
  //
  // So a customer taps Pay, the kiosk tells them the payment succeeded, and NO SALE
  // EXISTS: no revenue recorded, no stock deducted, nothing for reconciliation. On a
  // CUSTOMER-FACING device with no staff in the loop, that is the strongest claim the
  // UI can make about money and the one it is least entitled to.
  //
  // This is not a demo shell: `register.tsx` registers the route behind the real
  // backend feature `Feature::SelfServiceKiosk` (`crates/kasirmu-core/src/features.rs:499`)
  // with a nav item, and no plan or record documents the gap.
  //
  // A SOURCE check, because the fix is to wire a sale (or to stop claiming one) and
  // the defect is the ABSENCE of a call — which a render test can only observe as
  // "a toast appeared", the same thing it observes when the call succeeds.
  it('does not claim the payment was processed without recording a sale', () => {
    const src = readFileSync(resolve(__dirname, '../features/kiosk/KioskScreen.tsx'), 'utf-8');
    // Strip comments before matching: a fix would explain itself in prose.
    const code = src
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/\/\/[^\n]*/g, '');

    // ANY claim that the selection reached a system, not just the original one.
    //
    // The first version of this guard looked for `kiosk-pay-success` alone, so when
    // the replacement copy said "Order sent to the counter" it stayed GREEN — while
    // sending nothing anywhere. A guard keyed to one string cannot see the next
    // wording. This one matches the CLAIM SHAPE (paid / processed / recorded / sent /
    // submitted), so a third overclaim fails here too.
    const CLAIM = new RegExp(
      'kiosk-(pay-success|order-submitted|order-sent|payment-processed)|'
      + "\\b(processed|paid|recorded|sent|submitted)\\b",
      'i',
    );
    // The toast message keys this screen actually raises from the Pay handler.
    const payAt = code.indexOf('kiosk-checkout-pay');
    const handler = code.slice(payAt, payAt + 400);
    const claimsSuccess = CLAIM.test(handler);
    const performsAWrite =
      /completeSaleScoped|startSaleScoped|finalizeSale|printSalesReceipt|createKdsOrderFromSaleScoped|openCashDrawerScoped/.test(
        code,
      ) ||
      /from '@\/api\/sales'/.test(code) ||
      /import\(/.test(code);

    expect(
      claimsSuccess && !performsAWrite,
      'the kiosk pay handler claims an outcome (paid/processed/recorded/sent/submitted) '
      + 'while performing none of the seven operations a sale path does — either wire '
      + 'one or state only what happens',
    ).toBe(false);
  });

  // ── The attract screen must also DISCARD the abandoned order ───────────
  //
  // `resetIdle` clears only the `idle` flag. `setCart([])` and `setCheckout(false)`
  // exist on the PAY handler alone (:138-139), so an order abandoned at the attract
  // screen survives into the next customer's session.
  //
  // The consequence is not cosmetic and this is a CUSTOMER-FACING device with no
  // staff in the loop:
  //
  //   1. Customer A adds items and taps Checkout, then walks away.
  //   2. 60 s pass; the attract screen appears.
  //   3. Customer B taps "Tap to start".
  //   4. `idle` goes false and `checkout` is STILL TRUE — so B lands on A's
  //      checkout total, sees A's items, and can tap Pay.
  //
  // Both existing idle cases start from an EMPTY cart and no checkout, so neither
  // can observe it: idle-with-an-order is the state that matters and nothing
  // constructed it.
  it('discards an abandoned order when the attract screen is dismissed', async () => {
    // FAKE TIMERS FROM THE START, and every interaction goes through `fireEvent`.
    //
    // The first draft enabled fake timers only before the idle advance, which cannot
    // work: the mount effect (:57-61) and every `resetIdle` install their timer with
    // whatever `setTimeout` is current AT THAT MOMENT. Clicks made under real timers
    // left a real timer pending, so `advanceTimersByTime` had nothing of its own to
    // fire — measured, the checkout screen was still up after advancing 61 s.
    vi.useFakeTimers();
    try {
      mockListProducts.mockResolvedValue(sampleProducts);
      mockListCategories.mockResolvedValue(sampleCategories);
      await renderKiosk(kioskFtl);

      await act(async () => {
        await Promise.resolve();
      });

      // Customer A builds an order and opens checkout.
      fireEvent.click(screen.getByText('Indomie Goreng'));
      fireEvent.click(screen.getByText('Checkout'));
      expect(screen.getByText('Pay'), 'A is at the checkout step').toBeInTheDocument();

      // A walks away; the kiosk idles out. The idle listener is on `window`
      // click/touch/keydown (:63-73), so every interaction resets the timer.
      await act(async () => {
        vi.advanceTimersByTime(61000);
      });
      expect(
        screen.getByText('Tap to start'),
        'the kiosk must idle out while a checkout is open',
      ).toBeInTheDocument();

      // Customer B starts a session.
      fireEvent.click(screen.getByText('Tap to start'));

      expect(
        screen.queryByText('Pay'),
        'customer B landed on customer A\'s checkout — the abandoned order, its total, '
        + 'and the Pay button all survived the attract screen',
      ).toBeNull();
      // The cart region renders ONLY when the cart is non-empty (KioskScreen:209), so
      // its absence is the assertion — there is no "Cart is empty" string on this
      // screen, which the first draft of this case assumed.
      expect(
        screen.queryByRole('region', { name: /cart/i }),
        'the abandoned cart must be gone, not merely off the checkout step',
      ).toBeNull();
    } finally {
      // IN A `finally`: the first draft restored real timers after the assertions, so
      // a failure left them installed and broke the SEVEN cases below it — a test that
      // fails loudly is fine, one that poisons its neighbours is not.
      vi.useRealTimers();
    }
  });

  it('increments quantity when same product is added again', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    const productCard1 = screen.getAllByText('Indomie Goreng');
    await userEvent.click(productCard1[0]!);
    const productCard2 = screen.getAllByText('Indomie Goreng');
    await userEvent.click(productCard2[0]!);

    await waitFor(() => {
      expect(screen.getByText('Checkout')).toBeInTheDocument();
    });
  });

  it('opens checkout screen when Checkout is clicked', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Indomie Goreng'));

    await userEvent.click(screen.getByText('Checkout'));

    await waitFor(() => {
      expect(screen.getByText(/Checkout/)).toBeInTheDocument();
    });
  });

  it('shows low stock badge for products with stock <= 5', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText(/3 left/)).toBeInTheDocument();
    });
  });

  it('shows back button in checkout', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /back/i })).toBeInTheDocument();
    });
  });

  it('shows a retry surface when the menu fails to load', async () => {
    mockListProducts.mockRejectedValue(new Error('boom'));
    mockListCategories.mockRejectedValue(new Error('boom'));
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Failed to load the menu')).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('recovers after retry when the menu load succeeds', async () => {
    mockListProducts.mockRejectedValueOnce(new Error('boom'));
    mockListCategories.mockRejectedValueOnce(new Error('boom'));
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Failed to load the menu')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByRole('button', { name: /retry/i }));

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });
    expect(screen.queryByText('Failed to load the menu')).not.toBeInTheDocument();
  });

  it('toggles dining mode and accepts table number', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Dine In')).toBeInTheDocument();
    });

    const tableInput = screen.getByLabelText(/table number/i);
    expect(tableInput).toBeInTheDocument();
    await userEvent.type(tableInput, '8');
    expect(tableInput).toHaveValue('8');

    await userEvent.click(screen.getByRole('radio', { name: /takeaway/i }));
    expect(screen.queryByLabelText(/table number/i)).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole('radio', { name: /dine in/i }));
    expect(screen.getByLabelText(/table number/i)).toBeInTheDocument();
  });

  it('opens modifier modal when tapping a customizable item and adds with modifiers', async () => {
    const customizableProduct = {
      sku: 'SKU-MOD-01',
      name: 'Kopi Susu Gula Aren',
      category: 'cat-drink',
      price: { minor_units: 18000, currency: 'IDR' },
      barcode: null,
      in_stock: true,
      stock_qty: 30,
      tax_rate_ids: [],
      created_at: '',
      price_updated_at: '',
      notes: JSON.stringify([
        {
          id: 'grp-ice',
          name: 'Ice Level',
          minSelections: 1,
          maxSelections: 1,
          modifiers: [
            { id: 'opt-normal-ice', name: 'Normal Ice', priceMinor: 0 },
            { id: 'opt-less-ice', name: 'Less Ice', priceMinor: 1000 },
          ],
        },
      ]),
    };
    mockListProducts.mockResolvedValue([...sampleProducts, customizableProduct]);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Kopi Susu Gula Aren')).toBeInTheDocument();
    });
    expect(screen.getByText('Customizable')).toBeInTheDocument();

    await userEvent.click(screen.getByText('Kopi Susu Gula Aren'));

    await waitFor(() => {
      expect(screen.getByText('Ice Level')).toBeInTheDocument();
    });
    expect(screen.getByText('Less Ice')).toBeInTheDocument();

    await userEvent.click(screen.getByText('Less Ice'));
    const confirmBtn = screen.getByRole('button', { name: /confirm|add/i });
    await userEvent.click(confirmBtn);

    await waitFor(() => {
      expect(screen.getByText('Less Ice')).toBeInTheDocument();
    });
    expect(screen.getByText('Checkout')).toBeInTheDocument();
  });

  it('places order via Pay at Cashier, dispatches KDS ticket, and assigns table', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    mockStartSaleScoped.mockResolvedValue({ cartId: 'cart-kiosk-101' });
    mockCompleteSaleScoped.mockResolvedValue({
      saleId: 'sale-kiosk-101',
      receiptNumber: 'RCP-2026-101',
      lineCount: 1,
      total: { minor_units: 3500, currency: 'IDR' },
    });
    mockListTablesScoped.mockResolvedValue([{ id: 'tbl-4', name: 'Table 4', capacity: 4, active: true }]);
    mockCreateKdsOrderFromSaleScoped.mockResolvedValue([]);

    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    const tableInput = screen.getByLabelText(/table number/i);
    await userEvent.type(tableInput, '4');

    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));

    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Pay'));

    await waitFor(() => {
      expect(mockStartSaleScoped).toHaveBeenCalled();
    });
    expect(mockAddLineScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        cartId: 'cart-kiosk-101',
        sku: 'SKU-001',
        qty: 1,
      }),
    );
    expect(mockCompleteSaleScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        cartId: 'cart-kiosk-101',
        paymentMethod: 'counter',
      }),
    );
    expect(mockAssignTableOrderScoped).toHaveBeenCalledWith(
      expect.any(String),
      'tbl-4',
      'sale-kiosk-101',
    );
    expect(mockCreateKdsOrderFromSaleScoped).toHaveBeenCalledWith(
      expect.any(String),
      'sale-kiosk-101',
    );

    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });
    expect(screen.getByText(/RCP-2026-101/)).toBeInTheDocument();
    expect(screen.getByText(/Table 4/)).toBeInTheDocument();
  });

  it('serializes modifiers into modifiersJson, auto-creates missing table, and dismisses on Done', async () => {
    const customizableProduct = {
      sku: 'SKU-MOD-02',
      name: 'Nasi Goreng Seafood',
      category: 'cat-food',
      price: { minor_units: 25000, currency: 'IDR' },
      barcode: null,
      in_stock: true,
      stock_qty: 15,
      tax_rate_ids: [],
      created_at: '',
      price_updated_at: '',
      notes: JSON.stringify([
        {
          id: 'grp-topping',
          name: 'Topping',
          minSelections: 1,
          maxSelections: 1,
          modifiers: [
            { id: 'opt-egg', name: 'Telur Ceplok', priceMinor: 3000 },
          ],
        },
      ]),
    };
    mockListProducts.mockResolvedValue([...sampleProducts, customizableProduct]);
    mockListCategories.mockResolvedValue(sampleCategories);
    mockStartSaleScoped.mockResolvedValue({ cartId: 'cart-kiosk-999' });
    mockCompleteSaleScoped.mockResolvedValue({
      saleId: 'sale-kiosk-999',
      receiptNumber: 'RCP-2026-999',
      lineCount: 1,
      total: { minor_units: 28000, currency: 'IDR' },
    });
    mockListTablesScoped.mockResolvedValue([{ id: 'tbl-1', name: 'Table 1', capacity: 4, active: true }]);
    mockCreateTableScoped.mockResolvedValue({ id: 'tbl-99-new', name: 'Table 99', capacity: 4, active: true });
    mockCreateKdsOrderFromSaleScoped.mockResolvedValue([]);

    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Seafood')).toBeInTheDocument();
    });

    const tableInput = screen.getByLabelText(/table number/i);
    await userEvent.type(tableInput, '99');

    await userEvent.click(screen.getByText('Nasi Goreng Seafood'));
    await waitFor(() => {
      expect(screen.getByText('Topping')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Telur Ceplok'));
    const confirmBtn = screen.getByRole('button', { name: /confirm|add/i });
    await userEvent.click(confirmBtn);

    await userEvent.click(screen.getByText('Checkout'));

    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Pay'));

    await waitFor(() => {
      expect(mockAddLineScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          cartId: 'cart-kiosk-999',
          sku: 'SKU-MOD-02',
          modifiersJson: expect.stringContaining('Telur Ceplok'),
        }),
      );
    });

    expect(mockCreateTableScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        name: 'Table 99',
      }),
    );
    expect(mockAssignTableOrderScoped).toHaveBeenCalledWith(
      expect.any(String),
      'tbl-99-new',
      'sale-kiosk-999',
    );

    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });
    expect(screen.getByText(/RCP-2026-999/)).toBeInTheDocument();

    const doneBtn = screen.getByRole('button', { name: /done/i });
    await userEvent.click(doneBtn);

    await waitFor(() => {
      expect(screen.getByText('Tap to start')).toBeInTheDocument();
    });
  });

  it('completes QRIS payment flow and confirms order', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    mockStartSaleScoped.mockResolvedValue({ cartId: 'cart-qris-202' });
    mockCompleteSaleScoped.mockResolvedValue({
      saleId: 'sale-qris-202',
      receiptNumber: 'RCP-QRIS-202',
      lineCount: 1,
      total: { minor_units: 3500, currency: 'IDR' },
    });

    await renderKiosk(kioskFtl);

    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));

    await waitFor(() => {
      expect(screen.getByText('Pay with QRIS')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Pay with QRIS'));

    await waitFor(() => {
      expect(screen.getByRole('heading', { name: /scan with your payment app/i })).toBeInTheDocument();
    });

    const confirmPaymentBtn = screen.getByText('I received the payment');
    await userEvent.click(confirmPaymentBtn);

    await waitFor(() => {
      expect(mockCompleteSaleScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          cartId: 'cart-qris-202',
          paymentMethod: 'qris',
        }),
      );
    }, { timeout: 3000 });

    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });
    expect(screen.getByText(/RCP-QRIS-202/)).toBeInTheDocument();
  });
});

describe('KioskScreen — a double-tapped Pay places one order', () => {
  it('opens one sale when Pay is tapped twice', async () => {
    // KIOSK-DOUBLE-ORDER-01. `processOrder` starts with
    // `if (processingOrder || cart.length === 0) return;` and the Pay button with
    // `disabled={processingOrder}` -- both React state, so both are one render behind.
    // Two taps dispatched inside that window run the whole flow twice: a SECOND
    // startSaleScoped -> a second cart -> a second completeSaleScoped -> two sales,
    // two stock deductions, two kitchen tickets for one customer order. The kiosk
    // shows only the last success screen, and nothing on it ever says 'two'.
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    mockStartSaleScoped.mockImplementation(() => held);

    await renderKiosk(kioskFtl);
    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });

    const pay = screen.getByRole('button', { name: /^pay$/i });
    await act(async () => {
      fireEvent.click(pay);
      // The attribute React set is not authoritative for a live double tap.
      pay.removeAttribute('disabled');
      fireEvent.click(pay);
    });

    await waitFor(() => {
      expect(mockStartSaleScoped.mock.calls.length).toBeGreaterThan(0);
    });
    expect(
      mockStartSaleScoped.mock.calls.length,
      'a second tap started a second sale for the same order',
    ).toBe(1);

    release({ cartId: 'cart-kiosk-101' });
  });
});

describe('KioskScreen — the checkout carries an attempt id', () => {
  it('stamps completeSaleScoped with an attempt id', async () => {
    // KIOSK-NO-ATTEMPT-ID-01. `complete_sale_scoped` dedupes on `attemptId`
    // (CompleteSaleScopedArgs.attemptId, ui/src/api/sales.ts:443-445): a retry that
    // reuses the id replays the sale it already rang up, a fresh id rings up a
    // SECOND one. The kiosk sent none, so an order retried after a lost response
    // (the classic kiosk case: the customer tapped, the screen errored, they tapped
    // again) created two sales for one payment.
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    mockStartSaleScoped.mockResolvedValue({ cartId: 'cart-kiosk-201' });
    mockCompleteSaleScoped.mockResolvedValue({
      saleId: 'sale-kiosk-201',
      receiptNumber: 'RCP-2026-201',
      lineCount: 1,
      total: { minor_units: 3500, currency: 'IDR' },
    });

    await renderKiosk(kioskFtl);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => expect(screen.getByText('Pay')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^pay$/i }));

    await waitFor(() => expect(mockCompleteSaleScoped).toHaveBeenCalled());
    const args = mockCompleteSaleScoped.mock.calls[0]?.[1] as { attemptId?: string };
    expect(args.attemptId, 'the checkout sent no attempt id, so a retry cannot replay it').toMatch(
      /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i,
    );
  });

  it('reuses the same attempt id when the order is retried', async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    mockStartSaleScoped.mockResolvedValue({ cartId: 'cart-kiosk-202' });
    mockCompleteSaleScoped
      .mockRejectedValueOnce(new Error('response lost'))
      .mockResolvedValue({
        saleId: 'sale-kiosk-202',
        receiptNumber: 'RCP-2026-202',
        lineCount: 1,
        total: { minor_units: 3500, currency: 'IDR' },
      });

    await renderKiosk(kioskFtl);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => expect(screen.getByText('Pay')).toBeInTheDocument());

    await userEvent.click(screen.getByRole('button', { name: /^pay$/i }));
    await waitFor(() => expect(mockCompleteSaleScoped).toHaveBeenCalledTimes(1));
    // The cart survives a failed checkout, so the customer taps Pay again.
    await waitFor(() => expect(screen.getByRole('button', { name: /^pay$/i })).not.toBeDisabled());
    await userEvent.click(screen.getByRole('button', { name: /^pay$/i }));
    await waitFor(() => expect(mockCompleteSaleScoped).toHaveBeenCalledTimes(2));

    const first = mockCompleteSaleScoped.mock.calls[0]?.[1] as { attemptId?: string };
    const second = mockCompleteSaleScoped.mock.calls[1]?.[1] as { attemptId?: string };
    expect(second.attemptId, 'the retry sent no attempt id either').toBeTruthy();
    expect(second.attemptId, 'a retry minted a new attempt id, so it rang up a second sale').toBe(
      first.attemptId,
    );
  });

  it('mints a new attempt id for the next customer', async () => {
    // The other half of KIOSK-NO-ATTEMPT-ID-01: a retry must replay, but a SECOND
    // order must never be mistaken for one — a shared id across customers would let
    // the backend answer a brand-new order with the previous sale.
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    mockStartSaleScoped.mockResolvedValue({ cartId: 'cart-kiosk-301' });
    mockCompleteSaleScoped.mockResolvedValue({
      saleId: 'sale-kiosk-301',
      receiptNumber: 'RCP-2026-301',
      lineCount: 1,
      total: { minor_units: 3500, currency: 'IDR' },
    });

    await renderKiosk(kioskFtl);
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => expect(screen.getByText('Pay')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^pay$/i }));
    await waitFor(() => expect(mockCompleteSaleScoped).toHaveBeenCalledTimes(1));

    // The success screen's Done ends the session, then the next customer starts.
    await userEvent.click(screen.getByRole('button', { name: /done/i }));
    await waitFor(() => expect(screen.getByRole('button', { name: /kiosk attract/i })).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /kiosk attract/i }));
    await waitFor(() => expect(screen.getByText('Indomie Goreng')).toBeInTheDocument());
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => expect(screen.getByText('Pay')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^pay$/i }));
    await waitFor(() => expect(mockCompleteSaleScoped).toHaveBeenCalledTimes(2));

    const first = mockCompleteSaleScoped.mock.calls[0]?.[1] as { attemptId?: string };
    const second = mockCompleteSaleScoped.mock.calls[1]?.[1] as { attemptId?: string };
    expect(first.attemptId).toBeTruthy();
    expect(second.attemptId, 'the next customer replayed the previous sale').not.toBe(first.attemptId);
  });
});

/**
 * Cart stepping, sheet dismissals, refused wiring and the session countdown.
 *
 * The cases above read the screen; these drive the controls a customer
 * actually touches on the cart bar and the checkout header, plus the two
 * best-effort writes the sale survives without (a refused table assignment
 * and a refused kitchen ticket) and the idle timeout landing MID-CHAIN.
 */
describe('KioskScreen — cart steps, sheet dismissals and the session countdown', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  const openMenu = async () => {
    mockListProducts.mockResolvedValue(sampleProducts);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);
    await waitFor(() => {
      expect(screen.getByText('Indomie Goreng')).toBeInTheDocument();
    });
  };

  const cartQty = (): string | undefined | null =>
    document.querySelector('.kiosk-cart-item .kiosk-cart-controls span')?.textContent;

  it('steps a cart line up and drops it once it reaches zero', async () => {
    await openMenu();
    await userEvent.click(screen.getByText('Indomie Goreng'));
    expect(cartQty()).toBe('1');

    await userEvent.click(screen.getByRole('button', { name: 'Increase' }));
    expect(cartQty()).toBe('2');

    await userEvent.click(screen.getByRole('button', { name: 'Decrease' }));
    expect(cartQty()).toBe('1');

    // The last step down removes the line: the cart bar's own filter is what
    // keeps a zero-qty row from lingering as a free item.
    await userEvent.click(screen.getByRole('button', { name: 'Decrease' }));
    await waitFor(() => {
      expect(document.querySelector('.kiosk-cart-item')).toBeNull();
    });
  });

  const customizableProduct = {
    sku: 'SKU-MOD-CART',
    name: 'Kopi Susu Gula Aren',
    category: 'cat-drink',
    price: { minor_units: 18000, currency: 'IDR' },
    barcode: null,
    in_stock: true,
    stock_qty: 30,
    tax_rate_ids: [],
    created_at: '',
    price_updated_at: '',
    notes: JSON.stringify([
      {
        id: 'grp-ice',
        name: 'Ice Level',
        minSelections: 1,
        maxSelections: 1,
        modifiers: [
          { id: 'opt-normal-ice', name: 'Normal Ice', priceMinor: 0 },
          { id: 'opt-less-ice', name: 'Less Ice', priceMinor: 1000 },
        ],
      },
    ]),
  };

  it('closes the modifier sheet without adding a line', async () => {
    mockListProducts.mockResolvedValue([...sampleProducts, customizableProduct]);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);
    await waitFor(() => {
      expect(screen.getByText('Kopi Susu Gula Aren')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByText('Kopi Susu Gula Aren'));
    await waitFor(() => {
      expect(screen.getByText('Ice Level')).toBeInTheDocument();
    });

    // The sheet's own close control (ItemModifierModal.tsx:287-289) has to
    // reach the kiosk's onCloseModifiers, or a mis-tap would strand the sheet.
    const close = document.querySelector('.modifier-close-btn');
    expect(close).not.toBeNull();
    await userEvent.click(close as Element);
    await waitFor(() => {
      expect(screen.queryByText('Ice Level')).toBeNull();
    });
    expect(document.querySelector('.kiosk-cart-item')).toBeNull();
  });

  it('backs out of checkout with the cart intact', async () => {
    await openMenu();
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(document.querySelector('.kiosk-checkout')).not.toBeNull();
    });

    // aria-label comes from the shared 'back' key, which the kiosk bundle does
    // not carry, so the class is the stable handle.
    await userEvent.click(document.querySelector('.kiosk-checkout-back') as Element);
    await waitFor(() => {
      expect(screen.getByText('Teh Botol Sosro')).toBeInTheDocument();
    });
    expect(document.querySelector('.kiosk-cart-item')).not.toBeNull();
  });

  it('closes the QRIS sheet without recording a sale', async () => {
    await openMenu();
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));

    const qrisButton = await screen.findByText('Pay with QRIS');
    await waitFor(() => {
      expect(screen.getByText('Pay with QRIS')).toBeInTheDocument();
    });
    await userEvent.click(qrisButton);
    await waitFor(() => {
      expect(document.querySelector('.qris-close')).not.toBeNull();
    });

    await userEvent.click(document.querySelector('.qris-close') as Element);
    await waitFor(() => {
      expect(document.querySelector('.qris-close')).toBeNull();
    });
    expect(mockCompleteSaleScoped).not.toHaveBeenCalled();
    expect(document.querySelector('.kiosk-checkout')).not.toBeNull();
  });

  it('shows the recent-price hint only for a fresh price', async () => {
    const fresh = {
      ...sampleProducts[0]!,
      sku: 'SKU-FRESH',
      name: 'Ayam Geprek',
      price_updated_at: new Date().toISOString(),
    };
    const stale = {
      ...sampleProducts[1]!,
      sku: 'SKU-STALE',
      name: 'Es Teh Manis',
      price_updated_at: '2020-01-01T00:00:00.000Z',
    };
    mockListProducts.mockResolvedValue([fresh, stale]);
    mockListCategories.mockResolvedValue(sampleCategories);
    await renderKiosk(kioskFtl);
    await waitFor(() => {
      expect(screen.getByText('Ayam Geprek')).toBeInTheDocument();
    });

    // isPriceRecent answers true only inside the 24 h window; a stale stamp
    // must not paint the hint, or every card would carry one.
    expect(document.querySelectorAll('.kiosk-price-volatility-hint').length).toBe(1);
    const freshCard = screen.getByRole('button', { name: /Ayam Geprek/ });
    const staleCard = screen.getByRole('button', { name: /Es Teh Manis/ });
    expect(freshCard.querySelector('.kiosk-price-volatility-hint')).not.toBeNull();
    expect(staleCard.querySelector('.kiosk-price-volatility-hint')).toBeNull();
  });

  it('finishes the order when the table write and the kitchen ticket are refused', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    try {
      mockAssignTableOrderScoped.mockRejectedValueOnce(new Error('no table'));
      mockCreateKdsOrderFromSaleScoped.mockRejectedValueOnce(new Error('kds down'));
      await openMenu();
      await userEvent.type(screen.getByLabelText(/table number/i), '4');
      await userEvent.click(screen.getByText('Indomie Goreng'));
      await userEvent.click(screen.getByText('Checkout'));
      await waitFor(() => {
        expect(screen.getByText('Pay')).toBeInTheDocument();
      });
      await userEvent.click(screen.getByText('Pay'));

      // The sale is durable before either write, so a refusal is a warning,
      // never a failed order: the customer still sees the receipt.
      await waitFor(() => {
        expect(screen.getByText('Order Placed!')).toBeInTheDocument();
      });
      expect(warn).toHaveBeenCalledWith('assignTableOrderScoped failed', expect.any(Error));
      expect(warn).toHaveBeenCalledWith('createKdsOrderFromSale failed', expect.any(Error));
    } finally {
      warn.mockRestore();
    }
  });

  it('returns to the attract screen when the success countdown runs out', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openMenu();
    fireEvent.click(screen.getByText('Indomie Goreng'));
    fireEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });
    fireEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });

    await act(async () => {
      vi.advanceTimersByTime(11_000);
    });
    // shouldAdvanceTime lets real time move the fake clock too, so a
    // generous waitFor window covers a countdown interval that was
    // registered after the advance under CI load.
    await waitFor(
      () => {
        expect(screen.getByLabelText('Kiosk attract screen')).toBeInTheDocument();
      },
      { timeout: 15_000 },
    );
  });

  it('abandons the chain when the idle timeout lands between cart lines', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openMenu();
    fireEvent.click(screen.getByText('Indomie Goreng'));
    fireEvent.click(screen.getByText('Teh Botol Sosro'));
    fireEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });

    // Hold the FIRST line's write open: the idle timeout then fires while the
    // loop is parked, which is the only window in which the per-line session
    // check can see a dead session.
    const release: { current: ((value: { lineId: string }) => void) | null } = { current: null };
    mockAddLineScoped.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release.current = resolve as (value: { lineId: string }) => void;
        }),
    );
    fireEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(mockAddLineScoped).toHaveBeenCalledTimes(1);
    });

    await act(async () => {
      vi.advanceTimersByTime(61_000);
    });
    await act(async () => {
      release.current?.({ lineId: 'line-1' });
    });
    await waitFor(() => {
      expect(screen.getByLabelText('Kiosk attract screen')).toBeInTheDocument();
    });

    expect(mockCompleteSaleScoped).not.toHaveBeenCalled();
    // The second line is never even attempted: the loop returns before it.
    expect(mockAddLineScoped).toHaveBeenCalledTimes(1);
  });

  it('steps one line without disturbing the other', async () => {
    await openMenu();
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Teh Botol Sosro'));
    const lines = () => Array.from(document.querySelectorAll('.kiosk-cart-item'));
    expect(lines().length).toBe(2);

    // The updater maps over the WHOLE cart, so the untouched line takes the
    // identity arm: it must come back unchanged and still in the bar.
    // Two lines means two Increase controls: the FIRST belongs to the line
    // added first (the updater maps in cart order).
    await userEvent.click(screen.getAllByRole('button', { name: 'Increase' })[0]!);
    const qtys = Array.from(
      document.querySelectorAll('.kiosk-cart-item .kiosk-cart-controls span'),
    ).map((el) => el.textContent);
    expect(qtys).toEqual(['2', '1']);
    expect(lines().length).toBe(2);
  });

  it('reuses an existing table when the number already names one', async () => {
    mockListTablesScoped.mockResolvedValue([{ id: 'tbl-12', name: 'Table 12', capacity: 4, active: true }]);
    await openMenu();
    await userEvent.type(screen.getByLabelText(/table number/i), 'Table 12');
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });
    // A name that already reads as 'Table N' is used verbatim and matched
    // case-insensitively instead of being prefixed a second time.
    expect(mockCreateTableScoped).not.toHaveBeenCalled();
    // The sale id comes from whichever completeSale fixture this case inherited
    // (mockResolvedValue from an earlier case survives clearAllMocks).
    expect(mockAssignTableOrderScoped).toHaveBeenCalledWith(
      expect.any(String),
      'tbl-12',
      expect.stringMatching(/^sale-kiosk-/),
    );
  });

  it('keeps the sale when the idle timeout lands after it is recorded', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openMenu();
    fireEvent.click(screen.getByText('Indomie Goreng'));
    fireEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });

    const release: { current: ((value: unknown) => void) | null } = { current: null };
    mockCompleteSaleScoped.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release.current = resolve;
        }),
    );
    fireEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(mockCompleteSaleScoped).toHaveBeenCalledTimes(1);
    });

    await act(async () => {
      vi.advanceTimersByTime(61_000);
    });
    await act(async () => {
      release.current?.({
        saleId: 'sale-kiosk-late',
        receiptNumber: 'RCP-LATE-001',
        lineCount: 1,
        total: { minor_units: 3500, currency: 'IDR' },
      });
    });
    await waitFor(() => {
      expect(screen.getByLabelText('Kiosk attract screen')).toBeInTheDocument();
    });

    // Past the sale the writes still finish — a recorded sale is never left
    // half-wired — but the customer-facing success screen is skipped and the
    // attempt id is NOT rotated (the next customer must not inherit it).
    expect(mockCreateKdsOrderFromSaleScoped).toHaveBeenCalledWith(expect.any(String), 'sale-kiosk-late');
    expect(screen.queryByText('Order Placed!')).toBeNull();
  });

  it('creates a table named the way the customer typed it when none matches', async () => {
    mockListTablesScoped.mockResolvedValue([]);
    mockCreateTableScoped.mockResolvedValue({ id: 'tbl-77', name: 'Table 77', capacity: 4, active: true });
    await openMenu();
    await userEvent.type(screen.getByLabelText(/table number/i), 'Table 77');
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });

    // The create branch only runs when nothing matched, and it must not prefix
    // a second 'Table ' onto a name that already carries one.
    expect(mockCreateTableScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({ name: 'Table 77' }),
    );
    expect(mockAssignTableOrderScoped).toHaveBeenCalledWith(expect.any(String), 'tbl-77', expect.any(String));
  });

  it('places the order even when the table create answers nothing', async () => {
    mockListTablesScoped.mockResolvedValue([]);
    mockCreateTableScoped.mockResolvedValue(null);
    await openMenu();
    await userEvent.type(screen.getByLabelText(/table number/i), '9');
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });

    // A shell that answers no row leaves nothing to assign to; the sale still
    // stands, because the table wiring is best-effort.
    expect(mockCreateTableScoped).toHaveBeenCalled();
    expect(mockAssignTableOrderScoped).not.toHaveBeenCalled();
  });

  it('shows a takeaway receipt keyed by the sale id when no receipt number came back', async () => {
    mockCompleteSaleScoped.mockResolvedValueOnce({
      saleId: 'sale-kiosk-walkin',
      receiptNumber: '',
      lineCount: 1,
      total: { minor_units: 3500, currency: 'IDR' },
    });
    await openMenu();
    await userEvent.click(screen.getByRole('radio', { name: 'Takeaway' }));
    await userEvent.click(screen.getByText('Indomie Goreng'));
    await userEvent.click(screen.getByText('Checkout'));
    await waitFor(() => {
      expect(screen.getByText('Pay')).toBeInTheDocument();
    });
    await userEvent.click(screen.getByText('Pay'));
    await waitFor(() => {
      expect(screen.getByText('Order Placed!')).toBeInTheDocument();
    });

    // The success screen falls back to the sale id when the receipt number is
    // blank, and a takeaway order carries no table row at all.
    expect(screen.getByText(/sale-kiosk-walkin/)).toBeInTheDocument();
    expect(screen.queryByText(/Table 4/)).toBeNull();
  });
});

/*
 * Coverage ceiling, measured (KioskScreen.tsx, 303/305 statements, 132/141
 * branches over these four suites):
 *
 *   :232 `if (!sessionIsCurrent()) return null;` — the check that follows
 *        addKioskCartLines runs in the SAME microtask turn that returns from
 *        it, and every endSession() in this file is timer-driven (the idle
 *        timeout or the success countdown), so a lapse cannot land inside
 *        that gap. The case above reaches the per-line guard at :115 instead,
 *        which is the reachable half of the same contract.
 *   :986 `if (!customizingProduct) return;` — handleConfirmModifiers is only
 *        reachable from the modifier sheet, which renders only while
 *        customizingProduct is non-null (KioskScreen.tsx:739-740 returns
 *        null otherwise), so the guard is shadowed by the render.
 *   :948 the preview's catch arm needs previewPromotedTotalFromLinesScoped to
 *        reject; that door is mocked inline in the shared vi.mock factory with
 *        no handle a case can override without forking the factory.
 *   :801 `rawToken || ''` is the boot race where the kiosk mounts before the
 *        workspace token exists; every path in this suite mounts signed in.
 *   :85/:90 are the note arm of kioskModifiersJson (`item.note`) and its
 *        `?? []` twin: the kiosk has no note UI, so a note-bearing line cannot
 *        be produced from the screen.
 *   :134 `attemptId !== null` is always true by construction —
 *        claimKioskOrder mints the id before any payload is built.
 *   :970/:974 need a cart line that already carries modifiers to be re-tapped
 *        as a plain product with the same SKU; tapping a customizable product
 *        always reopens the sheet, and a wrapped line gets a fresh id.
 */
