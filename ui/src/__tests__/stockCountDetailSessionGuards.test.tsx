import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── The session here is REACTIVE ───────────────────────────────────
// The sibling suite inherits the frozen WorkspaceContext from the global
// test setup, which pins sessionToken, so none of the screen's six
// `if (!sessionToken) throw` guards could ever run. A lapsed token is a
// real state (a terminal that lost its session mid-count), and the
// contract is: refuse locally, write nothing, and say so in the
// operator's language.
const ws = vi.hoisted(() => ({
  state: { token: 'tok-1' as string | null },
  subs: new Set<() => void>(),
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => {
      const token = useSyncExternalStore(
        (cb: () => void) => {
          ws.subs.add(cb);
          return () => {
            ws.subs.delete(cb);
          };
        },
        () => ws.state.token,
      );
      return { sessionToken: token };
    },
    useWorkspaceScope: () => null,
  };
});

vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => 'Asia/Jakarta' }));

const mocks = vi.hoisted(() => ({
  getStockCount: vi.fn(),
  getLines: vi.fn(),
  addLine: vi.fn(),
  updateLine: vi.fn(),
  removeLine: vi.fn(),
  startCount: vi.fn(),
  complete: vi.fn(),
  listProducts: vi.fn(),
}));

vi.mock('@/api/inventoryCounts', () => ({
  getStockCount: (...a: unknown[]) => mocks.getStockCount(...a),
  getStockCountScoped: (...a: unknown[]) => mocks.getStockCount(...a),
  getCountLines: () => mocks.getLines(),
  getCountLinesScoped: () => mocks.getLines(),
  addCountLine: (...a: unknown[]) => mocks.addLine(...a),
  addCountLineScoped: (...a: unknown[]) => mocks.addLine(...a),
  updateCountLine: (...a: unknown[]) => mocks.updateLine(...a),
  updateCountLineScoped: (...a: unknown[]) => mocks.updateLine(...a),
  removeCountLine: () => mocks.removeLine(),
  removeCountLineScoped: () => mocks.removeLine(),
  updateStockCountStatus: (...a: unknown[]) => mocks.startCount(...a),
  updateStockCountStatusScoped: (...a: unknown[]) => mocks.startCount(...a),
  completeStockCount: (...a: unknown[]) => mocks.complete(...a),
  completeStockCountScoped: (...a: unknown[]) => mocks.complete(...a),
}));

vi.mock('@/api/products', () => ({
  listProducts: () => mocks.listProducts(),
  listProductsScoped: () => mocks.listProducts(),
}));

import StockCountDetail from '@/features/inventory/StockCountDetail';

const count = {
  id: 'sc-1',
  count_number: 'SC-001',
  status: 'draft' as const,
  count_type: 'full' as const,
  notes: 'Monthly inventory',
  counted_by: 'user-1',
  created_at: '2026-07-01',
  completed_at: null,
  updated_at: '2026-07-01',
};

const line = {
  id: 'line-1',
  count_id: 'sc-1',
  sku: 'SKU-001',
  product_name: 'Widget',
  expected_qty: 100,
  counted_qty: null as number | null,
  difference: 0,
  notes: '',
};

function renderDetail() {
  return renderWithFluentSync(
    <ToastProvider>
      <StockCountDetail countId="sc-1" onBack={vi.fn()} />
    </ToastProvider>,
    stockCountingFtl,
    sharedFtl,
  );
}

function lapseSession() {
  act(() => {
    ws.state.token = null;
    for (const cb of ws.subs) cb();
  });
}

async function openEditableCount() {
  mocks.getStockCount.mockResolvedValue(count);
  mocks.getLines.mockResolvedValue([line]);
  mocks.listProducts.mockResolvedValue([]);
  renderDetail();
  await waitFor(() => {
    expect(document.querySelectorAll('.sc-remove-btn')).toHaveLength(1);
  });
}

describe('StockCountDetail — a session that lapses mid-count (round 155)', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    ws.state.token = 'tok-1';
    ws.subs.clear();
    mocks.getStockCount.mockResolvedValue(null);
    mocks.getLines.mockResolvedValue([]);
    mocks.addLine.mockResolvedValue({});
    mocks.updateLine.mockResolvedValue({});
    mocks.removeLine.mockResolvedValue(undefined);
    mocks.startCount.mockResolvedValue(undefined);
    mocks.complete.mockResolvedValue([]);
    mocks.listProducts.mockResolvedValue([]);
  });

  it('never issues the count read without a session and reports the failure', async () => {
    ws.state.token = null;
    renderDetail();

    await waitFor(() => {
      expect(document.querySelector('.sc-load-error')).toHaveTextContent('Failed to load stock counts.');
    });
    expect(mocks.getStockCount).not.toHaveBeenCalled();
    expect(mocks.listProducts).not.toHaveBeenCalled();
  });

  it('refuses to add a line and writes nothing once the session is gone', async () => {
    const user = userEvent.setup();
    mocks.getStockCount.mockResolvedValue(count);
    mocks.getLines.mockResolvedValue([]);
    mocks.listProducts.mockResolvedValue([
      { sku: 'SKU-001', name: 'Widget', barcode: null, stock_qty: 100 },
    ]);
    renderDetail();
    await waitFor(() => {
      expect(screen.getByRole('searchbox')).toBeInTheDocument();
    });

    await user.type(screen.getByRole('searchbox'), 'wid');
    await user.click(await screen.findByText('Widget'));
    lapseSession();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    });

    await waitFor(() => {
      expect(document.querySelector('.sc-detail-err')).toHaveTextContent('Failed to add line');
    });
    expect(mocks.addLine).not.toHaveBeenCalled();
  });

  it('refuses to record a counted quantity and writes nothing', async () => {
    await openEditableCount();
    lapseSession();
    const input = document.querySelector('.sc-counted-input') as HTMLInputElement;
    await act(async () => {
      fireEvent.change(input, { target: { value: '42' } });
    });

    await waitFor(() => {
      expect(document.querySelector('.sc-detail-err')).toHaveTextContent('Failed to update line');
    });
    expect(mocks.updateLine).not.toHaveBeenCalled();
  });

  it('refuses to remove a line and writes nothing', async () => {
    await openEditableCount();
    lapseSession();
    await act(async () => {
      fireEvent.click(document.querySelector('.sc-remove-btn') as HTMLElement);
    });

    await waitFor(() => {
      expect(document.querySelector('.sc-detail-err')).toHaveTextContent('Failed to remove line');
    });
    expect(mocks.removeLine).not.toHaveBeenCalled();
  });

  it('refuses to start counting and leaves the count in draft', async () => {
    const user = userEvent.setup();
    mocks.getStockCount.mockResolvedValue(count);
    mocks.getLines.mockResolvedValue([]);
    renderDetail();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Start Counting' })).toBeInTheDocument();
    });

    lapseSession();
    await act(async () => {
      await user.click(screen.getByRole('button', { name: 'Start Counting' }));
    });

    await waitFor(() => {
      expect(document.querySelector('.sc-detail-err')).toHaveTextContent('Failed to start count');
    });
    expect(mocks.startCount).not.toHaveBeenCalled();
  });

  it('refuses to complete, reports it, and keeps the re-entry latch usable', async () => {
    await openEditableCount();
    lapseSession();
    const complete = screen.getByRole('button', { name: 'Complete Count' });

    await act(async () => {
      fireEvent.click(complete);
    });
    await waitFor(() => {
      expect(document.querySelector('.sc-detail-err')).toHaveTextContent('Failed to complete count');
    });
    expect(mocks.complete).not.toHaveBeenCalled();

    // A refusal must release the latch: a second press is still refused on
    // the SESSION, not swallowed by the first one's in-flight flag.
    await act(async () => {
      fireEvent.click(complete);
    });
    expect(mocks.complete).not.toHaveBeenCalled();
    expect(screen.queryByText(/completed/i)).not.toBeInTheDocument();
  });

  it('drops a catalogue failure that lands after the screen unmounted', async () => {
    let rejectProducts!: (e: unknown) => void;
    const products = new Promise<never[]>((_r, reject) => {
      rejectProducts = reject;
    });
    mocks.getStockCount.mockResolvedValue(count);
    mocks.getLines.mockResolvedValue([line]);
    mocks.listProducts.mockReturnValue(products);
    const view = renderDetail();
    await waitFor(() => {
      expect(document.querySelectorAll('.sc-remove-btn')).toHaveLength(1);
    });

    view.unmount();
    await act(async () => {
      rejectProducts(new Error('ipc down'));
    });
    // The durable catalogue alert belongs to a mounted screen; a late failure
    // must not resurrect state (or fire a toast into a dead tree).
    expect(document.querySelector('.sc-detail-products-error')).toBeNull();
  });

  it('renders a completed count read-only, with an em dash for an uncounted line', async () => {
    mocks.getStockCount.mockResolvedValue({ ...count, status: 'completed' as const });
    mocks.getLines.mockResolvedValue([
      { ...line, counted_qty: 98, difference: -2 },
      { ...line, id: 'line-2', sku: 'SKU-002', product_name: 'Gadget', counted_qty: null },
    ]);
    renderDetail();

    await waitFor(() => {
      expect(screen.getByText('SC-001')).toBeInTheDocument();
    });
    expect(document.querySelectorAll('.sc-counted-input')).toHaveLength(0);
    expect(document.querySelectorAll('.sc-remove-btn')).toHaveLength(0);
    expect(screen.queryByRole('button', { name: 'Start Counting' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Complete Count' })).not.toBeInTheDocument();
    expect(document.querySelector('.sc-lines-row')).toHaveTextContent('98');
    expect(screen.getAllByText('—').length).toBeGreaterThan(0);
  });
});
