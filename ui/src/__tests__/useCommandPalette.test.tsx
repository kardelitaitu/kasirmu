//! useCommandPalette (round 127): the analytics dashboard's Ctrl+K palette.
//!
//! The hook owns open/closed, the query, the selection index, three window
//! listeners' worth of behaviour and the input focus. AnalyticsScreen.test.tsx
//! only ever CLICKS the palette, so the keyboard layer - the whole point of the
//! feature - had no case of its own.

import { describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { useCommandPalette } from '@/features/analytics/useCommandPalette';

function key(init: KeyboardEventInit) {
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  });
}

const ITEMS = ['alpha', 'beta', 'gamma'];

function mount() {
  const run = vi.fn();
  const view = renderHook(() => useCommandPalette<string>());
  view.result.current.filteredItemsRef.current = ITEMS;
  view.result.current.runItemRef.current = run;
  return { view, run };
}

describe('useCommandPalette', () => {
  it('toggles on Ctrl+K and on Cmd+K, clearing the query and the selection', () => {
    const { view } = mount();
    expect(view.result.current.paletteOpen).toBe(false);

    act(() => view.result.current.setPaletteQuery('alp'));
    act(() => view.result.current.setPaletteIndex(2));

    key({ key: 'k', ctrlKey: true });
    expect(view.result.current.paletteOpen).toBe(true);
    expect(view.result.current.paletteQuery).toBe('');
    expect(view.result.current.paletteIndex).toBe(0);

    key({ key: 'K', metaKey: true });
    expect(view.result.current.paletteOpen).toBe(false);
  });

  it('claims the chord so the browser does not run its own search', () => {
    mount();
    const event = new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, cancelable: true });
    act(() => { window.dispatchEvent(event); });
    expect(event.defaultPrevented).toBe(true);
  });

  it('ignores a bare k and other chords', () => {
    const { view } = mount();
    key({ key: 'k' });
    key({ key: 'j', ctrlKey: true });
    key({ key: 'K', altKey: true });
    expect(view.result.current.paletteOpen).toBe(false);
  });

  it('walks the list with the arrows and stops at both ends', () => {
    const { view } = mount();
    key({ key: 'k', ctrlKey: true });

    key({ key: 'ArrowDown' });
    expect(view.result.current.paletteIndex).toBe(1);
    key({ key: 'ArrowDown' });
    expect(view.result.current.paletteIndex).toBe(2);
    key({ key: 'ArrowDown' });
    expect(view.result.current.paletteIndex).toBe(2);

    key({ key: 'ArrowUp' });
    key({ key: 'ArrowUp' });
    key({ key: 'ArrowUp' });
    expect(view.result.current.paletteIndex).toBe(0);
  });

  it('runs the item under the cursor on Enter, and nothing when there is none', () => {
    const { view, run } = mount();
    key({ key: 'k', ctrlKey: true });
    key({ key: 'ArrowDown' });

    key({ key: 'Enter' });
    expect(run).toHaveBeenCalledWith('beta');

    act(() => { view.result.current.filteredItemsRef.current = []; });
    key({ key: 'Enter' });
    expect(run).toHaveBeenCalledTimes(1);
  });

  it('closes and clears on Escape, and stops listening afterwards', () => {
    const { view, run } = mount();
    key({ key: 'k', ctrlKey: true });
    act(() => view.result.current.setPaletteQuery('be'));

    key({ key: 'Escape' });
    expect(view.result.current.paletteOpen).toBe(false);
    expect(view.result.current.paletteQuery).toBe('');

    key({ key: 'ArrowDown' });
    expect(view.result.current.paletteIndex).toBe(0);
    key({ key: 'Enter' });
    expect(run).not.toHaveBeenCalled();
  });

  it('focuses the search input when the palette opens', () => {
    const { view } = mount();
    const input = document.createElement('input');
    document.body.appendChild(input);
    act(() => { view.result.current.paletteInputRef.current = input; });

    key({ key: 'k', ctrlKey: true });
    expect(document.activeElement).toBe(input);
    input.remove();
  });

  it('keeps the selection at the top when the query changes', () => {
    const { view } = mount();
    key({ key: 'k', ctrlKey: true });
    key({ key: 'ArrowDown' });
    expect(view.result.current.paletteIndex).toBe(1);

    act(() => view.result.current.setPaletteQuery('g'));
    expect(view.result.current.paletteIndex).toBe(0);
  });

  it('detaches the Ctrl+K listener on unmount', () => {
    const { view } = mount();
    view.unmount();
    key({ key: 'k', ctrlKey: true });
    expect(view.result.current.paletteOpen).toBe(false);
  });
});
