import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import {
  assertAllInvokesHandled,
  recordUnmatchedInvoke,
  resetUnmatchedInvokes,
} from '@/__tests__/test-utils/invokeCoverage';
import { ToastProvider } from '@/components/Toast';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import InventoryAdjustmentScreen from '@/features/inventory/InventoryAdjustmentScreen';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const SAMPLE_PRODUCTS: any[] = [
  { sku: 'LATTE', name: 'Caffè Latte', price: { minor_units: 450, currency: 'USD' }, barcode: null, in_stock: true, stock_qty: 20, category: 'Beverages' },
  { sku: 'BAGEL', name: 'Plain Bagel', price: { minor_units: 250, currency: 'USD' }, barcode: '4901234567890', in_stock: true, stock_qty: 5, category: 'Food' },
  { sku: 'BROWNIE', name: 'Fudge Brownie', price: { minor_units: 295, currency: 'USD' }, barcode: null, in_stock: false, stock_qty: 0, category: 'Food' },
];

const { invokeMock } = vi.hoisted(() => ({
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  invokeMock: vi.fn() as any,
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}));

beforeEach(() => {
  invokeMock.mockClear();
  resetUnmatchedInvokes();
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === 'list_products_scoped') return Promise.resolve(SAMPLE_PRODUCTS);
    if (cmd === 'adjust_stock_scoped') return Promise.resolve(25);
    recordUnmatchedInvoke(cmd);
    return Promise.reject(new Error(`Unknown command: ${cmd}`));
  });
});

afterEach(() => assertAllInvokesHandled('InventoryAdjustmentScreen'));

describe('InventoryAdjustmentScreen', () => {
  it('renders title and step 1', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText(/inventory adjustment/i)).toBeInTheDocument();
    });
    expect(screen.getByText(/1\. select product/i)).toBeInTheDocument();
  });

  it('shows search input', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });
    expect(screen.getByPlaceholderText(/search by sku/i)).toBeInTheDocument();
  });

  it('shows hint text when no query', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText(/type to search for a product/i)).toBeInTheDocument();
    });
  });

  it('filters products by search', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });
    const searchInput = screen.getByRole('searchbox');
    await userEvent.type(searchInput, 'latte');
    await waitFor(() => {
      expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
    });
  });

  it('selects a product', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });
    const searchInput = screen.getByRole('searchbox');
    await userEvent.type(searchInput, 'latte');
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /caffè latte/i })).toBeInTheDocument();
    });
    await userEvent.click(screen.getByRole('option', { name: /caffè latte/i }));
    expect(screen.getByText('Caffè Latte')).toBeInTheDocument();
    expect(screen.getByText('$ 4,50')).toBeInTheDocument();
    expect(screen.getByText((c) => c.includes('20') && c.includes('in stock'))).toBeInTheDocument();
    expect(document.querySelector('.inv-adjust-stock--ok')).toBeInTheDocument();
  });

  it('applies low-stock status using custom product threshold', async () => {
    const customProduct = {
      sku: 'MUFFIN',
      name: 'Blueberry Muffin',
      price: { minor_units: 350, currency: 'USD' },
      barcode: null,
      in_stock: true,
      stock_qty: 12,
      low_stock_threshold: 15,
      category: 'Food',
    };
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_products_scoped') return Promise.resolve([customProduct]);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });

    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });
    await userEvent.type(screen.getByRole('searchbox'), 'muffin');
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /blueberry muffin/i })).toBeInTheDocument();
    });
    await userEvent.click(screen.getByRole('option', { name: /blueberry muffin/i }));
    expect(document.querySelector('.inv-adjust-stock--low')).toBeInTheDocument();
  });

  it('shows step 2 after product selected', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });
    const searchInput = screen.getByRole('searchbox');
    await userEvent.type(searchInput, 'bagel');
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /plain bagel/i })).toBeInTheDocument();
    });
    await userEvent.click(screen.getByRole('option', { name: /plain bagel/i }));
    await waitFor(() => {
      expect(screen.getByText(/2\. adjustment details/i)).toBeInTheDocument();
    });
    expect(screen.getByText(/quantity/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/reason/i)).toBeInTheDocument();
  });

  // A double submit on Apply must not apply the adjustment TWICE.
  //
  // `handleSubmit` sets `saving` and awaits; `saving` is STATE, so React commits it on
  // its next render -- after the second submit of a real double tap -- and the button's
  // own disabled state is not authoritative in the same task.
  //
  // The backend does NOT refuse the replay, and this is what distinguishes it from the
  // refused-replay screens. `adjust_stock_at_location_with_reason` mints a FRESH movement
  // id and INSERTs a delta row, then sets `new_qty = current_qty + delta`
  // (crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs:259-271). A stock
  // adjustment is a RELATIVE delta with no key to replay against, so two submissions
  // credit the quantity twice -- a silent stock gain or loss that only a physical count
  // would catch, and that then feeds the next adjustment.
  //
  // SHAPE 3 (round 139): both submits inside ONE act() batch, before React re-renders.
  it('applies a stock adjustment once for a double submit while the first is in flight', async () => {
    let releaseAdjust: (v: unknown) => void = () => {};
    const heldAdjust = new Promise((resolve) => { releaseAdjust = resolve; });
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_products_scoped') return Promise.resolve(SAMPLE_PRODUCTS);
      if (cmd === 'adjust_stock_scoped') return heldAdjust as never;
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });

    const user = userEvent.setup();
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });

    await user.type(screen.getByRole('searchbox'), 'latte');
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /caffè latte/i })).toBeInTheDocument();
    });
    await user.click(screen.getByRole('option', { name: /caffè latte/i }));
    await waitFor(() => {
      expect(screen.getByLabelText(/reason/i)).toBeInTheDocument();
    });

    // The qty field's accessible name is the whole label, which also carries the
    // "Current stock" hint; the reason is a <select>, not a textbox.
    const qtyInput = document.getElementById('inv-field-qty') as HTMLInputElement;
    await user.clear(qtyInput);
    await user.type(qtyInput, '5');
    fireEvent.change(document.getElementById('inv-field-reason') as HTMLSelectElement, { target: { value: 'restock' } });

    const applyBtn = screen.getByRole('button', { name: /apply/i });
    await act(async () => {
      fireEvent.click(applyBtn);
      // The disabled flag React set is not yet authoritative for a live double tap;
      // dropping it sends the second click to the handler the way a real one would.
      applyBtn.removeAttribute('disabled');
      fireEvent.click(applyBtn);
    });

    const adjustCalls = invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'adjust_stock_scoped');
    expect(
      adjustCalls.length,
      'a second submit re-applied the adjustment; the backend mints a fresh movement id ' +
        'per call with no dedupe, so the stock delta is credited twice',
    ).toBe(1);

    releaseAdjust(25);
    await act(async () => { await heldAdjust; });
  });
  it('rejects fractional quantities instead of silently truncating them', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });

    await userEvent.type(screen.getByRole('searchbox'), 'latte');
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /caffè latte/i })).toBeInTheDocument();
    });
    await userEvent.click(screen.getByRole('option', { name: /caffè latte/i }));

    await userEvent.type(screen.getByRole('spinbutton'), '2.5');
    await userEvent.selectOptions(screen.getByLabelText(/reason/i), 'damaged');

    // The apply button stays disabled for a fractional quantity — the
    // previous `parseInt(quantity, 10)` would have sent 2 silently.
    expect(screen.getByRole('button', { name: /apply restock/i })).toBeDisabled();
    expect(invokeMock).not.toHaveBeenCalledWith('adjust_stock');
  });

  // A rejected removal must not wedge Apply for the rest of the mount.
  //
  // `handleSubmit` latches `submitPendingRef` before its validation block, and
  // releases it only in the `finally` of the real write. The insufficient-stock
  // check returns between the two, so after ONE "not enough stock" refusal every
  // later Apply click silently returns at the latch — the cashier fixes the
  // quantity and the button stays dead.
  it('still applies a valid removal after an insufficient-stock refusal', async () => {
    const user = userEvent.setup();
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });

    await user.type(screen.getByRole('searchbox'), 'latte');
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /caffè latte/i })).toBeInTheDocument();
    });
    await user.click(screen.getByRole('option', { name: /caffè latte/i }));
    await waitFor(() => {
      expect(screen.getByLabelText(/reason/i)).toBeInTheDocument();
    });

    // Remove more than LATTE holds (20) -> refused, with an error on screen.
    await user.click(screen.getByRole('radio', { name: /stock out/i }));
    const qtyInput = document.getElementById('inv-field-qty') as HTMLInputElement;
    await user.clear(qtyInput);
    await user.type(qtyInput, '25');
    await user.selectOptions(screen.getByLabelText(/reason/i), 'damaged');
    await user.click(screen.getByRole('button', { name: /apply removal/i }));
    expect(invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'adjust_stock_scoped')).toHaveLength(0);
    expect(screen.getByRole('alert').textContent).toMatch(/only 20 in stock/i);

    // Correct the quantity to a valid removal and Apply again.
    await user.clear(qtyInput);
    await user.type(qtyInput, '5');
    await user.click(screen.getByRole('button', { name: /apply removal/i }));

    await waitFor(() => {
      expect(invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'adjust_stock_scoped')).toHaveLength(1);
    });
  });

  // ── Durable product-load error (INV-08) ────────────────────────

  it('shows a persistent error with retry when products fail to load', async () => {
    invokeMock.mockRejectedValue(new Error('list_products_scoped failed'));
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);

    await waitFor(() => {
      expect(document.querySelector('.inv-adjust-load-error')).toBeInTheDocument();
    });
    expect(document.querySelector('.inv-adjust-load-error')!.textContent).toContain('Failed to load products');
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });

  it('recovers when Retry succeeds after a failed product load', async () => {
    invokeMock.mockRejectedValueOnce(new Error('list_products_scoped failed'));
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);

    await waitFor(() => {
      expect(document.querySelector('.inv-adjust-load-error')).toBeInTheDocument();
    });

    // The default beforeEach implementation returns SAMPLE_PRODUCTS on retry.
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));

    await waitFor(() => {
      expect(document.querySelector('.inv-adjust-load-error')).not.toBeInTheDocument();
    });
    expect(screen.getByRole('searchbox')).toBeInTheDocument();
  });

  // ── Round 105: the clearing, refusal and status arms ─────────────────
  //
  // Measured dark on the round-98 board: handleClearSelection had never run
  // (neither the Change button nor the step-2 Cancel had ever been clicked),
  // the write's catch arm had never run (no case made the adjustment fail),
  // and the stock-status helper only ever saw a product between its two
  // thresholds -- so 'Stock tracking off' and the out-of-stock class were both
  // written but never painted.

  const selectProduct = async (query: string, name: RegExp) => {
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });
    await userEvent.type(screen.getByRole('searchbox'), query);
    await waitFor(() => {
      expect(screen.getByRole('option', { name })).toBeInTheDocument();
    });
    await userEvent.click(screen.getByRole('option', { name }));
  };

  const qtyInput = () => document.querySelector('#inv-field-qty') as HTMLInputElement;
  const reasonSelect = () => document.querySelector('#inv-field-reason') as HTMLSelectElement;
  const applyButton = (label: RegExp) => screen.getByRole('button', { name: label });
  const adjustPayloads = () =>
    invokeMock.mock.calls
      .filter((c: unknown[]) => c[0] === 'adjust_stock_scoped')
      .map((c: unknown[]) => (c[1] as { args: { sku: string; delta: number; reason: string } }).args);

  it('clears the selected product, the quantity and the reason from Change', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await selectProduct('latte', /caffè latte/i);
    await waitFor(() => {
      expect(document.querySelector('.inv-adjust-selected-product')).toBeInTheDocument();
    });
    fireEvent.change(qtyInput(), { target: { value: '3' } });
    expect(qtyInput().value).toBe('3');

    await userEvent.click(screen.getByLabelText('Change product'));

    // The search area is back...
    expect(document.querySelector('.inv-adjust-selected-product')).not.toBeInTheDocument();
    expect(screen.getByRole('searchbox')).toBeInTheDocument();
    // ...and the form was actually RESET, not just unmounted: reselecting the
    // same product shows an empty quantity rather than the 3 left behind.
    await selectProduct('latte', /caffè latte/i);
    await waitFor(() => {
      expect(qtyInput()).toBeInTheDocument();
    });
    expect(qtyInput().value).toBe('');
    expect(reasonSelect().value).toBe('');
  });

  it('clears the selection from the step-2 Cancel button too', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await selectProduct('bagel', /plain bagel/i);
    await waitFor(() => {
      expect(screen.getByText(/2\. adjustment details/i)).toBeInTheDocument();
    });

    await userEvent.click(screen.getByRole('button', { name: /^cancel$/i }));

    expect(document.querySelector('.inv-adjust-selected-product')).not.toBeInTheDocument();
    expect(screen.getByRole('searchbox')).toBeInTheDocument();
  });

  it('reports a refused adjustment with the localized message and lets the same form retry', async () => {
    let attempts = 0;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_products_scoped') return Promise.resolve(SAMPLE_PRODUCTS);
      if (cmd === 'adjust_stock_scoped') {
        attempts += 1;
        // The backend's own sentence must not reach the alert (ERR-05): the
        // panel prints the localized fallback instead.
        if (attempts === 1) return Promise.reject(new Error('db is locked'));
        return Promise.resolve(25);
      }
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });

    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await selectProduct('latte', /caffè latte/i);
    await waitFor(() => {
      expect(qtyInput()).toBeInTheDocument();
    });
    fireEvent.change(qtyInput(), { target: { value: '2' } });
    fireEvent.change(reasonSelect(), { target: { value: 'restock' } });

    await userEvent.click(applyButton(/apply restock/i));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Failed to adjust stock');
    expect(alert).not.toHaveTextContent('db is locked');
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    // The refusal releases the re-entry latch (the ref is cleared in finally),
    // so the operator's second press is a real write -- not a silent no-op, which
    // is exactly what a latch cleared only on success would have made it.
    await userEvent.click(applyButton(/apply restock/i));
    const status = await screen.findByRole('status');
    expect(status).toHaveTextContent(/adjusted/i);
    expect(status).toHaveTextContent('25');
    expect(adjustPayloads()).toHaveLength(2);
  });

  it('shows stock tracking off and an out-of-stock product as their own statuses', async () => {
    const untracked = {
      sku: 'NO-TRACK',
      name: 'Untracked Ribbon',
      price: { minor_units: 100, currency: 'USD' },
      barcode: null,
      in_stock: true,
      stock_qty: null,
      category: 'Supplies',
    };
    const empty = {
      sku: 'EMPTY',
      name: 'Empty Jar',
      price: { minor_units: 200, currency: 'USD' },
      barcode: null,
      in_stock: false,
      stock_qty: 0,
      category: 'Food',
    };
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_products_scoped') return Promise.resolve([untracked, empty]);
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });

    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await selectProduct('ribbon', /untracked ribbon/i);
    await waitFor(() => {
      expect(screen.getByText('Stock tracking off')).toBeInTheDocument();
    });
    // A product with no stock column is NOT a stock warning: the pill stays neutral.
    expect(document.querySelector('.inv-adjust-stock--ok')).toBeInTheDocument();

    await userEvent.click(screen.getByLabelText('Change product'));
    await selectProduct('jar', /empty jar/i);
    await waitFor(() => {
      expect(document.querySelector('.inv-adjust-stock--out')).toBeInTheDocument();
    });
    expect(screen.getByText((c) => c.includes('0') && c.includes('in stock'))).toBeInTheDocument();
  });

  it('sends a removal as a negative delta and flips the Apply label back', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await selectProduct('latte', /caffè latte/i);
    await waitFor(() => {
      expect(qtyInput()).toBeInTheDocument();
    });

    await userEvent.click(screen.getByRole('radio', { name: 'Stock Out' }));
    expect(screen.getByRole('radio', { name: 'Stock Out' })).toHaveAttribute('aria-checked', 'true');
    expect(applyButton(/apply removal/i)).toBeInTheDocument();

    fireEvent.change(qtyInput(), { target: { value: '3' } });
    fireEvent.change(reasonSelect(), { target: { value: 'stock-take' } });
    await userEvent.click(applyButton(/apply removal/i));

    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent(/adjusted/i);
    });
    expect(adjustPayloads()).toEqual([{ sku: 'LATTE', delta: -3, reason: 'stock-take' }]);

    // Back to stock-in: the arrow body sets the mode and the label follows, so the
    // operator is never left looking at 'Apply Removal' after changing their mind.
    await userEvent.click(screen.getByRole('radio', { name: 'Stock In' }));
    expect(applyButton(/apply restock/i)).toBeInTheDocument();
  });

  it('withholds Apply for the Other reason until a custom reason is typed, and trims it', async () => {
    renderWithFluentSync(<ToastProvider><InventoryAdjustmentScreen /></ToastProvider>, inventoryFtl);
    await selectProduct('latte', /caffè latte/i);
    await waitFor(() => {
      expect(qtyInput()).toBeInTheDocument();
    });
    fireEvent.change(qtyInput(), { target: { value: '2' } });
    fireEvent.change(reasonSelect(), { target: { value: 'other' } });

    await waitFor(() => {
      expect(document.querySelector('#inv-field-custom-reason')).toBeInTheDocument();
    });
    const custom = document.querySelector('#inv-field-custom-reason') as HTMLInputElement;
    expect(applyButton(/apply restock/i)).toBeDisabled();

    fireEvent.change(custom, { target: { value: '   ' } });
    expect(applyButton(/apply restock/i)).toBeDisabled();

    fireEvent.change(custom, { target: { value: '  spill at the counter  ' } });
    await waitFor(() => {
      expect(applyButton(/apply restock/i)).toBeEnabled();
    });
    await userEvent.click(applyButton(/apply restock/i));

    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent(/adjusted/i);
    });
    expect(adjustPayloads()).toEqual([{ sku: 'LATTE', delta: 2, reason: 'spill at the counter' }]);
  });});
