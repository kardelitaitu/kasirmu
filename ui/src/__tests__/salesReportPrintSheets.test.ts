import { describe, it, expect } from 'vitest';
import { buildSalesReportPrintSheets } from '@/features/reports/salesReportPrint';
import type { TopProductRow } from '@/api/reports';

const product = (name: string, currency: string, total_minor: number, total_qty = 1): TopProductRow => ({
  product_id: `p-${name}`,
  sku: name.toUpperCase(),
  name,
  currency,
  total_qty,
  total_minor,
  cogs_minor: 0,
  gross_profit_minor: total_minor,
  gross_margin_percent: 100,
});

describe('buildSalesReportPrintSheets', () => {
  it('prints ONE sheet per currency instead of a summed total in the first currency', () => {
    // The measured defect: IDR 100000 + USD 5000 used to print "Rp 105.000".
    const sheets = buildSalesReportPrintSheets(
      [
        { currency: 'IDR', total_minor: 100_000 },
        { currency: 'USD', total_minor: 5_000 },
      ],
      [product('Kopi', 'IDR', 100_000), product('Latte', 'USD', 5_000)],
    );

    expect(sheets).toHaveLength(2);
    expect(sheets[0]).toMatchObject({ currency: 'IDR', subtotalMinor: 100_000 });
    expect(sheets[1]).toMatchObject({ currency: 'USD', subtotalMinor: 5_000 });
    // No sheet may print 105000 in any currency: that number was never true.
    expect(sheets.map((s) => s.subtotalMinor)).not.toContain(105_000);
  });

  it('keeps each product on its own currency sheet', () => {
    const sheets = buildSalesReportPrintSheets(
      [
        { currency: 'IDR', total_minor: 100_000 },
        { currency: 'USD', total_minor: 5_000 },
      ],
      [product('Kopi', 'IDR', 100_000), product('Latte', 'USD', 5_000)],
    );
    expect(sheets[0]!.items.map((i) => i.name)).toEqual(['Kopi']);
    expect(sheets[1]!.items.map((i) => i.name)).toEqual(['Latte']);
  });

  it('yields exactly one sheet for a single-currency period (unchanged output)', () => {
    const sheets = buildSalesReportPrintSheets(
      [{ currency: 'IDR', total_minor: 250_000 }],
      [product('Kopi', 'IDR', 150_000), product('Teh', 'IDR', 100_000)],
    );
    expect(sheets).toHaveLength(1);
    expect(sheets[0]!.subtotalMinor).toBe(250_000);
    expect(sheets[0]!.items).toHaveLength(2);
  });
});
