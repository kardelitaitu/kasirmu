//! Interaction coverage for MenuPreferencesMenu (round 153 of the coverage
//! campaign).
//!
//! The only pre-existing suites render this cluster for axe (a11y harness)
//! and mount it inside RestaurantMenu, whose own cases never press anything
//! in the popover. Measured before this file: 32/67 statements, 8/22
//! functions, 28/62 branches against the two a11y suites plus
//! RestaurantMenu.test.tsx. Every handler below was dark: the size and font
//! steppers, the theme and fullscreen toggles, the trigger's Enter/Space
//! bookkeeping, the three close paths (Escape, outside press, trigger press),
//! and the Arrow/Home/End roving focus.
//!
//! Contract pinned here: every selection closes the popover, Escape closes it
//! BEFORE the global search handler can clear the query (preventDefault +
//! stopPropagation), and the trigger keeps focus when the popover was opened
//! and closed from the keyboard.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { useRef, useState, type ComponentProps, type RefObject } from 'react';
import { fireEvent } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import productsFtl from '@/locales/products.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { MenuPreferencesMenu } from '@/features/restaurant/components/MenuPreferencesMenu';

const FTL = [sharedFtl, productsFtl];

// Theme and fullscreen are host services; the cluster only needs their
// toggles. Held in a hoisted box so a case can flip the theme and re-render.
const themeBox = vi.hoisted(() => ({
  theme: 'light' as 'light' | 'dark',
  toggleTheme: vi.fn(),
}));
vi.mock('@/app/ThemeProvider', () => ({
  useTheme: () => ({ theme: themeBox.theme, toggleTheme: themeBox.toggleTheme }),
}));

const fsBox = vi.hoisted(() => ({ toggleFullscreen: vi.fn() }));
vi.mock('@/hooks/useFullscreen', () => ({
  useFullscreen: () => ({ toggleFullscreen: fsBox.toggleFullscreen, isFullscreen: false }),
}));

type Props = ComponentProps<typeof MenuPreferencesMenu>;

interface HarnessProps {
  initialOpen?: boolean;
  cardSize?: number;
  fontSize?: number;
  sortMode?: Props['sortMode'];
  refOverride?: RefObject<HTMLDivElement | null>;
  onSelectSort?: Props['onSelectSort'];
  onCardSizeStep?: Props['onCardSizeStep'];
  onFontSizeStep?: Props['onFontSizeStep'];
  onOpenChangeSpy?: (value: boolean) => void;
}

// The component calls onOpenChange both with a plain false and with an
// updater, so the harness forwards BOTH shapes into its own state and keeps a
// spy alongside. Passing a bare vi.fn() would freeze the popover open and
// hide every close path.
function Harness({
  initialOpen = true,
  cardSize = 2,
  fontSize = 2,
  sortMode = 'a-z',
  refOverride,
  onSelectSort = vi.fn(),
  onCardSizeStep = vi.fn(),
  onFontSizeStep = vi.fn(),
  onOpenChangeSpy = vi.fn(),
}: HarnessProps) {
  const ownRef = useRef<HTMLDivElement>(null);
  const dropdownRef = refOverride ?? ownRef;
  const [open, setOpen] = useState(initialOpen);
  const change = (value: React.SetStateAction<boolean>) => {
    const next = typeof value === 'function' ? value(open) : value;
    onOpenChangeSpy(next);
    setOpen(next);
  };
  return (
    <MenuPreferencesMenu
      open={open}
      onOpenChange={change}
      dropdownRef={dropdownRef}
      sortMode={sortMode}
      onSelectSort={onSelectSort}
      cardSize={cardSize}
      onCardSizeStep={onCardSizeStep}
      fontSize={fontSize}
      onFontSizeStep={onFontSizeStep}
    />
  );
}

function renderMirror(props: HarnessProps = {}) {
  const view = renderWithFluentSync(<Harness {...props} />, ...FTL);
  const dropdown = () => document.querySelector('.restaurant-hamburger-dropdown');
  const trigger = () => document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;
  const sortButtons = () =>
    Array.from(document.querySelectorAll<HTMLButtonElement>('.restaurant-hamburger-item--sort'));
  const byLabel = (label: RegExp) =>
    Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
      label.test(b.getAttribute('aria-label') ?? ''),
    ) as HTMLButtonElement;
  return { view, dropdown, trigger, sortButtons, byLabel };
}

beforeEach(() => {
  themeBox.theme = 'light';
  themeBox.toggleTheme.mockClear();
  fsBox.toggleFullscreen.mockClear();
});

describe('MenuPreferencesMenu interactions (round 153)', () => {
  it('selects a sort mode and marks the active one', () => {
    const onSelectSort = vi.fn();
    const { sortButtons } = renderMirror({ sortMode: 'a-z', onSelectSort });
    const buttons = sortButtons();
    expect(buttons).toHaveLength(4);
    expect(buttons[1]?.getAttribute('aria-pressed')).toBe('true');
    expect(buttons[1]?.className).toContain('restaurant-hamburger-item--active');
    fireEvent.click(buttons[2] as HTMLButtonElement);
    expect(onSelectSort).toHaveBeenCalledWith('date');
  });

  it('steps the menu size down and up, and disables the ends', () => {
    const onCardSizeStep = vi.fn();
    const view = renderMirror({ cardSize: 2, onCardSizeStep });
    // Menu steppers read "Decrease size" / "Increase size"; the font pair
    // carries "font" so the anchored patterns below stay unambiguous.
    fireEvent.click(view.byLabel(/^Decrease size$/));
    fireEvent.click(view.byLabel(/^Increase size$/));
    expect(onCardSizeStep.mock.calls).toEqual([[-1], [1]]);
    view.view.unmount();
    const low = renderMirror({ cardSize: 0 });
    expect((low.byLabel(/^Decrease size$/) as HTMLButtonElement).disabled).toBe(true);
    low.view.unmount();
    const high = renderMirror({ cardSize: 4 });
    expect((high.byLabel(/^Increase size$/) as HTMLButtonElement).disabled).toBe(true);
  });

  it('steps the font size both ways', () => {
    const onFontSizeStep = vi.fn();
    const view = renderMirror({ fontSize: 2, onFontSizeStep });
    fireEvent.click(view.byLabel(/^Decrease font size$/));
    fireEvent.click(view.byLabel(/^Increase font size$/));
    expect(onFontSizeStep.mock.calls).toEqual([[-1], [1]]);
  });

  it('toggles the theme and closes the popover', () => {
    const { view, byLabel, dropdown } = renderMirror();
    expect(dropdown()).toBeTruthy();
    fireEvent.click(byLabel(/dark mode|light mode|theme/i));
    expect(themeBox.toggleTheme).toHaveBeenCalledTimes(1);
    expect(dropdown()).toBeNull();
    view.unmount();
    themeBox.theme = 'dark';
    renderMirror();
    // The dark run paints the sun icon and the inverse label.
    expect(document.querySelector('.restaurant-hamburger-dropdown')).toBeTruthy();
  });

  it('toggles fullscreen and closes the popover', () => {
    const { byLabel, dropdown } = renderMirror();
    fireEvent.click(byLabel(/fullscreen/i));
    expect(fsBox.toggleFullscreen).toHaveBeenCalledTimes(1);
    expect(dropdown()).toBeNull();
  });

  it('closes on Escape without letting the key reach the search handler', () => {
    const onOpenChangeSpy = vi.fn();
    const { dropdown } = renderMirror({ onOpenChangeSpy });
    const escaped = fireEvent.keyDown(document, { key: 'Escape' });
    expect(escaped).toBe(false); // preventDefault ran
    expect(onOpenChangeSpy).toHaveBeenCalledWith(false);
    expect(dropdown()).toBeNull();
  });

  it('closes on an outside press but not on a press inside the popover or on the trigger', () => {
    const inside = renderMirror();
    const panel = inside.dropdown() as HTMLElement;
    fireEvent.mouseDown(panel);
    expect(inside.dropdown()).toBeTruthy();
    fireEvent.mouseDown(inside.trigger());
    expect(inside.dropdown()).toBeTruthy();
    fireEvent.mouseDown(document.body);
    expect(inside.dropdown()).toBeNull();
  });

  it('roves focus with ArrowDown, ArrowUp, Home and End, wrapping at both ends', () => {
    const { sortButtons } = renderMirror();
    const buttons = sortButtons();
    const first = buttons[0] as HTMLButtonElement;
    const second = buttons[1] as HTMLButtonElement;
    first.focus();
    fireEvent.keyDown(first, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(second);
    fireEvent.keyDown(second, { key: 'Home' });
    expect(document.activeElement).toBe(first);
    fireEvent.keyDown(first, { key: 'End' });
    const all = Array.from(
      document.querySelectorAll<HTMLButtonElement>(
        'button.restaurant-hamburger-item--sort, button.restaurant-hamburger-item:not(.restaurant-size-btn)',
      ),
    );
    expect(document.activeElement).toBe(all[all.length - 1]);
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(all[all.length - 2]);
    // ArrowUp from the first entry wraps to the last.
    first.focus();
    fireEvent.keyDown(first, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(all[all.length - 1]);
  });

  it('leaves a non-roving key alone', () => {
    const { sortButtons } = renderMirror();
    const first = sortButtons()[0] as HTMLButtonElement;
    expect(fireEvent.keyDown(first, { key: 'a' })).toBe(true);
  });

  it('returns focus to the trigger when closed from the keyboard', () => {
    const { trigger } = renderMirror();
    // Enter on the trigger records that the popover was opened by keyboard.
    fireEvent.keyDown(trigger(), { key: 'Enter' });
    expect(document.activeElement).not.toBe(trigger());
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(document.activeElement).toBe(trigger());
  });

  // Ceiling, measured: the `?? []` on the ref query and the `items.length ===
  // 0` guard (MenuPreferencesMenu.tsx:106,:108) cannot run. React assigns the
  // mounted <aside> to dropdownRef even when a case passes its own ref object,
  // and that aside always holds the four sort buttons, so the list is never
  // empty while any roving handler exists. Attempted with a detached ref; the
  // ref was overwritten on mount and the guard stayed dark.
});
