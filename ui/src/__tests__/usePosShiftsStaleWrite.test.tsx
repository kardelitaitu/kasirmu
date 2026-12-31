// ── usePosShifts — a shift write that lands after a session switch ───
//
// The active-shift READ is sequence-guarded (usePosShiftsStoreSwitch /
// Lifecycle): a slower earlier read must not overwrite the newer
// session's shift, because activeShift gates every sale. The confirm
// WRITES had no such guard: an open/close started under session A that
// resolves after the cashier hot-swapped to session B applied A's
// result to B's till — a stale open installs the previous store's
// shift as B's gate, a stale close nulls B's genuinely open shift and
// shows A's summary. The write itself already happened server-side
// under A and cannot be undone here; what must not happen is B's
// screen adopting A's outcome.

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

function params(over: Record<string, unknown> = {}) {
  return {
    sessionToken: 'tok-a',
    userId: 'user-a',
    lines: [],
    l10nRef: {
      current: { getString: (id: string) => id },
    } as never,
    currency: 'IDR',
    ...over,
  };
}

const SHIFT_A = {
  id: 'shift-a',
  opened_at: '2026-12-31T01:00:00Z',
  opening_balance: { minor_units: 50000, currency: 'IDR' },
} as never;

const SHIFT_B = {
  id: 'shift-b',
  opened_at: '2026-12-31T02:00:00Z',
  opening_balance: { minor_units: 75000, currency: 'IDR' },
} as never;

beforeEach(() => {
  getActiveShiftScoped.mockReset();
  openShiftScoped.mockReset();
  closeShiftScoped.mockReset();
});

describe('usePosShifts — stale confirm writes after a session switch', () => {
  it('does not install the previous session shift when its open lands late', async () => {
    let resolveOpen: (v: never) => void = () => {};
    getActiveShiftScoped.mockImplementation((token: string) =>
      Promise.resolve(token === 'tok-a' ? null : SHIFT_B),
    );
    openShiftScoped.mockImplementation(
      () => new Promise((resolve) => { resolveOpen = resolve; }),
    );
    const { result, rerender } = renderHook((p) => usePosShifts(p), {
      initialProps: params(),
    });
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));

    act(() => result.current.handleOpenShiftClick());
    act(() => result.current.setOpeningBalance('50000'));
    let confirm!: Promise<void>;
    act(() => { confirm = result.current.handleConfirmOpenShift(); });
    expect(openShiftScoped).toHaveBeenCalledWith('tok-a', 50000);
    expect(result.current.openingShift).toBe(true);

    // Hot-swap to session B, whose own shift is already open.
    rerender(params({ sessionToken: 'tok-b', userId: 'user-b' }));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT_B));

    // Session A's open finally answers. B's gate must stay B's shift,
    // and the in-flight flag must still re-arm for B.
    await act(async () => {
      resolveOpen(SHIFT_A);
      await confirm;
    });
    expect(result.current.activeShift).toBe(SHIFT_B);
    expect(result.current.openingShift).toBe(false);
  });

  it('does not null the new session shift when the previous close lands late', async () => {
    let resolveClose: (v: never) => void = () => {};
    getActiveShiftScoped.mockImplementation((token: string) =>
      Promise.resolve(token === 'tok-a' ? SHIFT_A : SHIFT_B),
    );
    closeShiftScoped.mockImplementation(
      () => new Promise((resolve) => { resolveClose = resolve; }),
    );
    const { result, rerender } = renderHook((p) => usePosShifts(p), {
      initialProps: params(),
    });
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT_A));

    act(() => result.current.handleCloseShiftClick());
    act(() => result.current.setClosingBalance('50000'));
    let confirm!: Promise<void>;
    act(() => { confirm = result.current.handleConfirmCloseShift(); });
    expect(closeShiftScoped).toHaveBeenCalledWith('tok-a', 'shift-a', 50000, null);
    expect(result.current.closingShift).toBe(true);

    rerender(params({ sessionToken: 'tok-b', userId: 'user-b' }));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT_B));

    await act(async () => {
      resolveClose(SHIFT_A);
      await confirm;
    });
    // B's shift is still open and no summary from A is shown to B.
    expect(result.current.activeShift).toBe(SHIFT_B);
    expect(result.current.closedShiftSummary).toBeNull();
    expect(result.current.closingShift).toBe(false);
  });

  it('does not surface the previous session refusal after a switch', async () => {
    let rejectOpen: (e: Error) => void = () => {};
    getActiveShiftScoped.mockImplementation((token: string) =>
      Promise.resolve(token === 'tok-a' ? null : SHIFT_B),
    );
    openShiftScoped.mockImplementation(
      () => new Promise((_resolve, reject) => { rejectOpen = reject; }),
    );
    const { result, rerender } = renderHook((p) => usePosShifts(p), {
      initialProps: params(),
    });
    await waitFor(() => expect(result.current.shiftLoading).toBe(false));

    act(() => result.current.handleOpenShiftClick());
    act(() => result.current.setOpeningBalance('50000'));
    let confirm!: Promise<void>;
    act(() => { confirm = result.current.handleConfirmOpenShift(); });

    rerender(params({ sessionToken: 'tok-b', userId: 'user-b' }));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT_B));

    await act(async () => {
      rejectOpen(new Error('shift already open'));
      await confirm;
    });
    expect(result.current.activeShift).toBe(SHIFT_B);
    expect(result.current.closeShiftError).toBeNull();
    expect(result.current.openingShift).toBe(false);
  });
});
