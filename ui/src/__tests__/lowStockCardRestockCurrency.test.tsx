/**
 * The low-stock card's 'Restock cost' KPI multiplied units by cost and summed
 * the products' minor units across every currency, then formatted the total in
 * the WORKSPACE currency — two false claims in one number (a sum that exists in
 * no denomination, labelled as one). LowStockAlert carries `currency` per row.
 */
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';

const alerts = [
  { product_id: 'p-1', sku: 'MILK', name: 'Milk', current_qty: 2, threshold: 10, currency: 'USD', price_minor: 500, cost_minor: 300 },
  { product_id: 'p-2', sku: 'GULA', name: 'Gula', current_qty: 1, threshold: 5, currency: 'IDR', price_minor: 30000, cost_minor: 20000 },
];

vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardData: () => ({ data: alerts, error: null }),
  useCardDataCompare: () => ({ data: alerts, prev: null, error: null }),
  rowDeltas: (r: unknown[]) => r,
}));
vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

describe('LowStockCard restock cost across currencies', () => {
  it('prices each currency on its own instead of one mixed workspace total', async () => {
    const { LowStockCard } = await import('@/features/analytics/cards/LowStockCard');
    const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
    renderWithFluentSync(
      <CurrencyProvider fallback="IDR">
        <LowStockCard q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }} title="Low stock" />
      </CurrencyProvider>,
      analyticsFtl,
    );
    const kpi = document.querySelector('.analytics-kpi-value')!;
    // 8 short at $3.00 = $24.00; 4 short at Rp 20.000 = Rp 80.000. The
    // formatter names the ISO code (IDR), not the local symbol.
    expect(kpi.textContent).toMatch(/\$24\.00/);
    expect(kpi.textContent).toMatch(/IDR\s?80[,.]000/);
    // The pre-fix figure: one workspace-code total summing both currencies.
    expect(kpi.textContent).not.toMatch(/IDR\s?82[,.]400/);
    expect(kpi.textContent).toContain(' · ');
  });
});