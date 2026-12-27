//! Row-flash state for Settings -> Data Management (round 124).
//!
//! The hook was only ever reached through the DataManagementScreen suites,
//! where a flash is a side effect of a write; triggerFlash's own re-trigger
//! path, the 1400 ms expiry and the unmount cleanup were never asserted.

import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useFlashRows } from '@/features/settings/hooks/useFlashRows';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('useFlashRows', () => {
  it('starts with nothing flashed', () => {
    const { result } = renderHook(() => useFlashRows());
    expect(result.current.flashRows.size).toBe(0);
  });

  it('flashes a key and clears it after 1400 ms', () => {
    const { result } = renderHook(() => useFlashRows());
    act(() => {
      result.current.triggerFlash('sales');
    });
    expect(result.current.flashRows.get('sales')).toBe('updated');

    act(() => {
      vi.advanceTimersByTime(1_399);
    });
    expect(result.current.flashRows.has('sales')).toBe(true);

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current.flashRows.has('sales')).toBe(false);
  });

  it('restarts the window when the same key flashes again', () => {
    const { result } = renderHook(() => useFlashRows());
    act(() => {
      result.current.triggerFlash('sales');
    });
    act(() => {
      vi.advanceTimersByTime(1_000);
    });
    act(() => {
      result.current.triggerFlash('sales');
    });

    // 500 ms after the second trigger the FIRST timer would have fired.
    act(() => {
      vi.advanceTimersByTime(500);
    });
    expect(result.current.flashRows.has('sales')).toBe(true);

    act(() => {
      vi.advanceTimersByTime(900);
    });
    expect(result.current.flashRows.has('sales')).toBe(false);
  });

  it('keeps two keys on independent timers', () => {
    const { result } = renderHook(() => useFlashRows());
    act(() => {
      result.current.triggerFlash('sales');
    });
    act(() => {
      vi.advanceTimersByTime(700);
    });
    act(() => {
      result.current.triggerFlash('products');
    });

    act(() => {
      vi.advanceTimersByTime(700);
    });
    expect(result.current.flashRows.has('sales')).toBe(false);
    expect(result.current.flashRows.has('products')).toBe(true);
  });

  it('cancels every pending timer on unmount', () => {
    const clearSpy = vi.spyOn(globalThis, 'clearTimeout');
    const { result, unmount } = renderHook(() => useFlashRows());
    act(() => {
      result.current.triggerFlash('sales');
      result.current.triggerFlash('products');
    });
    unmount();
    expect(clearSpy).toHaveBeenCalledTimes(2);

    // Nothing is left armed: the clock passing the window must not throw.
    act(() => {
      vi.advanceTimersByTime(2_000);
    });
  });
});
