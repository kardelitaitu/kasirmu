import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

/**
 * Offline docs service worker (public/sw.js) source pins. The worker is
 * a classic script served as-is, so its contract is pinned textually:
 * what it may cache, what it must never touch, and where registration
 * may appear. Behaviour (offline reload) is covered by the Playwright
 * probe recorded in the journal; these pins stop silent widening.
 */
const sw = readFileSync(new URL('../../public/sw.js', import.meta.url), 'utf8');
const read = (rel: string) =>
  readFileSync(new URL(`../${rel}`, import.meta.url), 'utf8');

describe('service worker cache scope', () => {
  it('only handles same-origin GET requests', () => {
    expect(sw).toContain("request.method !== 'GET'");
    expect(sw).toContain('url.origin !== self.location.origin');
  });

  it('never caches auth, account, pricing, checkout, admin or API paths', () => {
    for (const segment of [
      'account',
      'login',
      'signup',
      'pricing',
      'checkout',
      'admin',
      '__oz',
      'api',
    ]) {
      expect(sw, segment).toContain(segment);
    }
    expect(sw).toContain('NEVER_CACHE.test(url.pathname)');
  });

  it('cache-first only for hashed /_astro assets', () => {
    expect(sw).toContain("url.pathname.startsWith('/_astro/')");
    expect(sw).toContain('cacheFirst(request)');
  });

  it('SWR only for docs/guides navigation and OG cards', () => {
    expect(sw).toContain('(docs|guides|panduan)');
    expect(sw).toContain("request.mode === 'navigate'");
    expect(sw).toContain("url.pathname.startsWith('/og/')");
  });

  it('versioned caches with activate cleanup of old kasirmu caches', () => {
    expect(sw).toContain('kasirmu-docs-${VERSION}');
    expect(sw).toContain("key.startsWith('kasirmu-')");
    expect(sw).toContain('caches.delete(key)');
  });

  it('offline fallback is an inline bilingual message, no extra page', () => {
    expect(sw).toContain('Anda sedang offline / You are offline');
  });
});

describe('service worker registration', () => {
  const registering = [
    'layouts/DocsLayout.astro',
    'pages/[locale]/docs/index.astro',
    'pages/[locale]/[guideSegment]/index.astro',
    'pages/[locale]/[guideSegment]/[...slug].astro',
  ];

  it('registers deferred (idle/load) from docs and guide pages only', () => {
    for (const file of registering) {
      const src = read(file);
      expect(src, file).toContain("navigator.serviceWorker.register('/sw.js')");
      expect(src, file).toContain('requestIdleCallback');
    }
  });

  it('marketing/auth layout never registers the worker', () => {
    expect(read('layouts/Base.astro')).not.toContain('serviceWorker');
  });

  it('sw.js is served no-cache so updates land', () => {
    const headers = readFileSync(
      new URL('../../public/_headers', import.meta.url),
      'utf8',
    );
    expect(headers).toMatch(/\/sw\.js\n {2}Cache-Control: no-cache/);
  });
});
