// Sitemap options, extracted from astro.config.mjs so they can be unit-tested
// (src/__tests__/sitemap-options.test.ts). The config keeps only the wiring;
// the rules below live here because each one has already regressed or
// been wrong once.
//
//   1. <lastmod> per URL, from a real content date — never a build timestamp.
//      Implementation and rationale: scripts/sitemap-lastmod.mjs.
//
//   2. x-default must agree with the HTML. Base.astro and DocsLayout.astro
//      both point x-default at the `id` variant of the page; @astrojs/sitemap
//      emits only the en/id pair and no x-default at all, so the sitemap
//      would otherwise contradict the page it describes.
//
//   3. Guide URLs need their alternates injected. The segment is translated
//      (/en/guides/ vs /id/panduan/) and so are the slugs, so the plugin's
//      path grouping pairs nothing: all 26 guide URLs (24 articles + both
//      hubs) shipped with no hreflang at all while their HTML declared the
//      full en/id/x-default set. Pairing comes from the `pair:` frontmatter
//      each guide already carries for exactly this counterpart lookup.
//
//   4. The locale-detect root `/` must NOT be listed. `/` canonicalises to
//      /id/, so submitting it contradicts itself — and the plugin groups
//      alternates by *path*, and the root parses to path `/` with the default
//      locale, so listing it injects a third entry into the `/` group.
//      Measured before the fix: `/`, `/en/` and `/id/` each carried
//      hreflang="en" twice, the first pointing at the root itself. Duplicate
//      hreflang values in one <url> are invalid and get discarded.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createLastmodResolver } from './sitemap-lastmod.mjs';
import { GUIDE_SEGMENT, guidePath } from '../src/lib/guides.ts';
import { SITE, isNonPublic } from '../src/lib/site.ts';

// Re-exported for astro.config.mjs and the sitemap tests, so both keep one
// import site even though the constant now lives in src/lib/site.ts.
export { SITE };

export function createSitemapOptions() {
  // Lazily reads the git log on first use, so `astro dev` never pays for it.
  const lastmodFor = createLastmodResolver();

  return {
    // Emit <xhtml:link rel="alternate" hreflang> pairs for both locales so
    // search engines treat /en/… and /id/… as translations of each other.
    // `defaultLocale` is only consulted for a URL with no locale prefix —
    // which, now that the root is excluded, is none of them. It says `id` to
    // match the site's actual default (root canonical, x-default, <html lang>).
    i18n: {
      defaultLocale: 'id',
      locales: {
        en: 'en',
        id: 'id',
      },
    },

    // Skip the auth and gated pages (NON_PUBLIC_PAGES: no indexable content
    // on /account (session-gated), /login (form-only), /signup (form-only)
    // or /enterprise-trial (approval-code-gated)) and the locale-detect root
    // (rule 3 above). The page's own noindex meta and the llms.txt page list
    // derive from the same constant — one list, three agreeing surfaces.
    //
    // /signup was the odd one out: it carried no `noindex` meta (unlike
    // /login and /account) AND was submitted in the sitemap, i.e. the site
    // explicitly invited Google to index a page whose entire content is a
    // form. Measured on the live site before this change:
    // `https://kasir.mu/en/signup/` → 200, no robots meta, listed in
    // sitemap-0.xml. Both halves are fixed together — a sitemap entry for a
    // noindexed URL is a self-contradiction, and the noindex alone would
    // leave the contradiction in place.
    //
    // The docs hub (/en/docs/, /id/docs/) IS a real page (4-card landing,
    // src/pages/[locale]/docs/index.astro) so it stays in the sitemap; only
    // the locale-less bare /docs/ path is noise.
    filter: (page) => page !== `${SITE}/` && !isNonPublic(page),

    serialize: (item) => {
      const lastmod = lastmodFor(item.url);

      // Guides first: the plugin cannot pair them (rule 3), so their
      // alternate set is built from the `pair:` frontmatter. Everything
      // else keeps the plugin's grouping plus x-default.
      const guideLinks = guideAlternatesFor(item.url);
      // `links` is undefined for a page with no sibling locale (the plugin
      // returns nothing when a path resolves to a single URL), so there is
      // nothing to annotate.
      const links = guideLinks ?? (item.links?.length
        ? [...item.links, { url: idVariantOf(item), lang: 'x-default' }]
        : item.links);

      const next = { ...item, links };
      // Omit the field rather than claim "now" when no date is resolvable.
      if (lastmod) next.lastmod = lastmod;
      return next;
    },
  };
}

/**
 * The `id` variant of the same page — what the HTML layouts use for
 * x-default. Falls back to the URL itself if the group somehow has no `id`
 * member, so an x-default is always present rather than silently dropped.
 */
function idVariantOf(item) {
  return item.links.find((link) => link.lang === 'id')?.url ?? item.url;
}

const GUIDES_DIR = join(import.meta.dirname, '..', 'src', 'content', 'guides');

/**
 * Guide URL pathname -> its en/id absolute URLs, from the `pair:`
 * frontmatter (each guide names its counterpart slug; the pairs are
 * reciprocal, and either side alone is enough to build both URLs).
 * Memoized: read once per process, lazily on the first guide URL, so
 * `astro dev` and non-guide serializes never touch the content tree.
 * A guide with no readable `pair:` is simply absent — its entry then
 * ships without alternates, which the sitemap test enumerates and fails.
 */
let guidePairs;
function loadGuidePairs() {
  if (guidePairs) return guidePairs;
  guidePairs = new Map();
  const add = (enSlug, idSlug) => {
    const pair = {
      en: `${SITE}${guidePath('en', enSlug)}`,
      id: `${SITE}${guidePath('id', idSlug)}`,
    };
    guidePairs.set(new URL(pair.en).pathname, pair);
    guidePairs.set(new URL(pair.id).pathname, pair);
  };
  // The hubs pair with each other; only the segment differs.
  guidePairs.set(`/en/${GUIDE_SEGMENT.en}/`, {
    en: `${SITE}/en/${GUIDE_SEGMENT.en}/`,
    id: `${SITE}/id/${GUIDE_SEGMENT.id}/`,
  });
  guidePairs.set(`/id/${GUIDE_SEGMENT.id}/`, guidePairs.get(`/en/${GUIDE_SEGMENT.en}/`));
  for (const locale of ['en', 'id']) {
    let files;
    try {
      files = readdirSync(join(GUIDES_DIR, locale));
    } catch {
      continue;
    }
    for (const file of files) {
      if (!file.endsWith('.md')) continue;
      const slug = file.slice(0, -'.md'.length);
      let text;
      try {
        text = readFileSync(join(GUIDES_DIR, locale, file), 'utf8');
      } catch {
        continue;
      }
      const block = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text);
      const pair = block && /^pair:[ \t]*["']?([\w-]+)["']?[ \t]*$/m.exec(block[1]);
      if (!pair) continue;
      if (locale === 'en') add(slug, pair[1]);
      else add(pair[1], slug);
    }
  }
  return guidePairs;
}

/**
 * The full alternate set for a guide URL — en, id, and x-default at the
 * id variant, agreeing with the HTML — or undefined for non-guide URLs.
 */
function guideAlternatesFor(url) {
  let pathname;
  try {
    pathname = new URL(url).pathname;
  } catch {
    return undefined;
  }
  const pair = loadGuidePairs().get(pathname);
  if (!pair) return undefined;
  return [
    { url: pair.en, lang: 'en' },
    { url: pair.id, lang: 'id' },
    { url: pair.id, lang: 'x-default' },
  ];
}
