import { describe, it, expect } from 'vitest';
import { sumRowsByCurrency, joinPerCurrency, shareWithinCurrency, groupRowsByCurrency } from '@/features/reports/dashboardCategoryTotals';

const format = (minor: number, currency: string) => `${currency}:${minor}`;

describe('dashboard category totals', () => {
  it('sums per currency instead of one mixed number', () => {
    const sums = sumRowsByCurrency([
      { currency: 'IDR', total_minor: 100_000 },
      { currency: 'USD', total_minor: 5_000 },
      { currency: 'IDR', total_minor: 20_000 },
    ]);
    expect(sums).toEqual([
      { currency: 'IDR', total_minor: 120_000 },
      { currency: 'USD', total_minor: 5_000 },
    ]);
    // 105000 was the false mixed total the donut used to print.
    expect(sums.map((s) => s.total_minor)).not.toContain(105_000);
  });

  it('labels each currency with its own formatter and joins them', () => {
    expect(
      joinPerCurrency(
        [
          { currency: 'IDR', total_minor: 120_000 },
          { currency: 'USD', total_minor: 5_000 },
        ],
        format,
      ),
    ).toBe('IDR:120000 · USD:5000');
  });

  it('skips a row with no currency rather than inventing a denomination', () => {
    expect(sumRowsByCurrency([{ currency: '', total_minor: 999 }])).toEqual([]);
  });
});

describe('shareWithinCurrency', () => {
  const rows = [
    { category_name: 'Coffee', total_minor: 100_000, currency: 'IDR' },
    { category_name: 'Tea', total_minor: 300_000, currency: 'IDR' },
    { category_name: 'Beans', total_minor: 5_000, currency: 'USD' },
  ];

  it('divides by the category own currency total, not the mixed total', () => {
    // 100000 of IDR 400000 = 25%. Against the mixed 405000 it would be 24.7%.
    expect(shareWithinCurrency(rows, 'Coffee')).toBeCloseTo(25, 5);
    expect(shareWithinCurrency(rows, 'Beans')).toBeCloseTo(100, 5);
  });

  it('the mixed-total denominator it replaced reports a different share', () => {
    // The old code divided by 100000+300000+5000 = 405000 (IDR minor units plus
    // USD minor units) and printed 24.7% for Coffee. The inequality is what makes
    // the case above discriminating rather than merely arithmetic.
    const mixed = rows.reduce((s, r) => s + r.total_minor, 0);
    expect((100_000 / mixed) * 100).not.toBeCloseTo(25, 1);
  });

  it('returns null for an unknown category or a zero currency total', () => {
    expect(shareWithinCurrency(rows, 'Nope')).toBeNull();
    expect(shareWithinCurrency([{ category_name: 'X', total_minor: 0, currency: 'IDR' }], 'X')).toBeNull();
  });
});

describe('groupRowsByCurrency', () => {
  it('groups rows by their own code, preserving first-seen order', () => {
    const groups = groupRowsByCurrency([
      { currency: 'USD', total_minor: 5000 },
      { currency: 'IDR', total_minor: 100000 },
      { currency: 'USD', total_minor: 2500 },
    ]);
    expect(groups.map((g) => g.currency)).toEqual(['USD', 'IDR']);
    expect(groups[0]?.rows).toHaveLength(2);
    expect(groups[1]?.rows).toHaveLength(1);
  });

  it('attributes a blank currency to the fallback, or drops it when there is none', () => {
    expect(groupRowsByCurrency([{ currency: '', total_minor: 700 }], 'IDR')).toEqual([
      { currency: 'IDR', rows: [{ currency: '', total_minor: 700 }] },
    ]);
    expect(groupRowsByCurrency([{ currency: '  ', total_minor: 700 }])).toEqual([]);
  });
});
