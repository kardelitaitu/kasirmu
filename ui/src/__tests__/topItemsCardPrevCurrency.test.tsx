/**
 * The top-items comparison delta needs BOTH periods in one currency.
 *
 * `TopItemsCard` had no currency guard at all: `total` summed every current
 * row's `total_minor` and `prevTotal` every previous row's, across the per-
 * (product, currency) rows REP-06 introduced. The chip therefore compared a
 * rupiah-plus-dollar sum against another one — a percentage of two numbers that
 * are not money in any single currency.
 */
import { screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import type { TopProductRow } from '@/api/reports';

const currentRows = [
  { name: "Widget", total_qty: 3, total_minor: 12000, currency: "USD", product_id: "p-1", sku: "W-1", cogs_minor: 0, gross_profit_minor: 12000, gross_margin_percent: 100 },
] satisfies TopProductRow[];

const mixedPrevRows = [
  { name: "Widget", total_qty: 2, total_minor: 10000, currency: "USD", product_id: "p-1", sku: "W-1", cogs_minor: 0, gross_profit_minor: 10000, gross_margin_percent: 100 },
  { name: "Widget", total_qty: 4, total_minor: 50000, currency: "IDR", product_id: "p-1", sku: "W-1", cogs_minor: 0, gross_profit_minor: 50000, gross_margin_percent: 100 },
] satisfies TopProductRow[];

const singlePrevRows = [
  { name: "Widget", total_qty: 2, total_minor: 10000, currency: "USD", product_id: "p-1", sku: "W-1", cogs_minor: 0, gross_profit_minor: 10000, gross_margin_percent: 100 },
] satisfies TopProductRow[];

let prevRows: TopProductRow[] = mixedPrevRows;

vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardDataCompare: () => ({ data: currentRows, prev: prevRows, error: null }),
  rowDeltas: (r: unknown[]) => r,
}));

vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

async function renderCard() {
  const { TopItemsCard } = await import('@/features/analytics/cards/TopItemsCard');
  const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
  renderWithFluentSync(
    <CurrencyProvider fallback="IDR">
      <TopItemsCard
        q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }}
        title="Top items"
        compare
      />
    </CurrencyProvider>,
    analyticsFtl,
  );
}

describe('TopItemsCard comparison delta', () => {
  it('draws no delta when the baseline spans two currencies', async () => {
    prevRows = mixedPrevRows;
    await renderCard();
    await screen.findAllByText('Widget');
    expect(document.querySelector('.analytics-delta')).toBeNull();
  });

  it('draws the delta when both periods share one currency', async () => {
    prevRows = singlePrevRows;
    await renderCard();
    await screen.findAllByText('Widget');
    expect(document.querySelector('.analytics-delta')).not.toBeNull();
  });
});
