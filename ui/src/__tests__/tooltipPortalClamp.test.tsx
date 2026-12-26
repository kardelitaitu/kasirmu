// ── Tooltip — portal placement and viewport clamping ───────────────
//
// The companion suite (Tooltip.test.tsx) covers the non-portal contract:
// show/hide timing, blur handling, aria state, CSS pointer-events. It never
// enables `portal`, so the whole portal branch was dark: the trigger rect
// captured on show, the fixed-position custom properties, and the
// useLayoutEffect that clamps the bubble inside the viewport for each of the
// four positions and three horizontal alignments.
//
// jsdom lays nothing out, so BOTH rects (trigger and bubble) are stubbed on
// HTMLElement.prototype and keyed by class. window.innerWidth/innerHeight are
// pinned so the clamp math is deterministic.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act } from 'react';
import { render, fireEvent, screen } from '@testing-library/react';
import Tooltip from '@/app/Tooltip';

const box = vi.hoisted(() => ({
  trigger: { left: 0, top: 0, width: 0, height: 0 },
}));

function rect(left: number, top: number, width: number, height: number): DOMRect {
  return {
    x: left,
    y: top,
    left,
    top,
    width,
    height,
    right: left + width,
    bottom: top + height,
    toJSON: () => ({}),
  } as DOMRect;
}

function setTriggerRect(r: { left: number; top: number; width: number; height: number }) {
  box.trigger = r;
}

const BUBBLE = { width: 200, height: 40 };

function stubRects() {
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
    this: HTMLElement,
  ) {
    if (this.classList.contains('tooltip-content')) {
      return rect(0, 0, BUBBLE.width, BUBBLE.height);
    }
    const t = box.trigger;
    return rect(t.left, t.top, t.width, t.height);
  });
}

function renderPortal(props: Partial<React.ComponentProps<typeof Tooltip>> = {}) {
  return render(
    <Tooltip content="Helpful hint" portal {...props}>
      <button type="button" data-testid="trigger">
        Hover me
      </button>
    </Tooltip>,
  );
}

function bubble(): HTMLElement {
  const el = document.querySelector('.tooltip-content');
  if (!(el instanceof HTMLElement)) throw new Error('tooltip not rendered');
  return el;
}

async function show() {
  fireEvent.mouseEnter(document.querySelector('.tooltip-wrapper')!);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
}

function setViewport(width: number, height: number) {
  Object.defineProperty(window, 'innerWidth', { value: width, configurable: true, writable: true });
  Object.defineProperty(window, 'innerHeight', { value: height, configurable: true, writable: true });
}

beforeEach(() => {
  vi.useFakeTimers();
  setTriggerRect({ left: 840, top: 200, width: 60, height: 20 });
  // Wide enough that the placement cases see the RAW offsets; the clamp case
  // narrows the viewport on purpose.
  setViewport(4000, 3000);
  stubRects();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  // No document.body.innerHTML reset here: the bubble renders through a
  // PORTAL, so wiping body before React's own cleanup unmounts it makes the
  // unmount throw NotFoundError ('the node to be removed is not a child').
});

describe('Tooltip — portal placement', () => {
  it('renders the bubble into document.body and captures the trigger rect', async () => {
    renderPortal();
    expect(document.querySelector('.tooltip-wrapper .tooltip-content')).toBeNull();

    await show();

    const el = bubble();
    expect(el.parentElement).toBe(document.body);
    expect(el.classList.contains('tooltip-content--portal')).toBe(true);
    expect(el.style.maxWidth).toBe('280px');
    expect(screen.getByTestId('trigger').getAttribute('aria-describedby')).toBe(el.id);
  });

  it('places a right-hand bubble beside the trigger, vertically centred', async () => {
    renderPortal({ position: 'right' });
    await show();

    const style = bubble().style;
    expect(style.left).toBe('910px'); // right 900 + 10
    expect(style.top).toBe('190px'); // 200 + 10 - 20
    expect(style.right).toBe('auto');
    expect(style.bottom).toBe('auto');
    expect(style.transform).toBe('none');
  });

  it('places a left-hand bubble beside the trigger', async () => {
    renderPortal({ position: 'left' });
    await show();

    const style = bubble().style;
    expect(style.left).toBe('630px'); // left 840 - 200 - 10
    expect(style.top).toBe('190px');
  });

  it('places a bottom bubble below the trigger for each alignment', async () => {
    const cases: Array<{ align: 'center' | 'left' | 'right'; left: number }> = [
      { align: 'center', left: 770 }, // 840 + 30 - 100
      { align: 'left', left: 840 },
      { align: 'right', left: 700 }, // 900 - 200
    ];

    for (const { align, left } of cases) {
      const view = renderPortal({ position: 'bottom', align });
      await show();
      const style = bubble().style;
      expect(style.left).toBe(left + 'px');
      expect(style.top).toBe('230px'); // bottom 220 + 10
      view.unmount();
    }
  });

  it('places a top bubble above the trigger for each alignment', async () => {
    const cases: Array<{ align: 'center' | 'left' | 'right'; left: number }> = [
      { align: 'center', left: 770 },
      { align: 'left', left: 840 },
      { align: 'right', left: 700 },
    ];

    for (const { align, left } of cases) {
      const view = renderPortal({ position: 'top', align });
      await show();
      const style = bubble().style;
      expect(style.left).toBe(left + 'px');
      expect(style.top).toBe('150px'); // 200 - 40 - 10
      view.unmount();
    }
  });

  it('clamps the bubble inside the viewport on both axes', async () => {
    setViewport(300, 120);
    setTriggerRect({ left: 280, top: 0, width: 10, height: 20 });
    renderPortal({ position: 'right' });
    await show();

    const style = bubble().style;
    // clampX: max(8, min(290, 300 - 200 - 8)) = 92
    expect(style.left).toBe('92px');
    // clampY: max(8, min(0 + 10 - 20, 120 - 40 - 8)) = 8
    expect(style.top).toBe('8px');
  });

  it('re-clamps when align changes while the bubble is visible', async () => {
    const view = renderPortal({ position: 'bottom', align: 'left' });
    await show();
    expect(bubble().style.left).toBe('840px');

    view.rerender(
      <Tooltip content="Helpful hint" portal position="bottom" align="right">
        <button type="button" data-testid="trigger">
          Hover me
        </button>
      </Tooltip>,
    );

    expect(bubble().style.left).toBe('700px');
  });

  it('drops the clamp and falls back to the trigger rect when the bubble hides', async () => {
    renderPortal({ position: 'right' });
    await show();
    expect(bubble().style.left).toBe('910px');

    fireEvent.mouseLeave(document.querySelector('.tooltip-wrapper')!);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(100);
    });

    const el = bubble();
    expect(el.classList.contains('tooltip-content--visible')).toBe(false);
    expect(el.style.left).toBe('');
    expect(el.style.top).toBe('');
    expect(el.style.getPropertyValue('--trigger-left')).toBe('840px');
    expect(el.style.getPropertyValue('--trigger-right')).toBe('900px');
  });
});
