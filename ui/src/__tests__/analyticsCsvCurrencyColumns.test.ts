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

import { exportStaffCsv, exportPaymentsCsv, exportTopItemsCsv, exportLowStockCsv } from '@/features/analytics/utils/analyticsCardCsv';

const fmtIn = (minor: number, code: string) => `${code} ${minor}`;
// The workspace formatter is still used for store-currency aggregates.
const fmtWs = (minor: number) => `WS ${minor}`;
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

  it('prices a payments row in the currency that row is denominated in', () => {
    // PaymentMethodRow is documented 'one row per method AND currency'
    // (ui/src/api/reports.ts:299-305). Before round 107 the export had no
    // currency column and formatted every amount with the workspace code.
    exportPaymentsCsv(
      [
        { currency: 'USD', payment_method: 'cash', total_minor: 500000, sale_count: 4 },
        { currency: 'IDR', payment_method: 'cash', total_minor: 2000000, sale_count: 9 },
      ],
      '2026-12-01', '2026-12-01', fmtIn, getString,
    );
    const columns = downloadCsv.mock.calls[0]![1] as Array<{ key: string }>;
    const rows = downloadCsv.mock.calls[0]![2] as Array<Record<string, string>>;
    expect(columns.map((c) => c.key)).toEqual(['method', 'currency', 'sales', 'orders']);
    expect(rows.map((r) => r['currency'])).toEqual(['USD', 'IDR']);
    expect(rows[0]!['sales']).toBe('USD 500000');
    expect(rows[1]!['sales']).toBe('IDR 2000000');
  });

  it('prices a staff sale total in the code its row names', () => {
    // The staff export already carried a currency column (one row per staff
    // AND currency), yet formatted both amounts with the workspace code: a USD
    // row read 'USD' in one cell and a rupiah-formatted amount beside it.
    exportStaffCsv(
      'staff-performance',
      [{
        user_id: 'u-1',
        display_name: 'Ayu',
        shift_count: 2,
        closed_shift_count: 2,
        shift_sales_minor: 700000,
        sale_count: 11,
        sale_totals_by_currency: [
          { currency: 'USD', sale_total_minor: 500000, sale_count: 4 },
          { currency: 'IDR', sale_total_minor: 2000000, sale_count: 7 },
        ],
      }],
      '2026-12-01', '2026-12-01', fmtWs, fmtIn, getString,
    );
    const rows = downloadCsv.mock.calls[0]![2] as Array<Record<string, string>>;
    expect(rows).toHaveLength(2);
    expect(rows[0]!['currency']).toBe('IDR');
    expect(rows[0]!['sale_total']).toBe('IDR 2000000');
    expect(rows[1]!['currency']).toBe('USD');
    expect(rows[1]!['sale_total']).toBe('USD 500000');
  });
});