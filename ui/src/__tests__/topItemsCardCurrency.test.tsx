/**
 * A report row is denominated in its OWN currency, and the analytics card must
 * say so.
 *
 * `TopProductRow` and `MenuEngineeringRow` (`ui/src/api/reports.ts`) both carry
 * `currency` with an explicit instruction: "Format with THIS code, never the
 * workspace default — that is what previously labelled a USD row as Rp." The
 * card used the workspace-currency `short()`, so under an IDR workspace a USD
 * 50.00 row rendered as ~"Rp 50" — an understatement of 100x, on the card whose
 * whole job is ranking revenue.
 *
 * The rows are supplied by mocking the card's data hook; the currency context is
 * a real `CurrencyProvider` pinned to IDR, so the assertion exercises the real
 * `useMoney`/`fmtIn` formatting rather than a stub of it.
 */
import { screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';

const rows = [
  { product_id: 'p-1', sku: 'ESPRESSO', name: 'Espresso', currency: 'USD', total_qty: 7, total_minor: 5000 },
];

vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardDataCompare: () => ({ data: rows, prev: null, error: null }),
  rowDeltas: (r: unknown[]) => r,
}));
vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

describe('TopItemsCard row currency', () => {
  it('formats a USD row in USD even when the workspace currency is IDR', async () => {
    const { TopItemsCard } = await import('@/features/analytics/cards/TopItemsCard');
    const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
    renderWithFluentSync(
      <CurrencyProvider fallback="IDR">
        <TopItemsCard q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }} title="Top items" />
      </CurrencyProvider>,
      analyticsFtl,
    );
    // USD 5000 minor units = $50.00. Under the workspace-currency bug the same
    // row rendered as "IDR 5K" — the workspace's compact format over IDR minor
    // digits, so both the code and the magnitude were wrong (RED before the fix:
    // found "IDR 5K · 7x" instead).
    expect(await screen.findByText(/\$50\.00/)).toBeInTheDocument();
    expect(screen.queryByText(/IDR\s*5K/)).toBeNull();
  });
});
