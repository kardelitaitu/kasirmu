import { describe, it, expect } from 'vitest';
import { relatedGuides, type RelatedGuideInput } from '../lib/related-guides.ts';

/**
 * Related guides must be related. The slug page used to take the first
 * four other guides in collection order, so most articles carried the
 * identical list regardless of topic. Ranking: shared commercialParent
 * (the frontmatter field naming the page a guide supports — the closest
 * thing guides have to a category; the schema has no tags), then
 * keyword overlap over title/target/description, then the guide's own
 * `order`, then id — fully deterministic, with zero-score guides still
 * filling the list in that stable order rather than vanishing.
 */

const guide = (over: Partial<RelatedGuideInput> & { id: string }): RelatedGuideInput => ({
  title: '',
  description: '',
  order: 0,
  ...over,
});

describe('relatedGuides', () => {
  it('ranks a topical match ahead of collection order', () => {
    const current = guide({
      id: 'en/qris',
      title: 'How to Accept QRIS Payments at the POS',
      description: 'Static vs dynamic QR, MDR fees, reconciliation.',
      target: 'accept qris payments',
      commercialParent: 'kasir-qris',
      order: 6,
    });
    const unrelatedFirst = guide({
      id: 'en/offline',
      title: 'Offline POS: Keep Selling When the Internet Drops',
      description: 'Sales stored on the device and synced later.',
      target: 'offline pos app',
      commercialParent: 'kasir-gratis',
      order: 1,
    });
    const topicalLater = guide({
      id: 'en/payments',
      title: 'QRIS and E-Wallet Payments Explained',
      description: 'Dynamic QR codes, MDR fees and settlement timing.',
      target: 'qris e-wallet payments',
      commercialParent: 'features',
      order: 9,
    });
    const result = relatedGuides(current, [unrelatedFirst, topicalLater], 2);
    expect(result.map((g) => g.id)).toEqual(['en/payments', 'en/offline']);
  });

  it('ranks a shared commercialParent ahead of keyword overlap alone', () => {
    const current = guide({
      id: 'en/a',
      title: 'Stock Reports for Minimarkets',
      description: 'Inventory reports and stock audits.',
      commercialParent: 'minimarket',
      order: 5,
    });
    const keywordOnly = guide({
      id: 'en/b',
      title: 'Stock Reports and Inventory Audits',
      description: 'Inventory stock reports audits minimarkets.',
      commercialParent: 'features',
      order: 1,
    });
    const sameParent = guide({
      id: 'en/c',
      title: 'Expiry Dates on the Shelf',
      description: 'FIFO rotation for packaged goods.',
      commercialParent: 'minimarket',
      order: 8,
    });
    const result = relatedGuides(current, [keywordOnly, sameParent], 2);
    expect(result[0].id).toBe('en/c');
  });

  it('excludes the guide itself', () => {
    const current = guide({ id: 'en/a', title: 'QRIS', commercialParent: 'kasir-qris' });
    const other = guide({ id: 'en/b', title: 'QRIS fees', commercialParent: 'kasir-qris' });
    expect(relatedGuides(current, [current, other]).map((g) => g.id)).toEqual(['en/b']);
  });

  it('falls back deterministically by order then id when nothing matches', () => {
    const current = guide({ id: 'en/current', title: 'Zebra husbandry', order: 1 });
    const candidates = [
      guide({ id: 'en/zeta', title: 'Alpha', order: 3 }),
      guide({ id: 'en/beta', title: 'Beta', order: 2 }),
      guide({ id: 'en/alpha', title: 'Gamma', order: 2 }),
    ];
    const first = relatedGuides(current, candidates, 3).map((g) => g.id);
    const second = relatedGuides(current, [...candidates].reverse(), 3).map((g) => g.id);
    expect(first).toEqual(['en/alpha', 'en/beta', 'en/zeta']);
    expect(second).toEqual(first);
  });

  it('respects the limit', () => {
    const current = guide({ id: 'en/a', title: 'QRIS' });
    const candidates = Array.from({ length: 8 }, (_, i) =>
      guide({ id: `en/g${i}`, title: `QRIS guide ${i}`, order: i }),
    );
    expect(relatedGuides(current, candidates, 4)).toHaveLength(4);
    expect(relatedGuides(current, candidates, 0)).toHaveLength(0);
  });
});
