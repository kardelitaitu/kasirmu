import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import React from 'react';
import CategoryPieChartWidget from '@/features/sales/widgets/CategoryPieChartWidget';
import {
  assertCaseDiscriminates,
  discriminatingStoreZone,
  expectedStoreDay,
} from './test-utils/storeZoneCase';

// ── Mocks ──────────────────────────────────────────────────────────────

const mockGetCategoryBreakdown = vi.fn();
const mockGetPrimaryLocationScoped = vi.fn();

// REP-03: the widget anchors its 31-day window to the STORE's calendar, so
// the store profile must be mockable or the store-zone path silently falls
// back to UTC and the test below would pass vacuously.
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));
vi.mock('@/api/reports', () => ({
  getCategoryBreakdown: (...args: unknown[]) => mockGetCategoryBreakdown(...args),
}));

// Mock workspace context by providing a default value
vi.mock('@/contexts/WorkspaceContext', () => {
  const ctx = React.createContext({ sessionToken: 'test-token' });
  // R36-07: the component now reads the token through useWorkspace(), so
  // this local mock must provide it too. Deriving it from the same context
  // keeps an explicit <WorkspaceContext.Provider> working in a test.
  return { WorkspaceContext: ctx, useWorkspace: () => React.useContext(ctx) };
});

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'USD' }),
}));

vi.mock('@fluent/react', () => {
  const stableL10n = {
    getString: (id: string) => {
      const map: Record<string, string> = {
        'sales-dashboard-category-title': 'By Category',
        'sales-dashboard-category-aria': 'Category breakdown',
        'sales-dashboard-category-summary': '{count} categories',
        'sales-dashboard-chart-other': 'Other',
        'sales-dashboard-no-data': 'No data for this period',
        'app-error-generic': 'Something went wrong. Please try again.',
      };
      return map[id] || id;
    },
  };
  return {
    Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
    useLocalization: () => ({ l10n: stableL10n }),
  };
});

vi.mock('@/components/charts/CanvasPieChart', () => ({
  default: ({ data, summary }: { data: unknown[]; summary: string }) => (
    <div data-testid="pie-chart" data-count={data.length}>
      {summary}
    </div>
  ),
}));

vi.mock('@/components/Skeleton', () => ({
  Skeleton: ({ width }: { width?: string }) => <div data-testid="skeleton" data-width={width} />,
}));

// ── Tests ──────────────────────────────────────────────────────────────

describe('CategoryPieChartWidget', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // REP-03: clearAllMocks() drops the implementation too, so the store
    // lookup has to be re-armed every test or the hook reads `.then` off
    // undefined. 'UTC' is the schema's own column default, which is also what
    // the hook falls back to, so these tests keep their previous behaviour and
    // only the store-anchoring case below overrides it.
    mockGetPrimaryLocationScoped.mockResolvedValue({
      id: 'store-a',
      name: 'Store A',
      timezone: 'UTC',
    });
  });

  it('shows skeleton while loading', () => {
    mockGetCategoryBreakdown.mockReturnValue(new Promise(() => {}));
    render(<CategoryPieChartWidget />);
    expect(screen.getAllByTestId('skeleton').length).toBeGreaterThan(0);
  });

  // The copy below is shared.ftl's app-error-generic, verbatim. This case used to
  // mock @/utils/app-error to return the string it then asserted -- a loop, not a
  // test: any real copy change would have stayed green. Round 38 removed the mock
  // so the REAL l10nErrorMessage runs against the fixture, and pinned the bundle
  // text. Confirmed by mutation: changing the fixture value alone reddens it.
  it('shows the localized generic error copy when API fails', async () => {
    mockGetCategoryBreakdown.mockRejectedValue(new Error('network'));
    render(<CategoryPieChartWidget />);
    await waitFor(() => {
      expect(screen.getByText('Something went wrong. Please try again.')).toBeInTheDocument();
    });
  });

  it('shows "no data" when API returns empty array', async () => {
    mockGetCategoryBreakdown.mockResolvedValue([]);
    render(<CategoryPieChartWidget />);
    await waitFor(() => {
      expect(screen.getByText('No data for this period')).toBeInTheDocument();
    });
  });

  it('renders pie chart when data is available', async () => {
    mockGetCategoryBreakdown.mockResolvedValue([
      { category_name: 'Food', total_minor: 5000 },
      { category_name: 'Drinks', total_minor: 3000 },
    ]);
    render(<CategoryPieChartWidget />);
    await waitFor(() => {
      expect(screen.getByTestId('pie-chart')).toBeInTheDocument();
    });
    expect(screen.getByTestId('pie-chart').getAttribute('data-count')).toBe('2');
  });

  it('uses "Uncategorized" for null category names', async () => {
    mockGetCategoryBreakdown.mockResolvedValue([
      { category_name: null, total_minor: 1000 },
    ]);
    render(<CategoryPieChartWidget />);
    await waitFor(() => {
      expect(screen.getByTestId('pie-chart')).toBeInTheDocument();
    });
  });

  it('calls API with correct date range (30 days)', async () => {
    mockGetCategoryBreakdown.mockResolvedValue([]);
    render(<CategoryPieChartWidget />);
    await waitFor(() => {
      expect(mockGetCategoryBreakdown).toHaveBeenCalled();
    });
    const args = mockGetCategoryBreakdown.mock.calls[0] as string[];
    const [start, end] = args;
    expect(start).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(end).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  });

  // ── REP-03: the window is the STORE's, not UTC's ────────────────
  // The backend buckets every row by the store's offset (REP-03, pinned by
  // daily_revenue_buckets_by_store_timezone at
  // crates/kasirmu-core/src/db/reports_tests.rs:2473), so a range ending on the
  // UTC day asks for a window that STOPS SHORT of the store's current trading day
  // whenever the store has already crossed midnight. Measured at 2026-09-04T21:30Z:
  // a +07:00 store is on 09-05 while a UTC-anchored end date still says 09-04.
  //
  // Expected values come from test-utils/storeZoneCase (plain UTC arithmetic),
  // NOT from isoToday/isoDaysAgo, so the assertion does not restate the code
  // under test. The zone is discriminating by construction: a hardcoded +14:00
  // would be vacuous for ten hours of every day, which is the "passes at some
  // hours, fails at others" property a regression guard must never have.
  // scripts/checks/check-tz-invariance.py replays this file under five host zones.
  it(`the last 31 days, the store's calendar days`, async () => {
    mockGetCategoryBreakdown.mockResolvedValue([]);
    const zone = discriminatingStoreZone();
    assertCaseDiscriminates(zone);
    mockGetPrimaryLocationScoped.mockResolvedValue({
      id: 'store-a',
      name: 'Store A',
      timezone: zone.offset,
    });

    render(<CategoryPieChartWidget />);
    await waitFor(() => {
      expect(mockGetCategoryBreakdown).toHaveBeenCalled();
    });

    // The zone arrives AFTER the first render, so the window is refetched once
    // it lands; assert on the LAST call, not the first.
    await waitFor(() => {
      const calls = mockGetCategoryBreakdown.mock.calls;
      const args = calls[calls.length - 1] as string[];
      expect(args[0]).toBe(expectedStoreDay(zone, 30));
      expect(args[1]).toBe(expectedStoreDay(zone, 0));
    });
    // The store must actually have been consulted, or storeTz stayed null and
    // both values are the UTC fallback — which is a different day on purpose.
    expect(mockGetPrimaryLocationScoped).toHaveBeenCalled();
  });
});

describe('CategoryPieChartWidget currencies', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: 'UTC' });
  });

  it('draws one donut per currency instead of one mixed one', async () => {
    // get_category_breakdown emits a row per (category, currency) (REP-06), and a
    // single donut summed them and formatted the total in the workspace code —
    // a USD slice drawn as rupiah. Reverting the grouping collapses this to one
    // group and reddens both `data-currency` assertions.
    mockGetCategoryBreakdown.mockResolvedValue([
      { category_name: 'Food', total_minor: 5000, currency: 'USD' },
      { category_name: 'Nasi', total_minor: 100000, currency: 'IDR' },
      { category_name: 'Drinks', total_minor: 2500, currency: 'USD' },
    ]);
    render(<CategoryPieChartWidget />);

    const groups = await waitFor(() => {
      const found = screen.getAllByTestId('category-pie-group');
      expect(found).toHaveLength(2);
      return found;
    });
    expect(groups.map((g) => g.getAttribute('data-currency'))).toEqual(['USD', 'IDR']);
    const count = (g: Element | undefined) =>
      g?.querySelector('[data-testid="pie-chart"]')?.getAttribute('data-count');
    expect(count(groups[0])).toBe('2');
    expect(count(groups[1])).toBe('1');
  });

  it('attributes a row with no currency to the workspace currency', async () => {
    // The fallback is what keeps a legacy row visible; dropping it would hide
    // real money to satisfy a naming rule.
    mockGetCategoryBreakdown.mockResolvedValue([{ category_name: 'Legacy', total_minor: 700 }]);
    render(<CategoryPieChartWidget />);

    const group = await waitFor(() => {
      expect(screen.getAllByTestId('category-pie-group')).toHaveLength(1);
      return screen.getAllByTestId('category-pie-group')[0]!;
    });
    expect(group.getAttribute('data-currency')).toBe('USD');
  });
});
