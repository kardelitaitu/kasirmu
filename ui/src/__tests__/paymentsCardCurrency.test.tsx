/**
 * A payment-method row is denominated in its OWN currency.
 *
 * `PaymentMethodRow` (`ui/src/api/reports.ts:299-305`) documents "one row per
 * method AND currency (REP-06)", and the card summed every row into one figure
 * before taking each method's share of it — so a rupiah method and a dollar
 * method were added into a number true in no currency, and the two shares were
 * computed by dividing across denominations.
 *
 * The rows come from a mocked data hook; `CurrencyProvider` is pinned to IDR so
 * the assertion exercises the real `useMoney`/`fmtIn` formatting.
 */
import { screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import type { PaymentMethodRow } from '@/api/reports';

const rows = [
  { payment_method: 'cash', currency: 'USD', total_minor: 10000, sale_count: 2 },
  { payment_method: 'cash', currency: 'IDR', total_minor: 50000, sale_count: 3 },
] satisfies PaymentMethodRow[];

vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardDataCompare: () => ({ data: rows, prev: null, error: null }),
  rowDeltas: (r: unknown[]) => r,
}));

vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

describe('PaymentsCard row currency', () => {
  it('draws one mix per currency instead of summing the codes', async () => {
    const { PaymentsCard } = await import('@/features/analytics/cards/PaymentsCard');
    const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
    renderWithFluentSync(
      <CurrencyProvider fallback="IDR">
        <PaymentsCard q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }} title="Payments" />
      </CurrencyProvider>,
      analyticsFtl,
    );
    const mixes = await screen.findAllByTestId('payment-mix');
    expect(mixes.map((m) => m.getAttribute('data-currency'))).toEqual(['USD', 'IDR']);
    // The mixed total (60000 minor) must not appear as one amount.
    expect(document.body.textContent ?? '').not.toContain('60,000');
  });
});
