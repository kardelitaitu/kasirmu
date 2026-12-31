//! The analytics dashboard's card layout hook.
//!
//! The screen suite drives the dashboard end to end, so the layout hook was
//! only ever reached through one drag and one reset. Its own contract is
//! storage-shaped: a saved order that must merge NEW cards at the end, a
//! corrupt or unreadable store that must fall back silently, a write that must
//! not lose the in-memory order when storage refuses, and four move directions
//! whose edge cases must be no-ops. Those are exercised here directly, with
//! the real localStorage and no screen mounted.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { useCardLayout } from '@/features/analytics/useCardLayout';
import type { AnalyticsCard } from '@/features/analytics/AnalyticsScreen';
import type { WorkspaceView } from '@/features/analytics/utils/dateRangePresets';

const STORAGE_PREFIX = 'oz-analytics-card-order-';

// Dual-shape storage spy (see topologyExport.test.ts): test-setup.ts
// installs a plain-object memory store whose methods are own properties,
// so a Storage.prototype spy is never called there; on a real jsdom
// Storage instance an own-property spy is silently ignored instead.
// Spy both shapes and count refusals in the implementation itself.
function spyStorage<M extends 'getItem' | 'setItem' | 'removeItem'>(
  method: M,
  impl: Storage[M],
) {
  let calls = 0;
  const counting = ((...args: unknown[]) => {
    calls += 1;
    return (impl as (...a: unknown[]) => unknown)(...args);
  }) as Storage[M];
  const protoSpy =
    typeof Storage !== 'undefined' && localStorage instanceof Storage
      ? vi.spyOn(Storage.prototype, method).mockImplementation(counting as never)
      : null;
  const instanceSpy = vi.spyOn(localStorage, method).mockImplementation(counting as never);
  return {
    get calls() { return calls; },
    mockRestore: () => {
      instanceSpy.mockRestore();
      protoSpy?.mockRestore();
    },
  };
}


function card(key: string): AnalyticsCard {
  return {
    key,
    workspace: null,
    titleKey: `title-${key}`,
    title: key,
    descKey: `desc-${key}`,
  };
}

const CARDS = [card('a'), card('b'), card('c')];
const cardId = (c: AnalyticsCard) => c.key;

function renderLayout(workspaceView: WorkspaceView = 'retail') {
  const showToast = vi.fn();
  const view = renderHook(() =>
    useCardLayout(workspaceView, cardId, CARDS, showToast, 'Layout saved', 'Layout reset'),
  );
  return { ...view, showToast };
}

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useCardLayout', () => {
  it('starts from the default order and reports it as default', () => {
    const { result } = renderLayout();

    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
    expect(result.current.defaultOrder).toEqual(['a', 'b', 'c']);
    expect(result.current.isDefaultOrder).toBe(true);
  });

  it('restores a saved order and appends cards added since it was written', () => {
    // 'b' was added after this order was saved: it must land at the END, not
    // at its default index, or a new card would shove the operator's layout.
    localStorage.setItem(`${STORAGE_PREFIX}retail`, JSON.stringify(['c', 'a']));
    const { result } = renderLayout();

    expect(result.current.cardOrder).toEqual(['c', 'a', 'b']);
    expect(result.current.isDefaultOrder).toBe(false);
  });

  it('drops saved ids that no longer exist and keeps the known ones in order', () => {
    localStorage.setItem(`${STORAGE_PREFIX}retail`, JSON.stringify(['ghost', 'b']));
    const { result } = renderLayout();

    expect(result.current.cardOrder).toEqual(['b', 'a', 'c']);
  });

  it('falls back to the default order when the stored value is not JSON', () => {
    localStorage.setItem(`${STORAGE_PREFIX}retail`, '{ not json');
    const { result } = renderLayout();

    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
  });

  it('falls back to the default order when storage itself throws', () => {
    const getItem = spyStorage('getItem', () => {
      throw new Error('storage denied');
    });
    const { result } = renderLayout();

    expect(getItem.calls).toBeGreaterThanOrEqual(1);
    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
  });

  it('keeps the in-memory order when the write is refused', () => {
    const setItem = spyStorage('setItem', () => {
      throw new Error('quota exceeded');
    });
    try {
      const { result, showToast } = renderLayout();

      act(() => { result.current.reorderCard('c', 'a'); });

      // A private-mode WebView throws on write; the drag must still reorder
      // the screen for this session rather than snapping back.
      expect(result.current.cardOrder).toEqual(['c', 'a', 'b']);
      expect(showToast).toHaveBeenCalledWith('Layout saved');
      expect(setItem.calls).toBeGreaterThanOrEqual(1);
    } finally {
      setItem.mockRestore();
    }
  });

  it('persists a reorder and confirms it', () => {
    const { result, showToast } = renderLayout();

    act(() => { result.current.reorderCard('c', 'a'); });

    expect(result.current.cardOrder).toEqual(['c', 'a', 'b']);
    expect(JSON.parse(localStorage.getItem(`${STORAGE_PREFIX}retail`)!)).toEqual(['c', 'a', 'b']);
    expect(showToast).toHaveBeenCalledWith('Layout saved');
  });

  it('ignores a reorder onto itself or of an unknown id', () => {
    const { result, showToast } = renderLayout();

    act(() => { result.current.reorderCard('a', 'a'); });
    act(() => { result.current.reorderCard('ghost', 'b'); });
    act(() => { result.current.reorderCard('a', 'ghost'); });

    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
    expect(showToast).not.toHaveBeenCalled();
  });

  it('moves a card one step in each direction', () => {
    const { result, showToast } = renderLayout();

    act(() => { result.current.moveCard('b', 'up'); });
    expect(result.current.cardOrder).toEqual(['b', 'a', 'c']);

    act(() => { result.current.moveCard('b', 'down'); });
    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);

    act(() => { result.current.moveCard('c', 'top'); });
    expect(result.current.cardOrder).toEqual(['c', 'a', 'b']);

    act(() => { result.current.moveCard('c', 'bottom'); });
    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
    expect(showToast).toHaveBeenCalledTimes(4);
  });

  it('refuses to move past either end', () => {
    const { result, showToast } = renderLayout();

    act(() => { result.current.moveCard('a', 'up'); });
    act(() => { result.current.moveCard('a', 'top'); });
    act(() => { result.current.moveCard('c', 'down'); });
    act(() => { result.current.moveCard('c', 'bottom'); });
    act(() => { result.current.moveCard('ghost', 'up'); });

    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
    expect(showToast).not.toHaveBeenCalled();
  });

  it('toggles a card collapsed and back without persisting it', () => {
    const { result } = renderLayout();
    expect(result.current.collapsedCards.size).toBe(0);

    act(() => { result.current.toggleCardCollapsed('b'); });
    expect(result.current.collapsedCards.has('b')).toBe(true);

    act(() => { result.current.toggleCardCollapsed('b'); });
    expect(result.current.collapsedCards.has('b')).toBe(false);
    // Collapse is a view state, not part of the persisted order.
    expect(localStorage.getItem(`${STORAGE_PREFIX}retail`)).toBeNull();
  });

  it('resets to the default order, clears the stored value and confirms', () => {
    const { result, showToast } = renderLayout();
    act(() => { result.current.reorderCard('c', 'a'); });
    expect(localStorage.getItem(`${STORAGE_PREFIX}retail`)).not.toBeNull();

    act(() => { result.current.resetLayout(); });

    expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
    expect(result.current.isDefaultOrder).toBe(true);
    expect(localStorage.getItem(`${STORAGE_PREFIX}retail`)).toBeNull();
    expect(showToast).toHaveBeenLastCalledWith('Layout reset');
  });

  it('still resets when removing the stored value is refused', () => {
    const { result } = renderLayout();
    const removeItem = spyStorage('removeItem', () => {
      throw new Error('storage denied');
    });
    try {
      act(() => { result.current.reorderCard('c', 'a'); });
      act(() => { result.current.resetLayout(); });
      // Prove the refusal actually ran, not just that reset survived it.
      expect(removeItem.calls).toBeGreaterThanOrEqual(1);
      expect(result.current.cardOrder).toEqual(['a', 'b', 'c']);
    } finally {
      removeItem.mockRestore();
    }
  });

  it('keeps one order per workspace view', () => {
    localStorage.setItem(`${STORAGE_PREFIX}restaurant`, JSON.stringify(['c', 'b', 'a']));
    const retail = renderLayout('retail');
    expect(retail.result.current.cardOrder).toEqual(['a', 'b', 'c']);

    retail.rerender();
    const restaurant = renderLayout('restaurant');
    expect(restaurant.result.current.cardOrder).toEqual(['c', 'b', 'a']);
  });
});
