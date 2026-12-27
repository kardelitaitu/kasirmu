import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import { useOrientation } from '@/hooks/useOrientation';

// ── Mocks ─────────────────────────────────────────────────────────────

/**
 * Create a mock screen.orientation object that duck-types the
 * ScreenOrientation API accessed via bracket notation in the hook.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function createMockOrientation() {
  let _angle = 0;
  let _resolveLock: (() => void) | null = null;

  return {
    get angle() { return _angle; },
    set angle(v: number) { _angle = v; },
    lock: vi.fn().mockImplementation((_type: string) => {
      return new Promise<void>((resolve) => {
        _resolveLock = resolve;
      });
    }),
    unlock: vi.fn().mockImplementation(() => {
      if (_resolveLock) {
        _resolveLock();
        _resolveLock = null;
      }
    }),
    // Helper to complete a pending lock
    _resolvePendingLock() {
      if (_resolveLock) {
        _resolveLock();
        _resolveLock = null;
      }
    },
  };
}

type MockOrientation = ReturnType<typeof createMockOrientation>;
let mockOrientation: MockOrientation;

// Track event listeners added to window
let windowListeners: Map<string, Set<EventListener>>;

const originalMatchMedia = window.matchMedia;

beforeEach(() => {
  // jsdom >= 31 implements matchMedia against its own default viewport and
  // ignores the innerWidth/innerHeight a test simulates, so answer the
  // orientation queries from the simulated viewport (the shape test-setup
  // stubs when matchMedia is absent entirely).
  window.matchMedia = ((query: string) => ({
    matches:
      query === '(orientation: landscape)'
        ? window.innerWidth > window.innerHeight
        : query === '(orientation: portrait)'
          ? window.innerHeight >= window.innerWidth
          : false,
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => true,
  })) as typeof window.matchMedia;
  mockOrientation = createMockOrientation();
  windowListeners = new Map();

  // Mock window.screen.orientation
  Object.defineProperty(window.screen, 'orientation', {
    value: mockOrientation,
    writable: true,
    configurable: true,
  });

  // Mock window.addEventListener to track registrations
  vi.spyOn(window, 'addEventListener').mockImplementation(
    (event: string, handler: EventListenerOrEventListenerObject) => {
      if (!windowListeners.has(event)) windowListeners.set(event, new Set());
      windowListeners.get(event)!.add(handler as EventListener);
    },
  );

  // Mock window.removeEventListener to track removals
  vi.spyOn(window, 'removeEventListener').mockImplementation(
    (event: string, handler: EventListenerOrEventListenerObject) => {
      windowListeners.get(event)?.delete(handler as EventListener);
    },
  );

  // Helper to simulate orientationchange
  window.dispatchEvent = vi.fn().mockImplementation((event: Event) => {
    const handlers = windowListeners.get(event.type);
    if (handlers) handlers.forEach((h) => h(event));
    return true;
  });
});

afterEach(() => {
  window.matchMedia = originalMatchMedia;
  vi.restoreAllMocks();
  windowListeners.clear();
});

// ── Tests ─────────────────────────────────────────────────────────────

describe('useOrientation', () => {
  it('returns supported=true when ScreenOrientation API is available', async () => {
    const { result } = renderHook(() => useOrientation());
    await waitFor(() => expect(result.current.supported).toBe(true));
  });

  it('returns supported=false when orientation API is missing', async () => {
    Object.defineProperty(window.screen, 'orientation', {
      value: undefined,
      writable: true,
      configurable: true,
    });
    const { result } = renderHook(() => useOrientation());
    await waitFor(() => expect(result.current.supported).toBe(false));
  });

  it('detects landscape when innerWidth > innerHeight', () => {
    // Simulate landscape: width > height
    Object.defineProperty(window, 'innerWidth', { value: 1024, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 768, configurable: true });
    const { result } = renderHook(() => useOrientation());
    expect(result.current.orientation.isLandscape).toBe(true);
  });

  it('detects portrait when innerWidth <= innerHeight', () => {
    // Simulate portrait: width < height
    Object.defineProperty(window, 'innerWidth', { value: 768, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 1024, configurable: true });
    const { result } = renderHook(() => useOrientation());
    expect(result.current.orientation.isLandscape).toBe(false);
  });

  it('reports the screen.orientation.angle', () => {
    mockOrientation.angle = 90;
    const { result } = renderHook(() => useOrientation());
    expect(result.current.orientation.angle).toBe(90);
  });

  it('calls lock when initialLock is provided', async () => {
    renderHook(() => useOrientation('landscape-primary'));
    // Complete the pending lock promise
    mockOrientation._resolvePendingLock();
    await vi.waitFor(() => {
      expect(mockOrientation.lock).toHaveBeenCalledWith('landscape-primary');
    });
  });

  it('does not call lock when initialLock is omitted', () => {
    renderHook(() => useOrientation());
    expect(mockOrientation.lock).not.toHaveBeenCalled();
  });

  it('sets locking=true during lock and false after', async () => {
    const { result } = renderHook(() => useOrientation('landscape-primary'));
    // Lock is pending — should be true
    expect(result.current.locking).toBe(true);

    // Resolve the lock
    mockOrientation._resolvePendingLock();
    await waitFor(() => expect(result.current.locking).toBe(false));
  });

  it('calls unlock on unmount when locked', async () => {
    const { unmount } = renderHook(() => useOrientation('landscape-primary'));
    mockOrientation._resolvePendingLock();
    await vi.waitFor(() => expect(mockOrientation.unlock).not.toHaveBeenCalled());
    unmount();
    expect(mockOrientation.unlock).toHaveBeenCalled();
  });

  it('registers orientationchange and resize listeners on mount', () => {
    renderHook(() => useOrientation());
    expect(windowListeners.has('orientationchange')).toBe(true);
    expect(windowListeners.has('resize')).toBe(true);
  });

  it('removes listeners on unmount', () => {
    const { unmount } = renderHook(() => useOrientation());
    unmount();
    expect(windowListeners.get('orientationchange')?.size).toBe(0);
    expect(windowListeners.get('resize')?.size).toBe(0);
  });

  it('updates orientation on orientationchange event', () => {
    Object.defineProperty(window, 'innerWidth', { value: 1024, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 768, configurable: true });

    const { result } = renderHook(() => useOrientation());
    expect(result.current.orientation.isLandscape).toBe(true);

    // Simulate rotation to portrait via orientationchange
    Object.defineProperty(window, 'innerWidth', { value: 768, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 1024, configurable: true });
    mockOrientation.angle = 90;

    act(() => {
      const event = new Event('orientationchange');
      window.dispatchEvent(event);
    });

    expect(result.current.orientation.isLandscape).toBe(false);
    expect(result.current.orientation.angle).toBe(90);
  });

  it('lock() function calls screen.orientation.lock', async () => {
    const { result } = renderHook(() => useOrientation());

    await act(async () => {
      result.current.lock('portrait-primary');
      mockOrientation._resolvePendingLock();
    });

    expect(mockOrientation.lock).toHaveBeenCalledWith('portrait-primary');
  });

  it('unlock() function calls screen.orientation.unlock', () => {
    const { result } = renderHook(() => useOrientation());

    act(() => {
      result.current.unlock();
    });

    expect(mockOrientation.unlock).toHaveBeenCalled();
  });

  it('does not crash when lock fails', async () => {
    mockOrientation.lock.mockRejectedValue(new Error('permission denied'));

    const { result } = renderHook(() => useOrientation('landscape-primary'));

    await waitFor(() => {
      expect(result.current.locking).toBe(false);
    });
  });
});

// ── The host-API fallbacks and the no-op control arms (round 119) ─────
//
// Dark because every existing case installed a complete ScreenOrientation and a working
// matchMedia: the embedded hosts the guards exist for (no matchMedia, a throwing getter,
// a shell whose orientation object answers angle but cannot lock) were never simulated.
describe('useOrientation host-API fallbacks', () => {
  it('falls back to the viewport when matchMedia is absent', () => {
    Object.defineProperty(window, 'innerWidth', { value: 1200, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 800, configurable: true });
    // An embedded host can be missing matchMedia entirely.
    (window as unknown as { matchMedia?: unknown }).matchMedia = undefined;

    const { result } = renderHook(() => useOrientation());

    expect(result.current.orientation.isLandscape).toBe(true);
  });

  it('falls back to the viewport when matchMedia throws', () => {
    Object.defineProperty(window, 'innerWidth', { value: 700, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 900, configurable: true });
    // The predicate read is the FIRST caller; the subscription effect (:211) calls
    // matchMedia again unguarded, so a host that always threw would crash at mount.
    // Throwing once is what a transient host failure looks like, and it is the only
    // shape that reaches readIsLandscape's catch.
    let calls = 0;
    const realMatchMedia = window.matchMedia.bind(window);
    window.matchMedia = ((query: string) => {
      calls += 1;
      if (calls === 1) throw new Error('matchMedia refused');
      return realMatchMedia(query);
    }) as typeof window.matchMedia;

    const { result } = renderHook(() => useOrientation());

    expect(result.current.orientation.isLandscape).toBe(false);
  });

  it('treats a throwing screen.orientation getter as unsupported', () => {
    Object.defineProperty(window.screen, 'orientation', {
      configurable: true,
      get() {
        throw new Error('host denied orientation');
      },
    });

    const { result } = renderHook(() => useOrientation());

    expect(result.current.supported).toBe(false);
  });

  it('skips the initial lock on a device whose orientation object cannot lock', () => {
    Object.defineProperty(window.screen, 'orientation', {
      value: { angle: 0 },
      writable: true,
      configurable: true,
    });

    const { result } = renderHook(() => useOrientation('landscape-primary'));

    expect(result.current.supported).toBe(false);
    expect(result.current.locking).toBe(false);
  });

  it('makes lock() and unlock() no-ops on an unsupported device', () => {
    Object.defineProperty(window.screen, 'orientation', {
      value: { angle: 0 },
      writable: true,
      configurable: true,
    });
    const { result } = renderHook(() => useOrientation());

    act(() => {
      result.current.lock('landscape-primary');
      result.current.unlock();
    });

    expect(result.current.locking).toBe(false);
  });

  it('refuses a lock when the API disappears after mount', async () => {
    const { result } = renderHook(() => useOrientation());
    await waitFor(() => expect(result.current.supported).toBe(true));

    // The shell can withdraw the API between mount and the tap.
    delete (mockOrientation as unknown as Record<string, unknown>)['lock'];

    await act(async () => {
      await result.current.lock('portrait-primary');
    });

    expect(result.current.locking).toBe(false);
  });

  it('keeps the same state object when a resize changes nothing', () => {
    Object.defineProperty(window, 'innerWidth', { value: 1024, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 768, configurable: true });
    const { result } = renderHook(() => useOrientation());
    const before = result.current.orientation;

    act(() => {
      window.dispatchEvent(new Event('resize'));
    });

    // Equal dimensions and angle: the updater returns prev, so consumers that
    // memoise on the object identity do not reflow.
    expect(result.current.orientation).toBe(before);
  });

  it('skips the initial lock when the API withdraws between the two mount effects', async () => {
    // supported is set by the FIRST effect; the lock effect re-reads the object. A getter
    // that answers the full API once and then a lock-less object is the only shape that
    // reaches that second guard while supported is already true.
    let reads = 0;
    const full = { angle: 0, lock: vi.fn(() => Promise.resolve()), unlock: vi.fn() };
    Object.defineProperty(window.screen, 'orientation', {
      configurable: true,
      get() {
        reads += 1;
        // Render-time state seeds on read 1, the supported effect on read 2, and the
        // initial-lock effect on read 3 - which is where the API has gone.
        return reads <= 2 ? full : { angle: 0 };
      },
    });

    const { result } = renderHook(() => useOrientation('landscape-primary'));

    await waitFor(() => expect(result.current.supported).toBe(true));
    expect(full.lock).not.toHaveBeenCalled();
    expect(result.current.locking).toBe(false);
  });

});
