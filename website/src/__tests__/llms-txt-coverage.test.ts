import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  LANDING_BY_SLUG,
  LLMS_LOCALE,
  LLMS_LOCALES,
  LLMS_PAGE_SLUGS,
  NON_PUBLIC_PAGES,
  PAGE_LABELS,
  PAGE_LABELS_BY_LOCALE,
  PLATFORM_TRUTH,
  VERTICAL_BY_SLUG,
} from '../lib/llms-pages';

/**
 * Rot guard for `/llms.txt`.
 *
 * The URL list used to be hardcoded inside `llms.txt.ts` and rotted to 16 of 75
 * published URLs — 0 of the 37 English ones and 14 of the 17 docs pages missing
 * — with nothing failing. Docs now come from the `docs` content collection, so
 * they cannot drift. The marketing-page list is data in
 * `src/lib/llms-pages.ts`, and this test is what keeps that honest: it fails if
 * the list and the pages on disk disagree, in either direction.
 *
 * The list is data rather than a Vite glob walk on purpose — a dynamic
 * resolver under `website/src` makes
 * `scripts/verify/verify-website-assets.py` disable its asset-orphan rule for the
 * whole tree. Guarding with a test instead keeps that gate active.
 *
 * Strategy matches `src/components/__tests__/footer-links.test.ts`: read the
 * filesystem and assert every target exists.
 */

const PAGES_DIR = join(import.meta.dirname, '..', 'pages', '[locale]');

/**
 * Slugs of every `.astro` page on disk, excluding the `docs` subtree (those
 * come from the content collection). `index.astro` becomes `''`; nested pages
 * keep their path (`legal/privacy`).
 */
function pageSlugsOnDisk(): string[] {
  const out: string[] = [];
  const walk = (dir: string, prefix: string): void => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) {
        // `docs` and `[guideSegment]` are both collection-driven: the URLs under
        // them come from content files, not from a page on disk, so they are not
        // marketing slugs this list can account for. Both are listed in llms.txt
        // via their content collections.
        if (name === 'docs' || name === '[guideSegment]') continue;
        walk(p, `${prefix}${name}/`);
        continue;
      }
      if (!name.endsWith('.astro')) continue;
      const leaf = name.slice(0, -'.astro'.length);
      out.push(leaf === 'index' ? prefix.slice(0, -1) : `${prefix}${leaf}`);
    }
  };
  walk(PAGES_DIR, '');
  return out.sort();
}

const onDisk = pageSlugsOnDisk();

describe('llms.txt page coverage', () => {
  it('finds the locale page directory', () => {
    // Guards the walk itself: a moved directory would otherwise yield an empty
    // list and every other assertion here would pass vacuously.
    expect(existsSync(PAGES_DIR)).toBe(true);
    expect(onDisk.length).toBeGreaterThan(0);
    expect(LLMS_LOCALE).toBe('id');
  });

  it('accounts for every page on disk — listed or explicitly non-public', () => {
    const accounted = new Set<string>([...LLMS_PAGE_SLUGS, ...NON_PUBLIC_PAGES]);
    const unaccounted = onDisk.filter((s) => !accounted.has(s));
    expect(
      unaccounted,
      'new page(s) on disk: add each to LLMS_PAGE_SLUGS or NON_PUBLIC_PAGES in src/lib/llms-pages.ts',
    ).toEqual([]);
  });

  it('lists no slug that has no page on disk', () => {
    const missing = LLMS_PAGE_SLUGS.filter((s) => !onDisk.includes(s));
    expect(missing, 'listed in llms-pages.ts but absent from src/pages/[locale]').toEqual([]);
  });

  it('has no duplicate slugs', () => {
    expect(new Set(LLMS_PAGE_SLUGS).size).toBe(LLMS_PAGE_SLUGS.length);
  });

  it('does not advertise auth-gated pages', () => {
    for (const slug of NON_PUBLIC_PAGES) {
      expect(LLMS_PAGE_SLUGS, `${slug} is auth-gated and must not be listed`).not.toContain(slug);
    }
  });

  it('does not list docs or guides pages — those come from content collections', () => {
    const docs = LLMS_PAGE_SLUGS.filter((s) => s === 'docs' || s.startsWith('docs/'));
    expect(docs).toEqual([]);
    const guides = LLMS_PAGE_SLUGS.filter(
      (s) => s === 'panduan' || s.startsWith('panduan/') || s === 'guides' || s.startsWith('guides/'),
    );
    expect(guides).toEqual([]);
  });

  it('maps only listed slugs in the label and i18n tables', () => {
    const referenced = [
      ...Object.keys(PAGE_LABELS),
      ...Object.values(PAGE_LABELS_BY_LOCALE).flatMap((labels) => Object.keys(labels)),
      ...Object.keys(VERTICAL_BY_SLUG),
      ...Object.keys(LANDING_BY_SLUG),
    ];
    const strays = referenced.filter((s) => !LLMS_PAGE_SLUGS.includes(s));
    expect(strays, 'stale key(s) in llms-pages.ts — the page was renamed or removed').toEqual([]);
  });
});

describe('llms.txt bilingual coverage and platform truth', () => {
  it('advertises both locales, Indonesian first', () => {
    expect([...LLMS_LOCALES]).toEqual(['id', 'en']);
  });

  it('states current platform truth in both locales', () => {
    for (const locale of LLMS_LOCALES) {
      const truth = PLATFORM_TRUTH[locale];
      expect(truth).toContain('macOS (Apple Silicon)');
      expect(truth).toContain('Windows');
      expect(truth).toContain('Android');
      expect(truth).toContain('Linux');
      expect(truth).toContain('iOS/iPad');
    }
    expect(PLATFORM_TRUTH.id).toContain('segera hadir');
    expect(PLATFORM_TRUTH.id).toContain('Tidak ada versi iOS/iPad');
    expect(PLATFORM_TRUTH.en).toContain('coming soon');
    expect(PLATFORM_TRUTH.en).toContain('no iOS/iPad version');
    // Stale Windows-era claims must not return.
    expect(PLATFORM_TRUTH.id).not.toMatch(/Gratis untuk Windows/);
    expect(PLATFORM_TRUTH.en).not.toMatch(/free for Windows/i);
  });

  it('generator lists every locale, not only the primary one', () => {
    const generator = readFileSync(join(import.meta.dirname, '..', 'pages', 'llms.txt.ts'), 'utf8');
    expect(generator).toContain('LLMS_LOCALES.map(localeBlock)');
    expect(generator).toContain('PLATFORM_TRUTH');
    expect(generator).toContain('/llms-full.txt');
    expect(generator).not.toMatch(/Gratis untuk Windows|free for Windows/i);
  });

  it('guide pairs are complete: equal counts, reciprocal pair slugs', () => {
    const guidesDir = join(import.meta.dirname, '..', 'content', 'guides');
    const slugs = (locale: string) =>
      readdirSync(join(guidesDir, locale))
        .filter((f) => f.endsWith('.md'))
        .map((f) => f.slice(0, -3));
    const pairOf = (locale: string, slug: string) => {
      const text = readFileSync(join(guidesDir, locale, `${slug}.md`), 'utf8');
      return text.match(/^pair:\s*"?([^"\n]+)"?/m)?.[1];
    };
    const en = slugs('en');
    const id = slugs('id');
    expect(en.length).toBeGreaterThanOrEqual(24);
    expect(id.length).toBe(en.length);
    for (const slug of en) {
      const pair = pairOf('en', slug);
      expect(pair, `en guide ${slug} has no pair`).toBeTruthy();
      expect(id, `en guide ${slug} pairs to missing id guide`).toContain(pair);
      expect(pairOf('id', pair as string)).toBe(slug);
    }
  });
});
