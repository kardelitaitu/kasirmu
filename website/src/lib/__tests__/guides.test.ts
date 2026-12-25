import { describe, expect, it } from 'vitest';
import { guideAlternatePath, guideHubPath, guidePath, guideSegment } from '../guides';

/**
 * Guide URL shape pins. The segment is translated (panduan/guides), so
 * hub and hreflang-alternate paths must use the TARGET locale's segment
 * — pointing /id/panduan/x/ at /en/panduan/x/ would 404 and fail the
 * reciprocity check.
 */
describe('guides paths', () => {
  it('hub path uses the translated segment per locale', () => {
    expect(guideHubPath('id')).toBe('/id/panduan/');
    expect(guideHubPath('en')).toBe('/en/guides/');
  });

  it('alternate path is locale-less with the other locale segment', () => {
    expect(guideAlternatePath('id', 'aplikasi-kasir-offline')).toBe(
      'panduan/aplikasi-kasir-offline',
    );
    expect(guideAlternatePath('en', 'offline-pos-app')).toBe('guides/offline-pos-app');
  });

  it('unknown locales fall back to the guides segment everywhere', () => {
    expect(guideSegment('fr')).toBe('guides');
    expect(guideHubPath('fr')).toBe('/fr/guides/');
    expect(guidePath('fr', 'x')).toBe('/fr/guides/x/');
    expect(guideAlternatePath('fr', 'x')).toBe('guides/x');
  });
});
