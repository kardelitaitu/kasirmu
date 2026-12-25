import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * Pins for /llms-full.txt: generated from the content collections (never a
 * hand-copied corpus), both locales, noindex header parity with /llms.txt.
 * The built-output size/coverage assertion lives in the build verification;
 * here we pin the source contract so a refactor cannot silently shrink it
 * to one locale or drop a collection.
 */
const root = join(import.meta.dirname, '..', '..');
const endpoint = readFileSync(join(root, 'src/pages/llms-full.txt.ts'), 'utf8');
const headers = readFileSync(join(root, 'public/_headers'), 'utf8');

describe('llms-full.txt', () => {
  it('is a prerendered endpoint generated from both collections', () => {
    expect(endpoint).toContain('export const prerender = true');
    expect(endpoint).toContain("getCollection('docs')");
    expect(endpoint).toContain("getCollection('guides')");
    expect(endpoint).toContain('pricingFor(locale)');
  });

  it('covers both locales and cites a source URL per entry', () => {
    expect(endpoint).toContain("['id', 'en']");
    expect(endpoint).toContain('Source: ${SITE}${guidePath(locale, slug)}');
    expect(endpoint).toContain('Source: ${SITE}/${locale}/docs/${slug}/');
  });

  it('is noindexed via _headers, like llms.txt (never robots Disallow)', () => {
    expect(headers).toMatch(/\/llms-full\.txt\n\s+X-Robots-Tag: noindex/);
    const robots = readFileSync(join(root, 'public/robots.txt'), 'utf8');
    expect(robots).not.toContain('Disallow: /llms');
  });

  it('corpus on disk is non-trivial in both locales', () => {
    for (const locale of ['id', 'en']) {
      const guides = readdirSync(join(root, 'src/content/guides', locale));
      const docs = readdirSync(join(root, 'src/content/docs', locale));
      expect(guides.length).toBeGreaterThan(10);
      expect(docs.length).toBeGreaterThan(10);
    }
  });
});
