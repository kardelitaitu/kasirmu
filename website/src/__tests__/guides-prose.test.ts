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

const GLOBAL_CSS = readFileSync(
  join(import.meta.dirname, '..', 'styles', 'global.css'),
  'utf-8',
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
});
