// @ts-check
import { defineConfig } from 'astro/config';
import react from '@astrojs/react';
import sitemap from '@astrojs/sitemap';
import tailwindcss from '@tailwindcss/vite';
import { unified } from '@astrojs/markdown-remark';
import rehypeCallouts from './src/plugins/rehype-callouts.mjs';
import rehypeTableDesign from './src/plugins/rehype-table-design.mjs';
import rehypeMermaidClass from './src/plugins/rehype-mermaid-class.mjs';
import { shouldRenderDiagrams } from './src/plugins/mermaid-host.ts';
import rehypeStripAuditFooter from './src/plugins/rehype-strip-audit-footer.mjs';
import rehypeMermaid from 'rehype-mermaid';
import { SITE, createSitemapOptions } from './scripts/sitemap-options.mjs';

// Static marketing site — two locales, path-prefixed (/en/, /id/), no
// server runtime. See website-plan.md §10 for the Cloudflare Pages settings.
// Canonical, og:url, sitemap, and hreflang all derive from `site`.
// Diagrams are rendered at build time by rehype-mermaid, which launches
// Playwright's Chromium (see the note beside `diagramPlugins` below). A host
// without a browser — the Cloudflare Workers builder is one — gets the fence's
// highlighted source instead of a failed build, so the plugin pair is simply
// left out there. Force either way with KASIRMU_MERMAID_OFFLINE=1 (source) or
// KASIRMU_MERMAID_OFFLINE=0 (render).
/** @type {any[]} — unified's plugin tuple shape is not expressible here without
 *  fighting rehype-mermaid's own option types. */
const diagramPlugins = shouldRenderDiagrams()
  ? [rehypeMermaidClass, [rehypeMermaid, { strategy: 'img-svg', cache: true }]]
  : [];

export default defineConfig({
  site: SITE,
  // External, content-hashed stylesheet (Astro 'auto': small sheets still
  // inline, global.css is emitted to /_astro/*.css). Measured 2026-12-24:
  // inlining cost ~14.6 KB gzip on EVERY page (homepage 32.0 KB gzip,
  // 3.66 MB gzip across 127 pages); externalising halves total HTML gzip
  // to 1.87 MB and the sheet is cached immutable for a year (public/_headers
  // /_astro/*), so only the first page pays for it. The FOUC in git history
  // (3b505842, reverted) came from a worker hack that DEFERRED the link
  // (media="print" onload swap) — a plain render-blocking <link> in <head>
  // does not flash unstyled content; it just waits for the sheet, same
  // origin, before first paint.
  build: { inlineStylesheets: 'auto' },
  integrations: [
    react(),
    // Sitemap rules (per-URL <lastmod>, x-default, the excluded root, the
    // gated pages) live in scripts/sitemap-options.mjs so they are unit-tested
    // rather than buried in config. See that file for the rationale.
    sitemap(createSitemapOptions()),
  ],
  markdown: {
    // THESE MUST USE THE `processor` KEY. Measured both ways with the content cache
    // wiped (round 140): `processor` leaves 0 of the 20 pages leaking; the flat
    // `rehypePlugins` key leaves ALL 20, so it does not reach the content layer
    // (src/content.config.ts, the `glob` loader). The flat key is also the deprecated
    // one. Two earlier commits (1f4edbc9d, d32a58176) concluded the reverse from builds
    // that had REUSED A STALE CACHE -- website/.astro caches rendered content, so a
    // config change appears to do nothing, and a plugin made deliberately inert still
    // appears to work. Wipe website/.astro when measuring this.
    //
    // rehypeMermaid renders ```mermaid blocks to inline SVG at build time
    // (Playwright, browser at build only — zero client JS; see
    // src/content/docs/en/docs-authoring.md → Charts & diagrams).
    // rehypeMermaidClass must run first: Astro's shiki marks the block with
    // data-language="mermaid" and no class, which rehype-mermaid won't match.
    //
    // cache: true writes rendered SVGs to node_modules/.cache/rehype-mermaid
    // so unchanged diagrams skip the Chromium launch on subsequent builds.
    // strategy img-svg embeds the SVG inline (no extra HTTP request).
    //
    // Both are left out entirely when this host has no Chromium (see
    // `diagramPlugins` at the top of this file): the fence stays shiki-highlighted
    // source, which is a page that builds. The Cloudflare Workers builder is that
    // host — it has no browser and no root to install one — and every worker build
    // from eda0ea931 failed on these two pages with `browserType.launch: Executable
    // doesn't exist`. Force either behaviour with KASIRMU_MERMAID_OFFLINE.
    //
    // rehypeStripAuditFooter drops the internal `> last audited …` marker that half
    // the copied docs pages carry; it is an audit artefact, not reader content. See
    // src/plugins/rehype-strip-audit-footer.mjs for why it is a build rule rather
    // than a one-off edit of those pages.
    processor: unified({ rehypePlugins: [rehypeStripAuditFooter, rehypeCallouts, rehypeTableDesign, ...diagramPlugins] }),
  },
  vite: {
    plugins: [tailwindcss()],
    build: {
      // CSP promotion: never inline bundled scripts into HTML. Astro/Vite
      // otherwise inlines small processed scripts, which would keep them
      // under script-src 'unsafe-inline' despite being "bundled". External
      // chunks are content-hashed and immutable-cached (/_astro/*).
      assetsInlineLimit: 0,
      rollupOptions: {
        output: {
          // Force below-fold account sections into one deferred chunk.
          // Rollup/rolldown shared-chunk grouping otherwise kept lazy()
          // account sections in the initial closure (measured 2026-12-25),
          // and manualChunks pulled React into the deferred chunk as a
          // dependency, making every island import it statically.
          // codeSplitting groups with priority: react first, then sections.
          codeSplitting: {
            groups: [
              { name: 'react-vendor', test: /node_modules\/(react|react-dom|scheduler)\//, priority: 20 },
              {
                // Shared helpers must not be captured by account-deferred,
                // or every island statically imports it for t()/region.
                name: 'shared-lib',
                test: /\/src\/i18n\/labels\.ts$|\/src\/lib\/(region|session|runtime-config)\.ts$/,
                priority: 18,
              },
              {
                // Account-island helpers extracted from paddle/PasswordField
                // so AccountView initial closure drops checkout-lib and
                // password-ui; own group so they are not captured into
                // checkout-lib (shared with the dynamic checkout import)
                // nor into shared-lib (marketing pages pay for that).
                name: 'account-lib',
                test: /\/src\/lib\/(password-labels|auth-flow)\.ts$|\/account\/accountShared\.ts$/,
                priority: 18,
              },
              {
                // CheckoutButton needs only the availability checks at
                // render; own chunk so pricing does not pay account-lib
                // (auth-flow/password-labels) for them.
                name: 'checkout-config',
                test: /\/src\/lib\/checkout-config\.ts$/,
                priority: 18,
              },
              {
                name: 'password-ui',
                test: /\/src\/components\/(PasswordField|PasswordStrength)\.tsx$/,
                priority: 16,
              },
              {
                name: 'checkout-lib',
                test: /\/src\/components\/(paddle|midtrans)\.tsx?$/,
                priority: 17,
              },
              {
                name: 'account-deferred',
                test: /\/src\/components\/account\/Account(Devices|Billing|Password|SignInMethods|Region|License|QuickActions|Subscription)\.tsx$/,
                priority: 10,
              },
            ],
          },
        },
      },
    },
  },
  i18n: {
    // `id` is the site's default in every observable signal: `/` canonicalises
    // to /id/, x-default points at /id/, <html lang> is "id", the root page's
    // noscript fallback is /id/, and the marketing copy is Indonesian. This
    // used to say `en`, contradicting all five.
    defaultLocale: 'id',
    locales: ['en', 'id'],
    routing: {
      // Both locales are path-prefixed: /en/… and /id/…
      prefixDefaultLocale: true,
    },
  },
});
