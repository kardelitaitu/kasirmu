/**
 * AOV is revenue ÷ orders, so both sides must share one denomination.
 *
 * The loader used to sum every `(day, currency)` row into one revenue figure and
 * one order count, then divide — `60000 / 7 = 8571` for USD 100.00 + IDR 50 000
 * across 7 orders, an average that is true in no currency. The trend slice now
 * carries `totalsByCurrency`; this asserts the card spends it.
 */
import { screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import type { AovTrend } from '@/features/analytics/analytics-data';

const trend: AovTrend = {
  buckets: [
    { label: '07-27', value: 5000, currency: 'USD' },
    { label: '07-27', value: 10000, currency: 'IDR' },
  ],
  totalsByCurrency: [
    { currency: 'USD', total_minor: 10000, total_orders: 2 },
    { currency: 'IDR', total_minor: 50000, total_orders: 5 },
  ],
  total_minor: 0,
  total_orders: 0,
};

// The card's job here is the money, not the canvas: stub the ECharts wrapper
// (its own tests cover the option builder, and this suite has no chart harness).
vi.mock('@/features/analytics/charts/AovTrendChart', () => ({
  AovTrendChart: () => <div data-testid="aov-chart" />,
}));
vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardDataCompare: () => ({ data: trend, prev: null, error: null }),
  rowDeltas: (r: unknown[]) => r,
}));
vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

describe('AovCard currency', () => {
  it('shows each currency’s own weighted AOV, never the cross-code division', async () => {
    const { AovCard } = await import('@/features/analytics/cards/AovCard');
    const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
    renderWithFluentSync(
      <CurrencyProvider fallback="IDR">
        <AovCard q={{ workspace: 'retail', granularity: 'custom', from: '2026-07-27', to: '2026-07-27', sessionToken: '' }} title="AOV" />
      </CurrencyProvider>,
      analyticsFtl,
    );
    // USD 100.00 / 2 = $50.00 and IDR 50 000 / 5 = 10 000 both appear (the
    // Fluent locale here is en-US, so IDR groups with commas).
    const body = document.body.textContent ?? '';
    expect(body).toContain('$50.00');
    expect(body).toContain('IDR');
    expect(body).toMatch(/10,000/);
    // The mixed division (60000 / 7 = 8571) must not.
    expect(body).not.toContain('85.71');
  });
});
