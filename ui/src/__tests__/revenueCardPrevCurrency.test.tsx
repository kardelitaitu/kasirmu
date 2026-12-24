/**
 * The revenue comparison delta needs BOTH periods in one currency.
 *
 * `RevenueCard` guarded its delta with `multiCurrency`, derived from the current
 * buckets only. A single-currency current window compared against a baseline
 * that carried a second denomination summed every previous bucket into
 * `prevTotal`, so the chip divided dollars by dollars-plus-rupiah — the same
 * one-sided guard `PaymentsCard` had (closed in round 223) and the same REP-06
 * cross-currency defect.
 */
import { screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import type { Bucket } from '@/features/analytics/analytics-data';

const currentBuckets: Bucket[] = [
  { label: '2026-12-01', value: 12000, currency: 'USD' },
];

const mixedPrevBuckets: Bucket[] = [
  { label: '2026-11-30', value: 10000, currency: 'USD' },
  { label: '2026-11-30', value: 50000, currency: 'IDR' },
];

const singlePrevBuckets: Bucket[] = [
  { label: '2026-11-30', value: 10000, currency: 'USD' },
];

let prevBuckets: Bucket[] = mixedPrevBuckets;

vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardDataCompare: () => ({ data: currentBuckets, prev: prevBuckets, error: null }),
  rowDeltas: (r: unknown[]) => r,
}));

vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

async function renderCard() {
  const { RevenueCard } = await import('@/features/analytics/cards/RevenueCard');
  const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
  renderWithFluentSync(
    <CurrencyProvider fallback="IDR">
      <RevenueCard
        q={{ workspace: 'retail', granularity: 'custom', from: '2026-12-01', to: '2026-12-01', sessionToken: '' }}
        title="Revenue"
        compare
      />
    </CurrencyProvider>,
    analyticsFtl,
  );
}

describe('RevenueCard comparison delta', () => {
  it('draws no delta when the baseline spans two currencies', async () => {
    prevBuckets = mixedPrevBuckets;
    await renderCard();
    await screen.findByText(/Revenue|revenue/i, undefined, { timeout: 3000 }).catch(() => null);
    expect(document.querySelector('.analytics-delta')).toBeNull();
  });

  it('draws the delta when both periods share one currency', async () => {
    prevBuckets = singlePrevBuckets;
    await renderCard();
    await screen.findByText(/Revenue|revenue/i, undefined, { timeout: 3000 }).catch(() => null);
    expect(document.querySelector('.analytics-delta')).not.toBeNull();
  });
});
