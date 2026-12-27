/**
 * AOV is revenue ÷ orders, so both sides must share one denomination.
 *
 * The loader used to sum every `(day, currency)` row into one revenue figure and
 * one order count, then divide — `60000 / 7 = 8571` for USD 100.00 + IDR 50 000
 * across 7 orders, an average that is true in no currency. The trend slice now
 * carries `totalsByCurrency`; this asserts the card spends it.
 */
import { beforeEach, describe, it, expect, vi } from 'vitest';
import { fireEvent } from '@testing-library/react';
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
const chartBox = vi.hoisted(() => ({ fmt: null as unknown }));

vi.mock('@/features/analytics/charts/AovTrendChart', () => ({
  AovTrendChart: (props: { fmt: unknown }) => {
    // Keep the formatter the card hands the chart: with the chart stubbed it is
    // otherwise CREATED and never called, which is what leaves its body dark.
    chartBox.fmt = props.fmt;
    return <div data-testid="aov-chart" />;
  },
}));
// Round 154: this mock used to be a frozen literal, so the error and loading
// states, the previous period and every export prop were unreachable. A hoisted
// box lets a case stage them; the default is the fixture the first case asserts.
const cardBox = vi.hoisted(() => ({
  data: null as unknown,
  prev: null as unknown,
  error: null as unknown,
}));
const csvSpy = vi.hoisted(() => ({ exportTrendCsv: vi.fn() }));

vi.mock('@/features/analytics/cards/shared/useCardData', () => ({
  useCardDataCompare: () => ({ data: cardBox.data, prev: cardBox.prev, error: cardBox.error }),
  rowDeltas: (r: unknown[]) => r,
}));
vi.mock('@/features/analytics/utils/analyticsCardCsv', () => ({
  exportTrendCsv: (...args: unknown[]) => csvSpy.exportTrendCsv(...args),
}));
vi.mock('@/api/currency', () => ({
  getDefaultCurrency: async () => 'IDR',
  getDefaultCurrencyScoped: async () => 'IDR',
  setDefaultCurrency: async () => {},
}));

beforeEach(() => {
  cardBox.data = trend;
  cardBox.prev = null;
  cardBox.error = null;
  csvSpy.exportTrendCsv.mockClear();
});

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

  // Round 154: measured at 44/55 statements, 10/17 functions and 38/74
  // branches against this suite alone — the frozen useCardDataCompare mock
  // meant no case could stage the error, the loading state, a previous
  // period, or a list with two buckets of one currency and a codeless row.
  const QUERY = { workspace: 'retail', granularity: 'custom', from: '2026-07-27', to: '2026-07-27', sessionToken: '' } as const;

  async function renderCard(compare?: boolean) {
    const { AovCard } = await import('@/features/analytics/cards/AovCard');
    const { CurrencyProvider } = await import('@/contexts/CurrencyContext');
    return renderWithFluentSync(
      <CurrencyProvider fallback="IDR">
        <AovCard
          q={{ ...QUERY }}
          title="AOV"
          compare={compare}
        />
      </CurrencyProvider>,
      analyticsFtl,
    );
  }

  it('renders the error card, never the raw backend text', async () => {
    cardBox.error = new Error('db is locked');
    await renderCard();
    const panel = document.querySelector('.analytics-card-error');
    expect(panel).not.toBeNull();
    expect(panel?.getAttribute('role')).toBe('alert');
    expect((panel?.textContent ?? '')).not.toContain('db is locked');
  });

  it('renders the loading skeleton while the query is in flight', async () => {
    cardBox.data = null;
    await renderCard();
    expect(document.querySelector('.analytics-card-skeleton')).not.toBeNull();
    expect(document.querySelector('[data-testid="aov-chart"]')).toBeNull();
  });

  it('merges buckets of one currency and skips a codeless row', async () => {
    cardBox.data = {
      buckets: [
        { label: 'a', value: 100, currency: 'USD' },
        { label: 'orphan', value: 900, currency: '' },
        { label: 'b', value: 300, currency: 'USD' },
      ],
      totalsByCurrency: [{ currency: 'USD', total_minor: 1000, total_orders: 2 }],
      total_minor: 0,
      total_orders: 0,
    } satisfies AovTrend;
    await renderCard();
    const body = document.body.textContent ?? '';
    // One currency group, so the KPI formats in the till's own currency
    // (IDR 10.00 / 2 orders = 500) rather than in an "USD" label.
    expect(body).toContain('500');
    // The peak insight comes from the MERGED pair: label b (300) beats a (100).
    const insight = document.querySelector('.analytics-card-insight');
    expect(insight).not.toBeNull();
    expect(insight?.textContent ?? '').toContain('b');
    // The codeless row is dropped, never labelled.
    expect(body).not.toContain('orphan');
  });

  it('compares against a previous period in the same currency', async () => {
    // ONE currency, so the delta is a real percentage rather than withheld.
    cardBox.data = {
      buckets: [{ label: '07-27', value: 500, currency: 'USD' }],
      totalsByCurrency: [{ currency: 'USD', total_minor: 500, total_orders: 1 }],
      total_minor: 0,
      total_orders: 0,
    } satisfies AovTrend;
    cardBox.prev = {
      buckets: [{ label: '07-20', value: 200, currency: 'USD' }],
      totalsByCurrency: [{ currency: 'USD', total_minor: 200, total_orders: 1 }],
      total_minor: 0,
      total_orders: 0,
    } satisfies AovTrend;
    await renderCard(true);
    const chip = document.querySelector('.analytics-delta');
    expect(chip).not.toBeNull();
    expect(chip?.textContent ?? '').toMatch(/%/);
  });

  it('withholds the delta when the buckets span more than one currency', async () => {
    await renderCard(true);
    // Two codes: a percentage change between denominations is not a number.
    expect(document.querySelector('.analytics-delta')).toBeNull();
    expect(document.body.textContent ?? '').toContain('·');
  });

  it('exports through the button with both formatters wired', async () => {
    await renderCard();
    const button = document.querySelector('.analytics-kpi-actions button') as HTMLButtonElement;
    fireEvent.click(button);
    expect(csvSpy.exportTrendCsv).toHaveBeenCalledTimes(1);
    const args = csvSpy.exportTrendCsv.mock.calls[0] as unknown[];
    expect(args[0]).toBe('aov');
    expect(typeof args[5]).toBe('function');
    expect(typeof args[6]).toBe('function');
    // Invoke both so the arrows are exercised, not merely created.
    expect(typeof (args[5] as (id: string) => string)('analytics-card-aov')).toBe('string');
    // The primary code is IDR here (its total is the larger one), so the money
    // formatter is the per-code twin and groups with a comma.
    expect((args[6] as (minor: number) => string)(1234)).toContain('1,234');
  });

  it('labels the chart axis through the per-currency formatter it hands over', async () => {
    await renderCard();
    expect(typeof chartBox.fmt).toBe('function');
    const text = (chartBox.fmt as (minor: number) => string)(2500);
    expect(typeof text).toBe('string');
    expect(text.length).toBeGreaterThan(0);
  });
});
