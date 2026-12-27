import { describe, expect, it, vi, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { msUntilNextStoreDay, useStoreDay } from '@/hooks/useStoreDay';

const HOUR = 3_600_000;
const DAY = 86_400_000;

afterEach(() => {
  vi.useRealTimers();
});

describe('msUntilNextStoreDay', () => {
  it('measures to the store midnight, not the device midnight', () => {
    // 16:59:50Z is 23:59:50 in a +07:00 store: ten seconds to its day boundary,
    // seven hours before UTC's.
    const at = Date.parse('2026-07-07T16:59:50Z');
    expect(msUntilNextStoreDay('+07:00', at)).toBe(10_000);
    expect(msUntilNextStoreDay('UTC', at)).toBe(7 * HOUR + 10_000);
  });

  it('is a whole day when the instant IS a store midnight', () => {
    const at = Date.parse('2026-07-08T00:00:00Z');
    expect(msUntilNextStoreDay('UTC', at)).toBe(DAY);
  });

  it('treats an unknown zone as the schema default (UTC), never the host', () => {
    const at = Date.parse('2026-07-07T18:00:00Z');
    expect(msUntilNextStoreDay(null, at)).toBe(6 * HOUR);
    expect(msUntilNextStoreDay(undefined, at)).toBe(6 * HOUR);
  });
});

describe('useStoreDay', () => {
  it('reports a new day once the store crosses midnight', () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-07-07T23:59:50Z'));
    const { result } = renderHook(() => useStoreDay('UTC'));
    expect(result.current).toBe('2026-07-07');

    act(() => {
      vi.advanceTimersByTime(20_000);
    });

    expect(result.current).toBe('2026-07-08');
  });

  it('rechecks on focus, which is what saves a throttled background timer', () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-07-07T23:00:00Z'));
    const { result } = renderHook(() => useStoreDay('UTC'));
    expect(result.current).toBe('2026-07-07');

    // The tab was backgrounded: the clock moved but the timer never fired.
    vi.setSystemTime(new Date('2026-07-08T01:00:00Z'));
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });

    expect(result.current).toBe('2026-07-08');
  });
});
// ── Round 109: the visibility recheck ──
//
// The hook re-arms on focus (already pinned) AND on visibilitychange, which is the
// arm that saves a backgrounded tab whose timers were throttled. Neither the
// visible nor the hidden side of that listener had ever run.
describe('useStoreDay visibility recheck', () => {
  function setVisibility(state: 'visible' | 'hidden') {
    Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
  }

  afterEach(() => {
    // Leave the document in the state every other suite expects.
    setVisibility('visible');
  });

  it('rechecks when the tab becomes visible again', () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-07-07T22:00:00Z'));
    const { result } = renderHook(() => useStoreDay('UTC'));
    expect(result.current).toBe('2026-07-07');

    // The laptop slept through midnight: the timer never fired.
    vi.setSystemTime(new Date('2026-07-08T09:00:00Z'));
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    expect(result.current).toBe('2026-07-08');
  });

  it('ignores the event while the tab is hidden', () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-07-07T22:00:00Z'));
    const { result } = renderHook(() => useStoreDay('UTC'));

    vi.setSystemTime(new Date('2026-07-08T09:00:00Z'));
    setVisibility('hidden');
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    // A hidden tab re-rendering on every visibility ping would be wasted work;
    // the visible leg above is what repaints.
    expect(result.current).toBe('2026-07-07');
  });
});