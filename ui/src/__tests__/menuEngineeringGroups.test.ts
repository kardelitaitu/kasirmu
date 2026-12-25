import { describe, expect, it } from 'vitest';
import type { MenuEngineeringRow } from '@/api/reports';
import {
  annotateRows,
  classifyQuadrant,
  groupMenuRows,
  medianThreshold,
} from '@/features/reports/menuEngineeringGroups';

function row(overrides: Partial<MenuEngineeringRow> & { sku: string }): MenuEngineeringRow {
  return {
    product_id: overrides.sku,
    name: overrides.sku,
    category_id: null,
    category_name: null,
    total_volume: 10,
    total_revenue_minor: 0,
    total_cost_minor: 0,
    total_margin_minor: 0,
    margin_per_unit: 0,
    unit_price_minor: 0,
    unit_cost_minor: 0,
    food_cost_percent: 0,
    currency: 'IDR',
    ...overrides,
  } as MenuEngineeringRow;
}

describe('medianThreshold — the reporting crate\'s published threshold', () => {
  it('returns the middle value for an odd count', () => {
    expect(medianThreshold([30, 10, 20])).toBe(20);
  });

  it('ceils the mean of the two middle values for an even count', () => {
    // The Rust report's own example: margins {4, 5} have an exact median of 4.5
    // and publish 5, because `4 >= 4.5` is false and `5 >= 4.5` is true.
    expect(medianThreshold([5, 4])).toBe(5);
    expect(medianThreshold([10, 20, 30, 40])).toBe(25);
  });

  it('handles a single value, an empty set and negative margins', () => {
    expect(medianThreshold([7])).toBe(7);
    expect(medianThreshold([])).toBe(0);
    expect(medianThreshold([-5, -4])).toBe(-4);
  });
});

describe('groupMenuRows — one threshold set per currency', () => {
  it('groups by the row\'s own currency, in code order', () => {
    const groups = groupMenuRows([row({ sku: 'a', currency: 'USD' }), row({ sku: 'b' })]);
    expect(groups.map((g) => g.code)).toEqual(['IDR', 'USD']);
  });

  it('computes each group\'s medians from that group alone', () => {
    const groups = groupMenuRows([
      row({ sku: 'usd-1', currency: 'USD', total_volume: 10, total_margin_minor: 500 }),
      row({ sku: 'usd-2', currency: 'USD', total_volume: 20, total_margin_minor: 100 }),
      row({ sku: 'idr-1', currency: 'IDR', total_volume: 10, total_margin_minor: 5_000_000 }),
      row({ sku: 'idr-2', currency: 'IDR', total_volume: 20, total_margin_minor: 1_000_000 }),
    ]);
    const usd = groups.find((g) => g.code === 'USD');
    const idr = groups.find((g) => g.code === 'IDR');
    expect(usd?.medianVolume).toBe(15);
    expect(usd?.medianMargin).toBe(300);
    expect(idr?.medianMargin).toBe(3_000_000);
  });
});

describe('annotateRows — a row is judged against its own currency', () => {
  // Two currencies, mirrored shapes. The USD row with the better margin (500) has
  // LOW volume (10 < 15), so it belongs in Puzzle: high margin, low volume. Judged
  // against the report's single global median (3,000,000 driven by the rupiah rows)
  // that same row falls into Dog instead -- "re-price or drop it" for a $5.00
  // contribution on a cheap item.
  const rows = [
    row({ sku: 'usd-1', currency: 'USD', total_volume: 10, total_margin_minor: 500 }),
    row({ sku: 'usd-2', currency: 'USD', total_volume: 20, total_margin_minor: 100 }),
    row({ sku: 'idr-1', currency: 'IDR', total_volume: 10, total_margin_minor: 5_000_000 }),
    row({ sku: 'idr-2', currency: 'IDR', total_volume: 20, total_margin_minor: 1_000_000 }),
  ];

  it('files the better-margin low-volume USD row as Puzzle, not Dog', () => {
    const bySku = new Map(annotateRows(rows).map((r) => [r.sku, r]));
    expect(bySku.get('usd-1')?.quadrant).toBe('Puzzle');
    expect(bySku.get('usd-2')?.quadrant).toBe('Plowhorse');
  });

  it('gives the mirrored rupiah rows the same quadrants', () => {
    const bySku = new Map(annotateRows(rows).map((r) => [r.sku, r]));
    expect(bySku.get('idr-1')?.quadrant).toBe('Puzzle');
    expect(bySku.get('idr-2')?.quadrant).toBe('Plowhorse');
  });

  it('names the group it judged the row inside', () => {
    const bySku = new Map(annotateRows(rows).map((r) => [r.sku, r]));
    expect(bySku.get('usd-1')?.groupCode).toBe('USD');
    expect(bySku.get('idr-1')?.groupCode).toBe('IDR');
  });

  it('classifies a single-currency report against the REPORT thresholds', () => {
    // With one currency the report's published medians are authoritative — they are
    // what the screen has always used — so a row above the published margin is a Star
    // even when it sits below the median of the rows that happen to be on screen.
    const single = [
      row({ sku: 'a', total_volume: 100, total_margin_minor: 2500 }),
      row({ sku: 'b', total_volume: 10, total_margin_minor: 100 }),
    ];
    const annotated = annotateRows(single, { medianVolume: 50, medianMargin: 2500 });
    expect(annotated.find((r) => r.sku === 'a')?.quadrant).toBe('Star');
    expect(annotated.find((r) => r.sku === 'b')?.quadrant).toBe('Dog');
  });

  it('ignores the published medians once a second currency is present', () => {
    // The published 3,000,000 is a rupiah-scale number; the USD row must not be
    // compared with it. Same fixture as the mirrored-quadrant cases above.
    const mixed = [
      row({ sku: 'usd-1', currency: 'USD', total_volume: 10, total_margin_minor: 500 }),
      row({ sku: 'usd-2', currency: 'USD', total_volume: 20, total_margin_minor: 100 }),
      row({ sku: 'idr-1', currency: 'IDR', total_volume: 10, total_margin_minor: 5_000_000 }),
      row({ sku: 'idr-2', currency: 'IDR', total_volume: 20, total_margin_minor: 1_000_000 }),
    ];
    const bySku = new Map(
      annotateRows(mixed, { medianVolume: 15, medianMargin: 3_000_000 }).map((r) => [r.sku, r]),
    );
    expect(bySku.get('usd-1')?.quadrant).toBe('Puzzle');
  });
});

describe('classifyQuadrant', () => {
  it('counts a row exactly on both medians as a Star', () => {
    expect(classifyQuadrant(5, 5, 5, 5)).toBe('Star');
  });
});
