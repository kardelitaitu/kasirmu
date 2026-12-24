/**
 * The comparison delta needs BOTH periods in one currency.
 *
 * `PaymentsCard` guarded the delta on the CURRENT period's currency groups only:
 * `prevTotal` summed every previous row, so a single-currency current period
 * compared against a mixed-currency baseline divided dollar minor units by a
 * rupiah-plus-dollar sum. The percentage was a number true in no currency —
 * the REP-06 defect one period later — while `StaffCard.singleCurrencyTotal`
 * had already drawn the line on both sides.
 *
 * These rows come from a mocked data hook; `CurrencyProvider` is pinned to IDR
 * so `useMoney` formats for real.
 */
import { screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import type { PaymentMethodRow } from '@/api/reports';

const currentRows = [
  { payment_method: 'cash', currency: 'USD', total_minor: 12000, sale_count: 3 },
] satisfies PaymentMethodRow[];

// Previous window: the same rail in two denominations.
const mixedPrevRows = [
  { payment_method: 'cash', currency: 'USD', total_minor: 10000, sale_count: 2 },
  { payment_method: 'cash', currency: 'IDR', total_minor: 50000, sale_count: 3 },
] satisfies PaymentMethodRow[];

const singlePrevRows = [
  { payment_method: 'cash', currency: 'USD', total_minor: 10000, sale_count: 2 },
] satisfies PaymentMethodRow[];

let prevRows: PaymentMethodRow[] = mixedPrevRows;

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
  const { PaymentsCard } = await import('@/features/analytics/cards/PaymentsCard');
  const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
  renderWithFluentSync(
    <CurrencyProvider fallback="IDR">
      <PaymentsCard
        q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }}
        title="Payments"
        compare
      />
    </CurrencyProvider>,
    analyticsFtl,
  );
}

describe('PaymentsCard comparison delta', () => {
  it('draws no delta when the baseline spans two currencies', async () => {
    prevRows = mixedPrevRows;
    await renderCard();
    await screen.findAllByTestId('payment-mix');
    expect(document.querySelector('.analytics-delta')).toBeNull();
  });

  it('draws the delta when both periods share one currency', async () => {
    prevRows = singlePrevRows;
    await renderCard();
    await screen.findAllByTestId('payment-mix');
    expect(document.querySelector('.analytics-delta')).not.toBeNull();
  });
});
