// ── MenuEngineeringScreen — the chart seam, the stale-fetch guards, the CSV export ─
//
// The screen's own suite mocks recharts as a set of null components, which is
// right for asserting the DOM it OWNS but throws away the props it HANDS to the
// chart: tickFormatter, the dot shape, the tooltip renderer and the legend
// formatter were therefore never called (101/129 statements, 34/41 functions,
// 53/83 branches before this file). This suite's recharts mock CAPTURES those
// props and hands them back, so the screen's formatting logic runs without a
// real chart in jsdom.
//
// It also covers the two arms that no rendering can reach by accident: the
// fetch generation guard (a stale read must not repaint) and the §B admin lock
// (which returns before the screen mounts at all).

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, cloneElement } from 'react';
import { render, screen, waitFor, fireEvent } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import { createEnUsLocalization } from '@/i18n/createEnUsLocalization';
import MenuEngineeringScreen from '@/features/reports/MenuEngineeringScreen';
import { isoDaysAgo } from '@/features/analytics/analytics-data';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';
import * as reportsApi from '@/api/reports';
import * as csvApi from '@/features/reports/csv';
import type { MenuEngineeringResult } from '@/api/reports';

// Everything the recharts mock hands back to a test lives in one hoisted box
// (vi.mock factories are hoisted above imports).
const probe = vi.hoisted(() => ({
  gate: { locked: false, state: 'active' as string },
  tickFormatter: null as null | ((v: number) => string),
  tooltipContent: null as null | ((a: unknown) => unknown),
  legendFormatter: null as null | ((v: string) => unknown),
  dotShape: null as null | unknown,
}));

vi.mock('recharts', () => {
  const Passthrough = ({ children }: { children?: React.ReactNode }) => <div>{children}</div>;
  return {
    ScatterChart: Passthrough,
    ResponsiveContainer: Passthrough,
    ReferenceLine: () => null,
    ReferenceArea: () => null,
    CartesianGrid: () => null,
    XAxis: () => null,
    Scatter: (props: Record<string, unknown>) => {
      probe.dotShape = props['shape'];
      return null;
    },
    YAxis: (props: Record<string, unknown>) => {
      probe.tickFormatter = (props['tickFormatter'] as (v: number) => string) ?? null;
      return null;
    },
    Tooltip: (props: Record<string, unknown>) => {
      probe.tooltipContent = (props['content'] as (a: unknown) => unknown) ?? null;
      return null;
    },
    Legend: (props: Record<string, unknown>) => {
      probe.legendFormatter = (props['formatter'] as (v: string) => unknown) ?? null;
      return null;
    },
  };
});

vi.mock('@/contexts/SubscriptionContext', () => ({
  useAdminGate: () => probe.gate,
}));

vi.mock('@/api/reports', () => ({ getMenuEngineering: vi.fn() }));

const mockGetPrimaryLocationScoped = vi.fn();
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'USD', setCurrency: vi.fn(), loading: false }),
}));

// The CSV writer is exercised through its own suite; here the screen's job is
// the SHAPE it builds (headers, per-row cells, the filename's window).
vi.mock('@/features/reports/csv', () => ({
  buildCsv: vi.fn(() => 'CSV-BODY'),
  downloadCsv: vi.fn(),
}));

const RESULT: MenuEngineeringResult = {
  median_volume: 50,
  median_margin: 2500,
  rows: [
    {
      product_id: 'p1',
      sku: 'STEAK',
      name: 'Ribeye Steak',
      total_volume: 100,
      unit_price_minor: 2500,
      unit_cost_minor: 800,
      margin_per_unit: 1700,
      total_margin_minor: 170000,
      total_revenue_minor: 250000,
      currency: 'USD',
    },
    {
      product_id: 'p2',
      sku: 'COMP',
      name: 'Comped Water',
      total_volume: 10,
      unit_price_minor: 0,
      unit_cost_minor: 0,
      margin_per_unit: 0,
      total_margin_minor: 0,
      total_revenue_minor: 0,
      currency: 'USD',
    },
  ],
};

function renderScreen() {
  const l10n = createEnUsLocalization();
  return render(
    <LocalizationProvider l10n={l10n}>
      <MenuEngineeringScreen />
    </LocalizationProvider>,
  );
}

async function waitForTable() {
  await waitFor(() => expect(screen.getByText('Ribeye Steak')).toBeTruthy());
}

// The generation-guard cases below depend on ONE premise: the window re-seeds to
// a DIFFERENT calendar day when the store's offset lands, so a second read is
// issued. A hardcoded store offset only satisfies that for part of the day - with
// the host at +07:00 and the fixture at '+07:00' the two windows are the SAME, no
// second read is ever issued, and the case hangs on a spinner that is doing the
// right thing. Measured 2026-12-27 07:57 WIB: getMenuEngineering called once.
// So the offset is chosen at test time and PROVEN to move the window.
function storeTzWithADifferentWindow(): string {
  const deviceOffsetMin = -new Date().getTimezoneOffset();
  const fmt = (minutes: number): string => {
    const sign = minutes < 0 ? '-' : '+';
    const abs = Math.abs(minutes);
    return sign + String(Math.floor(abs / 60)).padStart(2, '0') + ':' + String(abs % 60).padStart(2, '0');
  };
  for (const deltaHours of [12, -12, 11, -11, 13, -13, 10, -10, 14, -14]) {
    const tz = fmt(deviceOffsetMin + deltaHours * 60);
    if (isoDaysAgo(30, tz) !== isoDaysAgo(30)) return tz;
  }
  throw new Error('no store offset moves the 30-day window off the device day');
}

describe('MenuEngineeringScreen — the recharts props it hands out', () => {
  beforeEach(() => {
    probe.gate = { locked: false, state: 'active' };
    probe.tickFormatter = null;
    probe.tooltipContent = null;
    probe.legendFormatter = null;
    probe.dotShape = null;
    vi.mocked(reportsApi.getMenuEngineering).mockReset();
    vi.mocked(reportsApi.getMenuEngineering).mockResolvedValue(RESULT);
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
    vi.mocked(csvApi.buildCsv).mockClear();
    vi.mocked(csvApi.downloadCsv).mockClear();
  });

  it('compacts the margin axis: millions, thousands, and a plain count', async () => {
    renderScreen();
    await waitForTable();
    expect(probe.tickFormatter).not.toBeNull();
    const fmt = probe.tickFormatter!;
    // Minor units get very large very fast on a rupiah store; the axis label
    // is the only place a reader can tell 1.5M from 1500.
    expect(fmt(2_000_000)).toBe('2.0M');
    expect(fmt(1_500)).toBe('1.5K');
    expect(fmt(12)).toBe('12');
  });

  it('renders a placed dot and nothing for an unplaced one', async () => {
    renderScreen();
    await waitForTable();
    expect(probe.dotShape).not.toBeNull();
    const shape = probe.dotShape as React.ReactElement;
    const placed = render(
      <LocalizationProvider l10n={createEnUsLocalization()}>
        {shape}
      </LocalizationProvider>,
    );
    // recharts clones the element with the point's coordinates; rendering the
    // element as-is has no cx/cy, which is exactly the guard under test.
    const { container, unmount } = placed;
    expect(container.querySelector('.menu-eng-scatter-dot')).toBeNull();
    unmount();
    const cloned = cloneElement(shape, { cx: 10, cy: 20, fill: '#10b981' } as never);
    const withPoint = render(
      <LocalizationProvider l10n={createEnUsLocalization()}>{cloned}</LocalizationProvider>,
    );
    expect(withPoint.container.querySelector('.menu-eng-scatter-dot')).not.toBeNull();
  });

  it('renders the hover tooltip with the row currency and a dash for a free item', async () => {
    renderScreen();
    await waitForTable();
    expect(probe.tooltipContent).not.toBeNull();
    const content = probe.tooltipContent!;

    // Four refusal arms before the body: no hover, no payload, an empty
    // payload, and an entry that carries no row.
    expect(content({ active: false, payload: [{ payload: RESULT.rows[0] }] })).toBeNull();
    expect(content({ active: true, payload: [] })).toBeNull();
    expect(content({ active: true })).toBeNull();
    expect(content({ active: true, payload: [{}] })).toBeNull();

    const { container } = render(
      <LocalizationProvider l10n={createEnUsLocalization()}>
        {content({ active: true, payload: [{ payload: RESULT.rows[0] }] }) as React.ReactElement}
      </LocalizationProvider>,
    );
    const tip = container.querySelector('.menu-eng-tooltip') as HTMLElement;
    expect(tip).not.toBeNull();
    expect(tip).toHaveTextContent('Ribeye Steak');
    expect(tip).toHaveTextContent('100');
    // The ROW's own currency, at its own exponent.
    expect(tip).toHaveTextContent('$2,500.00');
    expect(tip).toHaveTextContent('32.0%');

    const free = render(
      <LocalizationProvider l10n={createEnUsLocalization()}>
        {content({ active: true, payload: [{ payload: RESULT.rows[1] }] }) as React.ReactElement}
      </LocalizationProvider>,
    );
    // A zero-priced row has no food-cost ratio; the tooltip must not print NaN.
    expect(free.container.querySelector('.menu-eng-tooltip')).toHaveTextContent('—');
  });

  it('colours the legend entry for a known quadrant and tolerates an unknown one', async () => {
    renderScreen();
    await waitForTable();
    expect(probe.legendFormatter).not.toBeNull();
    const fmt = probe.legendFormatter!;
    const known = render(
      <LocalizationProvider l10n={createEnUsLocalization()}>
        {fmt('Star') as React.ReactElement}
      </LocalizationProvider>,
    );
    const span = known.container.querySelector('span') as HTMLElement;
    expect(span.style.color).toBe('rgb(16, 185, 129)');

    const unknown = render(
      <LocalizationProvider l10n={createEnUsLocalization()}>
        {fmt('Mystery') as React.ReactElement}
      </LocalizationProvider>,
    );
    // A quadrant the meta table does not know must not crash the legend.
    expect(unknown.container.querySelector('span')).toHaveTextContent('Mystery');
  });
});

describe('MenuEngineeringScreen — the fetch generation guard', () => {
  // Pin the clock to 20:00Z: the UTC-anchored first window ends 2026-01-15
  // while a +07:00 store is already on 2026-01-16, so the re-seed MOVES the
  // window and a second read really is issued. Unpinned, the two windows
  // name the same dates for most of the day (and all day on a +07:00 host),
  // no second read fires, and these cases time out on the spinner — the
  // guard was never the thing failing.
  let nowSpy: ReturnType<typeof vi.spyOn> | null = null;
  beforeEach(() => {
    probe.gate = { locked: false, state: 'active' };
    vi.mocked(reportsApi.getMenuEngineering).mockReset();
    mockGetPrimaryLocationScoped.mockReset();
    nowSpy = vi.spyOn(Date, 'now').mockReturnValue(Date.UTC(2026, 0, 15, 20, 0, 0));
  });
  afterEach(() => {
    nowSpy?.mockRestore();
    nowSpy = null;
  });

  // The two reads must name DIFFERENT windows, or there is no stale read
  // for the guard to ignore and the case proves nothing.
  function expectWindowMoved() {
    const windows = vi
      .mocked(reportsApi.getMenuEngineering)
      .mock.calls.map(([start, end]) => [start, end]);
    expect(windows).toEqual([
      ['2025-12-16', '2026-01-15'],
      ['2025-12-17', '2026-01-16'],
    ]);
  }

  // The window re-seeds itself the moment the store timezone resolves, so a
  // mount with a late store profile puts TWO reads in flight with DIFFERENT
  // windows — exactly the race the guard exists for. Driving it that way (not
  // through the date inputs) also keeps the picker out of the picture: the
  // screen renders the spinner, not the form, while a read is pending.
  it('ignores a stale SUCCESS that lands after a newer read', async () => {
    const slow = { release: null as null | ((v: unknown) => void) };
    const store = { release: null as null | ((v: unknown) => void) };
    mockGetPrimaryLocationScoped.mockReturnValue(
      new Promise((resolve) => {
        store.release = resolve;
      }),
    );
    let call = 0;
    vi.mocked(reportsApi.getMenuEngineering).mockImplementation(() => {
      call += 1;
      if (call === 1) {
        // The first read is for the LOCAL window and is the one to discard.
        return new Promise((resolve) => {
          slow.release = resolve;
        }) as never;
      }
      return Promise.resolve({
        ...RESULT,
        rows: [{ ...RESULT.rows[0]!, product_id: 'p9', name: 'Fresh Item' }],
      });
    });

    renderScreen();
    await waitFor(() => expect(mockGetPrimaryLocationScoped).toHaveBeenCalled());
    await act(async () => {
      store.release?.({ id: 'store-a', name: 'Store A', timezone: storeTzWithADifferentWindow() });
    });
    // The premise, asserted rather than assumed: the re-seed must have produced a
    // SECOND read. Without it the guard under test is never exercised.
    await waitFor(() => expect(vi.mocked(reportsApi.getMenuEngineering)).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByText('Fresh Item')).toBeTruthy());
    expectWindowMoved();

    // The first read now answers with the window nobody is looking at.
    await act(async () => {
      slow.release?.(RESULT);
    });
    expect(screen.getByText('Fresh Item')).toBeTruthy();
    expect(screen.queryByText('Ribeye Steak')).toBeNull();
  });

  it('ignores a stale FAILURE that lands after a newer read', async () => {
    const slow = { reject: null as null | ((e: unknown) => void) };
    const store = { release: null as null | ((v: unknown) => void) };
    mockGetPrimaryLocationScoped.mockReturnValue(
      new Promise((resolve) => {
        store.release = resolve;
      }),
    );
    let call = 0;
    vi.mocked(reportsApi.getMenuEngineering).mockImplementation(() => {
      call += 1;
      if (call === 1) {
        return new Promise((_resolve, reject) => {
          slow.reject = reject;
        }) as never;
      }
      return Promise.resolve({
        ...RESULT,
        rows: [{ ...RESULT.rows[0]!, product_id: 'p9', name: 'Fresh Item' }],
      });
    });

    renderScreen();
    await waitFor(() => expect(mockGetPrimaryLocationScoped).toHaveBeenCalled());
    await act(async () => {
      store.release?.({ id: 'store-a', name: 'Store A', timezone: storeTzWithADifferentWindow() });
    });
    // The premise, asserted rather than assumed: the re-seed must have produced a
    // SECOND read. Without it the guard under test is never exercised.
    await waitFor(() => expect(vi.mocked(reportsApi.getMenuEngineering)).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByText('Fresh Item')).toBeTruthy());
    expectWindowMoved();

    await act(async () => {
      slow.reject?.(new Error('backend went away'));
    });
    // A stale rejection must not raise the banner over a good table. The
    // banner is localized (raw backend text never renders), so assert on
    // the banner element itself — the text check alone cannot fail.
    expect(document.querySelector('.menu-eng-error')).toBeNull();
    expect(screen.queryByText(/backend went away/)).toBeNull();
    expect(screen.getByText('Fresh Item')).toBeTruthy();
  });
});

describe('MenuEngineeringScreen — §B lock and the CSV export', () => {
  beforeEach(() => {
    probe.gate = { locked: false, state: 'active' };
    vi.mocked(reportsApi.getMenuEngineering).mockReset();
    vi.mocked(reportsApi.getMenuEngineering).mockResolvedValue(RESULT);
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
    vi.mocked(csvApi.buildCsv).mockClear();
    vi.mocked(csvApi.downloadCsv).mockClear();
  });

  it('renders the admin lock instead of the report when the subscription is not active', async () => {
    probe.gate = { locked: true, state: 'grace' };
    renderScreen();

    // The lock is a §B gate: the report must not even READ its data.
    expect(document.querySelector('.tier-locked')).not.toBeNull();
    expect(reportsApi.getMenuEngineering).not.toHaveBeenCalled();
    expect(screen.queryByText('Menu Engineering')).toBeNull();
  });

  it('exports the annotated rows with the row currency and the chosen window', async () => {
    renderScreen();
    await waitForTable();

    // Only the start date moves: changing it puts the screen back into its
    // spinner (the form unmounts while a read is pending), so the filename is
    // asserted against the start date plus the untouched default end date.
    const endDate = (screen.getByLabelText('End date') as HTMLInputElement).value;
    fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '2026-01-01' } });
    await waitFor(() =>
      expect(reportsApi.getMenuEngineering).toHaveBeenLastCalledWith(
        '2026-01-01',
        endDate,
        HARNESS_SESSION_TOKEN,
      ),
    );
    await waitForTable();

    fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));

    expect(csvApi.buildCsv).toHaveBeenCalledTimes(1);
    const [headers, rows] = vi.mocked(csvApi.buildCsv).mock.calls[0]!;
    expect(headers).toEqual([
      'Name', 'SKU', 'Currency', 'Qty', 'Revenue', 'Margin', 'Margin/Unit',
      'Food Cost %', 'Unit Price', 'Unit Cost', 'Quadrant', 'Recommendation',
    ]);
    expect(rows).toHaveLength(2);
    // One row per (product, currency); money in the ROW's code and exponent.
    expect(rows[0]).toEqual([
      'Ribeye Steak',
      'STEAK',
      'USD',
      '100',
      '$2,500.00',
      '$1,700.00',
      '$17.00',
      '32.0%',
      '$25.00',
      '$8.00',
      expect.any(String),
      expect.any(String),
    ]);
    // A zero-priced row has no food-cost ratio; the cell says so.
    expect(rows[1]![7]).toBe('—');
    expect(csvApi.downloadCsv).toHaveBeenCalledWith(
      'CSV-BODY',
      'menu-engineering-2026-01-01-' + endDate + '.csv',
    );
  });

  it('offers no export before a report has rows', async () => {
    vi.mocked(reportsApi.getMenuEngineering).mockResolvedValue({
      median_volume: 0,
      median_margin: 0,
      rows: [],
    });
    renderScreen();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Export CSV' })).toBeDisabled());
  });
});

describe('MenuEngineeringScreen — the failure banner and the table interactions', () => {
  beforeEach(() => {
    probe.gate = { locked: false, state: 'active' };
    vi.mocked(reportsApi.getMenuEngineering).mockReset();
    vi.mocked(reportsApi.getMenuEngineering).mockResolvedValue(RESULT);
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
  });

  it('renders the localized banner — and not the backend text — when the read fails', async () => {
    vi.mocked(reportsApi.getMenuEngineering).mockRejectedValue(new Error('backend exploded'));
    renderScreen();

    await waitFor(() => expect(document.querySelector('.menu-eng-error')).not.toBeNull());
    const banner = document.querySelector('.menu-eng-error') as HTMLElement;
    // ERR-05: a screen reports the localized sentence, never err.message.
    expect(banner.textContent).toContain('Failed to load menu engineering');
    expect(banner.textContent).not.toContain('backend exploded');
  });

  it('keeps one revenue KPI per currency instead of summing two codes together', async () => {
    // A store that ever traded in two currencies gets rows in both. Summing
    // them would print an amount that is not money in either code.
    vi.mocked(reportsApi.getMenuEngineering).mockResolvedValue({
      ...RESULT,
      rows: [
        RESULT.rows[0]!,
        {
          ...RESULT.rows[1]!,
          product_id: 'p3',
          sku: 'NASI',
          name: 'Fried Rice',
          currency: 'IDR',
          total_volume: 10,
          unit_price_minor: 15000,
          unit_cost_minor: 10000,
          margin_per_unit: 5000,
          total_revenue_minor: 150000,
          total_margin_minor: 50000,
        },
      ],
    });
    renderScreen();
    await waitForTable();

    const labels = [...document.querySelectorAll('.menu-eng-kpi-label')].map((n) => n.textContent ?? '');
    const revenue = labels.filter((t) => /^Total Revenue/.test(t));
    // Two buckets, so BOTH labels carry their code; the order is the sorted
    // code order, which is what keeps the cards from shuffling between reads.
    expect(revenue).toHaveLength(2);
    expect(revenue[0]!.trim().endsWith('IDR')).toBe(true);
    expect(revenue[1]!.trim().endsWith('USD')).toBe(true);
  });

  it('reads a new window when the end date moves', async () => {
    renderScreen();
    await waitForTable();
    const start = (screen.getByLabelText('Start date') as HTMLInputElement).value;

    fireEvent.change(screen.getByLabelText('End date'), { target: { value: '2026-03-31' } });

    await waitFor(() =>
      expect(reportsApi.getMenuEngineering).toHaveBeenLastCalledWith(
        start,
        '2026-03-31',
        HARNESS_SESSION_TOKEN,
      ),
    );
    await waitForTable();
  });

  it('marks the hovered table row and clears it again', async () => {
    renderScreen();
    await waitForTable();
    const row = document.querySelector('.menu-eng-table-row') as HTMLElement;
    expect(row.className).not.toContain('is-hovered');

    fireEvent.mouseEnter(row);
    expect(row.className).toContain('is-hovered');
    fireEvent.mouseLeave(row);
    expect(row.className).not.toContain('is-hovered');
  });
});
