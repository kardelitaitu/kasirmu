import type React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act } from '@testing-library/react';
import { useKeyboardAvoidance } from '@/hooks/useKeyboardAvoidance';

// ── Wrapper: renders the hook inside a real DOM container ──────────────

// skipcq: JS-0067 -- ES module scope, not the global scope
function TestHarness({ options }: { options?: { selector?: string; scrollPadding?: number } }) {
  const { containerRef } = useKeyboardAvoidance(options);
  // React 19 types the hook's ref as RefObject<T | null>; a DOM ref prop wants Ref<T>.
  return <div ref={containerRef as unknown as React.Ref<HTMLDivElement>} data-testid="container" />;
}

// ── Tests ──────────────────────────────────────────────────────────────

describe('useKeyboardAvoidance', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('renders a container element', () => {
    const { getByTestId } = render(<TestHarness />);
    expect(getByTestId('container')).toBeDefined();
  });

  it('sets scrollMargin on focus of an input element', () => {
    render(<TestHarness options={{ scrollPadding: 24 }} />);

    const input = document.createElement('input');
    document.body.appendChild(input);

    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });

    expect(input.style.scrollMargin).toBe('24px');

    document.body.removeChild(input);
  });

  it('restores original scrollMargin on focusout', () => {
    render(<TestHarness />);

    const input = document.createElement('input');
    input.style.scrollMargin = '8px';
    document.body.appendChild(input);

    // Focus
    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });
    expect(input.style.scrollMargin).toBe('16px'); // default padding

    // Blur
    act(() => {
      input.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    });
    expect(input.style.scrollMargin).toBe('8px'); // restored

    document.body.removeChild(input);
  });

  it('ignores non-matching elements', () => {
    render(<TestHarness />);

    const div = document.createElement('div');
    document.body.appendChild(div);

    act(() => {
      div.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });

    expect(div.style.scrollMargin).toBe('');

    document.body.removeChild(div);
  });

  it('respects custom selector', () => {
    render(<TestHarness options={{ selector: '.custom-input' }} />);

    const input = document.createElement('input');
    document.body.appendChild(input);

    const custom = document.createElement('input');
    custom.className = 'custom-input';
    document.body.appendChild(custom);

    // Regular input should be ignored
    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });
    expect(input.style.scrollMargin).toBe('');

    // Custom input should be picked up
    act(() => {
      custom.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });
    expect(custom.style.scrollMargin).toBe('16px');

    document.body.removeChild(input);
    document.body.removeChild(custom);
  });

  it('scrolls element into view after keyboard delay', () => {
    render(<TestHarness />);

    const input = document.createElement('input');
    document.body.appendChild(input);

    // Make the input appear "below visible area"
    vi.spyOn(input, 'getBoundingClientRect').mockReturnValue({
      top: 800,
      bottom: 832,
      left: 0,
      right: 100,
      width: 100,
      height: 32,
      x: 0,
      y: 800,
      toJSON: vi.fn(),
    });

    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });

    // The setTimeout fires at 350ms — advance past it
    act(() => {
      vi.advanceTimersByTime(400);
    });

    // Should not throw
    document.body.removeChild(input);
  });
});

// ── The arms the first suite could not reach ─────────────────────────────
//
// Every earlier case attached the container and left window.visualViewport
// undefined, so three things never ran: the effect's no-container return, the
// scrollBy call itself (the element sat below the fold but jsdom has no
// scrollBy, so the typeof guard took its FALSE arm), and the visualViewport
// resize listener - the mobile path the hook exists for.

function NoContainerHarness() {
  useKeyboardAvoidance();
  return null;
}

describe('useKeyboardAvoidance - container, scrollBy and visualViewport', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    delete (window as unknown as { visualViewport?: unknown }).visualViewport;
  });

  it('registers no listeners when the container ref is never attached', () => {
    const addSpy = vi.spyOn(document, 'addEventListener');
    render(<NoContainerHarness />);
    expect(addSpy).not.toHaveBeenCalledWith('focusin', expect.any(Function));
  });

  it('scrolls the container by the shortfall once the keyboard delay elapses', () => {
    const { getByTestId } = render(<TestHarness options={{ scrollPadding: 16 }} />);
    const container = getByTestId('container');

    // The container ends at 600; the input ends at 800 -> 800 - 600 + 16 = 216.
    vi.spyOn(container, 'getBoundingClientRect').mockReturnValue({
      top: 0, bottom: 600, left: 0, right: 400, width: 400, height: 600, x: 0, y: 0, toJSON: vi.fn(),
    });
    const scrollBy = vi.fn();
    (container as unknown as { scrollBy: unknown }).scrollBy = scrollBy;

    const input = document.createElement('input');
    document.body.appendChild(input);
    vi.spyOn(input, 'getBoundingClientRect').mockReturnValue({
      top: 768, bottom: 800, left: 0, right: 100, width: 100, height: 32, x: 0, y: 768, toJSON: vi.fn(),
    });

    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });
    act(() => {
      vi.advanceTimersByTime(400);
    });

    expect(scrollBy).toHaveBeenCalledWith({ top: 216, behavior: 'smooth' });
    document.body.removeChild(input);
  });

  it('takes no action when the focused element has already been blurred', () => {
    const { getByTestId } = render(<TestHarness />);
    const container = getByTestId('container');
    const scrollBy = vi.fn();
    (container as unknown as { scrollBy: unknown }).scrollBy = scrollBy;

    const input = document.createElement('input');
    document.body.appendChild(input);
    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });
    // Blur before the 350ms delay fires: the pending timer then finds no
    // active element and must return at its first guard.
    act(() => {
      input.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    });
    act(() => {
      vi.advanceTimersByTime(400);
    });

    expect(scrollBy).not.toHaveBeenCalled();
    document.body.removeChild(input);
  });

  it('re-scrolls on a visualViewport resize and detaches the listener on unmount', () => {
    const add = vi.fn();
    const remove = vi.fn();
    (window as unknown as { visualViewport?: unknown }).visualViewport = {
      height: 500,
      addEventListener: add,
      removeEventListener: remove,
    };

    const { getByTestId, unmount } = render(<TestHarness />);
    const container = getByTestId('container');
    const scrollBy = vi.fn();
    (container as unknown as { scrollBy: unknown }).scrollBy = scrollBy;
    vi.spyOn(container, 'getBoundingClientRect').mockReturnValue({
      top: 0, bottom: 600, left: 0, right: 400, width: 400, height: 600, x: 0, y: 0, toJSON: vi.fn(),
    });

    expect(add).toHaveBeenCalledWith('resize', expect.any(Function));
    const handler = add.mock.calls[0]?.[1] as () => void;

    const input = document.createElement('input');
    document.body.appendChild(input);
    vi.spyOn(input, 'getBoundingClientRect').mockReturnValue({
      top: 700, bottom: 740, left: 0, right: 100, width: 100, height: 32, x: 0, y: 700, toJSON: vi.fn(),
    });
    act(() => {
      input.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    });
    act(() => {
      handler();
    });
    // The KEYBOARD top wins over the container bottom: visibleBottom is
    // min(container 600, visualViewport 500) = 500, so 740 - 500 + 16 = 256.
    expect(scrollBy).toHaveBeenCalledWith({ top: 256, behavior: 'smooth' });

    unmount();
    expect(remove).toHaveBeenCalledWith('resize', handler);
    document.body.removeChild(input);
  });
});

  it('ignores a focusout and a viewport resize while nothing is focused', () => {
    const add = vi.fn();
    (window as unknown as { visualViewport?: unknown }).visualViewport = {
      height: 500,
      addEventListener: add,
      removeEventListener: vi.fn(),
    };

    const { getByTestId } = render(<TestHarness />);
    const container = getByTestId('container');
    const scrollBy = vi.fn();
    (container as unknown as { scrollBy: unknown }).scrollBy = scrollBy;
    const handler = add.mock.calls[0]?.[1] as () => void;

    // Both handlers guard on the tracked element; with none tracked the
    // focusout must not touch scrollMargin and the resize must not scroll.
    act(() => {
      document.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    });
    act(() => {
      handler();
    });

    expect(scrollBy).not.toHaveBeenCalled();
  });
