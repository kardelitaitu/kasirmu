// ── StockCountHistory: the two session arms and the failed read (round 120) ──
//
// The sibling suite renders against the REAL workspace provider, so the token was never
// null and the load's own throw at StockCountHistory.tsx:65 could not fire; a refused
// read had no case either, so the error render at :142 was never painted. This file owns
// the token so both arms are reachable.
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/inventoryCounts', () => ({
  listStockCounts: vi.fn(),
  listStockAdjustments: vi.fn(),
  getCountLines: vi.fn(),
}));

const tokenStore = vi.hoisted(() => {
  let token: string | null = 'tok-1';
  const listeners = new Set<() => void>();
  return {
    get: () => token,
    set: (next: string | null) => { token = next; listeners.forEach((l) => l()); },
    subscribe: (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    reset: () => { token = 'tok-1'; },
  };
});
vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({ sessionToken: useSyncExternalStore(tokenStore.subscribe, tokenStore.get) }),
  };
});

import StockCountHistory from '@/features/inventory/StockCountHistory';
import { listStockCounts, listStockAdjustments, getCountLines } from '@/api/inventoryCounts';

const mockListCounts = listStockCounts as ReturnType<typeof vi.fn>;
const mockListAdjustments = listStockAdjustments as ReturnType<typeof vi.fn>;
const mockGetLines = getCountLines as ReturnType<typeof vi.fn>;

const COUNT = { id: 'sc-1', count_number: 'SC-001', status: 'completed' as const, count_type: 'full' as const,
  notes: '', counted_by: 'user-1', created_at: '2026-07-01', completed_at: '2026-07-01', updated_at: '2026-07-01' };

const render = () => renderWithFluentSync(<ToastProvider><StockCountHistory /></ToastProvider>, stockCountingFtl, sharedFtl);

beforeEach(() => {
  tokenStore.reset();
  vi.clearAllMocks();
  mockListCounts.mockResolvedValue([COUNT]);
  mockListAdjustments.mockResolvedValue([]);
  mockGetLines.mockResolvedValue([]);
});

describe('StockCountHistory session arms', () => {
  it('reports the failed read instead of claiming an empty history', async () => {
    // A refused read is an ERROR, not an empty answer: the screen must paint its error
    // branch (the retry control lives there), not 'No completed counts'.
    mockListCounts.mockRejectedValue(new Error('db is locked'));
    render();

    // Two alerts are on screen: the toast and the error panel. Address the panel.
    await waitFor(() => expect(document.querySelector('.sc-load-error')).not.toBeNull());
    const panel = document.querySelector('.sc-load-error')!;
    expect(panel.textContent).toMatch(/Failed to load history/);
    expect(panel.textContent).not.toMatch(/db is locked/);
    expect(screen.queryByText(/no completed counts/i)).toBeNull();
  });

  it('refuses to read with no session and reports it', async () => {
    tokenStore.set(null);
    render();

    await waitFor(() => expect(document.querySelector('.sc-load-error')).not.toBeNull());
    expect(mockListCounts).not.toHaveBeenCalled();
    expect(mockListAdjustments).not.toHaveBeenCalled();
  });

  // CEILING: handleSelectCount's no-session throw (:86) is unreachable from a mounted row.
  // A null token re-runs the load effect (load depends on sessionToken), which paints the
  // error branch and unmounts the list - so the row that would dispatch the tap is gone
  // before the tap can happen. Measured: after lapsing the token the list no longer holds
  // SC-001, and the error panel is up.
});
