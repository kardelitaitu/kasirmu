/**
 * Rows on the Top Items card are per (product, currency) (REP-06), so the card's
 * ranking has to live inside ONE denomination. Row 108 taught it to FORMAT each
 * row in its own currency, but the ORDER and the bar lengths still came from the
 * backend's mixed ordering by `total_minor`: a product invoiced in rupiah
 * outranks a genuinely larger dollar line because 1.000.000 > 500.000, and the
 * 'Top Product' KPI named the inflated row without saying which currency won.
 */
import { screen, within } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';

const rows = [
  { product_id: 'p-1', sku: 'KOPI', name: 'Kopi Susu', currency: 'IDR', total_qty: 12, total_minor: 1000000 },
  { product_id: 'p-2', sku: 'BEANS', name: 'Beans', currency: 'USD', total_qty: 3, total_minor: 500000 },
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

async function renderCard() {
  const { TopItemsCard } = await import('@/features/analytics/cards/TopItemsCard');
  const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
  renderWithFluentSync(
    <CurrencyProvider fallback="IDR">
      <TopItemsCard q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }} title="Top items" />
    </CurrencyProvider>,
    analyticsFtl,
  );
}

describe('TopItemsCard ranking across currencies', () => {
  it('ranks each currency on its own list instead of comparing minor units', async () => {
    await renderCard();
    const lists = screen.getAllByRole('list');
    expect(lists.length, 'one ranking per currency').toBe(2);

    const idrList = lists.find((l) => /IDR/.test(l.getAttribute('aria-label') ?? ''));
    const usdList = lists.find((l) => /USD/.test(l.getAttribute('aria-label') ?? ''));
    expect(idrList).toBeTruthy();
    expect(usdList).toBeTruthy();

    // Each list holds only its own denomination's rows.
    expect(within(idrList!).getByText('Kopi Susu')).toBeInTheDocument();
    expect(within(idrList!).queryByText('Beans')).toBeNull();
    expect(within(usdList!).getByText('Beans')).toBeInTheDocument();
    expect(within(usdList!).queryByText('Kopi Susu')).toBeNull();
  });

  it('names the top product of each currency instead of one cross-currency winner', async () => {
    await renderCard();
    const value = document.querySelector('.analytics-kpi-value')!;
    expect(value.textContent).toContain('Kopi Susu (IDR)');
    expect(value.textContent).toContain('Beans (USD)');
  });
});