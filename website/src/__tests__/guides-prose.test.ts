import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

/**
 * Guide articles must render with the site's .docs-content prose system
 * (the same rules DocsLayout applies), not the undefined `prose` class:
 * no .prose rule exists in global.css and no typography plugin is
 * installed, so `prose` left 24 articles unstyled under Tailwind
 * preflight. .docs-content tables must also scroll horizontally instead
 * of overflowing the page on narrow screens.
 */

const GUIDE_SLUG_SRC = readFileSync(
  join(
    import.meta.dirname,
    '..',
    'pages',
    '[locale]',
    '[guideSegment]',
    '[...slug].astro',
  ),
  'utf-8',
);

const GUIDE_HUB_SRC = readFileSync(
  join(import.meta.dirname, '..', 'pages', '[locale]', '[guideSegment]', 'index.astro'),
  'utf-8',
);

const GLOBAL_CSS = readFileSync(
  join(import.meta.dirname, '..', 'styles', 'global.css'),
  'utf-8',
);
const SCRIPT_SRC = readFileSync(
  new URL('../scripts/docs-features.ts', import.meta.url),
  'utf8',
);

describe('guides prose styling', () => {
  it('wraps guide content in docs-content, not the undefined prose class', () => {
    expect(GUIDE_SLUG_SRC).toContain('class="docs-content mt-8"');
    expect(GUIDE_SLUG_SRC).not.toContain('class="prose');
  });

  it('lets docs-content tables scroll horizontally on narrow screens', () => {
    const tableRules = GLOBAL_CSS.match(/\.docs-content table \{[^}]*\}/g) ?? [];
    const scrollRule = tableRules.find((rule) =>
      /overflow-x:\s*auto/.test(rule),
    );
    expect(scrollRule).toBeDefined();
    expect(scrollRule).toMatch(/display:\s*block/);
    expect(scrollRule).toMatch(/max-width:\s*100%/);
  });
  it('renders a TOC from render() headings only for longer guides', () => {
    expect(GUIDE_SLUG_SRC).toContain('const { Content, headings } = await render(guide)');
    expect(GUIDE_SLUG_SRC).toContain('toc.length >= 3');
    expect(GUIDE_SLUG_SRC).toContain('data-guide-toc');
    expect(GUIDE_SLUG_SRC).toContain('href={`#${h.slug}`}');
  });

  it('reserves expanded guide TOC geometry in CSS at desktop widths', () => {
    // The deferred docs-features script opens the TOC at >=1024px;
    // without CSS expanding it from first paint that flip pushed
    // .docs-content down (CLS 0.0544, e2e/cls.spec.ts guide 1280px).
    const tocRule = GLOBAL_CSS.match(
      /@media \(min-width: 1024px\) \{[\s\S]*?\[data-guide-toc\]:not\(\[data-toc-user-closed\]\)::details-content \{[^}]*\}/,
    )?.[0];
    expect(tocRule).toBeDefined();
    expect(tocRule).toMatch(/content-visibility:\s*visible/);
    expect(GLOBAL_CSS).toMatch(/\[data-guide-toc\]:not\(\[data-toc-user-closed\]\) > nav \{\s*display: block;/);
    // Deliberate collapse must still work at desktop width.
    expect(SCRIPT_SRC).toContain('tocUserClosed');
  });

  it('shows a visible breadcrumb matching the BreadcrumbList schema', () => {
    for (const src of [GUIDE_SLUG_SRC, GUIDE_HUB_SRC]) {
      expect(src).toContain("t(locale, 'guides.breadcrumb')");
      expect(src).toContain('aria-current="page"');
      expect(src).toContain('breadcrumbListSchema(');
    }
    // Article schema already existed; the visible nav must not duplicate it.
    expect(GUIDE_SLUG_SRC.match(/breadcrumbListSchema\(/g)).toHaveLength(1);
  });
});
