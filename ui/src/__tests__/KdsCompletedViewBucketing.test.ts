/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// Unit tests for time-bucket assignment — the BUCKETS configuration and the
// bucket-assignment rule KdsCompletedView uses to group completed orders into
// Today / Yesterday / This Week / Older columns.
//
// This suite previously declared its own BUCKETS array, its own dayOffset() ("Same
// dayOffset as KdsCompletedView.tsx") and its own assignBucket(). All three now come from
// the module, so the tests describe the shipped component. That mattered: the local
// assignBucket ended with `return 'older'; // fallback`, while the real loop drops an order
// that matches no range. A negative or NaN offset would have been filed under "older" by
// the test and vanish in production -- and the suite could not have noticed, because it was
// testing the copy that had the fallback.

// `beforeEach` was used but not imported. Vitest injects these names at runtime, so
// `npm run test` stayed green while `tsc --noEmit` failed -- the exact shape of
// KdsThresholdClamp.test.ts in 524be1e7, and the reason CI's ui-test typecheck matters.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  BUCKETS,
  dayOffset,
  bucketForOffset as assignBucket,
} from '@/features/kds/KdsCompletedView';

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-09-05T14:00:00Z'));
});

afterEach(() => {
  vi.useRealTimers();
});

describe('BUCKETS configuration', () => {
  it('has exactly 4 buckets', () => {
    expect(BUCKETS).toHaveLength(4);
  });

  it('starts at 0 and ends at Infinity', () => {
    expect(BUCKETS[0]!.start).toBe(0);
    expect(BUCKETS[BUCKETS.length - 1]!.end).toBe(Infinity);
  });

  it('each bucket end matches next bucket start', () => {
    for (let i = 0; i < BUCKETS.length - 1; i++) {
      expect(BUCKETS[i]!.end).toBe(BUCKETS[i + 1]!.start);
    }
  });

  it('bucket keys are unique', () => {
    const keys = BUCKETS.map((b) => b.key);
    expect(new Set(keys).size).toBe(keys.length);
  });
});

describe('assignBucket', () => {
  it('day 0 → today', () => {
    expect(assignBucket(0)).toBe('today');
  });

  it('day 1 → yesterday', () => {
    expect(assignBucket(1)).toBe('yesterday');
  });

  it('day 2 → this-week', () => {
    expect(assignBucket(2)).toBe('this-week');
  });

  it('day 6 → this-week (end of range)', () => {
    expect(assignBucket(6)).toBe('this-week');
  });

  it('day 7 → older', () => {
    expect(assignBucket(7)).toBe('older');
  });

  it('day 30 → older', () => {
    expect(assignBucket(30)).toBe('older');
  });

  it('day 365 → older', () => {
    expect(assignBucket(365)).toBe('older');
  });
});

describe('bucket assignment end-to-end', () => {
  it('assigns today orders to today bucket', () => {
    expect(assignBucket(dayOffset('2026-09-05T10:00:00Z'))).toBe('today');
  });

  it('assigns yesterday orders to yesterday bucket', () => {
    expect(assignBucket(dayOffset('2026-09-04T10:00:00Z'))).toBe('yesterday');
  });

  it('assigns 3-day-old orders to this-week bucket', () => {
    expect(assignBucket(dayOffset('2026-09-02T10:00:00Z'))).toBe('this-week');
  });

  it('assigns 10-day-old orders to older bucket', () => {
    expect(assignBucket(dayOffset('2026-08-26T10:00:00Z'))).toBe('older');
  });
});

describe('store-day anchoring on an ADR #48 preset (PRESET-OFFSET-UNRESOLVED-01)', () => {
  it('files a late-night completion under the store day, not the UTC day', () => {
    // The clock is pinned at 2026-09-05T14:00Z: a Jakarta store is on the 5th
    // (21:00 local). An order completed at 19:00Z on the 4th is 02:00 on the 5th
    // in Jakarta -- today to the kitchen -- while UTC still calls it yesterday.
    // Before the preset resolution this board used the UTC day for every store
    // the regional card can actually write.
    expect(dayOffset('2026-09-04T19:00:00Z', 'Asia/Jakarta')).toBe(0);
    expect(dayOffset('2026-09-04T19:00:00Z', 'UTC')).toBe(1);
    expect(assignBucket(dayOffset('2026-09-04T19:00:00Z', 'Asia/Jakarta'))).toBe('today');
    // The preset and its fixed-offset spelling are one rule, not two.
    expect(dayOffset('2026-09-04T19:00:00Z', 'Asia/Jayapura')).toBe(0);
    // A name outside the presets keeps the documented UTC floor.
    expect(dayOffset('2026-09-04T19:00:00Z', 'Europe/Amsterdam')).toBe(1);
  });
});
