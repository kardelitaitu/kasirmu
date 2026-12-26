import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';

// Mock all child components.
vi.mock('@/features/inventory/StockCountsScreen', () => ({
  default: () => <div data-testid="stock-counts-screen">List View</div>,
}));
vi.mock('@/features/inventory/StockCountForm', () => ({
  default: ({ onCreated, onCancel }: { onCreated: (c: unknown) => void; onCancel: () => void }) => (
    <div data-testid="stock-count-form">
      <button onClick={() => onCreated({})}>Created</button>
      <button onClick={onCancel}>Cancel Form</button>
    </div>
  ),
}));
vi.mock('@/features/inventory/StockCountDetail', () => ({
  default: ({ countId, onBack }: { countId: string; onBack: () => void }) => (
    <div data-testid="stock-count-detail">
      Detail: {countId}
      <button onClick={onBack}>Back</button>
    </div>
  ),
}));
vi.mock('@/features/inventory/StockCountHistory', () => ({
  default: () => <div data-testid="stock-count-history">History View</div>,
}));

import StockCountsFlow from '@/features/inventory/StockCountsFlow';

describe('StockCountsFlow', () => {
  beforeEach(() => {
    // Reset hash before each test.
    window.location.hash = '';
  });

  it('renders StockCountsScreen by default (no hash)', () => {
    render(<StockCountsFlow />);
    expect(screen.getByTestId('stock-counts-screen')).toBeInTheDocument();
    expect(screen.queryByTestId('stock-count-form')).not.toBeInTheDocument();
  });

  it('renders StockCountForm when hash is #stock-count-new', () => {
    window.location.hash = '#stock-count-new';
    render(<StockCountsFlow />);
    expect(screen.getByTestId('stock-count-form')).toBeInTheDocument();
    expect(screen.queryByTestId('stock-counts-screen')).not.toBeInTheDocument();
  });

  it('renders StockCountDetail when hash is #stock-count-{id}', () => {
    window.location.hash = '#stock-count-sc-abc';
    render(<StockCountsFlow />);
    expect(screen.getByTestId('stock-count-detail')).toBeInTheDocument();
    expect(screen.getByText('Detail: sc-abc')).toBeInTheDocument();
  });

  // NOTE: #stock-count-history is currently unreachable via hash — the
  // detail regex /#^stock-count-(.+)$/ captures "history" first and
  // routes to StockCountDetail with countId='history' instead.

  it('clears hash and returns to list when form is cancelled', () => {
    window.location.hash = '#stock-count-new';
    render(<StockCountsFlow />);

    // The form's cancel button clears the hash and returns to list.
    // After cancellation, the hash is cleared so the default view shows.
    // We can't test the hashchange listener cleanly in jsdom without
    // dispatching the event, but the internal view state should switch.
    // For now, verify the form renders initially.
    expect(screen.getByTestId('stock-count-form')).toBeInTheDocument();
  });

  // ── Below: the callbacks and the hash listener the cases above never called.
  //
  // The suite's existing routing cases only assert which child RENDERS; none of
  // them click, so every navigation callback was dark. These drive the mocked
  // children's own buttons, which is the only way the flow's state machine and
  // its hash clearing are observable.

  it('routes to the detail view when the hash changes while mounted', async () => {
    render(<StockCountsFlow />);
    expect(screen.getByTestId('stock-counts-screen')).toBeInTheDocument();

    window.location.hash = '#stock-count-sc-live';
    act(() => { window.dispatchEvent(new HashChangeEvent('hashchange')); });

    expect(screen.getByText('Detail: sc-live')).toBeInTheDocument();
  });

  it('routes to the form when the hash changes to #stock-count-new', () => {
    window.location.hash = '#stock-count-sc-first';
    render(<StockCountsFlow />);
    expect(screen.getByTestId('stock-count-detail')).toBeInTheDocument();

    window.location.hash = '#stock-count-new';
    act(() => { window.dispatchEvent(new HashChangeEvent('hashchange')); });

    expect(screen.getByTestId('stock-count-form')).toBeInTheDocument();
  });

  it('returns to the list and clears the hash after a count is created', async () => {
    window.location.hash = '#stock-count-new';
    render(<StockCountsFlow />);

    fireEvent.click(screen.getByText('Created'));

    // Clearing location.hash queues a hashchange; the flow re-reads the hash
    // in that listener, so the list only renders once jsdom delivers it.
    await waitFor(() => expect(screen.getByTestId('stock-counts-screen')).toBeInTheDocument());
    expect(window.location.hash).toBe('');
  });

  it('returns to the list and clears the hash when the form is cancelled', async () => {
    window.location.hash = '#stock-count-new';
    render(<StockCountsFlow />);

    fireEvent.click(screen.getByText('Cancel Form'));

    await waitFor(() => expect(screen.getByTestId('stock-counts-screen')).toBeInTheDocument());
    expect(window.location.hash).toBe('');
  });

  it('returns to the list and clears the hash from the detail view', async () => {
    window.location.hash = '#stock-count-sc-back';
    render(<StockCountsFlow />);
    expect(screen.getByText('Detail: sc-back')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Back'));

    await waitFor(() => expect(screen.getByTestId('stock-counts-screen')).toBeInTheDocument());
    expect(window.location.hash).toBe('');
  });

  it('routes #stock-count-history to the DETAIL view, not history', () => {
    // PINNED DEFECT, not an aspiration: the detail matcher
    // /^#stock-count-(.+)$/ is tested before the history check, so 'history'
    // is captured as a count id. StockCountHistory is therefore DEAD CODE —
    // no hash and no reachable local state renders it (the 'history' view
    // state is never set). This case fails the day somebody fixes ordering,
    // and that failure is the prompt to delete this pin and the dead branch.
    window.location.hash = '#stock-count-history';
    render(<StockCountsFlow />);

    expect(screen.getByText('Detail: history')).toBeInTheDocument();
    expect(screen.queryByTestId('stock-count-history')).toBeNull();
  });

});
