import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { CurrencyProvider } from '@/contexts/CurrencyContext';
import SalesByHourWidget from '@/features/sales/widgets/SalesByHourWidget';
import salesFtl from '@/locales/sales.ftl?raw';
import type { SalesByHourRow } from '@/api/sales';
import { clearWidgets, getDeniedWidgets, getWidgets } from '@/registries/widget-registry';
import { registerSalesWidgets } from '@/features/sales/widgets';

const mockExportSalesByHour = vi.fn();

vi.mock('@/api/sales', () => ({
  exportDailySummary: vi.fn(),
  exportDailySummaryScoped: vi.fn(),
  exportSalesByHour: (...args: unknown[]) => mockExportSalesByHour(...args),
  exportSalesByHourScoped: (...args: unknown[]) => mockExportSalesByHour(...args),
}));

// The tile turns its day over at the STORE's midnight, and the store's zone comes from
// `get_primary_location_scoped` — whose dev-mock answer is `+07:00` (mockSeedData.ts:158).
// Pin it here: with the zone still null at mount the hook seeds a UTC day and the fetch
// then moves it, so the refetch could fire for a ZONE CHANGE instead of the midnight the
// test is about. '+07:00' also means the boundary is 17:00:00Z, not 00:00:00Z.
const STORE_TZ = '+07:00';
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => STORE_TZ }));

// ── access ─────────────────────────────────────────────────────────
// The tile no longer decides its own access; what its own suite pins is the
// DECLARATION that arms the host gate. Delete `requiredPermission` from the
// sales-by-hour registration in ../widgets/index.ts and these tests go red.
/** Staff: sales:view, no reports:export (platform/core rbac_presets.rs:136). */
const STAFF = { userRole: 'Staff', permissions: ['sales:view'] };
/** Anything holding the key the scoped command enforces. */
const MANAGER = { userRole: 'Manager', permissions: ['sales:view', 'reports:export'] };

beforeEach(() => {
  mockExportSalesByHour.mockReset();
});

function createRow(overrides: Record<string, unknown> = {}) {
  return {
    hour: 0,
    total_minor: 0,
    sale_count: 0,
    ...overrides,
  } as SalesByHourRow;
}

describe('SalesByHourWidget', () => {
  it('shows loading skeleton initially', () => {
    mockExportSalesByHour.mockImplementation(() => new Promise(() => {}));
    const { container } = renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    const skeletons = container.querySelectorAll('.skeleton');
    expect(skeletons.length).toBeGreaterThanOrEqual(8);
  });

  // ── the currency comes from the store, not a literal ──────────────────
  //
  // This widget read `const currency = 'USD'` unconditionally, so an IDR till saw
  // "$" on every hourly figure. `SalesByHourRow` cannot answer it — the row carries
  // only hour/total_minor/sale_count — so the currency context is the authority.
  it('formats with the store currency from the provider, not a USD literal', async () => {
    mockExportSalesByHour.mockResolvedValue([createRow({ hour: 9, total_minor: 120000, sale_count: 4 })]);
    renderWithFluentSync(
      <CurrencyProvider fallback="IDR">
        <SalesByHourWidget />
      </CurrencyProvider>,
      salesFtl,
    );

    const bar = await screen.findByRole('listitem');
    const label = bar.getAttribute('aria-label') ?? '';
    // IDR has exponent 0: 120000 minor units is Rp 120.000, not $1,200.00.
    expect(label, 'the widget formatted with a hardcoded currency').toContain('Rp');
    expect(label, 'a "$" on an IDR till is the defect this pins').not.toContain('$');
  });

  it('falls back to IDR (the app default) when no provider is mounted', async () => {
    // The suite renders bare elsewhere; a provider-less mount must not crash or
    // silently re-introduce USD.
    mockExportSalesByHour.mockResolvedValue([createRow({ hour: 9, total_minor: 120000, sale_count: 4 })]);
    renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    const bar = await screen.findByRole('listitem');
    expect(bar.getAttribute('aria-label') ?? '').toContain('Rp');
  });

  it('renders hourly bars after loading', async () => {
    const rows = [createRow({ hour: 9, total_minor: 120000, sale_count: 4 })];
    mockExportSalesByHour.mockResolvedValue(rows);
    renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    const item = await screen.findByRole('listitem');
    expect(item).toBeTruthy();
    expect(item.getAttribute('aria-label')).toContain('09:00');
    // IDR (the app's default when no provider is mounted) has exponent 0, so
    // 120000 minor units is Rp 120.000. This assertion used to read '1.200,00',
    // i.e. it pinned the hardcoded-USD formatting as if it were correct.
    expect(item.getAttribute('aria-label')).toContain('Rp 120.000');
    expect(item.getAttribute('aria-label')).toContain('4 sales');
  });

  it('shows empty state when no data', async () => {
    mockExportSalesByHour.mockResolvedValue([]);
    renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    await waitFor(() => {
      expect(screen.getByText('No data for today')).toBeTruthy();
    });
  });

  // ── a failed read is not a quiet day ──────────────────────────────
  //
  // This case used to assert 'No data for today' after a REJECTED read, i.e. it
  // pinned the defect: the widget caught the failure and set the rows to [] so the
  // dashboard's Busiest Hours tile reported an empty day beside three sibling
  // widgets (CategoryPieChart, HourlyHeatmap, RevenueLineChart) that each carry an
  // error state. A manager reading a failed query as "no sales" is the same
  // false all-clear as DASHBOARD-PAYABLES-TABLET-ALL-CLEAR-01.
  it('shows the failure instead of a quiet day when the read fails', async () => {
    mockExportSalesByHour.mockRejectedValue(new Error('API error'));
    renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    await waitFor(() => {
      expect(
        screen.queryByText('No data for today'),
        'a failed read was reported as a quiet day',
      ).toBeNull();
    });
    expect(screen.getByRole('alert').textContent).toContain('Something went wrong');
  });

  // The rows are the backend's "today"; a tile left open past the store's midnight
  // must ask again rather than keep yesterday's bars under today's chart.
  it('refetches when the store day turns over', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // 23:59:50 in the store's zone (+07:00) — ten seconds before ITS midnight. Written as
    // the UTC instant, 16:59:50Z, because that is what the fake clock takes: using 23:59:50Z
    // here would be 06:59 the NEXT store day, ten hours from the boundary, and the only
    // refetch the widget could make would be the zone change at mount.
    vi.setSystemTime(new Date('2026-07-07T16:59:50Z'));
    try {
      mockExportSalesByHour.mockResolvedValue([createRow({ hour: 9, total_minor: 1000, sale_count: 1 })]);
      renderWithFluentSync(<SalesByHourWidget />, salesFtl);
      await waitFor(() => expect(mockExportSalesByHour).toHaveBeenCalledTimes(1));

      await act(async () => {
        vi.advanceTimersByTime(20_000);
      });

      await waitFor(() => expect(mockExportSalesByHour).toHaveBeenCalledTimes(2));
    } finally {
      vi.useRealTimers();
    }
  });

  it('scales bar widths relative to peak', async () => {
    const rows = [
      createRow({ hour: 10, total_minor: 50000, sale_count: 2 }),
      createRow({ hour: 11, total_minor: 100000, sale_count: 5 }),
    ];
    mockExportSalesByHour.mockResolvedValue(rows);
    renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    const bars = await screen.findAllByRole('listitem');
    expect(bars).toHaveLength(2);
  });

  it('applies aria-label to the chart list', async () => {
    mockExportSalesByHour.mockResolvedValue([]);
    renderWithFluentSync(<SalesByHourWidget />, salesFtl);

    await waitFor(() => {
      const list = screen.getByRole('list');
      expect(list.getAttribute('aria-label')).toBe('Hourly sales bars');
    });
  });

  // ── access: owned by the registration + the host, not by this component ──

  it('is registered with requiredPermission reports:export', () => {
    clearWidgets();
    registerSalesWidgets();
    const tile = getWidgets(undefined, MANAGER).find((w) => w.id === 'sales-by-hour');
    expect(tile?.requiredPermission).toBe('reports:export');
  });

  it('is refused to a Staff session and reported as denied, not removed', () => {
    clearWidgets();
    registerSalesWidgets();
    expect(getWidgets(new Set(['simple-retail']), STAFF).map((w) => w.id)).not.toContain('sales-by-hour');
    expect(getDeniedWidgets(new Set(['simple-retail']), STAFF).map((w) => w.id)).toContain('sales-by-hour');
  });
});
