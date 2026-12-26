// ── The API wrappers' default arguments ────────────────────────────
//
// Every wrapper under ui/src/api is a thin function, and the thinness is the
// point: the bridge receives exactly what it was sent, so a default that goes
// missing becomes a null column on a report nobody notices until month-end. The
// full-UI run of 2026-12-26 measured the api area at 67.12% branches against a
// 67.8% floor — the shortfall was entirely the FALSE side of expressions like
// `sessionToken ?? ''`, `limit ?? null` and `orderBy = 'revenue'`, none of
// which any caller in the app ever exercises (they always pass a token and a
// page size). These tests call the wrappers the way an untyped caller would:
// no token, no optional arguments.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import * as reports from '@/api/reports';
import * as customers from '@/api/customers';
import * as sales from '@/api/sales';
import * as system from '@/api/system';

// Typed with the real call shape: an untyped vi.fn() gives `calls: []`, so the
// command argument cannot be indexed at all (TS2493) and every matcher reads
// `any`.
type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

const { invokeMock } = vi.hoisted(() => ({
  invokeMock: vi.fn<Invoke>(() => Promise.resolve({})),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

/**
 * The payload of the LAST call to `command`, or a readable failure.
 *
 * Last, not first: several cases below invoke the same command twice on purpose
 * (default then explicit, omitted page then given page) and assert the second
 * payload. Reading the first silently asserts the previous call.
 */
function payloadOf(command: string): Record<string, unknown> {
  const calls = invokeMock.mock.calls.filter(([name]) => name === command);
  const call = calls[calls.length - 1];
  if (!call) throw new Error('no invoke for ' + command);
  return call[1] ?? {};
}

beforeEach(() => {
  invokeMock.mockReset();
  invokeMock.mockImplementation(() => Promise.resolve({}));
});

describe('api/reports — defaults and the missing-token fallback', () => {
  it('sends an empty token rather than undefined for every range report', async () => {
    // A typed caller always has a token; `?? ''` exists for the untyped one. The
    // distinction matters at the bridge: undefined is dropped from the IPC object
    // and the command then fails to deserialize.
    const noToken = undefined as unknown as string;
    await reports.getDailyRevenue('2026-12-01', '2026-12-31', noToken);
    await reports.getWeeklyRevenue('2026-12-01', '2026-12-31', noToken);
    await reports.getMonthlyRevenue('2026-12-01', '2026-12-31', noToken);
    await reports.getHourlyHeatmap('2026-12-01', '2026-12-31', noToken);
    await reports.getCategoryBreakdown('2026-12-01', '2026-12-31', noToken);
    await reports.getPaymentMethodBreakdown('2026-12-01', '2026-12-31', noToken);
    await reports.getPiutangCollections('2026-12-01', '2026-12-31', noToken);
    await reports.getVoidedSalesSummary('2026-12-01', '2026-12-31', noToken);
    await reports.getBasketSize('2026-12-01', '2026-12-31', noToken);
    await reports.getBasketSizeTrend('2026-12-01', '2026-12-31', noToken);
    await reports.getCustomerSplit('2026-12-01', '2026-12-31', noToken);
    await reports.getDiscountsSummary('2026-12-01', '2026-12-31', noToken);
    await reports.getInventoryTurnover('2026-12-01', '2026-12-31', noToken, 'loc-1');
    await reports.getInventoryTrend('2026-12-01', '2026-12-31', noToken);
    await reports.getTableTurnover('2026-12-01', '2026-12-31', noToken);
    await reports.getHourlyOccupancy('2026-12-01', '2026-12-31', noToken);
    await reports.getMenuEngineering('2026-12-01', '2026-12-31', noToken);
    await reports.getSaleLineMarginsScoped(noToken, 'sale-1');
    await reports.buildCustomReport({ kind: 'sales' } as never, noToken);
    await reports.getLowStockAlerts(5, noToken);

    for (const command of [
      'get_daily_revenue_scoped',
      'get_weekly_revenue_scoped',
      'get_monthly_revenue_scoped',
      'get_hourly_heatmap_scoped',
      'get_category_breakdown_scoped',
      'get_payment_method_breakdown_scoped',
      'get_piutang_collections_scoped',
      'get_voided_sales_summary_scoped',
      'get_basket_size_scoped',
      'get_basket_size_trend_scoped',
      'get_customer_split_scoped',
      'get_discounts_summary_scoped',
      'get_inventory_turnover_scoped',
      'get_inventory_trend_scoped',
      'get_table_turnover_scoped',
      'get_hourly_occupancy_scoped',
      'get_menu_engineering_scoped',
      'get_sale_line_margins_scoped',
      'build_custom_report_scoped',
      'get_low_stock_alerts_scoped',
    ]) {
      expect(payloadOf(command)['sessionToken']).toBe('');
    }
  });

  it('sends the documented default for every optional report argument', async () => {
    // These defaults are the difference between "top 3 categories" and "the
    // server's own idea of top-N" — the payload is what the report shows.
    await reports.getTopProducts('2026-12-01', '2026-12-31', 10, 'tok');
    expect(payloadOf('get_top_products_scoped')).toMatchObject({ orderBy: 'revenue', limit: 10 });

    await reports.getCategoryPopularity('tok');
    expect(payloadOf('get_category_popularity_scoped')).toMatchObject({ topPerCategory: 3 });

    await reports.getCategoryForecast('tok', '2026-12-01', '2026-12-31', 'weekly');
    expect(payloadOf('get_category_forecast_scoped')).toMatchObject({
      granularity: 'weekly',
      topCategories: 5,
    });

    await reports.getCategoryPopularityTrend('tok', '2026-12-01', '2026-12-31', 'daily');
    expect(payloadOf('get_category_popularity_trend_scoped')).toMatchObject({ topCategories: 5 });

    await reports.getVoidedItems('2026-12-01', '2026-12-31', 'tok');
    expect(payloadOf('get_voided_items_scoped')).toMatchObject({ limit: 5 });

    // An explicit value must win over the default, or the default is a cap.
    await reports.getTopProducts('2026-12-01', '2026-12-31', 10, 'tok', 'profit');
    expect(payloadOf('get_top_products_scoped')).toMatchObject({ orderBy: 'profit' });
  });
});

describe('api/customers — the paging defaults', () => {
  it('sends null for an omitted page size and the number when one is given', async () => {
    await customers.searchCustomersScoped('tok', 'ann');
    expect(payloadOf('search_customers_scoped')).toMatchObject({ limit: null, offset: null });

    await customers.searchCustomersScoped('tok', 'ann', 25, 50);
    expect(payloadOf('search_customers_scoped')).toMatchObject({ limit: 25, offset: 50 });

    await customers.getCustomerHistoryScoped('tok', 'cust-1');
    expect(payloadOf('get_customer_history_scoped')).toMatchObject({
      customerId: 'cust-1',
      limit: null,
      offset: null,
    });

    // A zero offset is a real page, not an omission: ?? keeps it.
    await customers.getCustomerHistoryScoped('tok', 'cust-1', 10, 0);
    expect(payloadOf('get_customer_history_scoped')).toMatchObject({ limit: 10, offset: 0 });
  });
});

describe('api/sales — the sale-list shape normalizer', () => {
  it('maps the snake_case wire fields and keeps a camelCase answer untouched', async () => {
    // The bridge serializes snake_case; the renderer reads camelCase. Both
    // spellings can arrive (a generated DTO and a legacy row), hence ?? on each.
    const snake = {
      sales: [
        {
          id: 'sale-1',
          line_count: 3,
          payment_method: 'cash',
          user_id: 'u-1',
          created_at: '2026-12-01T10:00:00Z',
          display_code: 'INV-1',
          faktur_pajak: 'FP-1',
        },
      ],
    };
    invokeMock.mockImplementationOnce(() => Promise.resolve(snake));
    const page = await sales.listSalesScoped('tok');
    expect(page.sales[0]).toMatchObject({
      lineCount: 3,
      paymentMethod: 'cash',
      userId: 'u-1',
      createdAt: '2026-12-01T10:00:00Z',
      displayCode: 'INV-1',
      fakturPajak: 'FP-1',
    });

    const camel = { sales: [{ id: 'sale-2', lineCount: 1, paymentMethod: 'card' }] };
    invokeMock.mockImplementationOnce(() => Promise.resolve(camel));
    const again = await sales.listSalesScoped('tok', 10, 0);
    expect(again.sales[0]).toMatchObject({ lineCount: 1, paymentMethod: 'card', userId: null });
    expect(payloadOf('list_sales_scoped')).toMatchObject({ limit: 10, offset: 0 });
  });

  it('returns a body with no sales array exactly as it arrived', async () => {
    // Not a page: passing it through lets the caller see the real answer instead
    // of a silently empty list.
    invokeMock.mockImplementationOnce(() => Promise.resolve({ error: 'nope' }));
    const page = await sales.listSalesScoped('tok');
    expect(page).toEqual({ error: 'nope' });
  });
});

describe('api/system — the fallbacks', () => {
  it('falls back to the unscoped version command when the scoped one is unavailable', async () => {
    const answers: Record<string, () => Promise<unknown>> = {
      version_scoped: () => Promise.reject(new Error('version_scoped not found')),
      version: () => Promise.resolve({ version: '0.0.44', buildId: 'abc' }),
    };
    invokeMock.mockImplementation((command) => (answers[command] ?? (() => Promise.resolve({})))());
    await expect(system.getVersionScoped('tok')).resolves.toMatchObject({ version: '0.0.44' });
    expect(invokeMock.mock.calls.map(([name]) => name)).toContain('version');
  });

  it('rethrows a scoped version failure that is not about the command being missing', async () => {
    invokeMock.mockImplementation(() => Promise.reject(new Error('permission denied')));
    await expect(system.getVersionScoped('tok')).rejects.toThrow(/permission denied/);
  });

  it('returns null from the diagnostic path picker when the dialog is dismissed', async () => {
    vi.doMock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn(() => Promise.resolve(null)) }));
    const { pickDiagnosticExportPath } = await import('@/api/system');
    await expect(pickDiagnosticExportPath()).resolves.toBeNull();
    vi.doUnmock('@tauri-apps/plugin-dialog');
  });
});
