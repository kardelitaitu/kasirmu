#!/usr/bin/env node
/**
 * sitemap-lastmod.mjs
 *
 * Per-URL `<lastmod>` for the sitemap, derived from real content dates.
 *
 * WHY NOT `new Date()`: Google discards a lastmod that is always "now". A
 * build-time stamp makes every URL look freshly changed on every deploy, which
 * is strictly worse than omitting the field. So this resolves a genuine date
 * per URL and returns `undefined` when it cannot, rather than inventing one.
 *
 * Sources, in order:
 *   1. Docs and guide pages → the authored `updated` frontmatter date. That is
 *      the same value the page itself renders, so the sitemap and the page
 *      cannot disagree with each other.
 *   2. Everything else → the newest git commit date among the page's source
 *      files. Plural where the copy lives outside the .astro shell: legal
 *      pages render content/legal/<locale>/<doc>.md (Terms v1.2 effective
 *      2026-12-25 shipped with a 2026-09-16 lastmod from the untouched shell
 *      alone), pricing and the home pricing preview render
 *      content/pricing/<locale>.ts. Shared dictionaries (i18n/*.json) are
 *      deliberately NOT a dependency: they change for unrelated keys on
 *      most days, so every page would claim a fresh lastmod on every
 *      deploy — the always-now failure above, one step removed.
 *   3. No date available → `undefined`; the field is omitted for that URL.
 *
 * A SHALLOW clone counts as "no git dates". In a depth-1 clone every file
 * appears in the single fetched commit, so every URL would resolve to the
 * checkout date — precisely the always-now value this module exists to avoid.
 * `actions/checkout` is shallow by default, so that is the CI case, not a
 * hypothetical; the docs dates still come through there.
 */
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { GUIDE_SEGMENT } from '../src/lib/guides.ts';

const HERE = import.meta.dirname; // website/scripts
const WEBSITE = join(HERE, '..'); // website
const REPO = join(WEBSITE, '..'); // repo root

const DOCS_PREFIX = 'website/src/content/docs/';
// Guides take their lastmod from front matter for the same reason docs do: the
// git date of a repo-wide commit is not the date the advice on the page
// changed, and a guide is edited for accuracy rather than for features.
const GUIDES_PREFIX = 'website/src/content/guides/';

/**
 * Repo-relative source file for a sitemap URL, or null when the URL has no
 * single source file this map knows about.
 */
export function sourceFileFor(url) {
  let pathname;
  try {
    pathname = new URL(url).pathname;
  } catch {
    return null;
  }
  if (pathname === '/') return 'website/src/pages/index.astro';
  const m = /^\/([a-z]{2})\/(.*)$/.exec(pathname);
  if (!m) return null;
  const [, locale, rest] = m;
  const parts = rest.replace(/\/+$/, '').split('/').filter(Boolean);
  if (parts.length === 0) return 'website/src/pages/[locale]/index.astro';
  if (parts[0] === 'docs') {
    if (parts.length === 1) return 'website/src/pages/[locale]/docs/index.astro';
    return `${DOCS_PREFIX}${locale}/${parts.slice(1).join('/')}.md`;
  }
  // Guides: the segment is translated (`/id/panduan/`, `/en/guides/`), so the
  // locale in the URL decides whether this path is a guide at all — which is
  // why the mapping lives in src/lib/guides.ts rather than being spelled here.
  if (GUIDE_SEGMENT[locale] && parts[0] === GUIDE_SEGMENT[locale]) {
    if (parts.length === 1) return 'website/src/pages/[locale]/[guideSegment]/index.astro';
    return `${GUIDES_PREFIX}${locale}/${parts.slice(1).join('/')}.md`;
  }
  return `website/src/pages/[locale]/${parts.join('/')}.astro`;
}

/**
 * Every repo-relative source file whose change changes this URL's content.
 * `sourceFileFor` is the primary (first) entry; the resolver takes the
 * newest date across the set.
 */
export function sourceFilesFor(url) {
  const primary = sourceFileFor(url);
  if (!primary) return [];
  const parts = new URL(url).pathname.replace(/\/+$/, '').split('/').filter(Boolean);
  const [locale, ...rest] = parts;
  if (locale !== 'en' && locale !== 'id') return [primary];
  if (rest[0] === 'legal' && rest.length === 2) {
    return [primary, `website/src/content/legal/${locale}/${rest[1]}.md`];
  }
  if (rest.length === 0 || (rest.length === 1 && rest[0] === 'pricing')) {
    return [primary, `website/src/content/pricing/${locale}.ts`];
  }
  return [primary];
}

/**
 * Newest authored `updated` date in a content collection locale dir
 * (docs/guides), or undefined. Hub pages list the collection, so a new or
 * revised article IS a hub change even when the hub shell is untouched.
 */
export function collectionUpdatedMax(collection, locale) {
  let files;
  try {
    files = readdirSync(join(REPO, 'website', 'src', 'content', collection, locale));
  } catch {
    return undefined;
  }
  let max;
  for (const file of files) {
    if (!file.endsWith('.md')) continue;
    const date = frontmatterUpdated(join(REPO, 'website', 'src', 'content', collection, locale, file));
    if (date && (!max || date > max)) max = date;
  }
  return max;
}

/** `updated: "2026-08-30"` from a docs file's YAML frontmatter, or undefined. */
export function frontmatterUpdated(absPath) {
  let text;
  try {
    text = readFileSync(absPath, 'utf8');
  } catch {
    return undefined;
  }
  const block = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text);
  if (!block) return undefined;
  const m = /^updated:[ \t]*["']?(\d{4}-\d{2}-\d{2})["']?[ \t]*$/m.exec(block[1]);
  return m ? m[1] : undefined;
}

/**
 * Newest commit date per repo-relative path. The log is newest-first, so the
 * first sighting of a path wins. Returns an empty map when git is unavailable
 * or the clone is shallow — see the header note.
 *
 * MEMOIZED PER REPO. Each call reads a full `git log --name-only` over the
 * whole history, which on this repository is thousands of commits; without a
 * cache, callers that ask twice pay twice, and the test suite asked four times
 * — slow enough (≈1.2 s per call) to trip vitest's 5 s per-test timeout
 * whenever the machine was busy. The answer cannot change under a build, so it
 * is computed once per process and reused. Laziness is preserved: nothing runs
 * until the first call.
 */
const gitDatesCache = new Map();

export function gitDatesByPath(repo = REPO) {
  const cached = gitDatesCache.get(repo);
  if (cached) return cached;
  const result = readGitDates(repo);
  gitDatesCache.set(repo, result);
  return result;
}

/** The uncached read behind `gitDatesByPath` — never call this directly. */
function readGitDates(repo) {
  const git = (args) =>
    execFileSync('git', ['-C', repo, ...args], {
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
      stdio: ['ignore', 'pipe', 'ignore'],
    });

  try {
    if (git(['rev-parse', '--is-shallow-repository']).trim() === 'true') return new Map();
  } catch {
    return new Map();
  }

  let log;
  try {
    log = git(['log', '--format=%cI', '--name-only', '--diff-filter=ACMR']);
  } catch {
    return new Map();
  }

  const dates = new Map();
  let date;
  for (const line of log.split('\n')) {
    if (!line) continue;
    if (/^\d{4}-\d{2}-\d{2}T/.test(line)) {
      date = line;
    } else if (date && !dates.has(line)) {
      dates.set(line, date);
    }
  }
  return dates;
}

/**
 * `(url) => ISO date string | undefined`, for `@astrojs/sitemap`'s `serialize`.
 * The git log is read lazily so `astro dev` does not pay for it.
 */
export function createLastmodResolver() {
  let gitDates;
  const newest = (dates) => dates.filter(Boolean).sort((a, b) => Date.parse(a) - Date.parse(b)).at(-1);
  return (url) => {
    const files = sourceFilesFor(url);
    if (!files.length) return undefined;
    const [primary] = files;
    if (primary.startsWith(DOCS_PREFIX) || primary.startsWith(GUIDES_PREFIX)) {
      return frontmatterUpdated(join(REPO, primary));
    }
    gitDates ??= gitDatesByPath();
    const dates = files.map((f) => gitDates.get(f));
    // Hubs list a collection: fold in its newest authored date. The docs
    // hub lists docs AND guides; the guide hub its guides; /cara/ docs.
    const parts = new URL(url).pathname.replace(/\/+$/, '').split('/').filter(Boolean);
    const [locale, ...rest] = parts;
    if (rest.length === 1 && rest[0] === 'docs') {
      dates.push(collectionUpdatedMax('docs', locale), collectionUpdatedMax('guides', locale));
    } else if (rest.length === 1 && GUIDE_SEGMENT[locale] === rest[0]) {
      dates.push(collectionUpdatedMax('guides', locale));
    } else if (rest.length === 1 && rest[0] === 'cara') {
      dates.push(collectionUpdatedMax('docs', locale));
    }
    return newest(dates);
  };
}
