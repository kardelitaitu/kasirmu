import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { NON_PUBLIC_PAGES, isNonPublic } from '../lib/site';

/**
 * SEO head + heading invariants that the built HTML cannot assert cheaply
 * (that would need a full `astro build` in the test run). Each case below was
 * a real defect found by the SEO audit — the test exists so it cannot come
 * back silently, the same way docs-layout-features.test.ts guards the docs
 * scroll-spy selectors.
 *
 * What is asserted here is deliberately structural (does this tag/level
 * exist, is this value self-referential) rather than copy, which changes.
 */

const SRC = join(import.meta.dirname, '..');
const read = (...parts: string[]) => readFileSync(join(SRC, ...parts), 'utf8');

const BASE = read('layouts', 'Base.astro');
const SITE_HEAD = read('components', 'SiteHead.astro');
const FEATURES = read('pages', '[locale]', 'features.astro');
const PRICING = read('pages', '[locale]', 'pricing.astro');
const SIGNUP = read('pages', '[locale]', 'signup.astro');
const PRICING_GRID = read('components', 'PricingGrid.tsx');
const DOCS_LAYOUT = read('layouts', 'DocsLayout.astro');
const ROOT_STUB = read('pages', 'index.astro');
const NOT_FOUND = read('pages', '404.astro');

describe('social cards describe their image', () => {
  it('the shared head emits og:image:alt and twitter:image:alt once', () => {
    // og:image:alt and twitter:image:alt used to be duplicated in two hand-
    // rolled heads (Base + DocsLayout) that had to be kept in sync by hand.
    expect(SITE_HEAD).toContain('property="og:image:alt"');
    expect(SITE_HEAD).toContain('name="twitter:image:alt"');
    expect(BASE).not.toContain('og:image:alt');
    expect(BASE).not.toContain('twitter:image:alt');
  });

  it('per-article og:image plumbing agrees with the generator paths', () => {
    // Templates name /og/{guides,docs}/{locale}-{slug}.png and
    // scripts/og-images.mjs writes exactly those files in postbuild;
    // if either side renames alone, shared articles 404 their card.
    expect(SITE_HEAD).toContain('ogImage');
    expect(BASE).toContain('ogImage={ogImage}');
    expect(DOCS_LAYOUT).toContain('ogImage={ogImage}');
    const guide = read('pages', '[locale]', '[guideSegment]', '[...slug].astro');
    const doc = read('pages', '[locale]', 'docs', '[...slug].astro');
    expect(guide).toContain('/og/guides/${locale}-${slug}.png');
    expect(doc).toContain('/og/docs/${locale}-');
    const generator = readFileSync(join(SRC, '..', 'scripts', 'og-images.mjs'), 'utf8');
    expect(generator).toContain("'og', kind");
    expect(generator).toContain('`${locale}-${slug}.png`');
  });
});

describe('llms.txt discovery is on every layout', () => {
  it('Base.astro emits the describedby link via the shared head', () => {
    expect(BASE).toContain('<SiteHead');
    // The link itself lives in SiteHead — asserting it here too would be a
    // source-shape test; the built-HTML invariant is covered by the
    // dist-manifest check in the single-ownership verification.
    expect(SITE_HEAD).toContain('rel="describedby" href="/llms.txt"');
  });
});

describe('Organization structured data', () => {
  it('never lists kasir.mu in sameAs', () => {
    const sameAs = BASE.match(/"sameAs":\s*\[([^\]]*)\]/)?.[1] ?? '';
    expect(sameAs).not.toContain('kasir.mu');
  });

  it('still lists the community Discord profile', () => {
    const sameAs = BASE.match(/"sameAs":\s*\[([^\]]*)\]/)?.[1] ?? '';
    expect(sameAs).toContain('discord.gg');
  });
});

describe('SoftwareApplication structured data', () => {
  it('claims only platforms that ship today', () => {
    // Visible copy says macOS (Apple Silicon) today, Windows/Android/
    // Linux coming soon; schema must not assert the coming-soon
    // platforms as available.
    const os = BASE.match(/"operatingSystem":\s*"([^"]*)"/)?.[1] ?? '';
    expect(os).toBe('macOS (Apple Silicon)');
    expect(BASE).toContain('"downloadUrl": MACOS_DOWNLOAD_URL');
    expect(BASE).toContain('"softwareVersion": PUBLISHED_VERSION');
    expect(BASE).toContain("from '../lib/release'");
  });
});

describe('heading hierarchy', () => {
  it('pricing plan cards are h2, so the page never jumps h1 → h3', () => {
    expect(PRICING_GRID).toContain('<h2 id={`${tier.id}-name`} className="text-lg font-semibold">{tier.name}</h2>');
    expect(PRICING_GRID).not.toContain('<h3');
  });

  it('the features comparison section has a real heading', () => {
    // `features.comparisonTitle` existed in both dicts and rendered nowhere.
    expect(FEATURES).toMatch(/<h2[^>]*>\{t\(locale, 'features\.comparisonTitle'\)\}<\/h2>/);
  });
});

describe('mobile layout', () => {
  it('the comparison subtitle is allowed to wrap', () => {
    // whitespace-nowrap on a ~98-character sentence forced a horizontal
    // scrollbar at every phone width.
    const line = FEATURES.split('\n').find((l) => l.includes("features.comparisonSubtitle"));
    expect(line).toBeDefined();
    expect(line).not.toContain('whitespace-nowrap');
  });
});

describe('Product offers carry numeric prices', () => {
  it('pricing.astro converts display strings instead of emitting them', () => {
    // Emitting tier.prices.monthly.price directly shipped "$0" / "Custom" as
    // Offer.price, which Google drops — taking the Product rich result with it.
    expect(PRICING).toContain('schemaPrice(');
    expect(PRICING).not.toContain('"price": tier.prices');
  });
});

describe('auth pages are de-indexed', () => {
  it('signup.astro derives noindex from the shared list, like login and account', () => {
    expect(SIGNUP).toMatch(/<Base[^>]*\bnoindex=/);
  });

  it('every non-public page derives noindex from NON_PUBLIC_PAGES', () => {
    // The old failure mode: a page added to the de-index list in the sitemap
    // regex but not noindexed (or vice versa) — two hand-synced copies that
    // had already drifted once (/signup was submitted to the sitemap while
    // carrying no robots meta). The behavioral half of this rule is asserted
    // by sitemap-options.test.ts (the filter consumes the list) and by the
    // built output itself; what still needs pinning is the one structural
    // edge — Base renders the `robots` meta from the same prop the pages set —
    // plus the exact set membership.
    expect(isNonPublic('/en/signup/')).toBe(true);
    // One structural edge: SiteHead — the shared head — renders the robots
    // meta from the same noindex prop the gated pages set. Every layout gets
    // it by construction, so a hand-rolled second head cannot forget it.
    expect(SITE_HEAD).toMatch(/\{noindex\s*&&\s*<meta name="robots" content="noindex"\s*\/>\}/);
  });

  it('NON_PUBLIC_PAGES covers exactly the five gated pages', () => {
    expect([...NON_PUBLIC_PAGES].sort()).toEqual(['account', 'enterprise-trial', 'login', 'pair', 'signup']);
  });
});

describe('docs pages declare themselves as articles', () => {
  it('SiteHead emits og:type from a prop instead of hardcoding website', () => {
    // Before: og:type was the literal "website" on every page, so the 30 docs
    // content pages advertised themselves as generic web pages and lost the
    // article-specific OG fields.
    expect(SITE_HEAD).toContain('content={ogType}');
    expect(SITE_HEAD).not.toContain('property="og:type" content="website"');
  });

  it('defaults ogType to website so marketing pages are unchanged', () => {
    expect(SITE_HEAD).toContain("ogType = 'website'");
  });

  it('emits article:modified_time only for article pages with a date', () => {
    expect(SITE_HEAD).toMatch(/ogType === 'article' && articleUpdatedAt/);
    expect(SITE_HEAD).toContain('property="article:modified_time"');
  });

  it('DocsLayout requests og:type=article and passes the updated date', () => {
    expect(DOCS_LAYOUT).toMatch(/ogType="article"/);
    expect(DOCS_LAYOUT).toMatch(/articleUpdatedAt=\{updated\}/);
  });

  it('the docs Article structured data carries image, publisher and mainEntityOfPage', () => {
    // Google's Article guidance wants all three; the block shipped only
    // headline/description/inLanguage/author, so it could not qualify.
    expect(DOCS_LAYOUT).toContain('"mainEntityOfPage"');
    expect(DOCS_LAYOUT).toContain('"publisher"');
    expect(DOCS_LAYOUT).toContain('"image"');
  });
});

describe('social completeness on the root redirect stub', () => {
  it('the locale-detect root stub ships a Twitter card', () => {
    // The root "/" is the most-visited URL and was the only page with no
    // twitter:* tags at all (it hand-rolls its minimal head).
    expect(ROOT_STUB).toContain('name="twitter:card"');
    expect(ROOT_STUB).toContain('name="twitter:title"');
    expect(ROOT_STUB).toContain('name="twitter:image"');
  });
});

describe('404 carries its own description', () => {
  it('does not silently inherit the homepage description', () => {
    // Without a description prop, 404 fell back to meta.description — a
    // byte-identical description to en/index.
    expect(NOT_FOUND).toMatch(/<Base[^>]*\bdescription=/);
  });
});

describe('core commercial pages carry descriptive SEO titles', () => {
  // Audit 2026-12-26: pricing/features/download/support/contact/about shipped
  // 14-24 char titles ("kasir.mu — Pricing") — wasted SERP snippet. pageTitle
  // dictionary entries are the descriptive titles; H1s keep the short names.
  it('pageTitle entries exist en/id within the 60-char budget', async () => {
    const en = (await import('../i18n/en.json')).default as any;
    const id = (await import('../i18n/id.json')).default as any;
    for (const dict of [en, id]) {
      for (const key of ['pricing', 'features', 'download', 'support', 'contact', 'about']) {
        expect(dict.pageTitle[key].length).toBeGreaterThan(30);
        expect(dict.pageTitle[key].length).toBeLessThanOrEqual(60);
      }
      for (const key of ['pricing', 'support', 'contact', 'docs', 'warung']) {
        expect(dict.pageDesc[key].length).toBeGreaterThanOrEqual(110);
        expect(dict.pageDesc[key].length).toBeLessThanOrEqual(160);
      }
    }
  });
});
