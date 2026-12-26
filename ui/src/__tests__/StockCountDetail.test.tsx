import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// Shared mock instances for ADR #7 scoped-API pattern. Each pair below
// (legacy `getStockCount` + scoped `getStockCountScoped`, etc.) delegates
// to the same vi.fn() instance so a single `mockGetStockCount.mockResolvedValue(...)`
// call drives both the unscoped and scoped call sites.
//
// Write-side APIs (addCountLine, updateCountLine, removeCountLine and
// their scoped siblings) default to resolving with an empty object so
// the component's await returns cleanly without per-test setup.
const {
  mockGetStockCount,
  mockComplete,
  mockUpdateStatus,
  mockGetLines,
  mockAddCountLine,
  mockUpdateCountLine,
  mockRemoveCountLine,
  mockListProducts,
} = vi.hoisted(() => ({
  mockGetStockCount: vi.fn(),
  mockComplete: vi.fn(),
  mockUpdateStatus: vi.fn(),
  mockGetLines: vi.fn(),
  mockAddCountLine: vi.fn(),
  mockUpdateCountLine: vi.fn(),
  mockRemoveCountLine: vi.fn(),
  mockListProducts: vi.fn(),
}));

// getCountLines is dynamically imported — vi.fn() inside factory avoids hoisting issues.
vi.mock('@/api/inventoryCounts', () => ({
  getStockCount: () => mockGetStockCount(),
  getStockCountScoped: () => mockGetStockCount(),
  // Args forwarded: the add payload (sku, name, expected qty) is the assertion.
  addCountLine: (...args: unknown[]) => mockAddCountLine(...args),
  addCountLineScoped: (...args: unknown[]) => mockAddCountLine(...args),
  // Arguments forwarded, not dropped: a counted-qty assertion has to see WHAT was
  // written, which is the whole point of the uncounted-vs-zero cases below.
  updateCountLine: (...args: unknown[]) => mockUpdateCountLine(...args),
  updateCountLineScoped: (...args: unknown[]) => mockUpdateCountLine(...args),
  removeCountLine: () => mockRemoveCountLine(),
  removeCountLineScoped: () => mockRemoveCountLine(),
  completeStockCount: (...args: unknown[]) => mockComplete(...args),
  completeStockCountScoped: (...args: unknown[]) => mockComplete(...args),
  updateStockCountStatus: (...args: unknown[]) => mockUpdateStatus(...args),
  updateStockCountStatusScoped: (...args: unknown[]) => mockUpdateStatus(...args),
  getCountLines: () => mockGetLines(),
  getCountLinesScoped: () => mockGetLines(),
}));

// Default mock implementations: read paths return empty arrays / null,
// write paths return empty objects. Tests override per-test as needed.
beforeEach(() => {
  mockGetStockCount.mockResolvedValue(null);
  mockGetLines.mockResolvedValue([]);
  mockComplete.mockResolvedValue(undefined);
  mockUpdateStatus.mockResolvedValue(undefined);
  mockAddCountLine.mockResolvedValue({});
  mockUpdateCountLine.mockResolvedValue({});
  mockRemoveCountLine.mockResolvedValue(undefined);
  mockListProducts.mockResolvedValue([]);
});

// listProducts lives in @/api/products; mock it there so the
// StockCountDetail component can call it without hitting the Tauri backend.
vi.mock('@/api/products', () => ({
  listProducts: () => mockListProducts(),
  listProductsScoped: () => mockListProducts(),
}));

import StockCountDetail from '@/features/inventory/StockCountDetail';



const sampleCount = {
  id: 'sc-1', count_number: 'SC-001', status: 'draft' as const,
  count_type: 'full' as const, notes: 'Monthly inventory',
  counted_by: 'user-1', created_at: '2026-07-01', completed_at: null,
  updated_at: '2026-07-01',
};

const sampleLines = [
  { id: 'line-1', count_id: 'sc-1', sku: 'SKU-001', product_name: 'Widget', expected_qty: 100, counted_qty: null as number | null, difference: 0, notes: '' },
  { id: 'line-2', count_id: 'sc-1', sku: 'SKU-002', product_name: 'Gadget', expected_qty: 50, counted_qty: 48, difference: -2, notes: '' },
  { id: 'line-3', count_id: 'sc-1', sku: 'SKU-003', product_name: 'Thing', expected_qty: 25, counted_qty: 30, difference: 5, notes: '' },
];

describe('StockCountDetail', () => {
  beforeEach(() => {
    mockListProducts.mockResolvedValue([]);
    mockGetLines.mockResolvedValue([]);
  });

  // ── Loading / not found ──────────────────────────────────────
  it('shows loading skeleton initially', async () => {
    mockGetStockCount.mockReturnValue(new Promise(() => {}));
    const { container } = renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);
    const skeleton = container.querySelector('[aria-hidden="true"].sc-detail-screen');
    expect(skeleton).toBeInTheDocument();
    // Verify old loading text is not present
    expect(screen.queryByText(/loading/i)).not.toBeInTheDocument();
  });

  it('says the catalogue could not be read instead of letting every search return nothing', async () => {
    // A failed catalogue read used to leave `products` empty, so the add-line search
    // answered "no products match" for every query — a claim about the store's catalogue
    // made from a read that never came back. The toast it fired auto-dismisses.
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue([]);
    mockListProducts.mockRejectedValue(new Error('ipc down'));

    renderWithFluentSync(
      <ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>,
      stockCountingFtl,
      sharedFtl,
    );

    // Scoped to the add-line card: the screen has other alerts (toast, status).
    await waitFor(() => {
      expect(
        document.querySelector('.sc-detail-products-error'),
      ).toHaveTextContent(/Failed to load products/);
    });

    // Typing a query must NOT replace that with "no matches".
    const search = screen.getByRole('searchbox');
    await act(async () => {
      fireEvent.change(search, { target: { value: 'widget' } });
    });
    expect(document.querySelector('.sc-detail-products-error')).toHaveTextContent(/Failed to load products/);
    expect(screen.queryByText(/no products match/i)).toBeNull();
  });

  it('shows not found when count is null', async () => {
    mockGetStockCount.mockResolvedValue(null);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText(/count not found/i)).toBeInTheDocument();
    });
  });

  // ── Basic rendering ──────────────────────────────────────────
  it('renders count number and meta info', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    expect(screen.getByText('Draft')).toBeInTheDocument();
    expect(screen.getByText('Full')).toBeInTheDocument();
    expect(screen.getByText('Monthly inventory')).toBeInTheDocument();
  });

  it('shows Back button and calls onBack', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    mockGetStockCount.mockResolvedValue(sampleCount);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={onBack} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });

    await user.click(screen.getByText(/back/i));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  // ── Lines table ──────────────────────────────────────────────
  it('shows empty lines message when no lines exist', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    // FTL key sc-no-lines = "No lines in this count. Add products above."
    expect(screen.getByText(/no lines in this count/i)).toBeInTheDocument();
  });

  it('renders lines table with expected, counted, diff columns', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByText('Widget')).toBeInTheDocument();
    });
    expect(screen.getByText('Gadget')).toBeInTheDocument();
    expect(screen.getByText('100')).toBeInTheDocument();
    // 48 is rendered as an input value (draft mode editable) — use getByDisplayValue.
    expect(screen.getByDisplayValue('48')).toBeInTheDocument();
    expect(screen.getByDisplayValue('30')).toBeInTheDocument();
  });

  it('shows positive diff with + prefix', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue([sampleLines[2]!]);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      // +5 appears in both the line row and the total row.
    const plusFive = screen.getAllByText('+5');
    expect(plusFive.length).toBe(2);
    });
  });

  it('shows negative diff without +', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue([sampleLines[1]!]);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      const minusTwo = screen.getAllByText('-2');
    expect(minusTwo.length).toBe(2);
    });
  });

  it('shows total row with sums', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByText('Total')).toBeInTheDocument();
      expect(screen.getByText('175')).toBeInTheDocument();
      expect(screen.getByText('78')).toBeInTheDocument();
      expect(screen.getByText('+3')).toBeInTheDocument();
    });
  });

  // ── Actions ──────────────────────────────────────────────────
  it('shows Start Counting button for draft counts', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: /start counting/i })).toBeInTheDocument();
  });

  it('calls updateStockCountStatus when Start Counting is clicked', async () => {
    const user = userEvent.setup();
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockUpdateStatus.mockResolvedValue(undefined);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /start counting/i }));
    await waitFor(() => {
      expect(mockUpdateStatus).toHaveBeenCalledWith('mock-session-token', 'sc-1', 'in_progress');
    });
  });

  it('shows Complete Count button when editable and has lines', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /complete count/i })).toBeInTheDocument();
    });
  });

  it('calls completeStockCount and shows success message', async () => {
    const user = userEvent.setup();
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    mockComplete.mockResolvedValue([{ id: 'adj-1' }, { id: 'adj-2' }]);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /complete count/i })).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /complete count/i }));
    await waitFor(() => {
      expect(mockComplete).toHaveBeenCalledWith('mock-session-token', { countId: 'sc-1' });
      expect(screen.getByText(/count completed/i)).toBeInTheDocument();
    });
  });

  // A double tap on Complete must not send the complete twice.
  //
  // `handleComplete` has NO in-flight guard: it calls `setSaving(true)` and awaits, and
  // `saving` is STATE -- React commits it on its next render, after the second tap of a
  // real double tap -- so the button's `loading={saving}` is not authoritative in the
  // same task.
  //
  // core refuses the replay by compare-and-set:
  //   UPDATE stock_counts SET status = 'completed' ... WHERE id = ?3
  //     AND status IN ('draft', 'in_progress')      -- stock_counts.rs:529-539
  // and `claimed != 1` returns Validation. So NO second inventory adjustment is applied.
  // But that rejection lands in the catch that also reports the genuine failure case
  // asserted below ('Failed to complete count'), so a double tap shows an error for a
  // count that DID complete. Same shape as the purchasing and shift guards (136-141).
  //
  // SHAPE 3 (round 139): both taps inside ONE act() batch, before React can re-render.
  it('sends one complete call for a double tap while the first is in flight', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    let releaseComplete: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { releaseComplete = resolve; });
    mockComplete.mockImplementation(() => held as never);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    const completeBtn = await screen.findByRole('button', { name: /complete count/i });
    await act(async () => {
      fireEvent.click(completeBtn);
      // The disabled flag React set is not yet authoritative for a live double tap;
      // dropping it sends the second click to the handler the way a real one would.
      completeBtn.removeAttribute('disabled');
      fireEvent.click(completeBtn);
    });

    expect(
      mockComplete.mock.calls.length,
      'a second tap re-sent the complete; core refuses the replay, so the failure is ' +
        'reported for a count that DID complete',
    ).toBe(1);

    releaseComplete([{ id: 'adj-1' }]);
    await act(async () => { await held; });
  });
  it('shows error when completeStockCount fails', async () => {
    const user = userEvent.setup();
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    mockComplete.mockRejectedValue(new Error('Network failure'));
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /complete count/i })).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /complete count/i }));
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to complete count');
    });
  });

  // ── Remove line ──────────────────────────────────────────────
  it('shows remove × button on each line when editable', async () => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    renderWithFluentSync(<ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>, stockCountingFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByText('Widget')).toBeInTheDocument();
    });

    const removeButtons = screen.getAllByRole('button', { name: /remove/i });
    expect(removeButtons.length).toBeGreaterThanOrEqual(2);
  });
});

describe('StockCountDetail — an empty count field is not a physical zero', () => {
  beforeEach(() => {
    mockListProducts.mockResolvedValue([]);
  });

  it('clears a count line to UNCOUNTED instead of recording a physical zero', async () => {
    // COUNT-CLEAR-RECORDS-ZERO-01. An empty field was read as the number 0 and
    // written, so backspacing over a wrong count recorded "counted 0" — and
    // completing the count then posts a shrink equal to the whole expected quantity
    // (stock_counts.rs:499-650 skips only counted_qty = NULL). The bridge already
    // accepts counted_qty: null for exactly this reading.
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);

    renderWithFluentSync(
      <ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>,
      stockCountingFtl,
      sharedFtl,
    );

    const input = await screen.findByLabelText(/Counted quantity for SKU-002/);
    await act(async () => {
      fireEvent.change(input, { target: { value: '4' } });
    });
    await waitFor(() => {
      expect(mockUpdateCountLine).toHaveBeenCalled();
    });

    // Re-queried: the row re-renders from the reload that follows the first
    // write, and a stale node no longer reaches React's root listener.
    const cleared = await screen.findByLabelText(/Counted quantity for SKU-002/);
    await act(async () => {
      fireEvent.change(cleared, { target: { value: '' } });
    });

    await waitFor(() => {
      expect(mockUpdateCountLine).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.objectContaining({ lineId: 'line-2', countedQty: null }),
      );
    });
  });
});

describe('StockCountDetail — the add-line form and the write failures', () => {
  const catalogue = [
    { sku: 'SKU-001', name: 'Widget', stock_qty: 100, barcode: '9990001' },
    { sku: 'SKU-002', name: 'Gadget', stock_qty: 50, barcode: null },
  ] as never[];

  function renderDetail() {
    return renderWithFluentSync(
      <ToastProvider><StockCountDetail countId="sc-1" onBack={vi.fn()} /></ToastProvider>,
      stockCountingFtl,
      sharedFtl,
    );
  }

  /** Type into the catalogue search and let the filtered list render. */
  async function search(term: string) {
    const box = screen.getByRole('searchbox');
    await act(async () => {
      fireEvent.change(box, { target: { value: term } });
    });
    return box;
  }

  beforeEach(() => {
    mockGetStockCount.mockResolvedValue(sampleCount);
    mockGetLines.mockResolvedValue(sampleLines);
    mockListProducts.mockResolvedValue(catalogue);
    mockAddCountLine.mockResolvedValue({});
    mockUpdateCountLine.mockResolvedValue({});
    mockRemoveCountLine.mockResolvedValue(undefined);
    mockUpdateStatus.mockResolvedValue(undefined);
  });

  it('adds the product the search picked, then re-reads the count', async () => {
    const user = userEvent.setup();
    renderDetail();
    await waitFor(() => expect(screen.getByRole('searchbox')).toBeInTheDocument());

    await search('wid');
    const hit = document.querySelector('.sc-add-line-item')!;
    expect(hit).toHaveTextContent('Widget');
    expect(hit).toHaveTextContent('SKU-001');
    expect(hit).toHaveTextContent('100');

    await user.click(hit as HTMLElement);
    // Picking a product seeds the expected quantity from its stock on hand and
    // closes the result list.
    expect(document.querySelector('.sc-add-line-selected')).toHaveTextContent('Widget (SKU-001)');
    const qty = screen.getByLabelText('Expected Qty') as HTMLInputElement;
    expect(qty.value).toBe('100');
    expect(screen.getByRole('searchbox')).toHaveValue('');

    await user.clear(qty);
    await user.type(qty, '7');
    await user.click(screen.getByRole('button', { name: 'Add' }));

    await waitFor(() => expect(mockAddCountLine).toHaveBeenCalledTimes(1));
    expect(mockAddCountLine).toHaveBeenCalledWith(
      expect.any(String),
      { countId: 'sc-1', sku: 'SKU-001', productName: 'Widget', expectedQty: 7 },
    );
    // The line is written, then the count is re-read so the table shows it.
    await waitFor(() => expect(mockGetStockCount).toHaveBeenCalledTimes(2));
    expect(document.querySelector('.sc-add-line-form')).toBeNull();
  });

  it('matches the search on SKU and barcode as well as on the name', async () => {
    renderDetail();
    await waitFor(() => expect(screen.getByRole('searchbox')).toBeInTheDocument());

    await search('sku-002');
    expect(Array.from(document.querySelectorAll('.sc-add-line-item')))
      .toHaveLength(1);
    expect(document.querySelector('.sc-add-line-item')).toHaveTextContent('Gadget');

    await search('9990001');
    expect(document.querySelector('.sc-add-line-item')).toHaveTextContent('Widget');
  });

  it('refuses a fractional expected quantity without writing a line', async () => {
    const user = userEvent.setup();
    renderDetail();
    await waitFor(() => expect(screen.getByRole('searchbox')).toBeInTheDocument());

    await search('wid');
    await user.click(document.querySelector('.sc-add-line-item')! as HTMLElement);
    const qty = screen.getByLabelText('Expected Qty') as HTMLInputElement;
    // type=number drops the dot from typed text, so set it outright.
    fireEvent.change(qty, { target: { value: '7.5' } });
    await user.click(screen.getByRole('button', { name: 'Add' }));

    expect(screen.getByRole('alert')).toHaveTextContent(/whole number/i);
    expect(mockAddCountLine).not.toHaveBeenCalled();
  });

  it('keeps the picked product when the add write fails', async () => {
    const user = userEvent.setup();
    mockAddCountLine.mockRejectedValueOnce(new Error('ipc down'));
    renderDetail();
    await waitFor(() => expect(screen.getByRole('searchbox')).toBeInTheDocument());

    await search('wid');
    await user.click(document.querySelector('.sc-add-line-item')! as HTMLElement);
    await user.click(screen.getByRole('button', { name: 'Add' }));

    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/Failed to add line/));
    // The selection survives, so the operator can retry without searching again.
    expect(document.querySelector('.sc-add-line-selected')).toHaveTextContent('Widget (SKU-001)');
  });

  it('reports a failed line removal', async () => {
    mockRemoveCountLine.mockRejectedValueOnce(new Error('ipc down'));
    renderDetail();
    await waitFor(() => expect(document.querySelectorAll('.sc-remove-btn')).toHaveLength(3));

    await act(async () => {
      fireEvent.click(document.querySelectorAll('.sc-remove-btn')[0]!);
    });

    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/Failed to remove line/));
  });

  it('re-reads the count after a line is removed', async () => {
    renderDetail();
    await waitFor(() => expect(document.querySelectorAll('.sc-remove-btn')).toHaveLength(3));
    expect(mockGetStockCount).toHaveBeenCalledTimes(1);

    await act(async () => {
      fireEvent.click(document.querySelectorAll('.sc-remove-btn')[1]!);
    });

    await waitFor(() => expect(mockRemoveCountLine).toHaveBeenCalledTimes(1));
    // The deleted row is gone from the table because the count is re-read, not
    // because the screen spliced its own copy.
    await waitFor(() => expect(mockGetStockCount).toHaveBeenCalledTimes(2));
    expect(document.querySelector('.sc-detail-err')).toBeNull();
  });

  it('reports a failed start-count write', async () => {
    mockUpdateStatus.mockRejectedValueOnce(new Error('ipc down'));
    renderDetail();
    const start = await screen.findByRole('button', { name: 'Start Counting' });

    await act(async () => {
      fireEvent.click(start);
    });

    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/Failed to start count/));
    // The count stays a draft, so the button is still offered.
    expect(screen.getByRole('button', { name: 'Start Counting' })).toBeInTheDocument();
  });

  it('reports a failed counted-quantity write', async () => {
    mockUpdateCountLine.mockRejectedValueOnce(new Error('ipc down'));
    renderDetail();
    const field = await screen.findByLabelText('Counted quantity for SKU-001');

    await act(async () => {
      fireEvent.change(field, { target: { value: '42' } });
    });

    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/Failed to update line/));
  });

  it('reports a failed count read instead of rendering an empty count', async () => {
    mockGetStockCount.mockRejectedValueOnce(new Error('ipc down'));
    renderDetail();

    // A failed read leaves no count, so the screen renders its load-error
    // panel with a Retry button rather than an empty count.
    await waitFor(() =>
      expect(document.querySelector('.sc-load-error')).toHaveTextContent(/Failed to load stock counts/),
    );
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });
});
