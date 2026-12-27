// ── analyticsExport unit tests ─────────────────────────────────────
//
// The screen's export surface: the heatmap CSV shaped by the card's effective
// granularity, and the cache-key label. AnalyticsScreen.test.tsx only ever
// exported MONTHLY (its fixture answers daily rows), so the yearly branch and
// the weekly hourly grid — including the day-of-week remap and the zero-padded
// hour — had never produced a CSV at all.

import { beforeEach, describe, expect, it, vi } from 'vitest';

const { mockDownload } = vi.hoisted(() => ({ mockDownload: vi.fn() }));

vi.mock('@/utils/export-csv', () => ({ downloadCsv: mockDownload }));

import type {
  DailyRevenueRow,
  HourlyHeatmapRow,
  WeeklyRevenueRow,
} from '@/api/reports';
import { exportHeatmapCsv, shortCacheLabel } from '@/features/analytics/utils/analyticsExport';

function daily(date: string, minor: number, count: number, currency = 'USD'): DailyRevenueRow {
  return { date, total_minor: minor, currency, sale_count: count } as unknown as DailyRevenueRow;
}

function weekly(weekStart: string, minor: number, count: number, currency = 'USD'): WeeklyRevenueRow {
  return { week_start: weekStart, total_minor: minor, currency, sale_count: count } as unknown as WeeklyRevenueRow;
}

function hourly(dayOfWeek: number, hour: number, minor: number, count: number): HourlyHeatmapRow {
  return { day_of_week: dayOfWeek, hour, total_minor: minor, sale_count: count } as unknown as HourlyHeatmapRow;
}

const getString = (id: string) => `T:${id}`;
const fmt = (minor: number) => `fmt(${minor})`;

function downloaded(): [string, Array<{ key: string; label: string }>, Array<Record<string, unknown>>] {
  const call = mockDownload.mock.calls[0];
  if (!call) throw new Error('downloadCsv was not called');
  return call as unknown as [string, Array<{ key: string; label: string }>, Array<Record<string, unknown>>];
}

beforeEach(() => {
  mockDownload.mockReset();
});

describe('exportHeatmapCsv', () => {
  it('sums the daily rows per date for a monthly heatmap', () => {
    exportHeatmapCsv('monthly', {
      daily: [daily('2026-03-02', 1000, 2), daily('2026-03-02', 500, 1, 'IDR'), daily('2026-03-03', 700, 4)],
      hourly: [],
      weekly: [],
    }, '2026-03-01', '2026-03-31', fmt, getString);

    const [filename, columns, rows] = downloaded();
    expect(filename).toBe('heatmap-2026-03-01-to-2026-03-31.csv');
    expect(columns.map((c) => c.key)).toEqual(['date', 'sales', 'orders']);
    expect(columns.map((c) => c.label)).toEqual([
      'T:analytics-export-col-date', 'T:analytics-export-col-sales', 'T:analytics-export-col-orders',
    ]);
    // One row per calendar date, currencies folded together — the same
    // normalization the intensity builders apply, so the CSV and the heatmap
    // can never disagree about a day's revenue.
    expect(rows).toEqual([
      { date: '2026-03-02', sales: 'fmt(1500)', orders: '3' },
      { date: '2026-03-03', sales: 'fmt(700)', orders: '4' },
    ]);
  });

  it('sums the weekly rows per week start for a yearly heatmap', () => {
    exportHeatmapCsv('yearly', {
      daily: [],
      hourly: [],
      weekly: [
        weekly('2026-01-05', 900, 3),
        weekly('2026-01-05', 100, 1, 'EUR'),
        weekly('2026-01-12', 250, 2),
      ],
    }, '2026-01-01', '2026-12-31', fmt, getString);

    const [filename, columns, rows] = downloaded();
    expect(filename).toBe('heatmap-2026-01-01-to-2026-12-31.csv');
    expect(columns.map((c) => c.key)).toEqual(['week', 'sales', 'orders']);
    expect(columns.map((c) => c.label)).toEqual([
      'T:analytics-export-col-week', 'T:analytics-export-col-sales', 'T:analytics-export-col-orders',
    ]);
    expect(rows).toEqual([
      { week: '2026-01-05', sales: 'fmt(1000)', orders: '4' },
      { week: '2026-01-12', sales: 'fmt(250)', orders: '2' },
    ]);
  });

  it('exports the 7x24 hourly grid for a weekly heatmap', () => {
    // The wire's day_of_week is the JS convention (0 = Sunday), while
    // DAY_LABEL_KEYS starts at Monday, so the index is (d + 6) % 7: 1 is
    // Monday and 0 is Sunday. Hour 5 must print zero-padded.
    exportHeatmapCsv('weekly', {
      daily: [],
      hourly: [hourly(1, 5, 1200, 3), hourly(0, 23, 800, 1)],
      weekly: [],
    }, '2026-03-02', '2026-03-08', fmt, getString);

    const [, columns, rows] = downloaded();
    expect(columns.map((c) => c.key)).toEqual(['day', 'hour', 'sales', 'orders']);
    expect(rows).toEqual([
      { day: 'T:day-monday', hour: '05', sales: 'fmt(1200)', orders: '3' },
      { day: 'T:day-sunday', hour: '23', sales: 'fmt(800)', orders: '1' },
    ]);
  });

  it('treats daily and custom as the weekly hourly grid', () => {
    for (const g of ['daily', 'custom'] as const) {
      mockDownload.mockReset();
      exportHeatmapCsv(g, { daily: [daily('2026-03-02', 1, 1)], hourly: [hourly(2, 0, 400, 1)], weekly: [] },
        'from', 'to', fmt, getString);
      const [, columns, rows] = downloaded();
      expect(columns.map((c) => c.key)).toEqual(['day', 'hour', 'sales', 'orders']);
      expect(rows).toHaveLength(1);
      expect(rows[0]).toEqual({ day: 'T:day-tuesday', hour: '00', sales: 'fmt(400)', orders: '1' });
    }
  });
});

// ── Ceiling, measured ─────────────────────────────────────────────
//
// AnalyticsExport.ts:84 has a fallback: 'dayLabels[(day_of_week + 6) % 7] ??
// String(day_of_week)'. DAY_LABEL_KEYS is a fixed 7-element array and
// getString is typed to return a string, so map() always produces a string
// and the ?? arm is unreachable (an empty string is not nullish).

describe('shortCacheLabel', () => {
  it('returns the card id for a card cache key', () => {
    expect(shortCacheLabel('card:revenue:retail:daily:2026-03-01')).toBe('revenue');
  });

  it('falls back to the first segment for a query key', () => {
    // Query keys are the other half of the debug readout; before this case
    // only card keys had ever reached the helper.
    expect(shortCacheLabel('query:retail:daily:2026-03-01')).toBe('query');
  });

  it('returns the whole key when there is no separator', () => {
    expect(shortCacheLabel('lonely')).toBe('lonely');
  });
});
