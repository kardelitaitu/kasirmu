/**
 * The document title's length budget, and the one function that enforces it.
 *
 * WHY A BUDGET EXISTS. Google truncates a SERP title by pixel width — roughly
 * 600px, which is ~60 characters of Latin script. Past that the tail is
 * replaced with an ellipsis, so whatever the page parked there (often the
 * qualifying clause, sometimes the brand) is not shown to the searcher, and a
 * title that varies in length across a site makes for an uneven result list.
 * Seven of this site's pages were over the limit before this module existed
 * (restaurant 72, cafe 70, android 69 in characters as rendered).
 *
 * WHY IT DROPS THE BRAND. Every title is composed as `kasir.mu — <page name>`,
 * and the brand prefix is 11 of the ~60 characters. When the pair does not fit,
 * something has to give, and the two candidates are not equivalent: the brand
 * is already carried by the URL, by `og:site_name` and by the site's own
 * navigation, whereas the page name is the part that tells a searcher which
 * result to click. So `fitDocumentTitle` removes the prefix and NEVER trims the
 * name. A name that cannot fit on its own is a copy decision for a human, so it
 * is deliberately left long here — `scripts/check-seo.mjs` fails the build on
 * the rendered `<title>` and names the page, which is where that decision
 * belongs.
 *
 * Applied in `SiteHead.astro`, the single owner of the document head, so every
 * page gets the same rule whether or not its author remembers one exists.
 *
 * Consumed by: src/components/SiteHead.astro (render), and
 * src/lib/__tests__/seo.test.ts (the budget and the prefix rule).
 */

/** Canonical brand, matching `SITE` in src/lib/site.ts and og:site_name. */
export const BRAND = 'kasir.mu';

/** Longest title emitted into `<title>` / `og:title`, in characters. */
export const TITLE_BUDGET = 60;

/**
 * Longest `<meta name="description">` worth emitting, in characters.
 *
 * Descriptions are not a ranking input, but they are the snippet copy most
 * often shown under the title, and Google ellipsises past roughly 920px
 * (~160 characters). No page was over this when it was added; it is enforced so
 * the tail of a longer description — again, usually the qualifying clause —
 * cannot be written and forgotten.
 */
export const DESCRIPTION_BUDGET = 160;

/**
 * Shortest `<meta name="description">` a docs or guide article may ship,
 * in characters. Enforced by `scripts/check-seo.mjs` on those two page
 * classes only.
 *
 * WHY A FLOOR, AND WHY ONLY THERE. A description far under the budget is
 * not truncated — it is a wasted snippet: the searcher sees one short
 * clause where the page could have said what it covers. The docs corpus
 * proved the drift is real: all 40 articles sat at 43-92 characters
 * (median ~60) while guides, written later against the budget, sat at
 * 131-157. Marketing/content pages are exempt because their descriptions
 * are deliberately tagline-shaped (several legitimately run 53-109
 * characters); long-form articles have no such excuse, since their
 * frontmatter description is written as snippet copy for that article.
 *
 * WHY 110. It sits below the shortest guide (131) and below the
 * 120-155 range docs descriptions were expanded into, so the corpus
 * passes with headroom, while still refusing the stub shape (under ~90)
 * that prompted it. Raising it toward 120 is a copy decision for whoever
 * next expands the corpus; lowering it re-admits stubs.
 */
export const DESCRIPTION_FLOOR = 110;

/** The composed form a branded title opens with. */
const BRAND_PREFIX = `${BRAND} — `;

/**
 * Return `title` unchanged when it fits the budget, else drop the brand prefix.
 *
 * The fallback for an over-long title that is NOT branded is the title itself:
 * every page renders through the same head, and silently cutting text out of a
 * name would change what the page claims to be in a way no reviewer would see
 * in the source. `check-seo.mjs` turns that case into a build failure instead.
 */
export function fitDocumentTitle(title: string): string {
  if (title.length <= TITLE_BUDGET) return title;
  if (!title.startsWith(BRAND_PREFIX)) return title;
  return title.slice(BRAND_PREFIX.length);
}

/** One visible FAQ entry, as rendered by the faq-item templates. */
export interface FaqEntry {
  q: string;
  a: string;
}

/**
 * FAQPage JSON-LD for a page's visible FAQ. The one builder every
 * FAQ-rendering template (verticals, keyword landings, support) feeds the
 * SAME array it renders, so schema text cannot drift from visible text —
 * search engines require the marked-up Q/A to be on the page, and
 * check-seo.mjs verifies each question string appears in the rendered HTML.
 * Pages without a visible FAQ must not call this (cara's guide cards are an
 * ItemList, not questions). Pinned in seo.test.ts.
 */
export function faqPageSchema(faq: FaqEntry[]) {
  return {
    '@context': 'https://schema.org',
    '@type': 'FAQPage',
    mainEntity: faq.map((item) => ({
      '@type': 'Question',
      name: item.q,
      acceptedAnswer: { '@type': 'Answer', text: item.a },
    })),
  };
}

/** One visible breadcrumb entry, as rendered by the breadcrumb navs. */
export interface BreadcrumbEntry {
  name: string;
  /** Absolute URL; omitted for the current page, per schema.org guidance. */
  item?: string;
}

/**
 * BreadcrumbList JSON-LD from the SAME entries the visible nav renders.
 *
 * Position 1 used to be hard-coded `kasir.mu` -> site root in every
 * template while the visible nav read Home/Beranda -> /{locale}/ — schema
 * describing a trail the page does not show. Callers now pass the visible
 * labels and locale URLs (nav.home first), so the two cannot diverge.
 * Pinned in seo.test.ts.
 */
export function breadcrumbListSchema(entries: BreadcrumbEntry[]) {
  return {
    '@context': 'https://schema.org',
    '@type': 'BreadcrumbList',
    itemListElement: entries.map((entry, index) => ({
      '@type': 'ListItem',
      position: index + 1,
      name: entry.name,
      ...(entry.item ? { item: entry.item } : {}),
    })),
  };
}
