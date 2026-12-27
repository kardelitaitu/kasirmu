import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import {
  TtlCache,
  analyticsDataCache,
  cardQueryKey,
  clearAnalyticsCache,
  ANALYTICS_CACHE_STORAGE_KEY,
  ANALYTICS_CACHE_VERSION,
  type CachePersistence,
} from '@/features/analytics/analytics-cache';

/** In-memory storage double for persistence tests. */
function memStorage(): { store: Map<string, string>; api: CachePersistence } {
  const store = new Map<string, string>();
  return {
    store,
    api: {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => { store.set(k, v); },
      removeItem: (k: string) => { store.delete(k); },
      keys: () => [...store.keys()],
    },
  };
}

describe('TtlCache', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('stores and reads a fresh entry', () => {
    const cache = new TtlCache<string>();
    cache.set('a', 'hello');
    expect(cache.get('a')).toEqual({ value: 'hello', fresh: true });
  });

  it('expires entries after the TTL, keeping stale values readable', () => {
    const cache = new TtlCache<string>(1000);
    cache.set('a', 'hello');
    vi.advanceTimersByTime(999);
    expect(cache.get('a')).toEqual({ value: 'hello', fresh: true });
    vi.advanceTimersByTime(2);
    // Stale-while-revalidate: the value is still readable, just not fresh.
    expect(cache.get('a')).toEqual({ value: 'hello', fresh: false });
  });

  it('returns undefined for unknown keys', () => {
    const cache = new TtlCache<string>();
    expect(cache.get('nope')).toBeUndefined();
  });

  it('invalidates and clears entries', () => {
    const cache = new TtlCache<string>();
    cache.set('a', '1');
    cache.set('b', '2');
    cache.invalidate('a');
    expect(cache.get('a')).toBeUndefined();
    expect(cache.get('b')).toEqual({ value: '2', fresh: true });
    cache.clear();
    expect(cache.size).toBe(0);
    expect(cache.get('b')).toBeUndefined();
  });

  it('evicts the oldest entry when over capacity', () => {
    const cache = new TtlCache<string>(1000, 2);
    cache.set('a', '1');
    cache.set('b', '2');
    cache.set('c', '3');
    expect(cache.size).toBe(2);
    expect(cache.get('a')).toBeUndefined(); // evicted
    expect(cache.get('b')?.fresh).toBe(true);
    expect(cache.get('c')?.fresh).toBe(true);
  });

  it('purges an expired entry instead of evicting a still-live one', () => {
    const cache = new TtlCache<string>(1000, 2);
    cache.set('a', '1');
    vi.advanceTimersByTime(500);
    cache.set('b', '2'); // 'a' expires first (t=1000), 'b' at t=1500
    vi.advanceTimersByTime(700); // t=1200: 'a' expired, 'b' still fresh
    cache.set('c', '3');
    // 'a' was dropped for being expired; 'b' (live) survived the insert.
    expect(cache.get('a')).toBeUndefined();
    expect(cache.get('b')).toEqual({ value: '2', fresh: true });
    expect(cache.get('c')).toEqual({ value: '3', fresh: true });
  });

  it('evicts by recency: a read promotes a key above an unread one', () => {
    const cache = new TtlCache<string>(1000, 2);
    cache.set('a', '1');
    cache.set('b', '2');
    cache.get('a'); // promote 'a' to most-recently-used
    cache.set('c', '3');
    // 'b' was not read, so it is the LRU entry and gets evicted.
    expect(cache.get('a')).toEqual({ value: '1', fresh: true });
    expect(cache.get('b')).toBeUndefined();
    expect(cache.get('c')).toEqual({ value: '3', fresh: true });
  });
});

describe('TtlCache metrics', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('counts hits, misses, and expired reads per key', () => {
    const cache = new TtlCache<string>(1000);
    cache.set('a', 'hello');

    cache.get('a'); // hit
    cache.get('missing'); // miss

    vi.advanceTimersByTime(1001);
    cache.get('a'); // expired read

    const { perKey, totals } = cache.metrics();
    expect(perKey.get('a')).toEqual({ hits: 1, misses: 0, expiries: 1, sets: 1, evictions: 0 });
    expect(perKey.get('missing')).toEqual({ hits: 0, misses: 1, expiries: 0, sets: 0, evictions: 0 });
    expect(totals).toMatchObject({ hits: 1, misses: 1, expiries: 1, sets: 1, evictions: 0, reads: 3 });
    expect(totals.hitRate).toBeCloseTo(1 / 3);
  });

  it('reports hitRate null before any read and 100% on all hits', () => {
    const cache = new TtlCache<string>(1000);
    expect(cache.metrics().totals.hitRate).toBeNull();
    cache.set('a', 'x');
    cache.get('a');
    cache.get('a');
    expect(cache.metrics().totals.hitRate).toBe(1);
  });

  it('counts capacity evictions for the dropped key', () => {
    const cache = new TtlCache<string>(1000, 2);
    cache.set('a', '1');
    cache.set('b', '2');
    cache.set('c', '3'); // evicts 'a'
    const { perKey } = cache.metrics();
    expect(perKey.get('a')?.evictions).toBe(1);
    expect(perKey.get('c')?.evictions).toBe(0);
  });

  it('clear resets metrics history', () => {
    const cache = new TtlCache<string>(1000);
    cache.set('a', 'x');
    cache.get('a');
    cache.clear();
    const { perKey, totals } = cache.metrics();
    expect(perKey.size).toBe(0);
    expect(totals.reads).toBe(0);
  });

  it('invalidate drops the entry but keeps metrics history', () => {
    const cache = new TtlCache<string>(1000);
    cache.set('a', 'x');
    cache.get('a');
    cache.invalidate('a');
    expect(cache.get('a')).toBeUndefined(); // miss
    expect(cache.metrics().perKey.get('a')?.hits).toBe(1);
    expect(cache.metrics().perKey.get('a')?.misses).toBe(1);
  });
});

describe('TtlCache sessionStorage persistence', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('hydrates a fresh entry written by an earlier instance', () => {
    const { api } = memStorage();
    const writer = new TtlCache<string>(1000, 200, api);
    writer.set('a', 'hello');

    // A brand-new instance (e.g. after an in-tab navigation) reads the
    // same storage and serves the query from the snapshot.
    const reader = new TtlCache<string>(1000, 200, api);
    expect(reader.get('a')).toEqual({ value: 'hello', fresh: true });
  });

  it('splits persistence per partition via the storage-key resolver', () => {
    const { api, store } = memStorage();
    // Mirrors the real resolver: card keys embed workspace at index 2.
    const partition = (entryKey: string) => {
      const ws = entryKey.split(':')[2]!;
      return `oz-part-${ws}`;
    };
    const writer = new TtlCache<string>(1000, 200, api, 'oz-part', 1, partition);
    writer.set('card:revenue:retail:daily', 'r1');
    writer.set('card:revenue:restaurant:daily', 'd1');

    // Two separate snapshots exist under the resolver's keys.
    expect(store.has('oz-part-retail')).toBe(true);
    expect(store.has('oz-part-restaurant')).toBe(true);
    // The base key itself is never written when a resolver is present.
    expect(store.has('oz-part')).toBe(false);

    // A fresh instance hydrates both partitions back into one cache.
    const reader = new TtlCache<string>(1000, 200, api, 'oz-part', 1, partition);
    expect(reader.get('card:revenue:retail:daily')).toEqual({ value: 'r1', fresh: true });
    expect(reader.get('card:revenue:restaurant:daily')).toEqual({ value: 'd1', fresh: true });

    // Invalidating the last retail entry prunes the retail partition.
    writer.invalidate('card:revenue:retail:daily');
    expect(store.has('oz-part-retail')).toBe(false);
    expect(store.has('oz-part-restaurant')).toBe(true);

    // clear removes every partition.
    writer.clear();
    expect(store.has('oz-part-restaurant')).toBe(false);
  });

  it('does not re-enumerate storage on every write — partitions are tracked in memory', () => {
    const { store, api } = memStorage();
    let enumerations = 0;
    const spyApi: CachePersistence = {
      getItem: api.getItem,
      setItem: api.setItem,
      removeItem: api.removeItem,
      keys: () => {
        enumerations += 1;
        return [...store.keys()];
      },
    };
    const partition = (entryKey: string) => `oz-spy-${entryKey.split(':')[2]!}`;

    // Construction enumerates once (hydration discovers existing snapshots).
    const cache = new TtlCache<string>(1000, 200, spyApi, 'oz-spy', 1, partition);
    expect(enumerations).toBe(1);

    // Every subsequent write must prune against the in-memory set — no
    // more enumeration calls.
    cache.set('card:revenue:retail:daily', 'r1');
    cache.set('card:revenue:restaurant:daily', 'd1');
    cache.invalidate('card:revenue:retail:daily');
    expect(enumerations).toBe(1);

    // Pruning still works without enumeration — the empty retail
    // partition was dropped and the restaurant snapshot remains.
    expect(store.has('oz-spy-retail')).toBe(false);
    expect(store.has('oz-spy-restaurant')).toBe(true);

    // A later write to the pruned partition recreates it — still with no
    // extra enumeration.
    cache.set('card:revenue:retail:weekly', 'r2');
    expect(store.has('oz-spy-retail')).toBe(true);
    expect(enumerations).toBe(1);
  });

  it('reports how many entries were restored and from how many partitions', () => {
    const { api } = memStorage();
    const partition = (entryKey: string) => `oz-part-${entryKey.split(':')[2]!}`;
    const writer = new TtlCache<string>(1000, 200, api, 'oz-part', 1, partition);
    writer.set('card:revenue:retail:daily', 'r1');
    writer.set('card:revenue:retail:weekly', 'r2');
    writer.set('card:revenue:restaurant:daily', 'd1');

    const reader = new TtlCache<string>(1000, 200, api, 'oz-part', 1, partition);
    const hyd = reader.hydration();
    expect(hyd.restored).toBe(3);
    expect(hyd.partitions).toBe(2); // retail + restaurant
    expect(hyd.durationMs).not.toBeNull();
    expect(hyd.durationMs!).toBeGreaterThanOrEqual(0);
  });

  it('reports zero restored entries when storage is cold or mismatched', () => {
    const { api } = memStorage();
    // Cold storage: nothing written yet.
    const cold = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 1);
    expect(cold.hydration()).toEqual({ restored: 0, partitions: 0, durationMs: expect.any(Number) });

    // Version mismatch: the snapshot is discarded, so nothing restores.
    const writer = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 1);
    writer.set('a', '1');
    const mismatched = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 2);
    expect(mismatched.hydration().restored).toBe(0);
    expect(mismatched.size).toBe(0);
  });

  it('keeps the original TTL: expired snapshots hydrate as stale, not fresh', () => {
    const { api } = memStorage();
    const writer = new TtlCache<string>(1000, 200, api);
    writer.set('a', 'hello');

    vi.advanceTimersByTime(1001);
    const reader = new TtlCache<string>(1000, 200, api);
    // Value still readable (stale-while-revalidate), but not fresh — a
    // back-navigation past the TTL must refetch.
    expect(reader.get('a')).toEqual({ value: 'hello', fresh: false });
  });

  it('discards snapshots stamped with a different version', () => {
    const { api } = memStorage();
    const writer = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 1);
    writer.set('a', 'old');

    // Same storage key, newer schema version → old cache is dropped.
    const reader = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 2);
    expect(reader.get('a')).toBeUndefined();
    expect(reader.size).toBe(0);
  });

  it('ignores corrupt JSON instead of crashing', () => {
    const { api, store } = memStorage();
    store.set('oz-test-cache', 'not-json{{{');
    const cache = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 1);
    expect(cache.size).toBe(0);
    expect(cache.get('a')).toBeUndefined();
  });

  it('persists set and invalidate, and removes the key on clear', () => {
    const { api, store } = memStorage();
    const cache = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 1);
    cache.set('a', '1');
    expect(store.has('oz-test-cache')).toBe(true);

    cache.invalidate('a');
    const reader = new TtlCache<string>(1000, 200, api, 'oz-test-cache', 1);
    expect(reader.get('a')).toBeUndefined();

    cache.set('b', '2');
    cache.clear();
    expect(store.has('oz-test-cache')).toBe(false);
  });

  it('degrades gracefully when storage writes fail (quota)', () => {
    const failing: CachePersistence = {
      getItem: () => null,
      setItem: () => { throw new Error('QuotaExceededError'); },
      removeItem: () => { throw new Error('QuotaExceededError'); },
    };
    const cache = new TtlCache<string>(1000, 200, failing, 'oz-test-cache', 1);
    expect(() => cache.set('a', '1')).not.toThrow();
    expect(cache.get('a')).toEqual({ value: '1', fresh: true });
    expect(() => cache.clear()).not.toThrow();
  });

  it('degrades gracefully when storage reads fail (private mode)', () => {
    const failing: CachePersistence = {
      getItem: () => { throw new Error('SecurityError'); },
      setItem: () => { throw new Error('SecurityError'); },
      removeItem: () => { throw new Error('SecurityError'); },
    };
    expect(() => new TtlCache<string>(1000, 200, failing)).not.toThrow();
    const cache = new TtlCache<string>(1000, 200, failing);
    cache.set('a', '1');
    expect(cache.get('a')).toEqual({ value: '1', fresh: true });
  });

  it('shared analytics cache persists per-workspace snapshots', () => {
    clearAnalyticsCache();
    const retailKey = `${ANALYTICS_CACHE_STORAGE_KEY}-retail`;
    const restaurantKey = `${ANALYTICS_CACHE_STORAGE_KEY}-restaurant`;
    expect(sessionStorage.getItem(retailKey)).toBeNull();
    expect(sessionStorage.getItem(restaurantKey)).toBeNull();

    analyticsDataCache.set(cardQueryKey('revenue', 'retail', 'daily'), { ok: true });
    analyticsDataCache.set(cardQueryKey('revenue', 'restaurant', 'daily'), { ok: 2 });

    // Each workspace lands in its own partition, never the shared base key.
    expect(sessionStorage.getItem(ANALYTICS_CACHE_STORAGE_KEY)).toBeNull();
    const retailSnap = JSON.parse(sessionStorage.getItem(retailKey)!) as {
      version: number; entries: Array<[string, { value: unknown }]>;
    };
    const restaurantSnap = JSON.parse(sessionStorage.getItem(restaurantKey)!) as {
      version: number; entries: Array<[string, { value: unknown }]>;
    };
    expect(retailSnap.version).toBe(ANALYTICS_CACHE_VERSION);
    expect(retailSnap.entries.map(([k]) => k)).toContain('card:revenue:retail:daily::');
    expect(restaurantSnap.entries.map(([k]) => k)).toContain('card:revenue:restaurant:daily::');
    // Partitions stay separate: retail's snapshot never contains restaurant rows.
    expect(retailSnap.entries.some(([k]) => k.includes('restaurant'))).toBe(false);
    expect(restaurantSnap.entries.some(([k]) => k.includes('retail'))).toBe(false);

    // clearAnalyticsCache wipes both memory and every partition.
    clearAnalyticsCache();
    expect(sessionStorage.getItem(retailKey)).toBeNull();
    expect(sessionStorage.getItem(restaurantKey)).toBeNull();
    expect(analyticsDataCache.size).toBe(0);
  });

  it('routes unknown-workspace and non-card keys to the shared partition, never guessing', () => {
    clearAnalyticsCache();
    const sharedKey = `${ANALYTICS_CACHE_STORAGE_KEY}-shared`;

    // An unknown workspace falls back to `shared` (not a guessed segment).
    analyticsDataCache.set('card:revenue:kitchen:daily', { a: 1 });
    // A hand-rolled / legacy non-card key also lands in `shared`.
    analyticsDataCache.set('query:retail:daily', { b: 2 });

    const snap = JSON.parse(sessionStorage.getItem(sharedKey)!) as {
      entries: Array<[string, unknown]>;
    };
    expect(snap.entries.map(([k]) => k)).toEqual(
      expect.arrayContaining(['card:revenue:kitchen:daily', 'query:retail:daily']),
    );

    // Neither key created a retail/restaurant partition.
    expect(sessionStorage.getItem(`${ANALYTICS_CACHE_STORAGE_KEY}-retail`)).toBeNull();
    expect(sessionStorage.getItem(`${ANALYTICS_CACHE_STORAGE_KEY}-restaurant`)).toBeNull();

    clearAnalyticsCache();
    expect(sessionStorage.getItem(sharedKey)).toBeNull();
  });
});

describe('analytics card query keys', () => {
  it('builds canonical, stable keys', () => {
    expect(cardQueryKey('revenue', 'retail', 'daily')).toBe('card:revenue:retail:daily::');
    expect(cardQueryKey('revenue', 'retail', 'daily', '2026-08-01', '2026-08-12'))
      .toBe('card:revenue:retail:daily:2026-08-01:2026-08-12');
  });

  it('distinguishes queries that differ in any dimension', () => {
    expect(cardQueryKey('revenue', 'retail', 'daily')).not.toBe(cardQueryKey('revenue', 'retail', 'weekly'));
    expect(cardQueryKey('revenue', 'retail', 'daily', '2026-08-01', '2026-08-12'))
      .not.toBe(cardQueryKey('revenue', 'retail', 'daily', '2026-08-02', '2026-08-12'));
  });
});

describe('shared analytics cache', () => {
  it('is a real singleton with a clear helper', () => {
    analyticsDataCache.set('k', { anything: 1 });
    expect(analyticsDataCache.size).toBeGreaterThan(0);
    clearAnalyticsCache();
    expect(analyticsDataCache.size).toBe(0);
  });
});

// ── Round 126: the corrupt-snapshot and eviction paths ─────────────
describe('TtlCache — persistence corners (round 126)', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('discards corrupt JSON, a wrong version and a non-array entry list', () => {
    const bad = memStorage();
    bad.store.set(ANALYTICS_CACHE_STORAGE_KEY, '{not json');
    new TtlCache<string>(60_000, 10, bad.api);
    expect(bad.store.size).toBe(1);

    const versioned = memStorage();
    versioned.store.set(ANALYTICS_CACHE_STORAGE_KEY, JSON.stringify({ version: 99, entries: [] }));
    const v = new TtlCache<string>(60_000, 10, versioned.api);
    expect(v.get('anything')).toBeUndefined();

    const notArray = memStorage();
    notArray.store.set(ANALYTICS_CACHE_STORAGE_KEY, JSON.stringify({ version: ANALYTICS_CACHE_VERSION, entries: 'nope' }));
    expect(new TtlCache<string>(60_000, 10, notArray.api).get('anything')).toBeUndefined();
  });

  it('keeps the good rows of a snapshot that also carries malformed ones', () => {
    const { store, api } = memStorage();
    const good = { value: 'kept', expiresAt: Date.now() + 60_000 };
    store.set(ANALYTICS_CACHE_STORAGE_KEY, JSON.stringify({
      version: ANALYTICS_CACHE_VERSION,
      savedAt: Date.now(),
      entries: [
        ['good', good],
        ['bad-shape', 'not-an-object'],
        [42, good],
        ['no-expiry', { value: 'x' }],
        ['no-value', { expiresAt: Date.now() + 1000 }],
        ['good-2', { value: 'also', expiresAt: Date.now() + 60_000 }],
      ],
    }));
    const cache = new TtlCache<string>(60_000, 10, api);
    expect(cache.get('good')?.value).toBe('kept');
    expect(cache.get('good-2')?.value).toBe('also');
    expect(cache.hydration().restored).toBeGreaterThanOrEqual(2);
  });

  it('evicts the oldest entry once the cache is over capacity', () => {
    const cache = new TtlCache<string>(60_000, 2);
    cache.set('a', '1');
    cache.set('b', '2');
    cache.set('c', '3');
    expect(cache.get('a')).toBeUndefined();
    expect(cache.get('b')?.value).toBe('2');
    expect(cache.get('c')?.value).toBe('3');
    expect(cache.metrics().totals.evictions).toBeGreaterThanOrEqual(1);
  });

  it('works with no persistence at all', () => {
    const cache = new TtlCache<string>();
    cache.set('a', '1');
    expect(cache.get('a')?.value).toBe('1');
    cache.clear();
    expect(cache.get('a')).toBeUndefined();
  });
});

describe('analytics-cache — hydration bounds and the sessionStorage adapter (round 153)', () => {
  it('stops hydrating once the snapshot would exceed the entry cap', () => {
    const { store, api } = memStorage();
    const snap = {
      version: ANALYTICS_CACHE_VERSION,
      savedAt: 0,
      entries: [
        ['a', { value: 1, expiresAt: Date.now() + 60_000 }],
        ['b', { value: 2, expiresAt: Date.now() + 60_000 }],
        ['c', { value: 3, expiresAt: Date.now() + 60_000 }],
      ],
    };
    store.set(ANALYTICS_CACHE_STORAGE_KEY, JSON.stringify(snap));
    const cache = new TtlCache<number>(60_000, 1, api as never, ANALYTICS_CACHE_STORAGE_KEY, ANALYTICS_CACHE_VERSION);
    expect(cache.size).toBe(1);
    expect(cache.hydration().restored).toBe(1);
    expect(cache.get('a')?.value).toBe(1);
    expect(cache.get('b')).toBeUndefined();
  });

  it('enumerates a real Storage through key(i), restores snapshots and logs the warm count', async () => {
    const seeded = {
      version: 1,
      savedAt: 0,
      entries: [['card:x:retail:daily::', { value: { n: 1 }, expiresAt: Date.now() + 60_000 }]],
    };
    const values = new Map<string, string>([
      ['oz-analytics-cache-v1-retail', JSON.stringify(seeded)],
      ['unrelated-key', 'ignored'],
    ]);
    const fakeStorage = {
      get length() { return values.size; },
      key: (i: number) => [...values.keys()][i] ?? null,
      getItem: (k: string) => values.get(k) ?? null,
      setItem: (k: string, v: string) => { values.set(k, v); },
      removeItem: (k: string) => { values.delete(k); },
      clear: () => { values.clear(); },
    };
    const original = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage');
    Object.defineProperty(globalThis, 'sessionStorage', { value: fakeStorage, configurable: true });
    const info = vi.spyOn(console, 'info').mockImplementation(() => undefined);
    try {
      vi.resetModules();
      const fresh = await import('@/features/analytics/analytics-cache');
      expect(fresh.analyticsDataCache.hydration().restored).toBe(1);
      expect(info).toHaveBeenCalledWith(expect.stringContaining('hydrated 1 entries'));
    } finally {
      info.mockRestore();
      if (original) Object.defineProperty(globalThis, 'sessionStorage', original);
      else delete (globalThis as Record<string, unknown>)['sessionStorage'];
      vi.resetModules();
    }
  });

  it('builds a cache with no persistence when reading sessionStorage throws', async () => {
    const original = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage');
    Object.defineProperty(globalThis, 'sessionStorage', {
      configurable: true,
      get() { throw new Error('sandboxed storage'); },
    });
    try {
      vi.resetModules();
      const fresh = await import('@/features/analytics/analytics-cache');
      expect(fresh.analyticsDataCache.hydration().restored).toBe(0);
      fresh.analyticsDataCache.set('k', 1);
      expect(fresh.analyticsDataCache.get('k')?.value).toBe(1);
      fresh.clearAnalyticsCache();
      expect(fresh.analyticsDataCache.size).toBe(0);
    } finally {
      if (original) Object.defineProperty(globalThis, 'sessionStorage', original);
      else delete (globalThis as Record<string, unknown>)['sessionStorage'];
      vi.resetModules();
    }
  });

  it('treats a defined-but-empty sessionStorage binding as no persistence', async () => {
    const original = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage');
    Object.defineProperty(globalThis, 'sessionStorage', { value: undefined, configurable: true });
    try {
      vi.resetModules();
      const fresh = await import('@/features/analytics/analytics-cache');
      expect(fresh.analyticsDataCache.hydration().restored).toBe(0);
      fresh.analyticsDataCache.set('a', 1);
      expect(fresh.analyticsDataCache.size).toBe(1);
      fresh.clearAnalyticsCache();
    } finally {
      if (original) Object.defineProperty(globalThis, 'sessionStorage', original);
      else delete (globalThis as Record<string, unknown>)['sessionStorage'];
      vi.resetModules();
    }
  });

  it('skips a null key(i) while enumerating, and survives a storage whose length throws', async () => {
    const seeded = { version: 1, savedAt: 0, entries: [['card:x:retail:daily::', { value: 1, expiresAt: Date.now() + 60_000 }]] };
    const values = new Map<string, string>([['oz-analytics-cache-v1-retail', JSON.stringify(seeded)]]);
    const hostile = {
      get length(): number { throw new Error('detached storage'); },
      key: () => null,
      getItem: (k: string) => values.get(k) ?? null,
      setItem: () => undefined,
      removeItem: () => undefined,
    };
    const original = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage');
    Object.defineProperty(globalThis, 'sessionStorage', { value: hostile, configurable: true });
    const info = vi.spyOn(console, 'info').mockImplementation(() => undefined);
    try {
      vi.resetModules();
      const fresh = await import('@/features/analytics/analytics-cache');
      // Enumeration failed, so only the base key was consulted and nothing was restored.
      expect(fresh.analyticsDataCache.hydration().restored).toBe(0);
      expect(info).not.toHaveBeenCalled();
    } finally {
      info.mockRestore();
      if (original) Object.defineProperty(globalThis, 'sessionStorage', original);
      else delete (globalThis as Record<string, unknown>)['sessionStorage'];
      vi.resetModules();
    }
  });

  it('drops a null enumeration slot instead of hydrating an empty storage key', async () => {
    const seeded = { version: 1, savedAt: 0, entries: [['card:x:retail:daily::', { value: 9, expiresAt: Date.now() + 60_000 }]] };
    const values = new Map<string, string>([['oz-analytics-cache-v1-retail', JSON.stringify(seeded)]]);
    let call = 0;
    const storage = {
      get length() { return 2; },
      key: () => (call++ === 0 ? 'oz-analytics-cache-v1-retail' : null),
      getItem: (k: string) => values.get(k) ?? null,
      setItem: () => undefined,
      removeItem: () => undefined,
    };
    const original = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage');
    Object.defineProperty(globalThis, 'sessionStorage', { value: storage, configurable: true });
    try {
      vi.resetModules();
      const fresh = await import('@/features/analytics/analytics-cache');
      expect(fresh.analyticsDataCache.hydration().restored).toBe(1);
    } finally {
      if (original) Object.defineProperty(globalThis, 'sessionStorage', original);
      else delete (globalThis as Record<string, unknown>)['sessionStorage'];
      vi.resetModules();
    }
  });

  /*
   * Ceilings, proven rather than assumed:
   * analytics-cache.ts:168 -- snapshotKeys' no-persistence return. hydrate() is
   *   its only caller and the constructor calls hydrate() only when a
   *   persistence object exists.
   * analytics-cache.ts:196 -- hydrateFrom's no-persistence return is inside the
   *   loop over snapshotKeys(), which is empty without persistence.
   * analytics-cache.ts:335 -- evictIfNeeded's oldest === undefined break: the
   *   while condition guarantees a key exists, so Map iteration cannot yield
   *   undefined there.
   */
});
