// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { loadPaddle } from '../paddle';
import { loadSnap } from '../midtrans';

/**
 * SDK script-loader pins. Both loaders share one contract: resolve
 * immediately when the SDK global exists, join an in-flight script
 * element instead of injecting a second one, and on error REMOVE the
 * dead element and reject so the next call retries with a fresh script
 * (a failed element never fires another event — keeping it would hang
 * the checkout button until reload).
 */
const loaders = [
  { name: 'loadPaddle', load: loadPaddle, id: 'paddle-js', global: 'Paddle', src: 'cdn.paddle.com' },
  { name: 'loadSnap', load: loadSnap, id: 'midtrans-snap-js', global: 'snap', src: 'app.midtrans.com' },
] as const;

beforeEach(() => {
  document.head.innerHTML = '';
  delete (window as unknown as Record<string, unknown>).Paddle;
  delete (window as unknown as Record<string, unknown>).snap;
});
afterEach(() => vi.restoreAllMocks());

describe.each(loaders)('$name', ({ load, id, global, src }) => {
  it('resolves without injecting when the SDK global already exists', async () => {
    (window as unknown as Record<string, unknown>)[global] = {};
    await expect(load()).resolves.toBeUndefined();
    expect(document.getElementById(id)).toBeNull();
  });

  it('injects one async script and resolves on load', async () => {
    const pending = load();
    const script = document.getElementById(id) as HTMLScriptElement;
    expect(script).not.toBeNull();
    expect(script.async).toBe(true);
    expect(script.src).toContain(src);
    script.dispatchEvent(new Event('load'));
    await expect(pending).resolves.toBeUndefined();
  });

  it('joins an in-flight script instead of injecting a second', async () => {
    const existing = document.createElement('script');
    existing.id = id;
    document.head.appendChild(existing);
    const pending = load();
    expect(document.querySelectorAll(`#${id}`)).toHaveLength(1);
    existing.dispatchEvent(new Event('load'));
    await expect(pending).resolves.toBeUndefined();
  });

  it('removes the element and rejects on error, then a retry injects fresh', async () => {
    const pending = load();
    const script = document.getElementById(id) as HTMLScriptElement;
    script.dispatchEvent(new Event('error'));
    await expect(pending).rejects.toThrow(/failed to load/);
    expect(document.getElementById(id)).toBeNull();
    const retry = load();
    const fresh = document.getElementById(id) as HTMLScriptElement;
    expect(fresh).not.toBeNull();
    expect(fresh).not.toBe(script);
    fresh.dispatchEvent(new Event('load'));
    await expect(retry).resolves.toBeUndefined();
  });

  it('an in-flight element erroring also removes it and rejects', async () => {
    const existing = document.createElement('script');
    existing.id = id;
    document.head.appendChild(existing);
    const pending = load();
    existing.dispatchEvent(new Event('error'));
    await expect(pending).rejects.toThrow(/failed to load/);
    expect(document.getElementById(id)).toBeNull();
  });
});
