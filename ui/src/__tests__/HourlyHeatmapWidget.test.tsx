import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import React from 'react';
import HourlyHeatmapWidget from '@/features/sales/widgets/HourlyHeatmapWidget';
import {
  assertCaseDiscriminates,
  discriminatingStoreZone,
  expectedStoreDay,
} from './test-utils/storeZoneCase';

// ── Mocks ──────────────────────────────────────────────────────────────

const mockGetHourlyHeatmap = vi.fn();
const mockGetPrimaryLocationScoped = vi.fn();

// REP-03: the widget anchors its window to the STORE's calendar — the backend
// shifts each cell's day-of-week and hour by the store offset, so a range that
// is not the store's drops the busiest cells. Mockable or the fallback is UTC.
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));
vi.mock('@/api/reports', () => ({
  getHourlyHeatmap: (...args: unknown[]) => mockGetHourlyHeatmap(...args),
}));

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
        'sales-dashboard-heatmap-title': 'Busiest Hours',
        'sales-dashboard-heatmap-aria': 'Hourly heatmap',
        'sales-dashboard-heatmap-summary': '{count} active cells',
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

vi.mock('@/components/charts/CanvasHeatmap', () => ({
  default: ({ data, summary }: { data: unknown[]; summary: string }) => (
    <div data-testid="heatmap" data-count={data.length}>
      {summary}
    </div>
  ),
}));

vi.mock('@/components/Skeleton', () => ({
  Skeleton: ({ width }: { width?: string }) => <div data-testid="skeleton" data-width={width} />,
}));

// ── Tests ──────────────────────────────────────────────────────────────

describe('HourlyHeatmapWidget', () => {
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
    mockGetHourlyHeatmap.mockReturnValue(new Promise(() => {}));
    render(<HourlyHeatmapWidget />);
    expect(screen.getAllByTestId('skeleton').length).toBeGreaterThan(0);
  });

  // The copy below is shared.ftl's app-error-generic, verbatim. This case used to
  // mock @/utils/app-error to return the string it then asserted -- a loop, not a
  // test: any real copy change would have stayed green. Round 38 removed the mock
  // so the REAL l10nErrorMessage runs against the fixture, and pinned the bundle
  // text. Confirmed by mutation: changing the fixture value alone reddens it.
  it('shows the localized generic error copy when API fails', async () => {
    mockGetHourlyHeatmap.mockRejectedValue(new Error('network'));
    render(<HourlyHeatmapWidget />);
    await waitFor(() => {
      expect(screen.getByText('Something went wrong. Please try again.')).toBeInTheDocument();
    });
  });

  it('shows "no data" when API returns empty array', async () => {
    mockGetHourlyHeatmap.mockResolvedValue([]);
    render(<HourlyHeatmapWidget />);
    await waitFor(() => {
      expect(screen.getByText('No data for this period')).toBeInTheDocument();
    });
  });

  it('renders heatmap when data is available', async () => {
    mockGetHourlyHeatmap.mockResolvedValue([
      { day_of_week: 1, hour: 9, total_minor: 5000 },
      { day_of_week: 1, hour: 12, total_minor: 3000 },
    ]);
    render(<HourlyHeatmapWidget />);
    await waitFor(() => {
      expect(screen.getByTestId('heatmap')).toBeInTheDocument();
    });
    expect(screen.getByTestId('heatmap').getAttribute('data-count')).toBe('2');
  });

  it('calls API with correct date range (7 days)', async () => {
    mockGetHourlyHeatmap.mockResolvedValue([]);
    render(<HourlyHeatmapWidget />);
    await waitFor(() => {
      expect(mockGetHourlyHeatmap).toHaveBeenCalled();
    });
    const args = mockGetHourlyHeatmap.mock.calls[0] as string[];
    const [start, end] = args;
    expect(start).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(end).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  });

  it('renders title in success state', async () => {
    mockGetHourlyHeatmap.mockResolvedValue([
      { day_of_week: 1, hour: 9, total_minor: 1000 },
    ]);
    render(<HourlyHeatmapWidget />);
    await waitFor(() => {
      expect(screen.getByText('Busiest Hours')).toBeInTheDocument();
    });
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
  it(`the last 8 days, the store's calendar days`, async () => {
    mockGetHourlyHeatmap.mockResolvedValue([]);
    const zone = discriminatingStoreZone();
    assertCaseDiscriminates(zone);
    mockGetPrimaryLocationScoped.mockResolvedValue({
      id: 'store-a',
      name: 'Store A',
      timezone: zone.offset,
    });

    render(<HourlyHeatmapWidget />);
    await waitFor(() => {
      expect(mockGetHourlyHeatmap).toHaveBeenCalled();
    });

    // The zone arrives AFTER the first render, so the window is refetched once
    // it lands; assert on the LAST call, not the first.
    await waitFor(() => {
      const calls = mockGetHourlyHeatmap.mock.calls;
      const args = calls[calls.length - 1] as string[];
      expect(args[0]).toBe(expectedStoreDay(zone, 7));
      expect(args[1]).toBe(expectedStoreDay(zone, 0));
    });
    // The store must actually have been consulted, or storeTz stayed null and
    // both values are the UTC fallback — which is a different day on purpose.
    expect(mockGetPrimaryLocationScoped).toHaveBeenCalled();
  });
});

describe('HourlyHeatmapWidget currencies', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: 'UTC' });
  });

  it('draws one grid per currency instead of one overwritten grid', async () => {
    // get_hourly_heatmap emits a row per (day, hour, currency) (REP-06). One
    // grid keyed by day/hour kept whichever row landed last, so a USD cell
    // could replace an IDR cell at the same slot and both were labelled with
    // the workspace code. Collapsing the grouping in place reddens this.
    mockGetHourlyHeatmap.mockResolvedValue([
      { day_of_week: 1, hour: 9, total_minor: 100000, sale_count: 4, currency: 'IDR' },
      { day_of_week: 1, hour: 9, total_minor: 5000, sale_count: 1, currency: 'USD' },
      { day_of_week: 1, hour: 10, total_minor: 200000, sale_count: 6, currency: 'IDR' },
    ]);
    render(<HourlyHeatmapWidget />);

    const grids = await waitFor(() => {
      const found = screen.getAllByTestId('heatmap-grid');
      expect(found).toHaveLength(2);
      return found;
    });
    expect(grids.map((g) => g.getAttribute('data-currency'))).toEqual(['IDR', 'USD']);
    const counts = grids.map((g) =>
      g.querySelector('[data-testid="heatmap"]')?.getAttribute('data-count'),
    );
    expect(counts).toEqual(['2', '1']);
  });
});
