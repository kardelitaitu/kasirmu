import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// COUNT-CLEAR-RECORDS-ZERO-01, warehouse surface. WarehouseCountFlow has no
// suite of its own; this file exists because its counted-qty input read an
// emptied field as \`parseInt('') || 0\` — a recorded physical zero, which on
// Complete posts a shrink equal to the whole expected quantity
// (crates/kasirmu-core/src/db/stock_counts.rs:499-650 skips only NULL).
const { mockListCounts, mockGetLines, mockUpdateCountLine } = vi.hoisted(() => ({
  mockListCounts: vi.fn(),
  mockGetLines: vi.fn(),
  mockUpdateCountLine: vi.fn(),
}));

vi.mock('@/api/inventoryCounts', () => ({
  listStockCounts: (...args: unknown[]) => mockListCounts(...args),
  getCountLines: (...args: unknown[]) => mockGetLines(...args),
  updateCountLine: (...args: unknown[]) => mockUpdateCountLine(...args),
  createStockCount: vi.fn(),
  addCountLine: vi.fn(),
  removeCountLine: vi.fn(),
  // openCount marks the draft in_progress and calls .catch on the result while
  // the caller does not await it, so this one has to be a promise.
  updateStockCountStatus: () => Promise.resolve({}),
  completeStockCount: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listWarehouseProductsAtLocation: () => Promise.resolve([]),
}));

const draftCount = {
  id: 'sc-1', count_number: 'SC-101', status: 'draft' as const, count_type: 'full' as const,
  notes: '', counted_by: 'user-1', created_at: '2026-07-01', completed_at: null,
  updated_at: '2026-07-01',
};

const lines = [
  { id: 'line-2', count_id: 'sc-1', sku: 'SKU-002', product_name: 'Gadget', expected_qty: 50, counted_qty: 48 as number | null, difference: -2, notes: '' },
];

describe('WarehouseCountFlow — an empty count field is not a physical zero', () => {
  beforeEach(() => {
    mockListCounts.mockResolvedValue([draftCount]);
    mockGetLines.mockResolvedValue(lines);
    mockUpdateCountLine.mockResolvedValue({});
  });

  it('clears a count line to UNCOUNTED instead of recording a physical zero', async () => {
    renderWithFluentSync(
      <ToastProvider>
        <WarehouseCountFlow sessionToken="tok" locationId="loc-1" onCompleted={vi.fn()} />
      </ToastProvider>,
      stockCountingFtl,
      sharedFtl,
    );

    const openButton = await screen.findByRole('button', { name: /SC-101/ });
    await act(async () => {
      fireEvent.click(openButton);
    });

    const input = await screen.findByLabelText('Counted SKU-002');
    await act(async () => {
      fireEvent.change(input, { target: { value: '4' } });
    });
    await waitFor(() => {
      expect(mockUpdateCountLine).toHaveBeenCalled();
    });

    await act(async () => {
      fireEvent.change(input, { target: { value: '' } });
    });

    await waitFor(() => {
      expect(mockUpdateCountLine).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.objectContaining({ lineId: 'line-2', countedQty: null }),
      );
    });
  });
});
import WarehouseCountFlow from '@/features/warehouse/WarehouseCountFlow';
