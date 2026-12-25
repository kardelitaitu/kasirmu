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

  it('caches are bounded with oldest-first eviction on put', () => {
    expect(sw).toContain('const ASSET_CACHE_CAP = 60;');
    expect(sw).toContain('const PAGE_CACHE_CAP = 40;');
    expect(sw).toContain('putBounded(cache, request, response.clone(), ASSET_CACHE_CAP)');
    expect(sw).toContain('putBounded(cache, request, response.clone(), PAGE_CACHE_CAP)');
    // Re-put refreshes recency; eviction walks insertion-ordered keys.
    expect(sw).toContain('await cache.delete(request);');
    expect(sw).toContain('keys.slice(0, Math.max(0, keys.length - cap))');
    expect(sw).not.toContain('cache.put(request, response.clone())');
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
  const component = read('components/ServiceWorkerRegister.astro');
  const script = read('scripts/service-worker-register.ts');

  it('registers deferred (idle/load) from docs and guide pages only', () => {
    for (const file of registering) {
      const src = read(file);
      expect(src, file).toContain('<ServiceWorkerRegister locale={locale} />');
      // The registration itself lives in the one shared external script,
      // not copied inline per template.
      expect(src, file).not.toContain('serviceWorker');
    }
    expect(component).toContain("import '../scripts/service-worker-register.ts'");
    expect(script).toContain(".register('/sw.js')");
    expect(script).toContain('requestIdleCallback');
  });

  it('update prompt is localized, dismissible, and never auto-reloads', () => {
    expect(component).toContain("t(locale, 'docs.updateAvailable')");
    expect(component).toContain("t(locale, 'docs.updateReload')");
    expect(component).toContain("t(locale, 'docs.updateDismiss')");
    expect(script).toContain("'updatefound'");
    // Only prompts when an existing controller is being replaced,
    // not on first install.
    expect(script).toContain('navigator.serviceWorker.controller');
    expect(script).toContain('min-height:44px');
    expect(script).toContain('bar.remove()');
    // Reload happens only from the button click handler.
    expect(script.match(/location\.reload\(\)/g)).toHaveLength(1);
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
