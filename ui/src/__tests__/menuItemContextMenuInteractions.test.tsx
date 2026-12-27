//! Interaction coverage for MenuItemContextMenu (round 153 of the coverage
//! campaign).
//!
//! The only suites that mount this popup render it for axe and for the
//! Escape-guard source scan; RestaurantMenu.test.tsx proves where it opens and
//! how focus walks into it, but no case ever PRESSED anything. Measured before
//! this file: 23/70 statements, 5/17 functions, 29/58 branches. Every action
//! body was dark: pin/unpin, mark unavailable/available, the swatch set and
//! the clear swatch (including both identity-preserving early returns), the
//! keyboard roving, click-outside, Escape, the keyboard-open focus, and the
//! viewport clamp.
//!
//! Contract pinned here: both toggles mutate a SET (delete on the second
//! press), re-picking the current colour or clearing an absent one returns the
//! PREVIOUS state object untouched, Escape stops immediate propagation so the
//! global type-to-search handler cannot also fire, and Escape/outside-press
//! dismiss through onClose while a press inside does not.

import { describe, it, expect, vi } from 'vitest';
import { type ComponentProps, type SetStateAction } from 'react';
import { fireEvent, act } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import productsFtl from '@/locales/products.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { MenuItemContextMenu } from '@/features/restaurant/components/MenuItemContextMenu';

const FTL = [sharedFtl, productsFtl];

type Props = ComponentProps<typeof MenuItemContextMenu>;
type Menu = Props['menu'];

function makeMenu(overrides: Partial<Menu> = {}): Menu {
  return {
    sku: 'SKU-1',
    x: 100,
    y: 100,
    isPinned: false,
    isUnavailable: false,
    sourceInStock: true,
    currentColor: undefined,
    fromKeyboard: false,
    ...overrides,
  };
}

function renderMenu(menu: Menu = makeMenu(), overrides: Partial<Props> = {}) {
  const setPinned = vi.fn();
  const setUnavailable = vi.fn();
  const setColors = vi.fn();
  const onClose = vi.fn();
  const view = renderWithFluentSync(
    <MenuItemContextMenu
      menu={menu}
      setPinned={setPinned}
      setUnavailable={setUnavailable}
      setColors={setColors}
      onClose={onClose}
      {...overrides}
    />,
    ...FTL,
  );
  const panel = () => document.querySelector('.restaurant-context-menu') as HTMLElement;
  const actions = () =>
    Array.from(document.querySelectorAll<HTMLButtonElement>('.restaurant-context-item'));
  // jsdom normalises `background: #10b981` to rgb(), so the palette is
  // addressed by ORDER (COLOR_PALETTE: emerald, red, orange, amber, green,
  // cyan, blue, violet, fuchsia, pink) rather than by its inline hex.
  const swatches = () =>
    Array.from(document.querySelectorAll<HTMLButtonElement>('.restaurant-context-swatch'));
  const swatch = (index: number) => swatches()[index];
  return { view, setPinned, setUnavailable, setColors, onClose, panel, actions, swatches, swatch };
}

function feed<T>(updater: SetStateAction<T>, previous: T): T {
  return typeof updater === 'function' ? (updater as (p: T) => T)(previous) : updater;
}

describe('MenuItemContextMenu interactions (round 153)', () => {
  it('pins an unpinned item and unpins a pinned one', () => {
    const plain = renderMenu(makeMenu());
    fireEvent.click(plain.actions()[0] as HTMLButtonElement);
    expect(plain.onClose).toHaveBeenCalledTimes(1);
    const added = feed(plain.setPinned.mock.calls[0]?.[0] as SetStateAction<Set<string>>, new Set<string>());
    expect(Array.from(added)).toEqual(['SKU-1']);
    plain.view.unmount();

    const pinned = renderMenu(makeMenu({ isPinned: true }));
    expect(pinned.actions()[0]?.textContent).toContain('Unpin');
    fireEvent.click(pinned.actions()[0] as HTMLButtonElement);
    const removed = feed(
      pinned.setPinned.mock.calls[0]?.[0] as SetStateAction<Set<string>>,
      new Set<string>(['SKU-1', 'SKU-2']),
    );
    expect(Array.from(removed)).toEqual(['SKU-2']);
  });

  it('marks an item unavailable and back, and hides the action for source-empty items', () => {
    const available = renderMenu(makeMenu());
    fireEvent.click(available.actions()[1] as HTMLButtonElement);
    const marked = feed(
      available.setUnavailable.mock.calls[0]?.[0] as SetStateAction<Set<string>>,
      new Set<string>(),
    );
    expect(Array.from(marked)).toEqual(['SKU-1']);
    available.view.unmount();

    const unavailable = renderMenu(makeMenu({ isUnavailable: true }));
    expect(unavailable.actions()[1]?.textContent).toContain('available');
    fireEvent.click(unavailable.actions()[1] as HTMLButtonElement);
    const restored = feed(
      unavailable.setUnavailable.mock.calls[0]?.[0] as SetStateAction<Set<string>>,
      new Set<string>(['SKU-1']),
    );
    expect(restored.size).toBe(0);
    unavailable.view.unmount();

    const empty = renderMenu(makeMenu({ sourceInStock: false }));
    expect(empty.actions()).toHaveLength(1);
  });

  it('sets a colour, and re-picking the current colour keeps the previous map', () => {
    const first = renderMenu(makeMenu());
    const emerald = first.swatch(0);
    expect(emerald).toBeTruthy();
    fireEvent.click(emerald as HTMLButtonElement);
    expect(first.onClose).toHaveBeenCalledTimes(1);
    const stored = feed(
      first.setColors.mock.calls[0]?.[0] as SetStateAction<Record<string, string>>,
      {},
    );
    expect(stored).toEqual({ 'SKU-1': '#10b981' });
    first.view.unmount();

    const again = renderMenu(makeMenu({ currentColor: '#10b981' }));
    const previous = { 'SKU-1': '#10b981' };
    fireEvent.click(again.swatch(0) as HTMLButtonElement);
    const unchanged = feed(
      again.setColors.mock.calls[0]?.[0] as SetStateAction<Record<string, string>>,
      previous,
    );
    expect(unchanged).toBe(previous);
  });

  it('clears the colour only when one is set, and leaves an absent key alone', () => {
    const unset = renderMenu(makeMenu());
    expect(document.querySelector('.restaurant-context-swatch--clear')).toBeNull();
    unset.view.unmount();

    const set = renderMenu(makeMenu({ currentColor: '#ef4444' }));
    const clear = document.querySelector('.restaurant-context-swatch--clear') as HTMLButtonElement;
    expect(clear).toBeTruthy();
    fireEvent.click(clear);
    expect(set.onClose).toHaveBeenCalledTimes(1);
    const emptied = feed(
      set.setColors.mock.calls[0]?.[0] as SetStateAction<Record<string, string>>,
      { 'SKU-1': '#ef4444', 'SKU-2': '#3b82f6' },
    );
    expect(emptied).toEqual({ 'SKU-2': '#3b82f6' });
    set.view.unmount();

    const absent = renderMenu(makeMenu({ currentColor: '#22c55e' }));
    const previous = { 'SKU-9': '#22c55e' };
    fireEvent.click(document.querySelector('.restaurant-context-swatch--clear') as HTMLButtonElement);
    const untouched = feed(
      absent.setColors.mock.calls[0]?.[0] as SetStateAction<Record<string, string>>,
      previous,
    );
    expect(untouched).toBe(previous);
  });

  it('dismisses on Escape and stops the key from reaching other handlers', () => {
    const { onClose } = renderMenu();
    const event = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true });
    const stopSpy = vi.spyOn(event, 'stopImmediatePropagation');
    act(() => {
      document.dispatchEvent(event);
    });
    expect(stopSpy).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('dismisses on an outside press but not on a press inside the popup', () => {
    const { onClose, panel } = renderMenu();
    fireEvent.mouseDown(panel());
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.mouseDown(document.body);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('moves focus to the first action when the menu was opened from the keyboard', () => {
    const { actions } = renderMenu(makeMenu({ fromKeyboard: true }));
    expect(document.activeElement).toBe(actions()[0]);
  });

  it('roves focus across actions and swatches, wrapping in both directions', () => {
    const { panel } = renderMenu();
    const all = Array.from(
      document.querySelectorAll<HTMLElement>('.restaurant-context-item, .restaurant-context-colors button'),
    );
    expect(all.length).toBeGreaterThan(3);
    all[0]?.focus();
    fireEvent.keyDown(panel(), { key: 'ArrowDown' });
    expect(document.activeElement).toBe(all[1]);
    // ArrowDown from the last swatch wraps to the first action.
    all[all.length - 1]?.focus();
    fireEvent.keyDown(panel(), { key: 'ArrowDown' });
    expect(document.activeElement).toBe(all[0]);
    // ArrowUp with nothing focused lands on the last entry.
    (document.activeElement as HTMLElement).blur();
    fireEvent.keyDown(panel(), { key: 'ArrowUp' });
    expect(document.activeElement).toBe(all[all.length - 1]);
    fireEvent.keyDown(panel(), { key: 'ArrowUp' });
    expect(document.activeElement).toBe(all[all.length - 2]);
    // A non-roving key is left alone.
    expect(fireEvent.keyDown(panel(), { key: 'a' })).toBe(true);
  });

  it('clamps itself inside the viewport', () => {
    const inside = renderMenu(makeMenu({ x: 2000, y: 2000 }));
    const clamped = inside.panel().style;
    expect(Number.parseInt(clamped.left, 10)).toBeLessThanOrEqual(1020);
    expect(Number.parseInt(clamped.top, 10)).toBeLessThanOrEqual(764);
    expect(Number.parseInt(clamped.left, 10)).toBeGreaterThan(4);
    inside.view.unmount();

    const corner = renderMenu(makeMenu({ x: -50, y: -50 }));
    expect(corner.panel().style.left).toBe('4px');
    expect(corner.panel().style.top).toBe('4px');
  });

  it('keeps the requested position when it already fits', () => {
    const { panel } = renderMenu(makeMenu({ x: 120, y: 90 }));
    expect(panel().style.left).toBe('120px');
    expect(panel().style.top).toBe('90px');
  });
});

// Ceiling, measured: the `return;` inside `if (items.length === 0)` at
// MenuItemContextMenu.tsx:94 cannot run. The popup it queries always holds at
// least the pin action and the ten swatches, so the list is never empty while
// any keydown can reach the handler (the same shape as the preferences
// cluster's twin guard).
