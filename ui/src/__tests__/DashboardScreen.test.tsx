import { describe, it, expect, vi, beforeEach } from 'vitest';
import React from 'react';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import DashboardScreen from '@/features/reports/DashboardScreen';
import {
  assertCaseDiscriminates,
  discriminatingStoreZone,
  expectedStoreDay,
} from '@/__tests__/test-utils/storeZoneCase';

// Mock echarts-for-react — jsdom has no Canvas. The OPTION is captured because the
// charts' own arithmetic is what these tests grade: a chart can be present and draw
// two denominations on one axis, which is invisible to a DOM query.
const capturedCharts = vi.hoisted(() => ({ options: [] as Record<string, unknown>[] }));
vi.mock('echarts-for-react/lib/core', () => ({
  default: (props: Record<string, unknown>) => {
    if (props['option']) capturedCharts.options.push(props['option'] as Record<string, unknown>);
    // Drop the chart-only props so React doesn't warn about unknown DOM
    // attributes (notMerge, option, …) on the placeholder div.
    // eslint-disable-next-line @typescript-eslint/no-unused-vars
    const { option, notMerge, echarts, style, ...rest } = props;
    return React.createElement('div', { ...rest, 'data-testid': 'echarts-mock', style });
  },
}));

vi.mock('echarts/core', () => ({
  use: vi.fn(),
  init: vi.fn(() => ({ setOption: vi.fn(), dispose: vi.fn(), resize: vi.fn(), getOption: vi.fn(() => ({})), on: vi.fn(), off: vi.fn(), clear: vi.fn(), isDisposed: vi.fn(() => false), getWidth: vi.fn(() => 0), getHeight: vi.fn(() => 0), getDom: vi.fn(() => document.createElement('div')), showLoading: vi.fn(), hideLoading: vi.fn(), getDataURL: vi.fn(() => '') })),
  getInstanceByDom: vi.fn(() => null),
  dispose: vi.fn(),
  graphic: { LinearGradient: vi.fn() },
}));

vi.mock('echarts/charts', () => ({ BarChart: {}, LineChart: {}, PieChart: {}, HeatmapChart: {} }));
vi.mock('echarts/components', () => ({ GridComponent: {}, TooltipComponent: {}, LegendComponent: {}, VisualMapComponent: {}, GraphicComponent: {} }));
vi.mock('echarts/renderers', () => ({ CanvasRenderer: {} }));

// ── FTL bundles ────────────────────────────────────────────────────────
const sharedFtl = `
error-occurred = An error occurred
spinner-label = Loading dashboard
`;

// The dashboard filter keys are defined in shared-ui/locales/reports.ftl (EN,
// :78-80). This block used to omit them and the comment above claimed they
// "only exist in id locale" -- false -- so getString returned the raw id and
// the assertions below matched aria-labels like dashboard-filter-from.
const reportsFtl = `
dashboard-region-aria = Dashboard
dashboard-stock-alerts-aria = Low stock alerts
dashboard-stock-below-threshold = { $qty } left (below { $threshold })
dashboard-delta-new = New
dashboard-popularity-trend = Popularity Trend
dashboard-popularity-trend-aria = Popularity of the top category over the last 7 days
dashboard-popularity-trend-empty = No popularity data yet
dashboard-filter-from = From
dashboard-filter-to = To
dashboard-btn-apply = Apply
sales-report-category-popularity-uncategorized = Uncategorized
`;

// ── mock API functions ─────────────────────────────────────────────────
const mockGetDailyRevenue = vi.fn();
const mockGetWeeklyRevenue = vi.fn();
const mockGetMonthlyRevenue = vi.fn();
const mockGetTopProducts = vi.fn();
const mockGetLowStockAlerts = vi.fn();
const mockGetCategoryBreakdown = vi.fn();
const mockGetHourlyHeatmap = vi.fn();
const mockGetPrimaryLocationScoped = vi.fn();

// R36-05: DashboardScreen now fetches the primary store to anchor its default
// date range to the store's zone. Without this mock the call hits real invoke,
// rejects, and the component silently falls back to UTC -- so the store-zone
// path would look green while never being exercised.
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/api/reports', () => ({
  getDailyRevenue: (...args: unknown[]) => mockGetDailyRevenue(...args),
  getWeeklyRevenue: (...args: unknown[]) => mockGetWeeklyRevenue(...args),
  getMonthlyRevenue: (...args: unknown[]) => mockGetMonthlyRevenue(...args),
  getTopProducts: (...args: unknown[]) => mockGetTopProducts(...args),
  getLowStockAlerts: (...args: unknown[]) => mockGetLowStockAlerts(...args),
  getCategoryBreakdown: (...args: unknown[]) => mockGetCategoryBreakdown(...args),
  getHourlyHeatmap: (...args: unknown[]) => mockGetHourlyHeatmap(...args),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, className, shadow }: Record<string, unknown>) => (
    <div className={className as string} data-shadow={shadow as string}>{children as React.ReactNode}</div>
  ),
}));

vi.mock('@/components/Spinner', () => ({
  Spinner: (props: Record<string, unknown>) => <div data-testid="spinner" aria-label={props['aria-label'] as string} />,
}));

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'USD', setCurrency: vi.fn(), loading: false }),
}));

vi.mock('@/features/reports/DashboardScreen.css', () => ({}));

// ── helpers ────────────────────────────────────────────────────────────
// `useIsolating: false` matches the production loader (i18n/index.ts), so
// interpolated numbers render without U+2068/U+2069 bidi-isolating markers
// that would otherwise break `getByText` assertions.
const bundle = new FluentBundle('en', { useIsolating: false });
bundle.addResource(new FluentResource(sharedFtl));
bundle.addResource(new FluentResource(reportsFtl));
const l10n = new ReactLocalization([bundle]);

function buildRevenueRow(overrides: Partial<{ date: string; total_minor: number; currency: string; sale_count: number; cogs_minor: number; gross_profit_minor: number; gross_margin_percent: number }> = {}) {
  const total_minor = overrides.total_minor ?? 150000;
  const cogs_minor = overrides.cogs_minor ?? 60000;
  return {
    date: overrides.date ?? '2026-07-07',
    total_minor,
    currency: overrides.currency ?? 'USD',
    sale_count: overrides.sale_count ?? 12,
    cogs_minor,
    gross_profit_minor: overrides.gross_profit_minor ?? total_minor - cogs_minor,
    gross_margin_percent: overrides.gross_margin_percent ?? 60,
  };
}

function buildTopProductRow(overrides: Partial<{ product_id: string; sku: string; name: string; currency: string; total_qty: number; total_minor: number; cogs_minor: number; gross_profit_minor: number; gross_margin_percent: number }> = {}) {
  return {
    product_id: overrides.product_id ?? 'prod-1',
    currency: overrides.currency ?? 'USD',
    sku: overrides.sku ?? 'SKU001',
    name: overrides.name ?? 'Espresso',
    total_qty: overrides.total_qty ?? 45,
    total_minor: overrides.total_minor ?? 90000,
    cogs_minor: overrides.cogs_minor ?? 30000,
    gross_profit_minor: overrides.gross_profit_minor ?? 60000,
    gross_margin_percent: overrides.gross_margin_percent ?? 66.7,
  };
}

function buildLowStockAlert(overrides: Partial<{ product_id: string; sku: string; name: string; current_qty: number; threshold: number; currency: string; price_minor: number; cost_minor: number }> = {}) {
  return {
    product_id: overrides.product_id ?? 'prod-lo',
    sku: overrides.sku ?? 'SKU-LOW',
    name: overrides.name ?? 'Milk',
    current_qty: overrides.current_qty ?? 3,
    threshold: overrides.threshold ?? 10,
    currency: overrides.currency ?? 'USD',
    price_minor: overrides.price_minor ?? 1500,
    cost_minor: overrides.cost_minor ?? 900,
  };
}

function renderScreen() {
  return render(
    <LocalizationProvider l10n={l10n}>
      <DashboardScreen />
    </LocalizationProvider>,
  );
}

// ── tests ──────────────────────────────────────────────────────────────
describe('DashboardScreen', () => {
  beforeEach(() => {
    capturedCharts.options.length = 0;
    // Default for loading tests: never-resolving promises
    const pending = () => new Promise(() => {});
    mockGetDailyRevenue.mockImplementation(pending);
    mockGetWeeklyRevenue.mockImplementation(pending);
    mockGetMonthlyRevenue.mockImplementation(pending);
    mockGetTopProducts.mockImplementation(pending);
    mockGetLowStockAlerts.mockImplementation(pending);
    mockGetCategoryBreakdown.mockImplementation(pending);
    mockGetHourlyHeatmap.mockImplementation(pending);
    // Default: a store profile with no timezone configured, so the range lands
    // on the UTC fallback and the pre-existing assertions stay meaningful.
    // Tests that care about the store anchor override this explicitly.
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
  });

  /** Resolve all 7 endpoints with empty/default data to get past loading */
  function resolveAllWithDefaults() {
    mockGetDailyRevenue.mockResolvedValue([]);
    mockGetWeeklyRevenue.mockResolvedValue([]);
    mockGetMonthlyRevenue.mockResolvedValue([]);
    mockGetTopProducts.mockResolvedValue([]);
    mockGetLowStockAlerts.mockResolvedValue([]);
    mockGetCategoryBreakdown.mockResolvedValue([]);
    mockGetHourlyHeatmap.mockResolvedValue([]);
  }

  // ── Loading ────────────────────────────────────────────────────────
  it('shows loading spinner initially', () => {
    renderScreen();
    expect(screen.getByTestId('spinner')).toBeTruthy();
    expect(screen.getByTestId('spinner').getAttribute('aria-label')).toBe('Loading dashboard');
  });

  // ── Error ──────────────────────────────────────────────────────────
  it('shows error message when all API calls fail', async () => {
    const error = new Error('Server offline');
    mockGetDailyRevenue.mockRejectedValue(error);
    mockGetWeeklyRevenue.mockRejectedValue(error);
    mockGetMonthlyRevenue.mockRejectedValue(error);
    mockGetTopProducts.mockRejectedValue(error);
    mockGetLowStockAlerts.mockRejectedValue(error);
    mockGetCategoryBreakdown.mockRejectedValue(error);
    mockGetHourlyHeatmap.mockRejectedValue(error);
    renderScreen();
    // ERR-05: raw backend text must never leak — the screen renders the
    // localized user-safe message instead of `err.message`.
    await waitFor(() => {
      expect(screen.getByText('Something went wrong. Please try again.')).toBeTruthy();
    });
  });

  // ── Title ──────────────────────────────────────────────────────────
  it('renders the Dashboard title', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Dashboard')).toBeTruthy();
    });
  });

  // ── KPI cards ──────────────────────────────────────────────────────
  it('shows KPI labels: Revenue, Gross Profit, Orders, Top Product', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Revenue')).toBeTruthy();
      expect(screen.getByText('Gross Profit')).toBeTruthy();
      expect(screen.getByText('Orders')).toBeTruthy();
      expect(screen.getByText('Top Product')).toBeTruthy();
    });
  });

  it('shows gross profit KPI from the daily revenue rows', async () => {
    const revenue = [
      buildRevenueRow({ total_minor: 250000, cogs_minor: 100000, sale_count: 5 }),
      buildRevenueRow({ total_minor: 100000, cogs_minor: 40000, sale_count: 3 }),
    ];
    mockGetDailyRevenue.mockResolvedValue(revenue);
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue(revenue);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('$2,100.00')).toBeTruthy();
    });
  });

  it('renders a negative gross profit KPI in the danger color', async () => {
    const revenue = [buildRevenueRow({ total_minor: 100000, cogs_minor: 130000, sale_count: 5 })];
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue(revenue);
    renderScreen();
    await waitFor(() => {
      const value = screen.getByText('-$300.00');
      expect(value.className).toContain('dashboard-kpi-negative');
    });
  });

  it('displays formatted revenue and order count in KPIs', async () => {
    const revenue = [buildRevenueRow({ total_minor: 250000, sale_count: 5 })];
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue(revenue);
    renderScreen();
    await waitFor(() => {
      const amounts = screen.getAllByText('$2,500.00');
      expect(amounts.length).toBeGreaterThanOrEqual(1);
      expect(screen.getByText('5')).toBeTruthy();
    });
  });

  // ── REP-02: Dashboard KPI never sums across currencies ──────────────
  it('shows per-currency revenue KPI when the period spans multiple currencies', async () => {
    // Backend groups by currency; two-currency period arrives as two rows.
    // 10000 USD minor = $100.00 + 500000 IDR minor = Rp 500,000
    // The bug would collapse this to $5,100.00 (510000 minor formatted as USD).
    const revenue = [
      buildRevenueRow({ date: '2026-07-01', total_minor: 10000, currency: 'USD', sale_count: 1 }),
      buildRevenueRow({ date: '2026-07-01', total_minor: 500000, currency: 'IDR', sale_count: 2 }),
    ];
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue(revenue);
    renderScreen();
    await waitFor(() => {
      // Each currency's total should render in its own currency...
      expect(screen.getByText((content) => content.includes('$100.00'))).toBeTruthy();
      expect(screen.getByText((content) => content.includes('IDR 500,000'))).toBeTruthy();
      // ...and the collapsed single total must NOT appear.
      expect(screen.queryByText((content) => content.includes('$5,100.00'))).toBeNull();
    });
  });

  it('shows top product name or dash when none', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('-')).toBeTruthy();
    });
  });

  it('shows top product name when available', async () => {
    resolveAllWithDefaults();
    mockGetTopProducts.mockResolvedValue([buildTopProductRow({ name: 'Latte' })]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Latte')).toBeTruthy();
    });
  });

  // ── Revenue Trend chart heading ────────────────────────────────────
  it('renders "Revenue Trend" section heading', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Revenue Trend')).toBeTruthy();
    });
  });

  // ── Category Breakdown chart heading ──────────────────────────────
  it('renders "Category Breakdown" section heading', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Category Breakdown')).toBeTruthy();
    });
  });

  // ── Sales Heatmap chart heading ────────────────────────────────────
  it('renders "Sales Heatmap" section heading', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Sales Heatmap')).toBeTruthy();
    });
  });

  // ── Top 10 Products chart heading ──────────────────────────────────
  it('renders "Top 10 Products" section heading', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Top 10 Products')).toBeTruthy();
    });
  });

  // ── Granularity toggle ────────────────────────────────────────────
  it('renders Daily/Weekly/Monthly granularity toggle', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      // The granularity buttons have role="radio"
      const radios = screen.getAllByRole('radio');
      expect(radios.length).toBe(3);
      expect(radios[0]!.textContent?.toLowerCase()).toContain('daily');
      expect(radios[1]!.textContent?.toLowerCase()).toContain('weekly');
      expect(radios[2]!.textContent?.toLowerCase()).toContain('monthly');
    });
  });

  // ── Low stock alerts ───────────────────────────────────────────────
  it('renders "Low Stock Alerts" section heading', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Low Stock Alerts')).toBeTruthy();
    });
  });

  it('shows healthy stock message when no alerts', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('All stock levels are healthy.')).toBeTruthy();
    });
  });

  it('renders low stock items with name, quantity, and threshold context', async () => {
    const alerts = [
      buildLowStockAlert({ name: 'Milk', current_qty: 2 }),
      buildLowStockAlert({ product_id: 'prod-sugar', name: 'Sugar', current_qty: 5 }),
    ];
    resolveAllWithDefaults();
    mockGetLowStockAlerts.mockResolvedValue(alerts);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Milk')).toBeTruthy();
      expect(screen.getByText('2 left (below 10)')).toBeTruthy();
    });
  });

  it('low stock list has aria-label', async () => {
    resolveAllWithDefaults();
    mockGetLowStockAlerts.mockResolvedValue([buildLowStockAlert()]);
    renderScreen();
    await waitFor(() => {
      const list = screen.getByRole('list', { name: 'Low stock alerts' });
      expect(list).toBeTruthy();
    });
  });

  // ── ARIA ───────────────────────────────────────────────────────────
  it('has role="region" with aria-label="Dashboard" on container', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => {
      expect(screen.getByRole('region', { name: 'Dashboard' })).toBeTruthy();
    });
  });

  // ── Delta edge case (no previous period) ─────────────────────────
  it('shows a localized "New" delta when there is no previous period', async () => {
    const revenue = [buildRevenueRow({ total_minor: 250000, sale_count: 5 })];
    resolveAllWithDefaults();
    // First getDailyRevenue call is the current range; second is the previous
    // period (empty → prev totals are zero).
    mockGetDailyRevenue.mockResolvedValueOnce(revenue);
    mockGetDailyRevenue.mockResolvedValueOnce([]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getAllByText('New').length).toBeGreaterThan(0);
    });
  });

  // ── Delta honesty across mixed-currency periods (BUG-238) ────────
  it('shows no revenue delta when the previous period mixes currencies', async () => {
    resolveAllWithDefaults();
    // Today is USD only; yesterday has USD and IDR. Summing yesterday across
    // denominations made USD 100 look like a 98% collapse vs a 505,000 "total".
    mockGetDailyRevenue.mockResolvedValueOnce([buildRevenueRow({ total_minor: 100, currency: 'USD' })]);
    mockGetDailyRevenue.mockResolvedValueOnce([
      buildRevenueRow({ total_minor: 50, currency: 'USD' }),
      buildRevenueRow({ total_minor: 500_000, currency: 'IDR' }),
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());
    // Orders are currency-free and keep their delta; the MONEY cards must not.
    const moneyDeltas = Array.from(document.querySelectorAll('.dashboard-kpi'))
      .slice(0, 2)
      .map((card) => card.querySelector('.dashboard-kpi-delta')?.textContent ?? '');
    expect(moneyDeltas.some((t) => t.includes('%'))).toBe(false);
  });

  it('still shows the delta when both periods are the same single currency', async () => {
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValueOnce([buildRevenueRow({ total_minor: 200, currency: 'USD' })]);
    mockGetDailyRevenue.mockResolvedValueOnce([buildRevenueRow({ total_minor: 100, currency: 'USD' })]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());
    await waitFor(() => {
      const moneyDeltas = Array.from(document.querySelectorAll('.dashboard-kpi'))
        .slice(0, 2)
        .map((card) => card.querySelector('.dashboard-kpi-delta')?.textContent ?? '');
      expect(moneyDeltas.every((t) => t.includes('%'))).toBe(true);
    });
  });

  // ── Lazy granularity loading ─────────────────────────────────────
  it('lazy-loads the weekly/monthly series only when that granularity is selected', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());

    // The default daily view must not fetch the weekly/monthly aggregates.
    expect(mockGetWeeklyRevenue).not.toHaveBeenCalled();
    expect(mockGetMonthlyRevenue).not.toHaveBeenCalled();

    const radios = screen.getAllByRole('radio');
    fireEvent.click(radios[1]!); // Weekly
    await waitFor(() => expect(mockGetWeeklyRevenue).toHaveBeenCalledTimes(1));
    expect(mockGetMonthlyRevenue).not.toHaveBeenCalled();

    fireEvent.click(radios[2]!); // Monthly
    await waitFor(() => expect(mockGetMonthlyRevenue).toHaveBeenCalledTimes(1));
  });

  // ── No full-screen spinner on reload ─────────────────────────────
  it('keeps the dashboard visible (no full-screen spinner) while reloading', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());

    // Hold the next core load in flight to observe the non-blocking state.
    mockGetDailyRevenue.mockImplementation(() => new Promise(() => {}));

    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-06-01' } });
    fireEvent.click(screen.getByText('Apply'));

    // The dashboard must stay rendered with a lightweight status — never
    // replaced by the full-screen spinner.
    await waitFor(() => expect(screen.getByText('Refreshing…')).toBeTruthy());
    expect(screen.getByText('Revenue Trend')).toBeTruthy();
    expect(screen.queryByTestId('spinner')).toBeNull();
  });

  // ── R36-05: the default range anchors to the STORE, not the host ────
  // Expected values are computed with explicit UTC arithmetic here rather than
  // by calling isoToday/isoDaysAgo, so the assertion is independent of the code
  // under test. scripts/checks/check-tz-invariance.py runs this file under four host
  // zones; if the range ever depended on the device calendar these would diverge.
  it('anchors the default range to the primary store timezone (R36-05)', async () => {
    resolveAllWithDefaults();
    // The offset is chosen so its calendar day provably differs from UTC at the
    // moment the test runs -- a hardcoded +14:00 is vacuous for ten hours a day.
    const zone = discriminatingStoreZone();
    assertCaseDiscriminates(zone);
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: zone.offset });

    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());

    const fromInput = screen.getByLabelText('From') as HTMLInputElement;
    const toInput = screen.getByLabelText('To') as HTMLInputElement;

    await waitFor(() => {
      expect(toInput.value).toBe(expectedStoreDay(zone, 0));
      expect(fromInput.value).toBe(expectedStoreDay(zone, 29));
    });
    // The store must actually have been consulted -- otherwise storeTz stayed
    // null and these values would be the UTC fallback.
    expect(mockGetPrimaryLocationScoped).toHaveBeenCalled();
  });

  it('does not clobber a range the operator already edited', async () => {
    resolveAllWithDefaults();
    const zone = discriminatingStoreZone();
    // Hold the store response open so the edit provably precedes it. Resolving
    // eagerly races: the re-seed refires the fetch effect and the loading state
    // can unmount the inputs mid-assertion.
    let resolveStore: (v: unknown) => void = () => {};
    mockGetPrimaryLocationScoped.mockReturnValue(new Promise((r) => { resolveStore = r; }));

    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());

    const fromInput = screen.getByLabelText('From') as HTMLInputElement;
    fireEvent.change(fromInput, { target: { value: '2026-01-05' } });

    resolveStore({ id: 'store-a', name: 'Store A', timezone: zone.offset });
    await waitFor(() => {
      const input = screen.getByLabelText('From') as HTMLInputElement;
      expect(input.value).toBe('2026-01-05');
    });
  });

  // A refresh that FAILS must not leave the previous period's figures on screen
  // as though they described the newly selected range. The catch sets `error`
  // and the alert does render, but `dailyRevenue`/`topProducts`/`lowStock` are
  // never cleared and `hasLoaded` stays true — so the KPI row keeps showing the
  // OLD revenue and "All stock levels are healthy." directly beneath a banner
  // saying the load failed. Seen 2026-10-19: the range picker stays usable after
  // first load, so this path is reachable by any user who edits the dates while
  // the backend is down.
  it('does not keep the previous range\'s figures visible when a refresh fails', async () => {
    mockGetDailyRevenue.mockResolvedValue([
      {
        date: '2026-07-10', total_minor: 250000, currency: 'USD', sale_count: 5,
        cogs_minor: 100000, gross_profit_minor: 150000, gross_margin_percent: 60,
        refund_minor: 0, net_revenue_minor: 250000,
      },
    ]);
    mockGetTopProducts.mockResolvedValue([buildTopProductRow({ name: 'Old Latte' })]);
    mockGetLowStockAlerts.mockResolvedValue([buildLowStockAlert({ name: 'Old Beans' })]);
    mockGetCategoryBreakdown.mockResolvedValue([]);
    mockGetHourlyHeatmap.mockResolvedValue([]);
    mockGetWeeklyRevenue.mockResolvedValue([]);
    mockGetMonthlyRevenue.mockResolvedValue([]);

    renderScreen();
    await waitFor(() => expect(screen.getByText('Old Latte')).toBeTruthy());
    // The healthy-stock line is only rendered when the alert list is EMPTY,
    // so with one alert present it must be absent here.
    expect(screen.queryByText('All stock levels are healthy.')).toBeNull();

    // Now the backend goes down and the user applies a different range.
    mockGetDailyRevenue.mockRejectedValue(new Error('Server offline'));
    mockGetTopProducts.mockRejectedValue(new Error('Server offline'));
    mockGetLowStockAlerts.mockRejectedValue(new Error('Server offline'));
    fireEvent.change(screen.getByLabelText('From'), {
      target: { value: '2026-01-05' },
    });
    fireEvent.click(screen.getByLabelText('Apply'));

    await waitFor(() =>
      expect(screen.getByText('Something went wrong. Please try again.')).toBeTruthy(),
    );

    // The stale figures must be gone, not merely accompanied by an error.
    expect(screen.queryByText('Old Latte')).toBeNull();
    expect(screen.queryByText(/\$2,500\.00/)).toBeNull();
    // And the empty-state claims must not be made on behalf of a failed read.
    expect(screen.queryByText('All stock levels are healthy.')).toBeNull();
  });

  it('resets report caches when kasirmu:trimMemory event is dispatched', async () => {
    resolveAllWithDefaults();
    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());

    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:trimMemory', { detail: { level: 80 } }));
    });

    expect(screen.getByText('Revenue Trend')).toBeTruthy();
  });

  // ── One denomination per axis ─────────────────────────────────────
  // REP-02 forced every KPI to refuse a mixed sum, and the donut's centre already
  // prints `joinPerCurrency`. The two CHARTS did not follow: `daily_revenue` returns
  // one row per (day, currency) and the trend chart mapped every row into a single
  // series formatted with the WORKSPACE currency, so a store that took both IDR and
  // USD on one day got both minor-unit scales on one axis under one currency label
  // -- and two points sharing one x label.
  it('never plots two currencies as one revenue line', async () => {
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue([
      buildRevenueRow({ date: '2026-07-07', currency: 'IDR', total_minor: 100000, cogs_minor: 0 }),
      buildRevenueRow({ date: '2026-07-07', currency: 'USD', total_minor: 5000, cogs_minor: 0 }),
      buildRevenueRow({ date: '2026-07-08', currency: 'IDR', total_minor: 200000, cogs_minor: 0 }),
    ]);

    renderScreen();
    await waitFor(() => expect(screen.getByText('Revenue Trend')).toBeTruthy());
    await waitFor(() => expect(capturedCharts.options.length).toBeGreaterThan(0));

    const lineChart = capturedCharts.options.find((o) =>
      Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'line'),
    ) as { series: Array<{ name?: string; data: Array<number | null> }>; xAxis: { data: string[] } } | undefined;
    expect(lineChart).toBeTruthy();

    // No single line may carry both denominations.
    const mixed = lineChart!.series.filter(
      (s) => s.data.includes(100000) && s.data.includes(5000),
    );
    expect(mixed.map((s) => s.name), 'one line plotted IDR and USD minor units together').toEqual([]);
    // The legend has to name the currencies, or the reader cannot tell them apart.
    const names = lineChart!.series.map((s) => s.name ?? '').join(' | ');
    expect(names).toContain('IDR');
    expect(names).toContain('USD');
    // ...and one date is one point, not two.
    expect(new Set(lineChart!.xAxis.data).size).toBe(lineChart!.xAxis.data.length);
  });

  it('draws one category pie per currency instead of mixing slices', async () => {
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue([
      buildRevenueRow({ date: '2026-07-07', currency: 'IDR', total_minor: 100000, cogs_minor: 0 }),
    ]);
    // `category_breakdown` is per (category, currency) with `percentage`
    // normalising WITHIN its currency (REP-06), so one pie cannot carry both.
    mockGetCategoryBreakdown.mockResolvedValue([
      { currency: 'IDR', category_id: 'c1', category_name: 'Drinks', total_minor: 100000, sale_count: 4, percentage: 100 },
      { currency: 'USD', category_id: 'c1', category_name: 'Drinks', total_minor: 5000, sale_count: 1, percentage: 100 },
    ]);

    renderScreen();
    await waitFor(() => expect(screen.getByText('Category Breakdown')).toBeTruthy());
    await waitFor(() => expect(capturedCharts.options.length).toBeGreaterThan(0));

    const pies = capturedCharts.options.filter((o) =>
      Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'pie'),
    ) as Array<{ series: Array<{ data: Array<{ value: number }> }> }>;
    expect(pies.length, 'one pie per currency').toBe(2);
    for (const pie of pies) {
      const values = pie.series[0]!.data.map((d) => d.value);
      expect(values.includes(100000) && values.includes(5000)).toBe(false);
    }
  });

  // The top-products rows are per product AND currency too (`TopProductRow`
  // carries `currency`, REP-06), so the bar chart drew IDR and USD lengths on
  // one scale and the 'Top Product' KPI picked whichever row had the larger
  // MINOR integer — Rp 1.000.000 (about USD 62) beat a real $5,000.00.
  it('never ranks two currencies as one top product', async () => {
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue([
      buildRevenueRow({ date: '2026-07-07', currency: 'USD', total_minor: 100000, cogs_minor: 0 }),
    ]);
    mockGetTopProducts.mockResolvedValue([
      buildTopProductRow({ name: 'Kopi Susu', currency: 'IDR', total_minor: 1000000 }),
      buildTopProductRow({ name: 'Beans', currency: 'USD', total_minor: 500000 }),
    ]);

    renderScreen();
    await waitFor(() => expect(screen.getByText('Top Product')).toBeTruthy());

    // The KPI must name a winner PER currency, not silently compare integers.
    const kpiValue = document.querySelector('.dashboard-kpi-value--name')!;
    expect(kpiValue.textContent).toContain('Kopi Susu (IDR)');
    expect(kpiValue.textContent).toContain('Beans (USD)');

    const barChart = capturedCharts.options.find((o) =>
      Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'bar'),
    ) as { series: Array<{ name?: string; data: Array<number | { value: number } | null> }> } | undefined;
    expect(barChart).toBeTruthy();
    expect(barChart!.series.length, 'one bar series per currency').toBe(2);
    const valuesOf = (s: { data: Array<number | { value: number } | null> }) =>
      s.data.map((d) => (typeof d === 'number' ? d : d?.value)).filter((v): v is number => typeof v === 'number');
    for (const series of barChart!.series) {
      const values = valuesOf(series);
      expect(values.includes(1000000) && values.includes(500000)).toBe(false);
    }
  });

  // ── Tooltips with less than a chart library would hand them ────────
  //
  // The tooltip formatters are only ever called by ECharts itself, with a
  // complete params object -- the series name it just built, the marker it just
  // drew, a day index it just plotted. Their fallbacks exist for the sparse case
  // (an unknown series, a point with no marker, an index the label table does not
  // have), and nothing in the suite had ever called them that way.
  it('formats an unknown series, a bare point and an out-of-range day', async () => {
    resolveAllWithDefaults();
    mockGetDailyRevenue.mockResolvedValue([
      buildRevenueRow({ date: '2026-07-07', total_minor: 12345, currency: 'USD', sale_count: 2 }),
    ]);
    mockGetTopProducts.mockResolvedValue([buildTopProductRow({ name: 'Latte', currency: 'USD' })]);
    mockGetHourlyHeatmap.mockResolvedValue([
      { hour: 1, day_of_week: 1, sale_count: 3 } as unknown as never,
    ]);
    renderScreen();
    await waitFor(() => expect(capturedCharts.options.length).toBeGreaterThan(0));

    const revenue = capturedCharts.options.find((o) =>
      Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'line'),
    ) as { tooltip: { formatter: (p: unknown) => string } };
    const tip = revenue.tooltip.formatter;
    // A series the currency map has never heard of is formatted in the workspace
    // currency rather than as an empty code, and keeps the marker it was given.
    expect(tip([{ value: 500, seriesName: 'Mystery', marker: '<em>' }])).toContain('$5.00');
    expect(tip([{ value: 500, seriesName: 'Mystery', marker: '<em>' }])).toContain('<em>Mystery');
    // The same formatter with neither a marker nor a name must not print the
    // literal word undefined into a customer-visible tooltip.
    expect(tip([{ value: 700 }])).not.toContain('undefined');

    const bars = capturedCharts.options.find((o) =>
      Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'bar'),
    ) as { tooltip?: { formatter: (p: unknown) => string } } | undefined;
    if (bars?.tooltip) {
      expect(bars.tooltip.formatter([{ value: 900 }])).not.toContain('undefined');
    }

    const heat = capturedCharts.options.find((o) =>
      Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'heatmap'),
    ) as { tooltip: { formatter: (p: unknown) => string } };
    // A day index the label table does not have is an empty string, not the
    // literal text undefined inside the tooltip.
    expect(heat.tooltip.formatter({ value: [1, 99, 3] })).not.toContain('undefined');
  });

});
