// ── The close-shift guard must hold at CONFIRM time, not only at click ──
//
// handleCloseShiftClick refuses to open the modal while the cart is non-empty
// or a tab is outstanding. But the modal can sit open while the world changes:
// the barcode scanner stays enabled behind it (PosScreen registers it with no
// modal condition), so a scan during the counted-cash entry puts a line in the
// cart; likewise a tab can be resumed/assigned while the dialog is up, which
// flips hasOpenTabRef. Confirming then closed the shift over an unsold cart /
// outstanding tab — the exact cash-control failure the click-time guard exists
// to prevent, reached by timing instead of by clicking past it.

import { describe, expect, it, vi, beforeEach } from 'vitest';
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

import { usePosShifts, type UsePosShiftsParams } from '@/features/sales/hooks/usePosShifts';

const SHIFT = { id: 'shift-1' } as never;

function params(over: Partial<UsePosShiftsParams> = {}): UsePosShiftsParams {
  return {
    sessionToken: 'tok',
    userId: 'user-1',
    lines: [],
    l10nRef: { current: { getString: (id: string) => id } } as UsePosShiftsParams['l10nRef'],
    currency: 'IDR',
    ...over,
  };
}

beforeEach(() => {
  getActiveShiftScoped.mockReset().mockResolvedValue(SHIFT);
  openShiftScoped.mockReset();
  closeShiftScoped.mockReset().mockResolvedValue({ id: 'shift-1' });
});

describe('usePosShifts — confirm-time close guard', () => {
  it('refuses to confirm when a cart line arrives after the modal opened', async () => {
    const { result, rerender } = renderHook((p: UsePosShiftsParams) => usePosShifts(p), {
      initialProps: params(),
    });
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    expect(result.current.closeShiftExit.shouldRender).toBe(true);
    act(() => result.current.setClosingBalance('50000'));

    // A scan lands while the counted cash is being typed.
    rerender(params({ lines: [{ id: 'l-1' } as never] }));
    await act(async () => { await result.current.handleConfirmCloseShift(); });

    expect(closeShiftScoped).not.toHaveBeenCalled();
    expect(result.current.closeShiftError).toBe('pos-close-shift-cart-error');
    expect(result.current.activeShift).toBe(SHIFT);
    expect(result.current.closingShift).toBe(false);
  });

  it('refuses to confirm when a tab becomes outstanding after the modal opened', async () => {
    const hasOpenTabRef = { current: false };
    const { result } = renderHook(() => usePosShifts(params({ hasOpenTabRef })));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    expect(result.current.closeShiftExit.shouldRender).toBe(true);
    act(() => result.current.setClosingBalance('50000'));

    hasOpenTabRef.current = true;
    await act(async () => { await result.current.handleConfirmCloseShift(); });

    expect(closeShiftScoped).not.toHaveBeenCalled();
    expect(result.current.closeShiftError).toBe('pos-close-shift-open-tab-error');
    expect(result.current.activeShift).toBe(SHIFT);
  });

  it('still closes when cart and tabs stay clear through confirm', async () => {
    const hasOpenTabRef = { current: false };
    const { result } = renderHook(() => usePosShifts(params({ hasOpenTabRef })));
    await waitFor(() => expect(result.current.activeShift).toBe(SHIFT));
    act(() => result.current.handleCloseShiftClick());
    act(() => result.current.setClosingBalance('50000'));
    await act(async () => { await result.current.handleConfirmCloseShift(); });

    expect(closeShiftScoped).toHaveBeenCalledWith('tok', 'shift-1', 50000, null);
    expect(result.current.activeShift).toBeNull();
    expect(result.current.closedShiftSummary).not.toBeNull();
  });
});
