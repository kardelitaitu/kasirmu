import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import DailyTotalWidget from '@/features/sales/widgets/DailyTotalWidget';
import salesFtl from '@/locales/sales.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import type { DailySummaryRow } from '@/api/sales';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { makeSubscriptionCaps } from '@/__tests__/test-utils/mocks/subscriptionCaps';
import { clearWidgets, getDeniedWidgets, getWidgets } from '@/registries/widget-registry';
import { registerSalesWidgets } from '@/features/sales/widgets';

// The tile rolls at the STORE's midnight, and the store's zone comes from
// `get_primary_location_scoped` — whose dev-mock answer is `+07:00` (mockSeedData.ts:158).
// Pinned: with the zone null at mount the hook seeds a UTC day and the fetch then moves it,
// so a refetch could fire for the ZONE CHANGE instead of the midnight this test is about.
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => '+07:00' }));

vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: vi.fn(),
}));

const mockExportDailySummary = vi.fn();

vi.mock('@/api/sales', () => ({
  exportDailySummary: (...args: unknown[]) => mockExportDailySummary(...args),
  exportDailySummaryScoped: (...args: unknown[]) => mockExportDailySummary(...args),
  exportSalesByHour: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-1' }),
}));

// The store's currency, for the ZERO-day branch. Kept as a passthrough so the real
// CurrencyProvider (used by the shared test renderer) still mounts.
vi.mock('@/contexts/CurrencyContext', async (importOriginal) => {
  const actual = (await importOriginal()) as Record<string, unknown>;
  return {
    ...actual,
    useOptionalCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
    useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
  };
});

// ── access ─────────────────────────────────────────────────────────
// The tile no longer decides its own access (4274ee416 had it ask
// `hasGrantedPermission` in its own body; b3a1e6f7c moved that rule into the
// registry). What its own suite still pins is the DECLARATION that arms the
// host gate: delete `requiredPermission` from the daily-total registration in
// ../widgets/index.ts and the first test below goes red.
/** Staff: sales:view, no reports:export (platform/core rbac_presets.rs:136). */
const STAFF = { userRole: 'Staff', permissions: ['sales:view'] };
/** Anything holding the key the scoped command enforces. */
const MANAGER = { userRole: 'Manager', permissions: ['sales:view', 'reports:export'] };

beforeEach(() => {
  mockExportDailySummary.mockReset();
  vi.mocked(useSubscription).mockReturnValue({
    caps: null,
    state: 'active',
    loading: false,
    refresh: vi.fn(),
  });
});

function createRow(overrides: Record<string, unknown> = {}) {
  return {
    date: '2026-07-16',
    total_minor: 0,
    currency: 'USD',
    sale_count: 0,
    line_count: 0,
    ...overrides,
  } as unknown as DailySummaryRow;
}

describe('DailyTotalWidget', () => {
  it('shows loading skeleton initially', () => {
    mockExportDailySummary.mockImplementation(() => new Promise(() => {}));
    const { container } = renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    const skeletons = container.querySelectorAll('.skeleton');
    expect(skeletons.length).toBeGreaterThanOrEqual(3);
  });

  it('renders KPI values after loading', async () => {
    const rows = [
      createRow({ total_minor: 150000, currency: 'IDR', sale_count: 3, line_count: 12 }),
      createRow({ total_minor: 75000, currency: 'IDR', sale_count: 1, line_count: 5 }),
    ];
    mockExportDailySummary.mockResolvedValue(rows);
    renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    await waitFor(() => {
      expect(screen.getByText((t) => t.includes('Rp'))).toBeTruthy();
    });

    expect(screen.getByText('2')).toBeTruthy();
    expect(screen.getByText('17')).toBeTruthy();
  });

  it('shows a zero day in the STORE currency, not a dollar placeholder', async () => {
    // DASHBOARD-ZERO-DAY-USD-01. The empty branch was `formatTotal(0, 'USD')`, so every
    // store opened each morning to 'Daily Total: $ 0,00' — the dashboard's most
    // load-bearing KPI, in a currency the store may not take. This test used to assert
    // the '$' and so pinned the defect; a zero day is still this store's money.
    mockExportDailySummary.mockResolvedValue([]);
    const { container } = renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    await waitFor(() => {
      expect(container.querySelector('.reporting-widget-kpi-value--primary')?.textContent).toMatch(/Rp/);
    });
    expect(container.querySelector('.reporting-widget-kpi-value--primary')?.textContent).not.toMatch(/\$/);

    const zeros = screen.getAllByText('0');
    expect(zeros.length).toBeGreaterThanOrEqual(2);
  });

  it('falls back to USD when currency is empty string', async () => {
    mockExportDailySummary.mockResolvedValue([createRow({ total_minor: 5000, currency: '' })]);
    const { container } = renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    await waitFor(() => {
      expect(container.querySelector('.reporting-widget-kpi-value--primary')?.textContent)
        .toMatch(/50,00/);
    });
  });

  it('says the figures could not be loaded instead of printing a zero total', async () => {
    // This test used to assert that a currency figure RENDERED after a rejected read —
    // i.e. it pinned the defect. The widget shows a money KPI, so an unanswered read
    // printed "… 0" as the day's revenue. An unread day is not a zero day.
    mockExportDailySummary.mockRejectedValue(new Error('API error'));
    renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(/Could not load/i);
    });
    expect(screen.queryByText((t) => /^\$/.test(t))).toBeNull();
  });

  // ── the failure sentence is localized, not a literal ─────────────
  //
  // The alert above is correct to exist; the copy inside it was hardcoded English
  // ('Could not load today's figures.'), so an Indonesian store read its dashboard
  // money tile's failure in a language it does not use — and the copy gate could not
  // see it, because check-hardcoded-copy.py's TEXT_RE only matches JSX text that
  // starts on the same line as the opening tag, while this text sits on its own line.
  it('says the failure in the locale the operator reads', async () => {
    mockExportDailySummary.mockRejectedValue(new Error('API error'));
    renderWithFluentSync(<DailyTotalWidget />, salesIdFtl);

    await waitFor(() => {
      expect(
        screen.getByRole('alert').textContent,
        'the failure sentence was not localized',
      ).toContain('Gagal memuat');
    });
    expect(screen.getByRole('alert').textContent).not.toMatch(/Could not load/i);
  });

  // ── the day turns over while the screen is open ───────────────────
  //
  // This tile asks the backend for "today" (export_daily_summary_scoped takes no
  // date) and fetches once per session token. A dashboard left open past the store's
  // midnight therefore kept showing YESTERDAY'S takings under the label Daily Total —
  // a 24-hour store reads the wrong day until it reloads the window. The fix keeps a
  // live store day and refetches when it changes; pre-fix this measured ONE call.
  it('refetches when the store day turns over instead of reporting yesterday as today', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // Ten seconds before the STORE's midnight. With the zone pinned to `+07:00` the boundary
    // is 17:00:00Z, so 23:59:50Z (UTC's midnight) would be 06:59 the NEXT store day — ten
    // hours from the roll — and the only refetch it could observe was the zone resolving at
    // mount. That race is what failed under the full suite's parallel load: "expected 2,
    // got 1" (run 51626739832), while isolated runs stayed green.
    vi.setSystemTime(new Date('2026-07-07T16:59:50Z'));
    try {
      mockExportDailySummary.mockResolvedValue([createRow({ date: '2026-07-07', total_minor: 100000 })]);
      renderWithFluentSync(<DailyTotalWidget />, salesFtl);
      await waitFor(() => expect(mockExportDailySummary).toHaveBeenCalledTimes(1));

      // `advanceTimersByTimeAsync` flushes the timer's microtasks before the next
      // assertion; the sync form let the second call land after `waitFor` had already
      // read once, which failed as "expected 2, got 1" only under the full suite's
      // parallel load (this test passed 15/15 isolated either way -- measured
      // 2026-12-24 during the matrix certification).
      await act(async () => {
        await vi.advanceTimersByTimeAsync(20_000);
      });

      await waitFor(() => expect(mockExportDailySummary).toHaveBeenCalledTimes(2), {
        timeout: 5_000,
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it('sets aria-label on the widget', async () => {
    mockExportDailySummary.mockResolvedValue([]);
    renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    const widget = await screen.findByLabelText('Daily sales summary');
    expect(widget).toBeTruthy();
  });

  // ── C2.2: Free-tier gate — blurred teaser + upgrade CTA ────────

  it('shows blurred teaser with upgrade CTA for Free tier (C2.2)', () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'free', supportsDailyDashboard: false }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    // TierLockedFeature renders the title and CTA
    expect(screen.getByText('Daily Sales Dashboard')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /upgrade to plus/i })).toBeInTheDocument();

    // Preview content should be rendered but hidden (aria-hidden)
    const preview = document.querySelector('.tier-locked-preview');
    expect(preview).toBeInTheDocument();
    expect(preview).toHaveAttribute('aria-hidden', 'true');
  });

  it('renders full widget for Plus tier with supportsDailyDashboard (C2.2)', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'plus', supportsDailyDashboard: true }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    mockExportDailySummary.mockResolvedValue([
      { sale_id: 's-1', total_minor: 100000, currency: 'IDR', line_count: 15, status: 'completed', created_at: '2026-07-16T10:00:00Z' } as DailySummaryRow,
    ]);
    renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    await waitFor(() => {
      // The widget header renders via <Localized id="sales-dashboard-daily-total">
      expect(screen.getByRole('heading', { name: /daily total/i })).toBeInTheDocument();
    });
    // Should NOT show the locked feature overlay
    expect(screen.queryByRole('button', { name: /upgrade to plus/i })).not.toBeInTheDocument();
  });

  it('shows skeleton while caps are loading (C2.2)', () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: null,
      loading: true,
      refresh: vi.fn(),
    });
    mockExportDailySummary.mockImplementation(() => new Promise(() => {}));
    const { container } = renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    // Should show loading skeleton, not the locked feature
    const skeletons = container.querySelectorAll('.skeleton');
    expect(skeletons.length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText('Daily Sales Dashboard')).not.toBeInTheDocument();
  });

  // ── access: owned by the registration + the host, not by this component ──

  it('is registered with requiredPermission reports:export', () => {
    clearWidgets();
    registerSalesWidgets();
    const tile = getWidgets(undefined, MANAGER).find((w) => w.id === 'daily-total');
    expect(tile?.requiredPermission).toBe('reports:export');
  });

  it('is refused to a Staff session and reported as denied, not removed', () => {
    clearWidgets();
    registerSalesWidgets();
    const visible = getWidgets(new Set(['simple-retail']), STAFF).map((w) => w.id);
    const refused = getDeniedWidgets(new Set(['simple-retail']), STAFF).map((w) => w.id);
    expect(visible).not.toContain('daily-total');
    // The slot survives as a denial (SalesDashboardScreen renders this list);
    // a Staff user never sees an empty hole where the tile was.
    expect(refused).toContain('daily-total');
  });

  it('is mounted for the reports:* and "*" wildcards, not only the exact key', () => {
    clearWidgets();
    registerSalesWidgets();
    for (const permissions of [['reports:*'], ['*'], ['reports:export']]) {
      expect(
        getWidgets(new Set(['simple-retail']), { userRole: 'Owner', permissions })
          .map((w) => w.id),
      ).toContain('daily-total');
    }
  });
});

describe('DailyTotalWidget mixed currency', () => {
  it('reports one total per currency instead of one mixed figure', async () => {
    // Rows are one per SALE and carry their own currency. Reducing them into a
    // single number stamped with `summary[0].currency` printed IDR 100 000 +
    // USD 5 000 as one "Rp 105.000" -- a day's takings that is true in neither
    // currency. The old reduce is what would make the `not.toMatch` below fail.
    mockExportDailySummary.mockResolvedValue([
      createRow({ total_minor: 100_000, currency: 'IDR' }),
      createRow({ total_minor: 5_000, currency: 'USD' }),
    ]);
    const { container } = renderWithFluentSync(<DailyTotalWidget />, salesFtl);

    await waitFor(() => {
      const text = container.querySelector('.reporting-widget-kpi-value--primary')?.textContent ?? '';
      expect(text).toContain('Rp');
      expect(text).toContain('$');
      expect(text).not.toMatch(/105[.,]000/);
    });
  });
});
