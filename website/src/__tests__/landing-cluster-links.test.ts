import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import en from '../i18n/en.json';
import id from '../i18n/id.json';

/**
 * Internal-linking pin for the keyword-landing cluster.
 *
 * Audit 2026-12-26: the four keyword landings and the comparison page form
 * one search-intent cluster, but none linked to another — inbound body
 * links came only from the home-page chips and one guide each (the footer
 * aside), while the vertical landings already cross-linked. LandingPage
 * now renders the other cluster pages as related chips, and perbandingan
 * links back. This pin fails if a slug drops out of either list.
 */
const SRC = join(import.meta.dirname, '..');
const landingPage = readFileSync(join(SRC, 'components', 'LandingPage.astro'), 'utf8');
const perbandingan = readFileSync(
  join(SRC, 'pages', '[locale]', 'perbandingan.astro'),
  'utf8',
);

const LANDING_SLUGS = [
  'kasir-gratis',
  'kasir-murah',
  'kasir-qris',
  'aplikasi-kasir-android',
];

describe('keyword-landing cluster cross-links', () => {
  it('LandingPage links every other cluster page, excluding itself', () => {
    for (const slug of [...LANDING_SLUGS, 'perbandingan']) {
      expect(landingPage, `LandingPage cluster is missing ${slug}`).toContain(
        `slug: '${slug}'`,
      );
    }
    expect(landingPage).toContain('c.key !== landing');
  });

  it('perbandingan links back to every keyword landing', () => {
    for (const slug of LANDING_SLUGS) {
      expect(perbandingan, `perbandingan related list is missing ${slug}`).toContain(
        `slug: "${slug}"`,
      );
    }
  });

  it('related heading exists in both dictionaries', () => {
    expect(en.perbandingan.relatedTitle).toBeTruthy();
    expect(id.perbandingan.relatedTitle).toBeTruthy();
    expect(en.perbandingan.relatedTitle).not.toBe(id.perbandingan.relatedTitle);
  });
});
