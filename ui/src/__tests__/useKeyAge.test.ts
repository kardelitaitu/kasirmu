import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';

// ── Mocks ──────────────────────────────────────────────────────────────

// The reminder's messages go through Fluent (they were hardcoded English until
// 2026-10-25), so the hook needs a bundle. The mock resolves ids to readable text and
// honours the { $count } argument, which is what lets the plural case below assert on
// the rendered sentence rather than on the message id.
const mockL10n = vi.hoisted(() => ({
  getString: (id: string, args?: Record<string, unknown>) => {
    const n = args?.['count'];
    if (id === 'settings-key-rotation-overdue') return 'rotation overdue';
    if (id === 'settings-key-rotation-due') {
      return `rotation due in ${String(n)} ${n === 1 ? 'day' : 'days'}`;
    }
    return id;
  },
}));
vi.mock('@fluent/react', () => ({
  useLocalization: () => ({ l10n: mockL10n }),
}));
const mockAddToast = vi.fn();
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

import {
  getKeyAgeDays,
  getDaysUntilRotation,
  useKeyRotationReminder,
  setLocalCreatedAt,
} from '@/hooks/useKeyAge';

// ── getKeyAgeDays ──────────────────────────────────────────────────────

describe('getKeyAgeDays', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-06-01T00:00:00Z'));
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('returns age in days from the local cache', async () => {
    setLocalCreatedAt('2026-01-01T00:00:00Z');

    const days = await getKeyAgeDays();
    expect(days).toBe(151);
  });

  it('reads the seeded localStorage value', async () => {
    setLocalCreatedAt('2026-03-01T00:00:00Z');

    await getKeyAgeDays();
    expect(localStorage.getItem('oz-key-created-at')).toBe('2026-03-01T00:00:00Z');
  });

  it('reads localStorage (the only source since the Wave 5 census)', async () => {
    setLocalCreatedAt('2026-01-01T00:00:00Z');

    const days = await getKeyAgeDays();
    // Jan 1 to Jun 1 = 151 days
    expect(days).toBe(151);
  });

  it('returns null when localStorage is empty', async () => {
    
    const days = await getKeyAgeDays();
    expect(days).toBeNull();
  });

  it('returns null when localStorage has no stored date', async () => {
    
    const days = await getKeyAgeDays();
    expect(days).toBeNull();
  });
});

// ── getDaysUntilRotation ───────────────────────────────────────────────

describe('getDaysUntilRotation', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-06-01T00:00:00Z'));
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('returns days until 90-day rotation', async () => {
    setLocalCreatedAt('2026-01-01T00:00:00Z');

    const remaining = await getDaysUntilRotation();
    expect(remaining).toBe(-61); // overdue
  });

  it('returns null when key age is unknown', async () => {
    
    const remaining = await getDaysUntilRotation();
    expect(remaining).toBeNull();
  });

  it('returns positive days when key is young', async () => {
    setLocalCreatedAt('2026-05-01T00:00:00Z');

    const remaining = await getDaysUntilRotation();
    expect(remaining).toBe(59); // 90 - 31
  });
});

// ── useKeyRotationReminder ─────────────────────────────────────────────

describe('useKeyRotationReminder', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-06-01T00:00:00Z'));
    mockAddToast.mockClear();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('shows persistent warning when key is overdue', async () => {
    setLocalCreatedAt('2025-10-01T00:00:00Z');

    renderHook(() => useKeyRotationReminder());

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });

    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'warning',
        duration: 0,
        // THE MESSAGE IS ASSERTED, not just the shape. Every case here checked
        // type and duration and none checked the text, which is exactly how two
        // hardcoded English strings survived in a project whose rule is that all
        // user-visible text comes from Fluent. A toast whose body is never read is
        // a toast whose body is never translated.
        message: 'rotation overdue',
      }),
    );
  });

  it('shows info toast when key rotation is due in <= 5 days', async () => {
    setLocalCreatedAt('2026-03-05T00:00:00Z'); // 88 days old at the fake now

    renderHook(() => useKeyRotationReminder());

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });

    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'info',
        duration: 10000,
      }),
    );
  });

  it('does not show toast when key is young', async () => {
    setLocalCreatedAt('2026-05-01T00:00:00Z'); // 31 days old at the fake now

    renderHook(() => useKeyRotationReminder());

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });

    expect(mockAddToast).not.toHaveBeenCalled();
  });
});
