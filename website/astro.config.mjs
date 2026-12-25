// @ts-check
import { defineConfig } from 'astro/config';
import react from '@astrojs/react';
import sitemap from '@astrojs/sitemap';
import tailwindcss from '@tailwindcss/vite';
import { unified } from '@astrojs/markdown-remark';
import rehypeCallouts from './src/plugins/rehype-callouts.mjs';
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
    processor: unified({ rehypePlugins: [rehypeStripAuditFooter, rehypeCallouts, ...diagramPlugins] }),
  },
  vite: {
    plugins: [tailwindcss()],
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
