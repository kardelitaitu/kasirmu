/*
 * kasir.mu offline reading service worker — docs & guides only.
 *
 * Registered (deferred, idle-time) only from docs/guide pages, but scoped
 * to "/" so navigations between docs pages are covered. Runtime caching
 * only: there is deliberately no precache manifest/build step, so a page
 * is available offline only after it has been visited once online.
 *
 * Strategies:
 * - /_astro/* (content-hashed, immutable): cache-first.
 * - Docs/guides HTML and /og/* cards: stale-while-revalidate — instant
 *   repeat/offline render, background refresh for the next visit. The
 *   staleness window is therefore one visit: a redeployed doc shows its
 *   previous version once, then the fresh copy.
 * - Everything else: untouched network. Auth, account, pricing,
 *   checkout, admin, the runtime config and any API path are NEVER
 *   cached and never served from cache — offline they fail as they
 *   would without this worker.
 *
 * Bump VERSION to invalidate every cache on the next visit; /sw.js is
 * served no-cache (public/_headers) so the new worker is seen promptly.
 */
const VERSION = 'v1';
const PAGE_CACHE = `kasirmu-docs-${VERSION}`;
const ASSET_CACHE = `kasirmu-assets-${VERSION}`;
const KEEP = new Set([PAGE_CACHE, ASSET_CACHE]);

const DOCS_PATH = /^\/(en|id)\/(docs|guides|panduan)(\/|$)/;
const NEVER_CACHE =
  /^\/(admin|__oz|api)(\/|$)|^\/(en|id)\/(account|login|signup|pricing|checkout|download)(\/|$)/;

const offlineHtml = (lang) => `<!doctype html>
<html lang="${lang}"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Offline — kasir.mu</title></head>
<body style="font-family:system-ui,sans-serif;margin:3rem auto;max-width:32rem;padding:0 1rem;line-height:1.6">
<h1>Anda sedang offline / You are offline</h1>
<p>Halaman ini belum pernah dibuka, jadi belum tersimpan untuk dibaca offline.
Halaman dokumentasi dan panduan yang sudah pernah dibuka tetap bisa dibaca.</p>
<p>This page has not been visited yet, so it is not stored for offline
reading. Documentation and guide pages you have opened before remain
available.</p>
</body></html>`;

self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key.startsWith('kasirmu-') && !KEEP.has(key))
            .map((key) => caches.delete(key)),
        ),
      )
      .then(() => self.clients.claim()),
  );
});

async function cacheFirst(request) {
  const cache = await caches.open(ASSET_CACHE);
  const hit = await cache.match(request);
  if (hit) return hit;
  const response = await fetch(request);
  if (response.ok) cache.put(request, response.clone());
  return response;
}

async function staleWhileRevalidate(request, event) {
  const cache = await caches.open(PAGE_CACHE);
  const hit = await cache.match(request);
  const refresh = fetch(request)
    .then((response) => {
      if (response.ok) cache.put(request, response.clone());
      return response;
    })
    .catch(() => null);
  if (hit) {
    event.waitUntil(refresh);
    return hit;
  }
  const response = await refresh;
  if (response) return response;
  if (request.mode === 'navigate') {
    return new Response(offlineHtml(new URL(request.url).pathname.startsWith('/en/') ? 'en' : 'id'), {
      status: 503,
      headers: { 'Content-Type': 'text/html; charset=utf-8' },
    });
  }
  return Response.error();
}

self.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (NEVER_CACHE.test(url.pathname)) return;

  if (url.pathname.startsWith('/_astro/')) {
    event.respondWith(cacheFirst(request));
    return;
  }
  if (url.pathname.startsWith('/og/') || url.pathname === '/og-image.png') {
    event.respondWith(staleWhileRevalidate(request, event));
    return;
  }
  if (request.mode === 'navigate' && DOCS_PATH.test(url.pathname)) {
    event.respondWith(staleWhileRevalidate(request, event));
  }
  // All other requests (marketing, auth, API, search index, …) fall
  // through to the network exactly as if no worker were installed.
});
