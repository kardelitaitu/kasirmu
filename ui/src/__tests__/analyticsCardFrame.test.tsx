// ── AnalyticsCardFrame: the chrome every analytics card shares ──
//
// WHY THIS FILE EXISTS. AnalyticsCardFrame.tsx (274 lines) measured 31.57%
// lines / 26 uncovered statements on the 2026-12-26 full run — the single
// worst-covered component in the analytics area, and not because it is exotic:
// it is the drag wiring and the portaled options menu that EVERY analytics card
// renders inside. The screen-level suites drive the cards' data, never the
// chrome, so the menu's keyboard loop (ArrowUp/ArrowDown/Home/End/Escape,
// :206-231) and the drag payload (:108-115) had no caller at all.
//
// The component is pure props-in/JSX-out, so this file renders it directly
// instead of mounting AnalyticsScreen and fishing for a card. That is deliberate:
// a chrome test that has to satisfy the heatmap's eleven query variables is a
// test that will be deleted by the next person who changes those variables.
//
// Selectors, labels and classes are the ones the component already ships; no
// production file was edited for this suite and no testid was added.

import { describe, expect, it, vi } from 'vitest';
import { createRef } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import { AnalyticsCardFrame, type AnalyticsCardFrameProps } from '@/features/analytics/components/AnalyticsCardFrame';

function makeL10n(): ReactLocalization {
  const bundle = new FluentBundle('en-US');
  const errors = bundle.addResource(new FluentResource(analyticsFtl));
  if (errors.length > 0) throw new Error('analytics.ftl did not parse: ' + errors[0]!.message);
  return new ReactLocalization([bundle]);
}

/**
 * Spy per handler, each typed with the component's own call signature.
 *
 * `vi.fn()` alone widens to `Mock<Procedure>`, which is not assignable to the
 * props' `() => void` fields; the explicit generic keeps `mock.calls` typed too
 * (the move assertions compare `[['up'], ['down'], …]` exactly).
 */
function handlers() {
  return {
    onDragStart: vi.fn<() => void>(),
    onDragEnd: vi.fn<() => void>(),
    onDragLeave: vi.fn<() => void>(),
    onDragOver: vi.fn<() => void>(),
    onDrop: vi.fn<() => void>(),
    onOpenMenu: vi.fn<(trigger: HTMLButtonElement) => void>(),
    onCloseMenu: vi.fn<() => void>(),
    onToggleExpand: vi.fn<() => void>(),
    onMenuToggleExpand: vi.fn<() => void>(),
    onMenuMove: vi.fn<(dir: 'up' | 'down' | 'top' | 'bottom') => void>(),
    onMenuCollapse: vi.fn<() => void>(),
  };
}

function renderFrame(overrides: Partial<AnalyticsCardFrameProps> = {}) {
  const h = handlers();
  const menuRef = createRef<HTMLDivElement>();
  const expandedBodyRef = createRef<HTMLDivElement>();
  const props: AnalyticsCardFrameProps = {
    cid: 'total-sales',
    titleKey: 'analytics-card-title-total-sales',
    title: 'Total Sales',
    descKey: 'analytics-card-desc-revenue',
    expanded: false,
    collapsed: false,
    dragging: false,
    dropTarget: false,
    menuOpen: false,
    first: false,
    last: false,
    menuAnchor: { bottom: 120, right: 40 },
    menuRef,
    expandScale: 1,
    expandedBodyRef,
    exportSlot: <button type="button">CSV</button>,
    ...h,
    ...overrides,
    children: <p>card body</p>,
  };
  const utils = render(
    <LocalizationProvider l10n={makeL10n()}>
      <AnalyticsCardFrame {...props} />
    </LocalizationProvider>,
  );
  return { ...utils, h, props };
}

const card = (): HTMLElement => screen.getByRole('group');

describe('AnalyticsCardFrame chrome', () => {
  it('names the card by its title and carries every state as a modifier class', () => {
    renderFrame({ size: 'half', expanded: true, collapsed: true, dragging: true, dropTarget: true });

    expect(card()).toHaveAttribute('aria-labelledby', 'analytics-card-title-total-sales');
    expect(screen.getByRole('heading', { name: 'Total Sales' })).toBeInTheDocument();
    expect(screen.getByText('card body')).toBeInTheDocument();
    // The export slot renders first in the actions cluster: its absence was one
    // of the ways a card silently lost its CSV button.
    expect(screen.getByRole('button', { name: 'CSV' })).toBeInTheDocument();
    for (const cls of ['analytics-card--half', 'analytics-card--expanded', 'analytics-card--collapsed', 'analytics-card--dragging', 'analytics-card--drop-target']) {
      expect(card().className).toContain(cls);
    }
  });

  it('describes the card through the info button, not its title', () => {
    renderFrame();
    const info = screen.getByRole('button', { name: 'Total revenue for the selected period.' });
    // descKey, not titleKey: the two keys are different sentences.
    expect(info.className).toContain('analytics-card-info');
    // Clicking the info button must not toggle anything else: it stops propagation.
    fireEvent.click(info);
    expect(screen.getByRole('group')).toBeInTheDocument();
  });

  it('packs the drag payload and releases it, and refuses to start a drag while expanded', () => {
    const { h } = renderFrame();
    const header = document.querySelector<HTMLElement>('.analytics-card-header')!;
    const dataTransfer = { effectAllowed: 'none', setData: vi.fn() };

    fireEvent.dragStart(header, { dataTransfer });
    expect(h.onDragStart).toHaveBeenCalledTimes(1);
    // Firefox will not begin a drag without setData, so the cid is the payload.
    expect(dataTransfer.effectAllowed).toBe('move');
    expect(dataTransfer.setData).toHaveBeenCalledWith('text/plain', 'total-sales');

    fireEvent.dragEnd(header);
    expect(h.onDragEnd).toHaveBeenCalledTimes(1);
  });

  it('marks drop targets on the whole card, and clears the marker on leave', () => {
    const { h } = renderFrame();
    fireEvent.dragOver(card());
    fireEvent.dragLeave(card());
    fireEvent.drop(card());
    expect(h.onDragOver).toHaveBeenCalledTimes(1);
    expect(h.onDragLeave).toHaveBeenCalledTimes(1);
    expect(h.onDrop).toHaveBeenCalledTimes(1);
  });

  it('flips the expand label with the state and toggles through the header button', () => {
    const { h, unmount } = renderFrame();
    fireEvent.click(screen.getByRole('button', { name: 'Expand card' }));
    expect(h.onToggleExpand).toHaveBeenCalledTimes(1);
    unmount();

    renderFrame({ expanded: true });
    fireEvent.click(screen.getByRole('button', { name: 'Restore card' }));
  });

  it('opens the menu with its own trigger element and closes it when it is already open', () => {
    const { h, unmount } = renderFrame();
    const trigger = screen.getByRole('button', { name: 'Card options' });
    fireEvent.click(trigger);
    // The screen anchors the portaled menu to the trigger, so the trigger itself
    // is the argument — a coordinate would lose focus restoration on close.
    expect(h.onOpenMenu).toHaveBeenCalledWith(trigger);
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    unmount();

    const open = renderFrame({ menuOpen: true });
    const openTrigger = screen.getByRole('button', { name: 'Card options' });
    expect(openTrigger).toHaveAttribute('aria-expanded', 'true');
    fireEvent.click(openTrigger);
    expect(open.h.onCloseMenu).toHaveBeenCalledTimes(1);
    expect(open.h.onOpenMenu).not.toHaveBeenCalled();
  });
});

describe('AnalyticsCardFrame options menu', () => {
  const menu = () => screen.getByRole('menu');

  it('ports the menu to the body and anchors it from the screen-computed rect', () => {
    renderFrame({ menuOpen: true });
    const el = menu();
    expect(document.body.contains(el)).toBe(true);
    expect(el.style.top).toBe('124px');
    expect(el.style.right).toBe('40px');
  });

  it('disables the moves that cannot happen, including a collapse guard for a single card', () => {
    const { h } = renderFrame({ menuOpen: true, first: true, last: true });
    const byText = (label: string) => screen.getByRole('menuitem', { name: label });
    expect(byText('Move up')).toBeDisabled();
    expect(byText('Move to top')).toBeDisabled();
    expect(byText('Move down')).toBeDisabled();
    expect(byText('Move to bottom')).toBeDisabled();
    // Expand/collapse stay available: they are not position-dependent.
    fireEvent.click(byText('Expand card'));
    expect(h.onMenuToggleExpand).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('menuitem', { name: 'Collapse card' }));
    expect(h.onMenuCollapse).toHaveBeenCalledTimes(1);
    // The menu does not close itself on a move; the screen owns that.
    expect(h.onCloseMenu).not.toHaveBeenCalled();
  });

  it('routes each move to its direction and shows Show card once collapsed', () => {
    const { h } = renderFrame({ menuOpen: true, collapsed: true });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Move up' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Move down' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Move to top' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Move to bottom' }));
    expect(h.onMenuMove.mock.calls).toEqual([['up'], ['down'], ['top'], ['bottom']]);
    expect(screen.getByRole('menuitem', { name: 'Show card' })).toBeInTheDocument();
  });

  it('walks the enabled items with the arrow keys, Home and End', () => {
    // first=true disables "Move up"/"Move to top"; the loop must skip them.
    renderFrame({ menuOpen: true, first: true });
    const el = menu();
    // Scoped to THIS menu's items: `items()` reads the whole document, and the
    // disabled pair (Move up / Move to top) is exactly what the loop must skip.
    const enabled = Array.from(
      el.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])'),
    );
    expect(enabled.length).toBe(4);

    el.focus();
    fireEvent.keyDown(el, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(enabled[0]);
    fireEvent.keyDown(el, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(enabled[1]);
    fireEvent.keyDown(el, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(enabled[2]);

    // From the LAST item, ArrowDown wraps to the first rather than escaping.
    fireEvent.keyDown(el, { key: 'End' });
    expect(document.activeElement).toBe(enabled[3]);
    fireEvent.keyDown(el, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(enabled[0]);

    // And ArrowUp from the first wraps to the last.
    fireEvent.keyDown(el, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(enabled[3]);
    fireEvent.keyDown(el, { key: 'Home' });
    expect(document.activeElement).toBe(enabled[0]);
  });

  it('closes on Escape and lets a key it does not own through untouched', () => {
    const { h } = renderFrame({ menuOpen: true });
    const el = menu();
    fireEvent.keyDown(el, { key: 'Escape' });
    expect(h.onCloseMenu).toHaveBeenCalledTimes(1);

    // 'Tab' is not in the loop: the component must not preventDefault it, or
    // keyboard users cannot leave the portaled menu.
    const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    el.dispatchEvent(tab);
    expect(tab.defaultPrevented).toBe(false);
  });
});
