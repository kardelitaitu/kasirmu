/**
 * check-seo-corpus.mjs — the corpus/classify seam of check:seo.
 *
 * Everything check-seo.mjs needs to know about WHAT the site contains before
 * it can judge a page: the page classes, the docs/guides corpora read from
 * the content collections, the pure decisions over those corpora
 * (buildDocsCorpus/docsCorpusFrom/buildGuidesCorpus/corpusBuildFindings),
 * the sitemap and unclassified-page verdicts, guide counterpart resolution,
 * and classify() itself. Extracted verbatim from check-seo.mjs (Batch 5);
 * behaviour is identical — the live corpora still load at import time and
 * fail loudly on an unreadable/empty docs corpus, and seo-self-test still
 * receives these exact functions by injection from check-seo.mjs, never a
 * copy.
 */
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { GUIDE_SEGMENT } from '../src/lib/guides.ts';

/** `/en/cafe/index.html` → `/en/cafe/`; non-index files keep their path. */
export const dirUrl = (url) => (url.endsWith('/index.html') ? url.slice(0, -'index.html'.length) : url);

// ── Page classes ────────────────────────────────────────────────────────────
// Every built HTML file must land in exactly one class. A page that matches
// none is itself a finding: an unclassified page is how a surface ends up
// outside every check (the /signup half-state was exactly that).
const SELF_HEAD_PAGES = {
  '/index.html': { kind: 'root stub', canonicalPath: '/id/' },
  '/404.html': { kind: '404', canonicalPath: '/404/' },
  '/pair/index.html': { kind: 'standalone pair page', canonicalPath: null },
};
// Headless trees copied verbatim from public/, with no Astro head of their own.
// They are split by intent rather than lumped together because one pair owes a
// noindex header and the other must not be judged by it at all.
const HEADLESS_TREES = [
  { prefix: '/admin/', kind: 'static headless' },
  { prefix: '/dev/', kind: 'static headless' },
  { prefix: '/docs-portal/', kind: 'vendored portal' },
];

// The docs-article set is NOT a URL pattern — it is the content collection.
// `src/content.config.ts` loads `src/content/docs/**/*.md` and
// `[locale]/docs/[...slug].astro` builds exactly one page per entry at
// `/<locale>/docs/<id minus the locale prefix>`. Reading those same files here
// is what makes a doc at ANY depth the same class as a top-level one: the
// loader's glob is `**/*.md`, so `en/guides/deep.md` really does build
// `/en/docs/guides/deep/`, and a one-segment pattern would have called that
// page "marketing" and demanded the wrong structured data from it. It also
// means a doc that no longer builds is a finding rather than a silent gap.
const DOCS_SOURCE = new URL('../src/content/docs/', import.meta.url);

// ── Pure decisions ──────────────────────────────────���───────────────────────
// Everything from here to `isPricing` is a function of its ARGUMENTS alone: no
// readFileSync, no dist/, no process exit. These are the parts of this gate that
// DECIDE something, and every live arm below calls them rather than keeping a
// second copy — a copy would leave --self-test grading code the gate never
// runs. They are separated for one reason: a decision that cannot be called
// with a made-up input cannot be tested, and this file read an EMPTY input as
// agreement in two places (the sitemap set difference and the collection ⇄
// build comparison). A corpus that separates no source at all, and two sets
// that are both empty, are the shapes that pass a comparison by accident — see
// the `empty-*` cases in --self-test.

/**
 * Every doc the collection loads, keyed by the URL `[...slug].astro` builds for
 * it: the file's first directory is its locale prefix and the rest is its slug,
 * so `en/guides/deep.md` → `/en/docs/guides/deep/` at any depth.
 *
 * Note what is NOT here: a locale list. Whether a doc's URL is really served is
 * decided by the build in the check below, not by a list this script would have
 * to keep in step with src/i18n — so a doc filed under a locale the site does
 * not serve is a finding instead of a doc that silently exists nowhere.
 *
 * `sources` is every file the collection loads (repo-relative, forward
 * slashes). It is an argument rather than something read here so the decision
 * can be exercised against a corpus that is EMPTY — the one input this function
 * must never answer "all fine" to, since an empty map classifies every docs page
 * as marketing and still reports a clean run.
 */
export function buildDocsCorpus(sources) {
  const docs = new Map(); // built URL path -> source file, so findings can name it
  const unbuildable = []; // loaded by the collection, but no route can build it
  for (const name of sources) {
    const relative = String(name).split(sep).join('/');
    if (!relative.endsWith('.md')) continue;
    const source = `src/content/docs/${relative}`;
    const segments = relative.slice(0, -'.md'.length).split('/');
    if (segments.length < 2) {
      unbuildable.push({ source, because: 'it sits outside any locale directory' });
      continue;
    }
    docs.set(`/${segments[0]}/docs/${segments.slice(1).join('/')}/`, source);
  }
  return { docs, unbuildable };
}

/**
 * `buildDocsCorpus` plus the one fact a caller cannot recover afterwards:
 * whether there was any corpus AT ALL.
 *
 * Returns `null` when no source file produced an entry — the caller MUST treat
 * that as a finding, never as an empty-but-fine corpus. An empty map is
 * otherwise indistinguishable from "the docs layer was deleted on purpose", and
 * every docs page would be silently judged as a marketing page by a green run.
 */
export function docsCorpusFrom(sources) {
  const corpus = buildDocsCorpus(sources);
  if (corpus.docs.size === 0 && corpus.unbuildable.length === 0) return null;
  return corpus;
}

/**
 * Sitemap submissions judged against the pages the build can index, BOTH ways.
 * Pure: both sides arrive as arguments, and the reason a loc is disallowed
 * arrives as a callback so the domain text stays at the call site.
 *
 * The empty-input rule is the point of this function. `expected` (one entry per
 * indexable page) and `entries` (one per `<loc>`) are both EMPTY when their
 * walk fails — a build with no pages, a sitemap file with no locs — and the
 * naive form of this check is "each submission not expected: report" plus "each
 * expected not seen: report", a loop pair that says NOTHING when both sides are
 * empty. Emptiness is decided here, before any set difference, and reported as
 * a finding against the floor.
 */
export function sitemapVerdict({ expected, entries, minimumExpected = 1, describe }) {
  const problems = [];
  const seen = new Map();
  for (const { loc, file } of entries) {
    if (seen.has(loc)) {
      problems.push({ page: file, message: `submits ${loc} twice (also in ${seen.get(loc)})` });
    }
    seen.set(loc, file);
  }
  for (const { loc, file } of entries) {
    if (expected.has(loc)) continue;
    problems.push({ page: file, message: `submits ${loc}, which ${describe(loc)}` });
  }
  const missing = [];
  for (const loc of expected) if (!seen.has(loc)) missing.push(loc);
  for (const loc of missing) {
    problems.push({ page: loc, message: 'is an indexable built page but is missing from the sitemap' });
  }
  // Counted, not assumed: a sitemap check over zero expected pages has verified
  // nothing, and a green row for a site with no pages is the worst direction.
  if (expected.size < minimumExpected) {
    problems.push({
      page: '/sitemap-index.xml',
      message: `has ${expected.size} indexable page(s) to compare against (floor ${minimumExpected}) — the sitemap was compared against nothing, so this check verified nothing`,
    });
  }
  return { problems, submitted: seen.size, missing };
}

/** Every built page must be a class this gate knows how to vet. */
export const unclassifiedPages = (pages) =>
  pages.filter((page) => !page.rec).map((page) => ({ url: page.url }));

/**
 * The collection and the build must agree, in both directions.
 *
 * Direction one (a corpus entry with no page) was always here. Direction two is
 * the arm this function gained: a page the BUILD calls a docs article or a guide
 * must have an entry in its collection. Without it an empty corpus and a build
 * with no docs pages agreed perfectly and printed nothing — and the cost is not
 * only a missing message: `classify` demotes every docs page to `content` when
 * the corpus is empty, so those pages are then graded against marketing's rules
 * and their real defects go unreported.
 *
 * `requiredKinds` is `[[kind, corpusHasAnyEntry]]`, one pair per collection.
 * `docs` is `[url, source]` pairs; `unbuildable` is the docs loader's own list;
 * `guides.guides` is `[url, entry]` pairs, its `__unbuildable__` keys included.
 */
export function corpusBuildFindings({ docs, unbuildable, guides, builtPaths, requiredKinds }) {
  const problems = [];
  for (const [url, source] of docs) {
    if (!builtPaths.has(url)) {
      problems.push({
        page: source,
        message: `is loaded as a doc (the route would build ${url}) but the build produced no page for it — is its directory a locale the site serves?`,
      });
    }
  }
  for (const { source, because } of unbuildable) {
    problems.push({ page: source, message: `is loaded by the guides collection but can never be built: ${because}` });
  }
  for (const [url, entry] of guides.guides) {
    if (url.startsWith('__unbuildable__')) {
      problems.push({
        page: entry.source,
        message: 'is loaded by the guides collection but can never be built: it sits outside any locale directory',
      });
      continue;
    }
    if (!builtPaths.has(url)) {
      problems.push({
        page: entry.source,
        message: `is loaded as a guide (the route would build ${url}) but the build produced no page for it — is its directory a locale the site serves?`,
      });
    }
  }
  for (const [kind, hasCorpus] of requiredKinds) {
    if (hasCorpus) continue;
    problems.push({
      page: kind,
      message: `pages of this class are in the build, but its collection read no entry at all — the two-way comparison had an empty side, so it verified nothing`,
    });
  }
  return problems;
}

// Fail loudly rather than classify every docs page as marketing if the corpus
// cannot be read: without it this gate cannot tell a docs article from a
// marketing page, and guessing would produce exactly the false positives this
// class exists to prevent. An EMPTY corpus fails here for that same reason — see
// docsCorpusFrom, and the `empty-docs-corpus` case in --self-test.
export const { docs: docsCorpus, unbuildable } = (() => {
  let corpus;
  try {
    corpus = docsCorpusFrom(readdirSync(DOCS_SOURCE, { recursive: true }));
  } catch (error) {
    throw new Error(
      `cannot read the docs corpus at ${fileURLToPath(DOCS_SOURCE)} (${error.message}) — ` +
        'check:seo expects to run from the website package against a checkout that has src/content/docs',
    );
  }
  if (corpus === null) {
    throw new Error(
      `the docs corpus at ${fileURLToPath(DOCS_SOURCE)} holds no .md file — without it every docs ` +
        'page would be classified as a marketing page, and this gate would still report a clean run',
    );
  }
  return corpus;
})();

// The guides corpus, for the same reason the docs corpus is read rather than
// pattern-matched: a guide is whatever the collection loads, at any depth, so
// `/id/panduan/a/b/` is a guide and not a marketing page. Front matter is
// parsed here too, because check 15 judges a guide against what it DECLARES —
// its target query and the commercial page it supports — not only against what
// it happened to render.
//
// Absent directory is allowed on purpose: the layer ships as scaffolding, so a
// checkout with no guides yet has no corpus and no guides to judge.
const GUIDES_SOURCE = new URL('../src/content/guides/', import.meta.url);

/**
 * The guides corpus: `sources` is every file the collection loads, and
 * `readFrontmatter(relative)` supplies one file's front matter (the live caller
 * reads it from disk; --self-test hands back a literal, which is what makes the
 * `target` / `commercialParent` parsing callable).
 */
export function buildGuidesCorpus(sources, readFrontmatter) {
  const guides = new Map(); // built URL path -> { source, locale, slug, target, commercialParent }
  for (const name of sources) {
    const relative = String(name).split(sep).join('/');
    if (!relative.endsWith('.md')) continue;
    const source = `src/content/guides/${relative}`;
    const segments = relative.slice(0, -'.md'.length).split('/');
    // Outside any locale directory: the route could never build it. Reported as
    // a source-level finding rather than silently skipped.
    if (segments.length < 2) {
      guides.set(`__unbuildable__${source}`, { source, locale: null, slug: null, target: null, commercialParent: null });
      continue;
    }
    const [locale, ...rest] = segments;
    const slug = rest.join('/');
    const frontmatter = (() => {
      try {
        return /^---\r?\n([\s\S]*?)\r?\n---/.exec(String(readFrontmatter(relative) ?? ''))?.[1] ?? '';
      } catch {
        return '';
      }
    })();
    const field = (key) =>
      frontmatter.match(new RegExp(`^${key}:[ \\t]*["']?([^"'\\n]*?)["']?[ \\t]*$`, 'm'))?.[1]?.trim();
    guides.set(`/${locale}/${GUIDE_SEGMENT[locale] ?? 'guides'}/${slug}/`, {
      source,
      locale,
      slug,
      target: field('target'),
      commercialParent: field('commercialParent'),
      pair: field('pair'),
    });
  }
  return guides;
}

export const guidesCorpus = existsSync(GUIDES_SOURCE)
  ? buildGuidesCorpus(readdirSync(GUIDES_SOURCE, { recursive: true }), (relative) =>
      readFileSync(new URL(relative, GUIDES_SOURCE), 'utf8'),
    )
  : new Map();

/** `/id/panduan/` and `/en/guides/` — the hub of the guides layer, per locale. */
export const isGuideHub = (path, locale) => path === `/${locale}/${GUIDE_SEGMENT[locale] ?? 'guides'}/`;

/**
 * The counterpart URL of a guide page in `lang`, or null when it has none.
 *
 * Guides are the one surface on this site whose two locales do not share a
 * path: the segment is translated (§ /id/panduan/ ↔ /en/guides/) and the slug
 * may be too, which is what front-matter `pair` is for. So the hreflang rule
 * cannot compute the counterpart by swapping the locale prefix the way it does
 * for every other page — it has to ask the corpus. A guide with no counterpart
 * is a finding, because the owner ruled they are drafted together (R2).
 */
export function guideCounterpart(path, lang, guides = guidesCorpus) {
  const self = guides.get(path);
  if (self?.locale) {
    const slug = self.slug;
    for (const [url, other] of guides) {
      if (other.locale !== lang || !other.slug) continue;
      // NOTE: no `otherPaired` is computed here. The removed half of this rule accepted
      // `other.pair === slug`, and the only trace it left was this unused local, which
      // the comment below kept quoting after the half it described was deleted. A
      // variable that survives only inside prose is how a deleted rule reads as a live
      // one; removed 2026-10-24.
      const selfPaired = self.pair ?? slug;
      // ONLY this page's own declaration counts. The first half used to also accept
      // the pair when the OTHER page named us (`otherPaired === slug`), which made
      // this checker greener than the site: the route emits `guide.data.pair ?? slug`
      // (see [guideSegment]/[...slug].astro:46), so a page that declares nothing
      // ships NO hreflang while this gate reported the pair satisfied by the other
      // side's claim. Measured 2026-10-23 — with `a` carrying no `pair` and the id
      // page carrying `pair: "a"`, the old rule returned /id/panduan/x/ and the
      // rule below returns null.
      if (selfPaired === other.slug) return url;
    }
    return null;
  }
  const hub = /^\/([a-z]{2})\/[^\/]+\/$/.exec(path);
  if (hub && isGuideHub(path, hub[1])) return `/${lang}/${GUIDE_SEGMENT[lang] ?? 'guides'}/`;
  return null;
}

/**
 * The gate's top decision: one class per built page, or `null` for a page this
 * gate does not know — which is itself a finding (check 0), because an
 * unclassified page is how a surface ends up outside every check. The corpora
 * are arguments (defaulted to the live ones) so --self-test can classify a
 * made-up page against a made-up collection.
 */
export function classify(url, { docs = docsCorpus, guides = guidesCorpus } = {}) {
  if (SELF_HEAD_PAGES[url]) return { url, ...SELF_HEAD_PAGES[url] };
  const tree = HEADLESS_TREES.find((entry) => url.startsWith(entry.prefix));
  if (tree) return { url, kind: tree.kind, canonicalPath: null };
  const locale = url.match(/^\/(en|id)\//)?.[1];
  if (!locale) return null;
  const path = dirUrl(url);
  // A docs article is one the corpus builds. The docs hub (/xx/docs/) is a page
  // in its own right and stays a plain content page. A guide is the same idea
  // for the guides collection, whose segment differs per locale.
  const kind = docs.has(path) ? 'docs article' : guides.has(path) ? 'guide' : 'content';
  return { url, kind, locale, canonicalPath: path };
}

