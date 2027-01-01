// ── usePosShifts — the lifecycle the guards do not exercise ──────────
//
// The four sibling suites cover availability (a rejecting load), the open-tab
// guard, the 60 s clock and the store-switch race. Against its own suites the
// hook was 76/104 statements (73.1%), 13/19 functions and 27/36 branches: the
// whole open-shift flow, the close-shift failure banner, the no-session arm and
// all four exit-animation callbacks had never run.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';

const { getActiveShiftScoped, openShiftScoped, closeShiftScoped } = vi.hoisted(() => ({
  getActiveShiftScoped: vi.fn(),
  openShiftScoped: vi.fn(),
  closeShiftScoped: vi.fn(),
}));

vi.mock('@/api/shifts', () => ({
  getActiveShiftScoped: (...a: unknown[]) => getActiveShiftScoped(...a),
  openShiftScoped: (...a: unknown[]) => openShiftScoped(...a),
  closeShiftScoped: (...a: unknown[]) => closeShiftScoped(...a),
}));

import { usePosShifts } from '@/features/sales/hooks/usePosShifts';

const STRINGS: Record<string, string> = {
  'pos-close-shift-cart-error': 'Clear the cart before closing the shift.',
  'pos-close-shift-open-tab-error': 'A table still has an open tab.',
};

function params(over: Record<string, unknown> = {}) {
  return {
    sessionToken: 'tok',
    userId: 'user-1',
    lines: [],
    l10nRef: {
      current: {
        getString: (id: string) => STRINGS[id] ?? id,
      },
    } as never,
    currency: 'IDR',
    ...over,
  };
}

const SHIFT = {
  id: 'shift-1',
  opened_at: '2026-12-27T01:00:00Z',
  opening_balance: { minor_units: 50000, currency: 'IDR' },
} as never;

async function settle() {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 260));
  });
}

beforeEach(() => {
  getActiveShiftScoped.mockReset();
  openShiftScoped.mockReset();
  closeShiftScoped.mockReset();
  getActiveShiftScoped.mockResolvedValue(SHIFT);
});

describe('usePosShifts — the no-session and stale-read arms', () => {
  it('stops loading and reads nothing when no user is signed in', async () => {
    const { result } = renderHook(() => usePosShifts(params({ userId: '' })));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    expect(result.current.activeShift).toBeNull();
    expect(result.current.shiftUnavailable).toBe(false);
    expect(getActiveShiftScoped).not.toHaveBeenCalled();
  });

  it('drops a rejection that lands after a newer load began', async () => {
    let rejectFirst: ((e: Error) => void) | null = null;
    getActiveShiftScoped
      .mockImplementationOnce(() => new Promise((_res, rej) => { rejectFirst = rej; }))
      .mockResolvedValueOnce(SHIFT);
    const { result, rerender } = renderHook((p) => usePosShifts(p), {
      initialProps: params(),
    });
    // A store switch starts the second read while the first is in flight.
    rerender(params({ userId: 'user-2' }));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    expect(result.current.activeShift).toBe(SHIFT);
    await act(async () => { rejectFirst!(new Error('late')); });
    // The superseded failure must not stand the shift gate down.
    expect(result.current.shiftUnavailable).toBe(false);
    expect(result.current.activeShift).toBe(SHIFT);
  });
});

describe('usePosShifts — closing a shift', () => {
  it('refuses to confirm with no active shift and writes nothing', async () => {
    getActiveShiftScoped.mockResolvedValue(null);
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    await act(async () => { await result.current.handleConfirmCloseShift(); });
    expect(closeShiftScoped).not.toHaveBeenCalled();
  });

  it('refuses a blank or negative counted balance without writing', async () => {
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    act(() => result.current.setClosingBalance('   '));
    await act(async () => { await result.current.handleConfirmCloseShift(); });
    act(() => result.current.setClosingBalance('-5'));
    await act(async () => { await result.current.handleConfirmCloseShift(); });
    expect(closeShiftScoped).not.toHaveBeenCalled();
  });

  it('surfaces a refused close as the inline banner and re-arms the buttons', async () => {
    closeShiftScoped.mockRejectedValue(new Error('db is locked'));
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    act(() => result.current.setClosingBalance('50000'));
    await act(async () => { await result.current.handleConfirmCloseShift(); });
    expect(closeShiftScoped).toHaveBeenCalledWith('tok', 'shift-1', 50000, null);
    expect(result.current.closeShiftError).toBe('pos-close-shift-failed');
    expect(result.current.closingShift).toBe(false);
    // The shift stays active: a refused close must not make the till think it
    // is closed.
    expect(result.current.activeShift).toBe(SHIFT);
  });

  it('writes once when confirm-close is dispatched twice in one tick', async () => {
    // The button disables on the `closingShift` STATE and the Enter handler
    // checks the same flag, but state commits on the next render: a double
    // tap (or Enter + click) in one task reaches this handler twice before
    // either guard can see the first. The backend refuses the replay (the
    // shift is already closed), and that refusal used to banner
    // 'pos-close-shift-failed' over a close that DID land. The open twin
    // (handleConfirmOpenShift) and the retail/EOD close handlers already
    // latch synchronously; this handler was the odd one out.
    let resolveClose: ((v: never) => void) | null = null;
    closeShiftScoped.mockImplementation(
      () => new Promise((res) => { resolveClose = res as (v: never) => void; }),
    );
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    act(() => result.current.setClosingBalance('50000'));
    let first: Promise<void> | undefined;
    let second: Promise<void> | undefined;
    act(() => {
      first = result.current.handleConfirmCloseShift();
      second = result.current.handleConfirmCloseShift();
    });
    expect(closeShiftScoped).toHaveBeenCalledTimes(1);
    await act(async () => { resolveClose!(SHIFT); await first; await second; });
    expect(result.current.activeShift).toBeNull();
    expect(result.current.closedShiftSummary).toBe(SHIFT);
    expect(result.current.closeShiftError).toBeNull();
    expect(result.current.closingShift).toBe(false);
  });

  it('retires the confirmation through its own fade and clears the error', async () => {
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.setCloseShiftError('a stale banner'));
    act(() => result.current.handleCloseShiftClick());
    expect(result.current.closeShiftExit.shouldRender).toBe(true);
    act(() => result.current.closeShiftExit.requestClose());
    await settle();
    expect(result.current.closeShiftExit.shouldRender).toBe(false);
    expect(result.current.closeShiftError).toBeNull();
  });

  it('clears the error banner after its own fade', async () => {
    const { result } = renderHook(() => usePosShifts(params({ lines: [{ id: 'l1', qty: 1 }] })));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    expect(result.current.closeShiftError).toBe('Clear the cart before closing the shift.');
    // The banner's own × calls requestClose; the hook never fades it unasked.
    act(() => result.current.shiftErrorExit.requestClose());
    await settle();
    // shiftErrorExit's onClose is the only thing that clears the string.
    expect(result.current.closeShiftError).toBeNull();
  });
});

describe('usePosShifts — opening a shift', () => {
  it('opens with the typed float and closes the modal through its fade', async () => {
    openShiftScoped.mockResolvedValue(SHIFT);
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    act(() => result.current.handleOpenShiftClick());
    expect(result.current.openingBalance).toBe('');
    expect(result.current.openShiftExit.shouldRender).toBe(true);
    act(() => result.current.setOpeningBalance('75000'));
    await act(async () => { await result.current.handleConfirmOpenShift(); });
    expect(openShiftScoped).toHaveBeenCalledWith('tok', 75000);
    expect(result.current.activeShift).toBe(SHIFT);
    expect(result.current.openingShift).toBe(false);
    await settle();
    expect(result.current.openShiftExit.shouldRender).toBe(false);
  });

  it('writes once when confirm-open is dispatched twice in one tick', async () => {
    // The button disables on the `openingShift` STATE and the Enter handler
    // checks the same flag, but state commits on the next render: a double
    // tap (or Enter + click) in one task reaches this handler twice before
    // either guard can see the first. The backend refuses the replay
    // (one open shift per user), and that refusal used to banner
    // 'failed to open shift' over a shift that DID open.
    let resolveOpen: ((v: never) => void) | null = null;
    openShiftScoped.mockImplementation(
      () => new Promise((res) => { resolveOpen = res as (v: never) => void; }),
    );
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    act(() => result.current.handleOpenShiftClick());
    act(() => result.current.setOpeningBalance('10000'));
    let first: Promise<void> | undefined;
    let second: Promise<void> | undefined;
    act(() => {
      first = result.current.handleConfirmOpenShift();
      second = result.current.handleConfirmOpenShift();
    });
    expect(openShiftScoped).toHaveBeenCalledTimes(1);
    await act(async () => { resolveOpen!(SHIFT); await first; await second; });
    expect(result.current.activeShift).toBe(SHIFT);
    expect(result.current.closeShiftError).toBeNull();
    expect(result.current.openingShift).toBe(false);
  });

  it('refuses an unparsable float without writing', async () => {
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    act(() => result.current.handleOpenShiftClick());
    act(() => result.current.setOpeningBalance('abc'));
    await act(async () => { await result.current.handleConfirmOpenShift(); });
    expect(openShiftScoped).not.toHaveBeenCalled();
    expect(result.current.openingShift).toBe(false);
  });

  it('keeps the modal open and reports when the backend refuses a second shift', async () => {
    openShiftScoped.mockRejectedValue(new Error('shift already open'));
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));
    act(() => result.current.handleOpenShiftClick());
    act(() => result.current.setOpeningBalance('10000'));
    await act(async () => { await result.current.handleConfirmOpenShift(); });
    expect(result.current.closeShiftError).toBe('retail-toast-failed-open-shift');
    expect(result.current.openingShift).toBe(false);
    expect(result.current.openShiftExit.shouldRender).toBe(true);
  });

  it('clears the confirmation and its error once the summary is done', async () => {
    closeShiftScoped.mockResolvedValue({ ...(SHIFT as object), closing_balance: { minor_units: 50000, currency: 'IDR' } });
    const { result } = renderHook(() => usePosShifts(params()));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    act(() => result.current.setClosingBalance('50000'));
    await act(async () => { await result.current.handleConfirmCloseShift(); });
    expect(result.current.closedShiftSummary).not.toBeNull();
    act(() => result.current.shiftSummaryExit.requestClose());
    await settle();
    expect(result.current.closedShiftSummary).toBeNull();
    expect(result.current.closeShiftError).toBeNull();
  });
});
