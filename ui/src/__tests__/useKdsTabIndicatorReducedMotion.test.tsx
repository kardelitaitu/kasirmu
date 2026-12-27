import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act } from '@testing-library/react';
import type React from 'react';

/**
 * `useKdsTabIndicator` drives the Open/Completed pill with the Web Animations
 * API: `tabIndicatorRef.current.animate([...], { duration: 340 })`.
 *
 * WAAPI animations are NOT CSS animations. The blanket reduced-motion kill in
 * `reset.css` (`animation-duration: 0.01ms !important` on `*`) and the
 * `animation: none` in `tokens.css` both address CSS animations only —
 * `Element.animate()` runs unconditionally at whatever duration it is handed.
 * So a user who asked the OS for reduced motion got a full-speed 340ms
 * squeeze-and-overshoot on every KDS tab change: WCAG 2.1 §2.3.3.
 *
 * This is the same defect class already repaired once for the topology
 * editor's simulation pulse (JOURNAL 2026-08-12), which was gated with a
 * module-scope `prefersReducedMotion()` helper — except here the state churn
 * is a single imperative call, so the gate belongs on the call itself.
 *
 * `utils/animation.ts` reads `window.matchMedia` at MODULE top level, so the
 * stub must be installed before that module is first evaluated; hence the
 * dynamic `await import(...)` rather than a static import (same shape as
 * `animation.test.ts`).
 */

let reducedMotion = false;

Object.defineProperty(window, 'matchMedia', {
  writable: true,
  configurable: true,
  value: vi.fn().mockImplementation(() => ({
    get matches() {
      return reducedMotion;
    },
    media: '(prefers-reduced-motion: reduce)',
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  })),
});

const { useKdsTabIndicator } = await import('@/features/kds/useKdsTabIndicator');

/** jsdom ships no WAAPI; the hook feature-detects it, so install a stub. */
let animateSpy: ReturnType<typeof vi.fn>;

beforeEach(() => {
  animateSpy = vi.fn();
  (Element.prototype as unknown as { animate: unknown }).animate = animateSpy;
});

afterEach(() => {
  delete (Element.prototype as unknown as { animate?: unknown }).animate;
  reducedMotion = false;
});

// React 19 types `useRef<T>(null)` as RefObject<T | null>, while JSX's ref prop for a
// DOM node still asks for a Ref<T>. The hook is what it is; the harness bridges the two.
type DomRef<T extends Element> = React.Ref<T>;

function Host({ activeTab }: { activeTab: 'open' | 'completed' }) {
  const { tabIndicator, tabsTrackRef, tabOpenRef, tabCompletedRef, tabIndicatorRef } =
    useKdsTabIndicator({ activeTab, orderCount: 3 });
  return (
    <div ref={tabsTrackRef as unknown as DomRef<HTMLDivElement>}>
      <button type="button" ref={tabOpenRef as unknown as DomRef<HTMLButtonElement>}>Open</button>
      <button type="button" ref={tabCompletedRef as unknown as DomRef<HTMLButtonElement>}>Completed</button>
      <span
        ref={tabIndicatorRef as unknown as DomRef<HTMLSpanElement>}
        style={{ left: tabIndicator.left, width: tabIndicator.width }}
      />
    </div>
  );
}

describe('useKdsTabIndicator WAAPI under prefers-reduced-motion', () => {
  it('CONTROL: plays the squeeze/overshoot when motion is allowed', () => {
    reducedMotion = false;
    const { rerender } = render(<Host activeTab="open" />);
    animateSpy.mockClear();

    act(() => {
      rerender(<Host activeTab="completed" />);
    });

    expect(animateSpy).toHaveBeenCalledTimes(1);
    expect(animateSpy.mock.calls[0]?.[1]).toMatchObject({ duration: 340 });
  });

  it('does NOT run the WAAPI animation when the user asked for reduced motion', () => {
    reducedMotion = true;
    const { rerender } = render(<Host activeTab="open" />);
    animateSpy.mockClear();

    act(() => {
      rerender(<Host activeTab="completed" />);
    });

    // The pill still MOVES (it is driven by state, not by the animation) —
    // only the decorative 340ms flourish must be suppressed.
    expect(animateSpy).not.toHaveBeenCalled();
  });
});

// ── The two dark arms: a tab that is not mounted yet, and the resize re-measure
//
// The first effect returns at its first line while the tab refs are empty
// (the screen commits the pill before the tab markup exists on a cold mount),
// and the second effect's handler had never run at all: the pill only ever
// moved because of a tab CHANGE, so a window resize left it on the old tab.
describe('useKdsTabIndicator — unarmed tab refs and the resize re-measure', () => {
  function Host2({
    activeTab,
    showTabs,
  }: {
    activeTab: 'open' | 'completed';
    showTabs: boolean;
  }) {
    const { tabIndicator, tabsTrackRef, tabOpenRef, tabCompletedRef, tabIndicatorRef } =
      useKdsTabIndicator({ activeTab, orderCount: 1 });
    return (
      <div ref={tabsTrackRef as unknown as DomRef<HTMLDivElement>}>
        {showTabs && (
          <>
            <button type="button" ref={tabOpenRef as unknown as DomRef<HTMLButtonElement>}>Open</button>
            <button type="button" ref={tabCompletedRef as unknown as DomRef<HTMLButtonElement>}>Completed</button>
          </>
        )}
        <span
          data-testid="pill"
          ref={tabIndicatorRef as unknown as DomRef<HTMLSpanElement>}
          style={{ left: tabIndicator.left, width: tabIndicator.width }}
        />
      </div>
    );
  }

  it('measures nothing while the tabs are unmounted, then re-measures on resize', () => {
    const view = render(<Host2 activeTab="completed" showTabs={false} />);
    const pill = () => view.getByTestId('pill');

    // Both effects return early: no tab ref, so the pill keeps its seed.
    expect(pill().style.left).toBe('3px');
    expect(pill().style.width).toBe('0px');
    act(() => {
      window.dispatchEvent(new Event('resize'));
    });
    expect(pill().style.width).toBe('0px');

    // Mount the tabs, then let the window resize land on a laid-out button.
    view.rerender(<Host2 activeTab="completed" showTabs />);
    const completed = view.getByRole('button', { name: 'Completed' });
    Object.defineProperty(completed, 'offsetLeft', { configurable: true, value: 42 });
    Object.defineProperty(completed, 'offsetWidth', { configurable: true, value: 96 });

    act(() => {
      window.dispatchEvent(new Event('resize'));
    });
    expect(pill().style.left).toBe('42px');
    expect(pill().style.width).toBe('96px');
  });

  it('re-measures the OPEN tab on resize too', () => {
    const view = render(<Host2 activeTab="open" showTabs />);
    const open = view.getByRole('button', { name: 'Open' });
    Object.defineProperty(open, 'offsetLeft', { configurable: true, value: 12 });
    Object.defineProperty(open, 'offsetWidth', { configurable: true, value: 64 });

    act(() => {
      window.dispatchEvent(new Event('resize'));
    });
    expect(view.getByTestId('pill').style.left).toBe('12px');
    expect(view.getByTestId('pill').style.width).toBe('64px');
  });

});

