import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import DashboardScreen from '@/features/reports/DashboardScreen';
import reportsFtl from '@/locales/reports.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import subscriptionFtl from '@/locales/subscription.ftl?raw';

// ── Why this file exists ────────────────────────────────────────────
// DashboardScreen.test.tsx grades the KPIs and the per-currency split through
// the rendered DOM. What it never reaches is the OPTION BUILDER layer: the
// tooltip and axis formatters (which decide which currency a hovered point is
// priced in), the heatmap/donut option construction, the CSV export payload,
// the weekly/monthly series cache arms (success, failure, cancelled-on-unmount)
// and the granularity radiogroup's arrow keys. Those live in closures handed to
// ECharts, so the only way to grade them is to capture the option and call the
// formatter — which is exactly what a real tooltip does.

const gate = { locked: false };

const captured = vi.hoisted(() => ({
  charts: [] as Array<{ option: Record<string, unknown>; onEvents: Record<string, (p: unknown) => void> | undefined }>,
}));

vi.mock('echarts-for-react/lib/core', () => ({
  default: (props: Record<string, unknown>) => {
    captured.charts.push({
      option: props['option'] as Record<string, unknown>,
      onEvents: props['onEvents'] as Record<string, (p: unknown) => void> | undefined,
    });
    const { option, notMerge, echarts, style, onEvents, ...rest } = props;
    void option; void notMerge; void echarts; void onEvents;
    return <div {...rest} data-testid="echarts-mock" style={style as React.CSSProperties} />;
  },
}));

vi.mock('echarts/core', () => ({
  use: vi.fn(),
  init: vi.fn(),
  getInstanceByDom: vi.fn(() => null),
  dispose: vi.fn(),
  graphic: { LinearGradient: vi.fn() },
}));
vi.mock('echarts/charts', () => ({ BarChart: {}, LineChart: {}, PieChart: {}, HeatmapChart: {} }));
vi.mock('echarts/components', () => ({ GridComponent: {}, TooltipComponent: {}, LegendComponent: {}, VisualMapComponent: {}, GraphicComponent: {} }));
vi.mock('echarts/renderers', () => ({ CanvasRenderer: {} }));

const apiMocks = vi.hoisted(() => ({
  daily: vi.fn(),
  weekly: vi.fn(),
  monthly: vi.fn(),
  top: vi.fn(),
  stock: vi.fn(),
  cats: vi.fn(),
  heat: vi.fn(),
  downloadCsv: vi.fn(),
}));

vi.mock('@/api/reports', () => ({
  getDailyRevenue: (...a: unknown[]) => apiMocks.daily(...a),
  getWeeklyRevenue: (...a: unknown[]) => apiMocks.weekly(...a),
  getMonthlyRevenue: (...a: unknown[]) => apiMocks.monthly(...a),
  getTopProducts: (...a: unknown[]) => apiMocks.top(...a),
  getLowStockAlerts: (...a: unknown[]) => apiMocks.stock(...a),
  getCategoryBreakdown: (...a: unknown[]) => apiMocks.cats(...a),
  getHourlyHeatmap: (...a: unknown[]) => apiMocks.heat(...a),
}));

// The store-zone anchor RE-SEEDS the untouched range once it arrives, which
// cancels any on-demand series read that started before it. These cases grade
// the series arms, so the anchor stays unknown (the documented FALLBACK_STORE_TZ
// path) and the range is stable from the first paint.
// The store-zone anchor RE-SEEDS the untouched range the moment a zone arrives
// (and on failure it falls back to UTC), and that re-seed cancels any on-demand
// series read started before it. The anchor's own behaviour is graded in the
// zone suite; here it is pinned to "not known yet" so the range is stable from
// the first paint and the weekly/monthly arms can be driven without racing a
// second load.
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => null }));

vi.mock('@/utils/export-csv', () => ({ downloadCsv: (...a: unknown[]) => apiMocks.downloadCsv(...a) }));

vi.mock('@/contexts/SubscriptionContext', () => ({
  useAdminGate: () => ({ locked: gate.locked, state: gate.locked ? 'expired' : 'active' }),
  useSubscription: () => ({ state: 'active', caps: { tier: 'pro' } }),
}));

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'USD', setCurrency: vi.fn(), loading: false }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-1' }),
  useWorkspaceScope: () => null,
}));

vi.mock('@/hooks/useWorkspaceNav', () => ({ useWorkspaceNav: () => ({ goToWorkspacePicker: vi.fn() }) }));

vi.mock('@/features/reports/DebtRemindersCard', () => ({ DebtRemindersCard: () => null }));

vi.mock('@/components/Card', () => ({
  Card: ({ children, className }: { children?: React.ReactNode; className?: string }) => (
    <div className={className}>{children}</div>
  ),
}));
vi.mock('@/components/Spinner', () => ({ Spinner: (p: { 'aria-label'?: string }) => <div data-testid="spinner" aria-label={p['aria-label']} /> }));
vi.mock('@/features/reports/DashboardScreen.css', () => ({}));

const bundle = new FluentBundle('en', { useIsolating: false });
bundle.addResource(new FluentResource(reportsFtl));
bundle.addResource(new FluentResource(sharedFtl));
bundle.addResource(new FluentResource(subscriptionFtl));
const l10n = new ReactLocalization([bundle]);

function renderScreen() {
  return render(
    <LocalizationProvider l10n={l10n}>
      <DashboardScreen />
    </LocalizationProvider>,
  );
}

function revenueRow(currency: string, total: number, count = 1, date = '2026-07-07') {
  return {
    date, currency, total_minor: total, sale_count: count,
    cogs_minor: 0, gross_profit_minor: total, gross_margin_percent: 100,
  };
}

function findChart(predicate: (option: Record<string, unknown>) => boolean) {
  // The mock captures one option per RENDER, so the newest match is the live
  // one — the first is whatever the initial load drew.
  const hits = captured.charts.filter((c) => predicate(c.option));
  expect(hits.length, 'chart option was not built').toBeGreaterThan(0);
  return hits[hits.length - 1]!;
}

const lineChart = () => findChart((o) => Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'line'));
const barChart = () => findChart((o) => Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'bar'));
const pieChart = () => findChart((o) => Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'pie'));
const heatmapChart = () => findChart((o) => Array.isArray(o['series']) && (o['series'] as Array<{ type?: string }>).some((s) => s.type === 'heatmap'));

async function armDefaults(extra: Partial<Record<'daily' | 'weekly' | 'monthly' | 'top' | 'stock' | 'cats' | 'heat', unknown[]>> = {}) {
  apiMocks.daily.mockResolvedValue(extra.daily ?? []);
  apiMocks.weekly.mockResolvedValue(extra.weekly ?? []);
  apiMocks.monthly.mockResolvedValue(extra.monthly ?? []);
  apiMocks.top.mockResolvedValue(extra.top ?? []);
  apiMocks.stock.mockResolvedValue(extra.stock ?? []);
  apiMocks.cats.mockResolvedValue(extra.cats ?? []);
  apiMocks.heat.mockResolvedValue(extra.heat ?? []);
}

async function renderLoaded(extra: Parameters<typeof armDefaults>[0] = {}) {
  await armDefaults(extra);
  const view = renderScreen();
  await waitFor(() => expect(screen.queryByTestId('spinner')).toBeNull());
  return view;
}

describe('DashboardScreen option builders and series arms', () => {
  beforeEach(() => {
    gate.locked = false;
    captured.charts.length = 0;
    for (const fn of Object.values(apiMocks)) fn.mockReset();
    apiMocks.downloadCsv.mockReset();
  });

  it('renders the administrative lock and reads nothing while the subscription is not active', async () => {
    gate.locked = true;
    await armDefaults();
    renderScreen();
    expect(screen.getByLabelText('Administrative features locked')).toBeTruthy();
    await Promise.resolve();
    expect(apiMocks.daily).not.toHaveBeenCalled();
  });

  it('prices every hovered point in its own currency and breaks the line on a missing period', async () => {
    await renderLoaded({
      daily: [
        revenueRow('USD', 1234, 1, '2026-07-01'),
        revenueRow('IDR', 500000, 2, '2026-07-02'),
      ],
    });
    const option = lineChart().option as {
      tooltip: { formatter: (p: unknown) => string };
      xAxis: { data: string[] };
      yAxis: { axisLabel: { formatter: (v: number) => string } };
      series: Array<{ name: string; data: Array<number | null> }>;
    };
    expect(option.xAxis.data).toEqual(['2026-07-01', '2026-07-02']);

    // Series names are localized and suffixed with the code when more than one
    // currency is plotted — that suffix is what the formatter maps back.
    const revName = l10n.getString('dashboard-chart-revenue') + ' (USD)';
    const profitIdr = l10n.getString('dashboard-chart-profit') + ' (IDR)';
    const html = option.tooltip.formatter([
      { seriesName: revName, marker: 'A', value: 1234 },
      { seriesName: profitIdr, marker: 'B', value: 500000 },
      { seriesName: revName, marker: 'C', value: null },
      { seriesName: revName, marker: 'D', value: undefined },
    ]);
    expect(html).toContain('A' + revName + ': $12.34');
    // The IDR point is priced by ITS OWN code, never reformatted as dollars.
    expect(html).toContain('B' + profitIdr + ': IDR');
    expect(html).not.toContain('B' + profitIdr + ': $');
    expect(html.split('<br/>')).toHaveLength(2);

    // A two-currency axis stays unitless; the tooltip carries the code.
    expect(option.yAxis.axisLabel.formatter(1200)).toBe('1.2K');

    // The USD series has no row on the IDR-only day, so the point is a BREAK.
    const usd = option.series.find((s) => s.name === l10n.getString('dashboard-chart-revenue') + ' (USD)')!;
    expect(usd.data).toEqual([1234, null]);
  });

  it('labels a single-currency axis with that currency and ignores a malformed tooltip payload', async () => {
    await renderLoaded({ daily: [revenueRow('USD', 1234)] });
    const option = lineChart().option as {
      tooltip: { formatter: (p: unknown) => string };
      yAxis: { axisLabel: { formatter: (v: number) => string } };
    };
    expect(option.yAxis.axisLabel.formatter(1234)).toContain('$');
    expect(option.tooltip.formatter('not-an-array')).toBe('');
    expect(option.tooltip.formatter([])).toBe('');
  });

  it('builds one heatmap option on the store day names with the max sale count', async () => {
    await renderLoaded({ heat: [{ hour: 1, day_of_week: 1, sale_count: 7 }, { hour: 2, day_of_week: 0, sale_count: 3 }] });
    const option = heatmapChart().option as {
      visualMap: { max: number };
      yAxis: { data: string[] };
      xAxis: { data: string[] };
      tooltip: { formatter: (p: { value: [number, number, number] }) => string };
    };
    expect(option.visualMap.max).toBe(7);
    expect(option.xAxis.data).toHaveLength(24);
    expect(option.xAxis.data[1]).toBe('1:00');
    expect(option.yAxis.data[1]).toBe(l10n.getString('day-monday'));
    expect(option.tooltip.formatter({ value: [1, 1, 7] })).toBe(l10n.getString('dashboard-heatmap-tooltip', { day: l10n.getString('day-monday'), hour: '1:00', count: '7' }));
  });

  it('prices each top-product bar series in its own currency', async () => {
    const row = (name: string, currency: string, total: number) => ({
      product_id: name, sku: name, name, currency, total_qty: 1, total_minor: total,
      cogs_minor: 0, gross_profit_minor: total, gross_margin_percent: 100,
    });
    await renderLoaded({
      top: [row('Latte', 'USD', 90000), row('Beans', 'USD', 45000), row('Kopi', 'IDR', 700000)],
    });
    const option = barChart().option as {
      tooltip: { formatter: (p: unknown) => string };
      xAxis: { axisLabel: { formatter: (v: number) => string } };
      series: Array<{ name: string; data: Array<number | { value: number } | null> }>;
    };
    // Two same-currency products fill one bucket; the third opens a second.
    // With more than one denomination EVERY series is suffixed with its code.
    expect(option.series.map((s) => s.name).sort()).toEqual([
      l10n.getString('dashboard-chart-top-products') + ' (IDR)',
      l10n.getString('dashboard-chart-top-products') + ' (USD)',
    ].sort());

    const html = option.tooltip.formatter([
      { seriesName: l10n.getString('dashboard-chart-top-products') + ' (USD)', marker: '', value: { value: 90000 } },
      { seriesName: l10n.getString('dashboard-chart-top-products') + ' (USD)', marker: '', value: null },
      { seriesName: l10n.getString('dashboard-chart-top-products') + ' (IDR)', marker: '', value: 700000 },
    ]);
    expect(html).toContain('$900.00');
    expect(html).toContain('(IDR): IDR');
    expect(html.split('<br/>')).toHaveLength(2);

    expect(option.xAxis.axisLabel.formatter(900)).toBe('900');
    expect(option.xAxis.axisLabel.formatter(1200)).toBe('1.2K');
  });

  it('formats a single-currency top-product axis with its currency and tolerates junk params', async () => {
    await renderLoaded({ top: [{ product_id: 'p', sku: 'p', name: 'Latte', currency: 'USD', total_qty: 1, total_minor: 90000, cogs_minor: 0, gross_profit_minor: 90000, gross_margin_percent: 100 }] });
    const option = barChart().option as {
      tooltip: { formatter: (p: unknown) => string };
      xAxis: { axisLabel: { formatter: (v: number) => string } };
    };
    expect(option.xAxis.axisLabel.formatter(90000)).toContain('$');
    expect(option.tooltip.formatter(undefined)).toBe('');
  });

  it('opens the category detail on a slice click and closes it again', async () => {
    await renderLoaded({
      cats: [
        { category_name: 'Drinks', total_minor: 75000, currency: 'USD' },
        { category_name: 'Food', total_minor: 25000, currency: 'USD' },
      ],
    });
    const pie = pieChart();
    const option = pie.option as { tooltip: { valueFormatter: (v: unknown) => string } };
    expect(option.tooltip.valueFormatter(75000)).toBe('$750.00');

    act(() => { pie.onEvents!['click']!({ name: 'Drinks' }); });
    await waitFor(() => expect(document.querySelector('.dashboard-category-detail-name')?.textContent).toBe('Drinks'));
    expect(document.querySelector('.dashboard-category-detail-pct')?.textContent).toBe('75.0%');

    fireEvent.click(document.querySelector('.dashboard-category-detail-clear')!);
    await waitFor(() => expect(document.querySelector('.dashboard-category-detail')).toBeNull());
  });

  it('draws one donut per currency so a slice is never a share of a mixed total', async () => {
    await renderLoaded({
      cats: [
        { category_name: 'Drinks', total_minor: 75000, currency: 'USD' },
        { category_name: 'Kopi', total_minor: 500000, currency: 'IDR' },
      ],
    });
    // Two donuts are MOUNTED (the capture array holds every render's copy).
    expect(screen.getAllByLabelText(l10n.getString('dashboard-chart-category-aria'))).toHaveLength(2);
    const labels = Array.from(document.querySelectorAll('.dashboard-category-currency')).map((el) => el.textContent);
    expect(labels.sort()).toEqual(['IDR', 'USD']);
  });

  it('exports the revenue series with its currency column and stringified figures', async () => {
    await renderLoaded({
      daily: [revenueRow('USD', 1234, 3), revenueRow('IDR', 500000, 2)],
    });
    fireEvent.click(screen.getByLabelText('Export dashboard data as CSV'));
    expect(apiMocks.downloadCsv).toHaveBeenCalledTimes(1);
    const [filename, columns, rows] = apiMocks.downloadCsv.mock.calls[0] as [string, Array<{ key: string }>, Array<Record<string, string>>];
    expect(filename).toMatch(/^reports-dashboard-.*-to-.*\.csv$/);
    expect(columns.map((c) => c.key)).toEqual(['date', 'currency', 'total', 'profit', 'count']);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toEqual({ date: '2026-07-07', currency: 'USD', total: '1234', profit: '1234', count: '3' });
  });

  it('re-reads the range when the To date is edited and Apply is pressed', async () => {
    await renderLoaded({ daily: [revenueRow('USD', 1234)] });
    // The To input carries min={fromDraft}, and the default window ends today,
    // so the edited value must sit INSIDE the draft window to be accepted.
    const fromInput = screen.getByLabelText('From') as HTMLInputElement;
    const to = screen.getByLabelText('To');
    const nextDay = (() => {
      const [y, m, d] = fromInput.value.split('-').map(Number);
      const date = new Date(Date.UTC(y!, m! - 1, d! + 1));
      return date.toISOString().slice(0, 10);
    })();
    fireEvent.change(to, { target: { value: nextDay } });
    const before = apiMocks.daily.mock.calls.length;
    fireEvent.click(screen.getByLabelText('Apply'));
    await waitFor(() => expect(apiMocks.daily.mock.calls.length).toBeGreaterThan(before));
    // Each load reads the current range AND the previous period, so the newest
    // call is not necessarily the current one — match on the edited bound.
    expect(apiMocks.daily.mock.calls.some((c) => c[1] === nextDay)).toBe(true);
  });

  it('moves the granularity radiogroup with its arrow keys and wraps at both ends', async () => {
    await renderLoaded({ daily: [revenueRow('USD', 1234)] });
    const radios = screen.getAllByRole('radio');
    const [daily, weekly, monthly] = radios as [HTMLElement, HTMLElement, HTMLElement];
    expect(daily.getAttribute('aria-checked')).toBe('true');

    fireEvent.keyDown(daily, { key: 'ArrowRight' });
    await waitFor(() => expect(weekly.getAttribute('aria-checked')).toBe('true'));
    expect(document.activeElement).toBe(weekly);

    fireEvent.keyDown(weekly, { key: 'ArrowRight' });
    await waitFor(() => expect(monthly.getAttribute('aria-checked')).toBe('true'));
    fireEvent.keyDown(monthly, { key: 'ArrowRight' });
    await waitFor(() => expect(daily.getAttribute('aria-checked')).toBe('true'));

    fireEvent.keyDown(daily, { key: 'ArrowUp' });
    await waitFor(() => expect(monthly.getAttribute('aria-checked')).toBe('true'));

    // Tab (or any other key) must leave the group alone.
    fireEvent.keyDown(monthly, { key: 'Tab' });
    expect(monthly.getAttribute('aria-checked')).toBe('true');
  });


  it('maps the weekly series onto week_start and reuses the cached read', async () => {
    await renderLoaded({
      daily: [revenueRow('USD', 1234)],
      weekly: [{ week_start: '2026-07-06', total_minor: 9000, gross_profit_minor: 4000, sale_count: 2, currency: 'USD' }],
    });
    fireEvent.click(screen.getAllByRole('radio')[1]!);
    await waitFor(() => expect(apiMocks.weekly).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByTestId('spinner')).toBeNull());
    const weeklyOption = lineChart().option as { xAxis: { data: string[] } };
    expect(weeklyOption.xAxis.data).toEqual(['2026-07-06']);

    // Back to Daily, then Weekly again: the cached read is reused.
    fireEvent.click(screen.getAllByRole('radio')[0]!);
    await waitFor(() => expect(screen.getAllByRole('radio')[0]!.getAttribute('aria-checked')).toBe('true'));
    fireEvent.click(screen.getAllByRole('radio')[1]!);
    await waitFor(() => expect(screen.getAllByRole('radio')[1]!.getAttribute('aria-checked')).toBe('true'));
    expect(apiMocks.weekly).toHaveBeenCalledTimes(1);
  });

  it('maps the monthly series onto month', async () => {
    await renderLoaded({
      daily: [revenueRow('USD', 1234)],
      monthly: [{ month: '2026-07', total_minor: 9000, gross_profit_minor: 4000, sale_count: 2, currency: 'USD' }],
    });
    fireEvent.click(screen.getAllByRole('radio')[2]!);
    await waitFor(() => expect(apiMocks.monthly).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByTestId('spinner')).toBeNull());
    const option = lineChart().option as { xAxis: { data: string[] } };
    expect(option.xAxis.data).toEqual(['2026-07']);
  });

  // The series cache is keyed by granularity AND range, so a failure can only be
  // observed on a range that has not been read yet: render, then fail the first
  // monthly read. (Switching back to a cached granularity reuses the cache and
  // never issues the read at all — that is the weekly case above.)
  it('reports a failed series read instead of leaving the card spinning', async () => {
    apiMocks.monthly.mockRejectedValueOnce(new Error('boom'));
    await renderLoaded({ daily: [revenueRow('USD', 1234)] });
    fireEvent.click(screen.getAllByRole('radio')[2]!);
    await waitFor(() => expect(apiMocks.monthly).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(document.querySelector('.dashboard-error')?.textContent).toBe(l10n.getString('dashboard-error-load')));
    expect(screen.queryByTestId('spinner')).toBeNull();
  });

  it('drops a series response that lands after the screen unmounted', async () => {
    const view = await renderLoaded({ daily: [revenueRow('USD', 1234)] });
    let settle: (rows: unknown[]) => void = () => {};
    apiMocks.weekly.mockImplementation(() => new Promise((resolve) => { settle = resolve; }));
    const consoleError = vi.spyOn(console, 'error');
    fireEvent.click(screen.getAllByRole('radio')[1]!);
    await waitFor(() => expect(apiMocks.weekly).toHaveBeenCalled());
    // Unmount while the read is open: the effect cleanup sets cancelled, and the
    // late answer must not touch state (React would warn about it).
    view.unmount();
    await act(async () => { settle([{ week_start: '2026-07-06', total_minor: 1, gross_profit_minor: 1, sale_count: 1, currency: 'USD' }]); });
    expect(consoleError).not.toHaveBeenCalled();
    consoleError.mockRestore();
  });
});
