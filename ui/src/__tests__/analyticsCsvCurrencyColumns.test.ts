/**
 * Analytics CSV exports that list rows carrying their OWN currency must write
 * that currency, or the file invites summing minor units across denominations.
 * The top-items and low-stock exports shipped without a currency column and
 * formatted every row with the workspace code (round 102-105 fixed the same
 * class on screens; these two files were the last unlabelled ones).
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';

const downloadCsv = vi.hoisted(() => vi.fn());
vi.mock('@/utils/export-csv', () => ({ downloadCsv }));

import { exportTopItemsCsv, exportLowStockCsv } from '@/features/analytics/utils/analyticsCardCsv';

const fmtIn = (minor: number, code: string) => `${code} ${minor}`;
const getString = (id: string) => id;

beforeEach(() => downloadCsv.mockClear());

describe('analytics CSV exports name each row currency', () => {
  it('writes the currency of a top-items row and formats it in that currency', () => {
    exportTopItemsCsv(
      [{ product_id: 'p1', sku: 'BEANS', name: 'Beans', currency: 'USD', total_qty: 3, total_minor: 500000, cogs_minor: 0, gross_profit_minor: 0, gross_margin_percent: 0 }],
      '2026-12-01', '2026-12-01', fmtIn, getString,
    );
    const columns = downloadCsv.mock.calls[0]![1] as Array<{ key: string }>;
    const rows = downloadCsv.mock.calls[0]![2] as Array<Record<string, string>>;
    expect(columns.map((c) => c.key)).toContain('currency');
    expect(rows[0]!['currency']).toBe('USD');
    expect(rows[0]!['revenue']).toBe('USD 500000');
  });

  it('writes the currency of a low-stock row and prices the restock in it', () => {
    exportLowStockCsv(
      [{ product_id: 'p2', sku: 'GULA', name: 'Gula', currency: 'IDR', current_qty: 1, threshold: 5, price_minor: 30000, cost_minor: 20000 }],
      '2026-12-01', '2026-12-01', fmtIn, getString,
    );
    const columns = downloadCsv.mock.calls[0]![1] as Array<{ key: string }>;
    const rows = downloadCsv.mock.calls[0]![2] as Array<Record<string, string>>;
    expect(columns.map((c) => c.key)).toContain('currency');
    expect(rows[0]!['currency']).toBe('IDR');
    // 4 units short at 20.000 minor each, priced in the row's own currency.
    expect(rows[0]!['cost']).toBe('IDR 80000');
  });
});