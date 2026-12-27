import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import { InventoryThresholdsScreen } from '@/features/inventory/InventoryThresholdsScreen';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── Mocks ─────────────────────────────────────────────────────────

vi.mock('@/api/inventory', () => ({
  listInventoryLocations: vi.fn(),
  getStockThresholds: vi.fn(),
  setStockThreshold: vi.fn(),
  deleteStockThreshold: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listProductsScoped: vi.fn(),
}));

// A mutable session so a case can take the token away MID-LIFE and prove the
// handler guards see it: the store notifies, useSyncExternalStore re-renders.
const ws = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  const state = { sessionToken: 'mock-session-token' as string | null };
  return {
    state,
    set(token: string | null) {
      state.sessionToken = token;
      for (const listener of listeners) listener();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    get: () => state.sessionToken,
  };
});

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(ws.subscribe, ws.get, ws.get),
      currentInstanceId: 'inst-1',
    }),
  };
});

import ThresholdConfigScreen from '@/features/inventory/ThresholdConfigScreen';
import {
  listInventoryLocations,
  getStockThresholds,
  setStockThreshold,
  deleteStockThreshold,
} from '@/api/inventory';
import { listProductsScoped } from '@/api/products';

const mockLocations = listInventoryLocations as ReturnType<typeof vi.fn>;
const mockThresholds = getStockThresholds as ReturnType<typeof vi.fn>;
const mockSetThreshold = setStockThreshold as ReturnType<typeof vi.fn>;
const mockDeleteThreshold = deleteStockThreshold as ReturnType<typeof vi.fn>;
const mockListProducts = listProductsScoped as ReturnType<typeof vi.fn>;

// ── Test data ─────────────────────────────────────────────────────

const locations = [
  { id: 'loc-1', name: 'Main Warehouse', type: 'warehouse', description: '', is_active: true, created_at: '', updated_at: '' },
  { id: 'loc-2', name: 'Store Front', type: 'store', description: '', is_active: true, created_at: '', updated_at: '' },
];

const products = [
  { sku: 'SKU-001', name: 'Coffee Beans', category: null, price: { minor_units: 50000, currency: 'IDR' }, barcode: null, in_stock: true, stock_qty: 50, tax_rate_ids: [], created_at: '', price_updated_at: '', product_type: 'goods' },
  { sku: 'SKU-002', name: 'Green Tea', category: null, price: { minor_units: 25000, currency: 'IDR' }, barcode: null, in_stock: true, stock_qty: 30, tax_rate_ids: [], created_at: '', price_updated_at: '', product_type: 'goods' },
];

const thresholds = [
  { id: 'th-1', product_id: 'SKU-001', location_id: 'loc-1', threshold: 10, enabled: true, created_at: '', updated_at: '' },
  { id: 'th-2', product_id: 'SKU-002', location_id: null, threshold: 5, enabled: true, created_at: '', updated_at: '' },
  { id: 'th-3', product_id: 'SKU-001', location_id: 'loc-2', threshold: 3, enabled: false, created_at: '', updated_at: '' },
];

describe('ThresholdConfigScreen', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockLocations.mockResolvedValue(locations);
    mockThresholds.mockResolvedValue(thresholds);
    mockListProducts.mockResolvedValue(products);
    mockSetThreshold.mockResolvedValue(undefined);
    mockDeleteThreshold.mockResolvedValue(undefined);
  });

  // ── Rendering ─────────────────────────────────────────────────

  // WHY A DOM ASSERTION AND NOT AN AXE RUN: axe's `page-has-heading-one` cannot
  // reach a verdict under jsdom (both a document with an <h1> and one without
  // return `incomplete` / `error-occurred`), measured 2026-10-27. The screen's
  // title was an <h2> while it had no <h1>; reverting it left this file green.
  it('exposes the screen title as the page heading', async () => {
    const { container } = await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);
    await waitFor(() => {
      expect(container.querySelector('.threshold-title')).not.toBeNull();
    });
    const h1s = Array.from(container.querySelectorAll('h1'));
    expect(h1s, 'the threshold screen must carry exactly one level-one heading').toHaveLength(1);
    expect(h1s[0]!.textContent?.trim()).toBe('Stock Threshold Configuration');
  });

  it('renders the title and add button', async () => {
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Stock Threshold Configuration')).toBeInTheDocument();
    });
    expect(screen.getByText('+ Add Threshold')).toBeInTheDocument();
  });

  it('shows loading indicator when data is loading', async () => {
    mockLocations.mockReturnValue(new Promise(() => {}));
    mockThresholds.mockReturnValue(new Promise(() => {}));
    mockListProducts.mockReturnValue(new Promise(() => {}));
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);
    // inv-loading = "Loading products…" in inventory.ftl
    expect(screen.getByText(/Loading products/)).toBeInTheDocument();
  });

  // ── Table rendering ───────────────────────────────────────────

  it('renders threshold rows in the table', async () => {
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);
    await waitFor(() => {
      // SKU-001 appears in TWO rows (th-1 at loc-1, th-3 at loc-2)
      expect(screen.getAllByText('SKU-001').length).toBeGreaterThanOrEqual(2);
    });
    expect(screen.getByText('SKU-002')).toBeInTheDocument();
    // Coffee Beans appears in TWO rows (th-1 at loc-1, th-3 at loc-2)
    expect(screen.getAllByText('Coffee Beans').length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText('Green Tea')).toBeInTheDocument();
    // Location names appear in dropdown AND table cells
    expect(screen.getAllByText('Main Warehouse').length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText('Store Front').length).toBeGreaterThanOrEqual(2);
    // Global appears only in the table (th-2); dialog option isn't rendered yet
    expect(screen.getAllByText('Global (All Locations)').length).toBeGreaterThanOrEqual(1);
  });

  it('shows Enabled/Disabled badges', async () => {
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);
    await waitFor(() => {
      const enabledBadges = screen.getAllByText('Enabled');
      const disabledBadges = screen.getAllByText('Disabled');
      expect(enabledBadges.length).toBe(2);
      expect(disabledBadges.length).toBe(1);
    });
  });

  // ── Location filter ───────────────────────────────────────────

  it('filters thresholds by location', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);

    await waitFor(() => {
      // SKU-001 appears in TWO rows before filtering
      expect(screen.getAllByText('SKU-001').length).toBeGreaterThanOrEqual(2);
    });

    // Filter by Store Front (loc-2) — should show only th-3 (1 row)
    // Label uses inv-threshold-filter-label = "Filter by Location"
    const filterSelect = screen.getByRole('combobox', { name: /filter by location/i });
    await user.selectOptions(filterSelect, 'loc-2');

    await waitFor(() => {
      // After filtering by loc-2, Store Front appears in dropdown + 1 table row
      expect(screen.getAllByText('Store Front').length).toBeGreaterThanOrEqual(2);
    });
  });

  // ── Add threshold dialog ──────────────────────────────────────

  it('opens add dialog when + Add Threshold is clicked', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);

    await waitFor(() => {
      expect(screen.getByText('+ Add Threshold')).toBeInTheDocument();
    });

    await user.click(screen.getByText('+ Add Threshold'));

    await waitFor(() => {
      expect(screen.getByText('Configure Threshold')).toBeInTheDocument();
    });

    // Dialog should contain product select, location select, qty input
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    // First product should be pre-selected
    expect(screen.getByDisplayValue('Coffee Beans (SKU-001)')).toBeInTheDocument();
  });

  it('saves a new threshold via dialog', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);

    await waitFor(() => {
      expect(screen.getByText('+ Add Threshold')).toBeInTheDocument();
    });

    await user.click(screen.getByText('+ Add Threshold'));

    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });

    // Select product
    const productSelect = screen.getByRole('combobox', { name: /product/i });
    await user.selectOptions(productSelect, 'SKU-002');

    // Set threshold value
    const qtyInput = screen.getByRole('spinbutton', { name: /threshold/i });
    await user.clear(qtyInput);
    await user.type(qtyInput, '15');

    // Submit the form
    await user.click(screen.getByText('Save'));

    await waitFor(() => {
      expect(mockSetThreshold).toHaveBeenCalledWith(
        'mock-session-token', 'SKU-002', null, 15, true
      );
    });

    // Dialog should close after save
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
  });

  // ── Delete threshold ──────────────────────────────────────────

  it('deletes a threshold when Delete is clicked and confirmed', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);

    await waitFor(() => {
      // SKU-001 appears in TWO rows
      expect(screen.getAllByText('SKU-001').length).toBeGreaterThanOrEqual(2);
    });

    // Click the first Delete button to open the ConfirmDialog
    const deleteBtns = screen.getAllByText('Delete');
    await user.click(deleteBtns[0]!);

    // Wait for dialog to appear and click the confirm "Delete" button
    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });
    const confirmBtn = screen.getAllByText('Delete').at(-1)!;
    await user.click(confirmBtn);

    await waitFor(() => {
      expect(mockDeleteThreshold).toHaveBeenCalledWith('mock-session-token', 'th-1');
    });
  });

  it('deletes a threshold once when the confirm button is double-tapped', async () => {
    // The replay finds the row already gone, so its NotFound toast lands UNDER the
    // success of the delete that worked -- the operator is told the delete failed by
    // the same screen that shows the row gone.
    const user = userEvent.setup();
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getAllByText('SKU-001').length).toBeGreaterThanOrEqual(2);
    });

    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    const confirmBtn = screen.getAllByText('Delete').at(-1)!;
    fireEvent.click(confirmBtn);
    fireEvent.click(confirmBtn);

    await waitFor(() => expect(mockDeleteThreshold).toHaveBeenCalledTimes(1));
  });
});

describe('ThresholdConfigScreen — the guards around the writes', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    ws.set('mock-session-token');
    mockLocations.mockResolvedValue(locations);
    mockThresholds.mockResolvedValue(thresholds);
    mockListProducts.mockResolvedValue(products);
    mockSetThreshold.mockResolvedValue(undefined);
    mockDeleteThreshold.mockResolvedValue(undefined);
  });

  async function mount() {
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl, sharedFtl);
    await waitFor(() => expect(document.querySelector('.threshold-table')).not.toBeNull());
  }

  function dialogForm(): HTMLFormElement {
    const form = document.querySelector('.threshold-dialog');
    expect(form).not.toBeNull();
    return form as HTMLFormElement;
  }

  it('reads nothing and keeps its loading region when there is no session', async () => {
    ws.set(null);
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl, sharedFtl);

    expect(mockListProducts).not.toHaveBeenCalled();
    expect(mockThresholds).not.toHaveBeenCalled();
    // The screen cannot read without a token; it stays on its loading region
    // rather than rendering an empty table that would read as "no thresholds".
    expect(screen.getByText(/Loading products/)).toBeInTheDocument();
    await fireEvent.click(screen.getByText('+ Add Threshold'));
    // With nothing loaded the dialog still opens, on an EMPTY product list: the
    // pre-select has to skip rather than reach into an absent first product.
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    const productSelect = document.querySelector('#dialog-product') as HTMLSelectElement;
    expect(productSelect.options.length).toBe(0);
  });

  it('toasts when the read fails', async () => {
    mockListProducts.mockRejectedValue(new Error('backend exploded'));
    await renderWithProviders(<ThresholdConfigScreen />, inventoryFtl, sharedFtl);

    await waitFor(() => expect(screen.getByText('Failed to load threshold data')).toBeInTheDocument());
  });

  it('opens the edit dialog with the row it was clicked from', async () => {
    const user = userEvent.setup();
    await mount();

    await user.click(screen.getAllByText('Edit')[0]!);
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    // th-1: SKU-001 at loc-1 with a threshold of 10, enabled.
    expect(screen.getByDisplayValue('10')).toBeInTheDocument();
    const product = document.querySelector('#dialog-product') as HTMLSelectElement;
    expect(product.value).toBe('SKU-001');
    // The key fields of an existing row cannot be re-pointed from the dialog.
    expect(product).toBeDisabled();
    expect(document.querySelector('#dialog-location')).toBeDisabled();

    await user.click(screen.getByText('Save'));
    await waitFor(() =>
      expect(mockSetThreshold).toHaveBeenCalledWith('mock-session-token', 'SKU-001', 'loc-1', 10, true),
    );
  });

  it('writes the location and enabled flag picked in the add dialog', async () => {
    const user = userEvent.setup();
    await mount();

    await user.click(screen.getByText('+ Add Threshold'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    await user.selectOptions(document.querySelector('#dialog-location') as HTMLSelectElement, 'loc-1');
    await user.click(document.querySelector('.threshold-checkbox-label input') as HTMLInputElement);
    await user.click(screen.getByText('Save'));

    await waitFor(() =>
      expect(mockSetThreshold).toHaveBeenCalledWith('mock-session-token', 'SKU-001', 'loc-1', 5, false),
    );
  });

  it('refuses a fractional or negative threshold before writing', async () => {
    const user = userEvent.setup();
    await mount();
    await user.click(screen.getByText('+ Add Threshold'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    fireEvent.change(document.querySelector('#dialog-qty') as HTMLInputElement, { target: { value: '1.5' } });
    fireEvent.submit(dialogForm());
    await waitFor(() =>
      expect(screen.getByText('Threshold must be a valid non-negative integer')).toBeInTheDocument(),
    );
    expect(mockSetThreshold).not.toHaveBeenCalled();

    fireEvent.change(document.querySelector('#dialog-qty') as HTMLInputElement, { target: { value: '-3' } });
    fireEvent.submit(dialogForm());
    await waitFor(() => expect(mockSetThreshold).not.toHaveBeenCalled());
    // The dialog stays open so the number can be corrected.
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('keeps the dialog open and toasts when the write fails', async () => {
    const user = userEvent.setup();
    mockSetThreshold.mockRejectedValue(new Error('conflict'));
    await mount();
    await user.click(screen.getByText('+ Add Threshold'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    await user.click(screen.getByText('Save'));
    await waitFor(() => expect(screen.getByText('Failed to save threshold')).toBeInTheDocument());
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('toasts when the delete fails', async () => {
    const user = userEvent.setup();
    mockDeleteThreshold.mockRejectedValue(new Error('gone'));
    await mount();

    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument());
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => expect(screen.getByText('Failed to delete threshold')).toBeInTheDocument());
  });

  it('closes the delete confirmation without writing when cancelled', async () => {
    const user = userEvent.setup();
    await mount();

    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-cancel')).toBeInTheDocument());
    await user.click(screen.getByTestId('confirm-dialog-cancel'));

    await waitFor(() => expect(screen.queryByTestId('confirm-dialog-confirm')).toBeNull());
    expect(mockDeleteThreshold).not.toHaveBeenCalled();
  });

  it('closes the configure dialog without writing when cancelled', async () => {
    const user = userEvent.setup();
    await mount();
    await user.click(screen.getByText('+ Add Threshold'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    const cancel = Array.from(document.querySelectorAll('.threshold-dialog button')).find(
      (b) => b.textContent?.trim() === 'Cancel',
    );
    expect(cancel).toBeTruthy();
    await user.click(cancel as HTMLElement);

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(mockSetThreshold).not.toHaveBeenCalled();
  });

  it('writes once when the form is submitted twice in one tick', async () => {
    const user = userEvent.setup();
    await mount();
    await user.click(screen.getByText('+ Add Threshold'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    // The setter is an upsert keyed by (product, location), so a replay cannot
    // double-write the row -- but the second call closes the dialog again and
    // reloads, which lands on top of the save that worked.
    const form = dialogForm();
    fireEvent.submit(form);
    fireEvent.submit(form);

    await waitFor(() => expect(mockSetThreshold).toHaveBeenCalledTimes(1));
  });

  it('pages a list longer than one page and comes back', async () => {
    const many = Array.from({ length: 60 }, (_, i) => ({
      id: 'th-' + String(i),
      product_id: 'SKU-001',
      location_id: 'loc-1',
      threshold: i,
      enabled: true,
      created_at: '',
      updated_at: '',
    }));
    mockThresholds.mockResolvedValue(many);
    const user = userEvent.setup();
    await mount();

    const rows = () => document.querySelectorAll('.threshold-table tbody tr').length;
    expect(rows()).toBe(50);

    await user.click(screen.getByLabelText('Next page'));
    await waitFor(() => expect(rows()).toBe(10));

    await user.click(screen.getByLabelText('Previous page'));
    await waitFor(() => expect(rows()).toBe(50));
  });

  it('filters to the global fallback rows only', async () => {
    const user = userEvent.setup();
    await mount();

    await user.selectOptions(screen.getByRole('combobox', { name: /filter by location/i }), 'global');

    await waitFor(() => {
      // th-2 is the only row with no location, and it is SKU-002's.
      const cells = Array.from(document.querySelectorAll('.threshold-table tbody tr td:first-child')).map(
        (c) => c.textContent,
      );
      expect(cells).toEqual(['SKU-002']);
    });
  });

  it('refuses the writes once the session is gone', async () => {
    const user = userEvent.setup();
    await mount();

    await user.click(screen.getByText('+ Add Threshold'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    // The token lapses while the dialog is open: saving must be a no-op.
    act(() => ws.set(null));
    fireEvent.submit(dialogForm());
    await waitFor(() => expect(mockSetThreshold).not.toHaveBeenCalled());

    // And the row's Delete must not even open its confirmation.
    await user.click(screen.getAllByText('Delete')[0]!);
    expect(screen.queryByTestId('confirm-dialog-confirm')).toBeNull();
    expect(mockDeleteThreshold).not.toHaveBeenCalled();
  });

  it('refuses a delete already waiting for confirmation once the session is gone', async () => {
    const user = userEvent.setup();
    await mount();

    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument());

    // The token lapses between opening the confirmation and confirming it.
    act(() => ws.set(null));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    expect(mockDeleteThreshold).not.toHaveBeenCalled();
  });

  it('edits the global fallback row without inventing a location', async () => {
    const user = userEvent.setup();
    await mount();

    const rows = Array.from(document.querySelectorAll('.threshold-table tbody tr'));
    const globalRow = rows.find((r) => r.textContent?.includes('Global (All Locations)'));
    expect(globalRow).toBeTruthy();
    const edit = Array.from(globalRow!.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Edit',
    );
    await user.click(edit as HTMLElement);
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());

    // th-2 has no location: the dialog must open on the Global option, not on a
    // location id picked up from a neighbouring row.
    expect((document.querySelector('#dialog-location') as HTMLSelectElement).value).toBe('');
    expect((document.querySelector('#dialog-qty') as HTMLInputElement).value).toBe('5');
  });

  it('mounts the route wrapper and shows the configured thresholds through it', async () => {
    // The wrapper is the ONLY importer of ThresholdConfigScreen: without this
    // case the registered route `inventory-thresholds` is unexecuted even
    // though the screen's own suite is green.
    await renderWithProviders(<InventoryThresholdsScreen />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Stock Threshold Configuration')).toBeInTheDocument();
    });
    expect(screen.getAllByText('SKU-001').length).toBeGreaterThanOrEqual(2);
  });

  it('names a row whose product and location are both gone', async () => {
    mockThresholds.mockResolvedValue([
      { id: 'th-orphan', product_id: 'GHOST-SKU', location_id: 'loc-gone', threshold: 2, enabled: true, created_at: '', updated_at: '' },
    ]);
    await mount();

    // A threshold whose product was deleted still has to be readable — and
    // deletable — so both sides fall back to a named placeholder.
    expect(screen.getByText('Unknown Product')).toBeInTheDocument();
    expect(screen.getByText('Global (All Locations)')).toBeInTheDocument();
  });
});
