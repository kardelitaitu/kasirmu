//! StockCountsScreen guards and navigation doors (round 133).
//!
//! The 15-case sibling suite proves the list renders and filters. This file
//! drives what it never reached: the no-session refusal, a refused read with
//! its retry, and the two hash navigations the screen owns.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const wsState = vi.hoisted(() => ({ token: 'tok-1' as string | null }));
const api = vi.hoisted(() => ({ list: vi.fn() }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsState.token }),
}));

vi.mock('@/api/inventoryCounts', () => ({ listStockCounts: api.list }));

import StockCountsScreen from '@/features/inventory/StockCountsScreen';

const COUNTS = [
  { id: 'sc-1', count_number: 'SC-001', status: 'draft', count_type: 'full', notes: '', counted_by: null, created_at: '2026-07-01', completed_at: null, updated_at: '2026-07-01' },
];

function mount() {
  return renderWithFluentSync(<ToastProvider><StockCountsScreen /></ToastProvider>, stockCountingFtl, sharedFtl);
}

beforeEach(() => {
  wsState.token = 'tok-1';
  api.list.mockReset();
  api.list.mockResolvedValue(COUNTS);
  window.location.hash = '';
});

describe('StockCountsScreen — guards and navigation', () => {
  // ERR-05: the arm throws a localized reason, but l10nErrorMessage owns what the
  // operator reads, so the banner is the fallback copy, never the thrown text.
  it('refuses to read without a session and paints the load failure', async () => {
    wsState.token = null;
    mount();
    await waitFor(() => expect(document.querySelector('.sc-load-error')).toBeTruthy());
    expect(document.querySelector('.sc-load-error')?.textContent).toContain('Failed to load stock counts.');
    expect(api.list).not.toHaveBeenCalled();
    expect(document.querySelector('.toast__message')?.textContent).toContain('Failed to load stock counts.');
  });

  it('reports a refused read, retries it, and keeps the backend text out', async () => {
    api.list.mockRejectedValueOnce(new Error('db is locked'));
    mount();
    await waitFor(() => expect(document.querySelector('.sc-load-error')).toBeTruthy());
    expect(document.querySelector('.sc-load-error')?.textContent).toContain('Failed to load stock counts.');
    expect(document.body.textContent).not.toContain('db is locked');

    fireEvent.click(screen.getByText('Retry'));
    await waitFor(() => expect(screen.getByText('SC-001')).toBeTruthy());
    expect(api.list).toHaveBeenCalledTimes(2);
  });

  it('opens the new-count route and a card detail route through the hash', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('SC-001')).toBeTruthy());

    fireEvent.click(screen.getByText('New Count'));
    expect(window.location.hash).toBe('#stock-count-new');

    fireEvent.click(screen.getByRole('button', { name: /View count SC-001/ }));
    expect(window.location.hash).toBe('#stock-count-sc-1');
  });
});