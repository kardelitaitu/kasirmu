// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { timedFetch } from '../timed-fetch';

describe('timedFetch', () => {
  afterEach(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

  it('still bounds the wait where AbortSignal.timeout is absent (older Safari/WebView)', async () => {
    const desc = Object.getOwnPropertyDescriptor(AbortSignal, 'timeout');
    if (!desc) throw new Error('AbortSignal.timeout missing entirely — nothing to remove');
    Object.defineProperty(AbortSignal, 'timeout', { value: undefined, configurable: true, writable: true });
    vi.useFakeTimers();
    try {
      let seen: AbortSignal | undefined;
      vi.stubGlobal('fetch', vi.fn().mockImplementation((_url: string, init?: RequestInit) => {
        seen = init?.signal ?? undefined;
        return new Promise((_resolve, reject) =>
          seen?.addEventListener('abort', () => reject(new Error('aborted'))));
      }));
      const pending = timedFetch('https://license.test/me', {}, 5_000);
      const assertion = expect(pending).rejects.toThrow('aborted');
      expect(seen).toBeInstanceOf(AbortSignal);
      await vi.advanceTimersByTimeAsync(5_000);
      await assertion;
    } finally {
      Object.defineProperty(AbortSignal, 'timeout', desc);
    }
  });

  it('composes a caller signal instead of clobbering it with the timeout', async () => {
    const caller = new AbortController();
    let seen: AbortSignal | undefined;
    vi.stubGlobal('fetch', vi.fn().mockImplementation((_url: string, init?: RequestInit) => {
      seen = init?.signal ?? undefined;
      return new Promise((_resolve, reject) =>
        seen?.addEventListener('abort', () => reject(new Error('aborted'))));
    }));
    const pending = timedFetch('https://license.test/me', { signal: caller.signal }, 60_000);
    const assertion = expect(pending).rejects.toThrow('aborted');
    caller.abort();
    await assertion;
  }, 3_000);
});
