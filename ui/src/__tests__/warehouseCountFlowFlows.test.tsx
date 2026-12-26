import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import WarehouseCountFlow from '@/features/warehouse/WarehouseCountFlow';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import salesFtl from '@/locales/sales.ftl?raw';

// ── WarehouseCountFlow, the picker and the scan loop ────────────────────────
//
// The file has one narrow suite already (WarehouseCountFlowCountedInput) which
// pins exactly one rule: an emptied counted field is UNCOUNTED, not a physical
// zero. Everything else in the component was reached only through the console's
// F3 tab, where the count flow is one panel among many and the scan loop is
// never driven. Measured 2026-12-26 on a full-UI run: 57 of 161 statements and
// 14 of 29 functions uncovered.
//
// The rules this suite exists to protect, in the order the operator meets them:
//   1. a draft count is marked in_progress the moment it is opened, an
//      in_progress one is not written again;
//   2. creating a count takes its TYPE and NOTES from the dialog;
//   3. a scan either adds a line or increments the one already there, and a
//      second scan of a SKU whose write is still in flight is DROPPED rather
//      than read stale (the +1 would otherwise be lost on a physical count);
//   4. an unreadable catalogue is reported as unreadable, never as no-match;
//   5. Complete runs once per count even if the button is tapped twice.

const apiMocks = vi.hoisted(() => ({
  listStockCounts: vi.fn(),
  getCountLines: vi.fn(),
  updateCountLine: vi.fn(),
  addCountLine: vi.fn(),
  removeCountLine: vi.fn(),
  createStockCount: vi.fn(),
  updateStockCountStatus: vi.fn(),
  completeStockCount: vi.fn(),
  listWarehouseProductsAtLocation: vi.fn(),
  shell: { tablet: false },
}));

vi.mock('@/api/inventoryCounts', () => ({
  listStockCounts: (...args: unknown[]) => apiMocks.listStockCounts(...args),
  getCountLines: (...args: unknown[]) => apiMocks.getCountLines(...args),
  updateCountLine: (...args: unknown[]) => apiMocks.updateCountLine(...args),
  addCountLine: (...args: unknown[]) => apiMocks.addCountLine(...args),
  removeCountLine: (...args: unknown[]) => apiMocks.removeCountLine(...args),
  createStockCount: (...args: unknown[]) => apiMocks.createStockCount(...args),
  updateStockCountStatus: (...args: unknown[]) => apiMocks.updateStockCountStatus(...args),
  completeStockCount: (...args: unknown[]) => apiMocks.completeStockCount(...args),
}));

vi.mock('@/api/products', () => ({
  listWarehouseProductsAtLocation: (...args: unknown[]) => apiMocks.listWarehouseProductsAtLocation(...args),
}));

vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => apiMocks.shell.tablet }));

const count = (over: Record<string, unknown> = {}) => ({
  id: 'sc-1',
  count_number: 'SC-101',
  status: 'draft',
  count_type: 'full',
  notes: '',
  counted_by: 'user-1',
  created_at: '2026-07-01',
  completed_at: null,
  updated_at: '2026-07-01',
  ...over,
});

const line = (over: Record<string, unknown> = {}) => ({
  id: 'line-1',
  count_id: 'sc-1',
  sku: 'SKU-9',
  product_name: 'Widget',
  expected_qty: 12,
  counted_qty: null as number | null,
  difference: null,
  notes: '',
  ...over,
});

const product = (over: Record<string, unknown> = {}) => ({
  sku: 'SKU-9',
  name: 'Widget',
  barcode: 'BC-9',
  stock_qty: 12,
  price: { minor_units: 1000, currency: 'IDR' },
  ...over,
});

const onCompleted = vi.fn();

const renderFlow = () => renderWithFluentSync(
  <ToastProvider>
    <WarehouseCountFlow sessionToken="tok" locationId="loc-1" onCompleted={onCompleted} />
  </ToastProvider>,
  stockCountingFtl,
  sharedFtl,
  salesFtl,
);

const scanInput = () => document.querySelector('.warehouse-scan-input') as HTMLInputElement | null;

async function openCount(name: RegExp) {
  const button = await screen.findByRole('button', { name });
  await act(async () => {
    fireEvent.click(button);
  });
  await screen.findByRole('button', { name: /^Back$/ });
}

async function scan(code: string) {
  const input = scanInput()!;
  await act(async () => {
    fireEvent.change(input, { target: { value: code } });
    fireEvent.keyDown(input, { key: 'Enter' });
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.shell.tablet = false;
  apiMocks.listStockCounts.mockResolvedValue([count()]);
  apiMocks.getCountLines.mockResolvedValue([]);
  apiMocks.updateCountLine.mockResolvedValue({});
  apiMocks.addCountLine.mockResolvedValue({});
  apiMocks.removeCountLine.mockResolvedValue({});
  apiMocks.createStockCount.mockResolvedValue(count({ id: 'sc-new', count_number: 'SC-200' }));
  apiMocks.updateStockCountStatus.mockResolvedValue({});
  apiMocks.completeStockCount.mockResolvedValue([{ sku: 'SKU-9', delta: -2 }]);
  apiMocks.listWarehouseProductsAtLocation.mockResolvedValue([product()]);
});

describe('WarehouseCountFlow — the count picker', () => {
  it('separates open counts from history, keeps ten of the history, and opens a draft', async () => {
    const history = Array.from({ length: 12 }, (_, i) => count({
      id: 'done-' + i, count_number: 'SC-9' + String(i).padStart(2, '0'), status: 'completed',
    }));
    apiMocks.listStockCounts.mockResolvedValue([
      count({ id: 'sc-1', count_number: 'SC-101', status: 'draft' }),
      count({ id: 'sc-2', count_number: 'SC-102', status: 'in_progress', count_type: 'cyclic' }),
      ...history,
      count({ id: 'sc-3', count_number: 'SC-098', status: 'cancelled' }),
    ]);
    renderFlow();

    expect(await screen.findByText('Open counts')).toBeInTheDocument();
    expect(screen.getByText('History')).toBeInTheDocument();

    // Open counts are reachable; history is read-only and capped at ten rows.
    expect(screen.getByRole('button', { name: /SC-101/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /SC-102/ })).toBeInTheDocument();
    expect(document.querySelectorAll('.warehouse-count-history-item')).toHaveLength(10);

    await openCount(/SC-101/);
    // A draft becomes in_progress the moment it is opened...
    await waitFor(() => expect(apiMocks.updateStockCountStatus).toHaveBeenCalledWith('tok', 'sc-1', 'in_progress'));
    // ...and its lines are read, not assumed.
    expect(apiMocks.getCountLines).toHaveBeenCalledWith('tok', 'sc-1');
    expect(scanInput()).toBeInTheDocument();
  });

  it('does not write a status for a count that is already in progress', async () => {
    apiMocks.listStockCounts.mockResolvedValue([count({ status: 'in_progress' })]);
    renderFlow();

    await openCount(/SC-101/);
    expect(apiMocks.updateStockCountStatus).not.toHaveBeenCalled();
    expect(apiMocks.getCountLines).toHaveBeenCalled();
  });

  it('leaves the picker usable when the count list never answers', async () => {
    apiMocks.listStockCounts.mockRejectedValue(new Error('offline'));
    renderFlow();

    // The list is non-critical: no banner, and Start Count still works.
    expect(await screen.findByRole('button', { name: 'Start Count' })).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('returns to the picker from an open count without completing it', async () => {
    renderFlow();
    await openCount(/SC-101/);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /^Back$/ }));
    });

    expect(scanInput()).toBeNull();
    expect(screen.getByRole('button', { name: 'Start Count' })).toBeInTheDocument();
    expect(apiMocks.completeStockCount).not.toHaveBeenCalled();
  });
});

describe('WarehouseCountFlow — creating a count', () => {
  it('carries the chosen type and notes into the create call, then opens the count', async () => {
    renderFlow();

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Start Count' }));
    });

    // Cyclic is the default, so changing it to Spot is what the payload pins.
    fireEvent.change(document.querySelector('.warehouse-select')!, { target: { value: 'spot' } });
    fireEvent.change(document.querySelector('.warehouse-adjust-input')!, { target: { value: 'aisle 4' } });

    await act(async () => {
      fireEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    });

    expect(apiMocks.createStockCount).toHaveBeenCalledWith('tok', { countType: 'spot', notes: 'aisle 4' });
    // The new count is promoted before it is shown, so a crash mid-count can resume it.
    expect(apiMocks.updateStockCountStatus).toHaveBeenCalledWith('tok', 'sc-new', 'in_progress');
    // The flow switches straight into the created count.
    expect(await screen.findByText('SC-200')).toBeInTheDocument();
    expect(scanInput()).toBeInTheDocument();
  });

  it('keeps the dialog open with the reason when the create is refused', async () => {
    apiMocks.createStockCount.mockRejectedValue(new Error('count already open'));
    renderFlow();

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Start Count' }));
    });
    await act(async () => {
      fireEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    });

    // The operator has to see the failure where the form is, not on a screen the
    // dialog would have covered.
    // The banner carries the screen's own localized wording (`warehouse-count-error`),
    // not the backend text — ERR-05 keeps IPC detail out of the console.
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toMatch(/Count failed/);
    expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument();
  });
});

describe('WarehouseCountFlow — the scan loop', () => {
  it('adds a line for a new barcode and clears the field', async () => {
    renderFlow();
    await openCount(/SC-101/);

    await scan('BC-9');

    expect(apiMocks.addCountLine).toHaveBeenCalledWith('tok', {
      countId: 'sc-1',
      sku: 'SKU-9',
      productName: 'Widget',
      expectedQty: 12,
    });
    // The barcode matched on the barcode field; a SKU scan resolves the same product.
    expect(scanInput()!.value).toBe('');
  });

  it('matches on the SKU as well as the barcode', async () => {
    renderFlow();
    await openCount(/SC-101/);

    await scan('SKU-9');

    expect(apiMocks.addCountLine).toHaveBeenCalledTimes(1);
  });

  it('increments the line that is already there instead of adding a second one', async () => {
    apiMocks.getCountLines.mockResolvedValue([line({ counted_qty: 4 })]);
    renderFlow();
    await openCount(/SC-101/);

    await scan('BC-9');

    // The write is ABSOLUTE: the caller has to read counted + 1 from the list it holds.
    expect(apiMocks.updateCountLine).toHaveBeenCalledWith('tok', { lineId: 'line-1', countedQty: 5, notes: '' });
    expect(apiMocks.addCountLine).not.toHaveBeenCalled();
  });

  it('drops a second scan while the first increment is still in flight', async () => {
    apiMocks.getCountLines.mockResolvedValue([line({ counted_qty: 4 })]);
    // A write that never answers: the guard is what must hold, not the round trip.
    apiMocks.updateCountLine.mockReturnValue(new Promise(() => {}));
    renderFlow();
    await openCount(/SC-101/);

    await scan('BC-9');
    await scan('BC-9');

    expect(apiMocks.updateCountLine).toHaveBeenCalledTimes(1);
  });

  it('reports an unreadable catalogue as unavailable, never as no-match', async () => {
    apiMocks.listWarehouseProductsAtLocation.mockRejectedValue(new Error('ipc down'));
    renderFlow();
    await openCount(/SC-101/);

    await scan('BC-9');

    // The product may exist perfectly well; claiming no match is a false lockout,
    // and on this screen it would look like the barcode is wrong.
    // Both a toast and the count panel report it, which is deliberate: the toast is what
    // the operator sees with the scan field focused, the panel is what remains after it fades.
    await waitFor(() => expect(screen.getAllByText(/Failed to load products/).length).toBeGreaterThan(0));
    expect(screen.queryByText(/No product matches that barcode/)).toBeNull();
    expect(apiMocks.addCountLine).not.toHaveBeenCalled();
  });

  it('warns that the barcode matched nothing in the catalogue it did read', async () => {
    apiMocks.listWarehouseProductsAtLocation.mockResolvedValue([product({ barcode: 'OTHER', sku: 'OTHER' })]);
    renderFlow();
    await openCount(/SC-101/);

    await scan('BC-9');

    await waitFor(() => expect(screen.getByText(/No product matches that barcode/)).toBeInTheDocument());
    expect(apiMocks.addCountLine).not.toHaveBeenCalled();
  });

  it('reports a failed add without leaving the scan field locked', async () => {
    apiMocks.addCountLine.mockRejectedValue(new Error('write refused'));
    renderFlow();
    await openCount(/SC-101/);

    await scan('BC-9');

    // A failed ADD is a toast (the scan field stays the live surface), not the panel banner.
    await waitFor(() => expect(screen.getAllByText(/Count failed/).length).toBeGreaterThan(0));
    expect(apiMocks.getCountLines).toHaveBeenCalled();
    expect(scanInput()).toBeInTheDocument();
    // The field is cleared and focused either way, so the next scan can land.
    expect(scanInput()!.value).toBe('');
  });
});

describe('WarehouseCountFlow — counted quantities and removal', () => {
  it('records an integer and ignores a fractional keystroke', async () => {
    apiMocks.getCountLines.mockResolvedValue([line({ counted_qty: 1 })]);
    renderFlow();
    await openCount(/SC-101/);

    const input = await screen.findByLabelText('Counted SKU-9');
    await act(async () => {
      fireEvent.change(input, { target: { value: '7' } });
    });
    await waitFor(() => expect(apiMocks.updateCountLine).toHaveBeenCalledWith('tok', { lineId: 'line-1', countedQty: 7, notes: '' }));

    apiMocks.updateCountLine.mockClear();
    await act(async () => {
      fireEvent.change(input, { target: { value: '7.5' } });
    });
    // A decimal is not a quantity of anything countable: nothing is written.
    expect(apiMocks.updateCountLine).not.toHaveBeenCalled();
  });

  it('removes a line and re-reads the list', async () => {
    apiMocks.getCountLines.mockResolvedValue([line()]);
    renderFlow();
    await openCount(/SC-101/);

    await act(async () => {
      fireEvent.click(screen.getByLabelText('Remove SKU-9'));
    });

    expect(apiMocks.removeCountLine).toHaveBeenCalledWith('tok', { lineId: 'line-1' });
    await waitFor(() => expect(apiMocks.getCountLines).toHaveBeenCalledTimes(2));
  });

  it('shows a remove failure instead of a line that silently stayed', async () => {
    apiMocks.getCountLines.mockResolvedValue([line()]);
    apiMocks.removeCountLine.mockRejectedValue(new Error('line locked'));
    renderFlow();
    await openCount(/SC-101/);

    await act(async () => {
      fireEvent.click(screen.getByLabelText('Remove SKU-9'));
    });

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toMatch(/Count failed/);
  });
});

describe('WarehouseCountFlow — completing', () => {
  it('posts the count once, reports the adjustments and hands control back', async () => {
    apiMocks.getCountLines.mockResolvedValue([line({ counted_qty: 10 })]);
    apiMocks.completeStockCount.mockResolvedValue([{ sku: 'SKU-9' }, { sku: 'SKU-8' }, { sku: 'SKU-7' }]);
    renderFlow();
    await openCount(/SC-101/);

    const complete = await screen.findByRole('button', { name: 'Complete Count' });
    await act(async () => {
      // A real double tap: both clicks land before React commits the busy state.
      fireEvent.click(complete);
      fireEvent.click(complete);
    });

    expect(apiMocks.completeStockCount).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.getByText(/Count complete — 3 adjustments posted/)).toBeInTheDocument());
    expect(onCompleted).toHaveBeenCalledTimes(1);
    // The flow leaves the count view and returns to the picker.
    await waitFor(() => expect(scanInput()).toBeNull());
  });

  it('keeps the count open when the complete is refused', async () => {
    apiMocks.getCountLines.mockResolvedValue([line({ counted_qty: 10 })]);
    apiMocks.completeStockCount.mockRejectedValue(new Error('count changed underneath'));
    renderFlow();
    await openCount(/SC-101/);

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Complete Count' }));
    });

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toMatch(/Count failed/);
    // Still on the count, with the button usable for a retry.
    expect(scanInput()).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Complete Count' })).not.toBeDisabled();
    expect(onCompleted).not.toHaveBeenCalled();
  });
});

describe('WarehouseCountFlow — the tablet shell', () => {
  it('never asks for the location catalogue on the tablet and says so', async () => {
    apiMocks.shell.tablet = true;
    renderFlow();
    await openCount(/SC-101/);

    // The tablet does not register list_warehouse_products_at_location, so the call
    // must not fire at all — the guard grades the call site, not the control.
    expect(apiMocks.listWarehouseProductsAtLocation).not.toHaveBeenCalled();
    expect(await screen.findByText(/Failed to load products/)).toBeInTheDocument();
  });
});
