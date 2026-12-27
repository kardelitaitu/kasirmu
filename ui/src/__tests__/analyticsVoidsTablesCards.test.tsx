import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import type { AnalyticsQuery, Bucket, VoidedItemRow } from '@/features/analytics/analytics-data';
import { TablesCard } from '@/features/analytics/cards/TablesCard';
import { VoidsCard } from '@/features/analytics/cards/VoidsCard';

// ── The two cards' OWN statements ────────────────────────────────────────
//
// A screen suite mounts these cards against healthy data, so the arms that
// only fire for a FAILED read, an in-flight read, an empty answer and a
// previous period had never executed. They are the cards' whole error and
// comparison surface: CardError must render the localized fallback (ERR-05,
// never the IPC text), CardLoading must render while the query is null, and
// the two "active bucket" predicates (value > 0) decide whether a peak/low
// pair or a period-over-period delta is even computed — a zero-filled day is
// "no data", not a 0-minute turn.
//
// The shared children and the query hook are probes here so a failure names
// the card rather than echarts or a ranked-list row.

const box = vi.hoisted(() => ({
  value: { data: null as unknown, prev: null as unknown, error: null as unknown },
}));

vi.mock('@fluent/react', () => ({
  Localized: ({ children }: { children?: ReactNode }) => <>{children}</>,
  useLocalization: () => ({
    l10n: {
      getString: (id: string, args?: Record<string, unknown>) =>
        args && args['n'] !== undefined ? id + ':' + String(args['n']) : id,
    },
  }),
}));

vi.mock('@/features/analytics/cards/shared/useCardData', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return { ...actual, useCardDataCompare: () => box.value };
});

const exportVoids = vi.hoisted(() => vi.fn());
const exportTrend = vi.hoisted(() => vi.fn());

vi.mock('@/features/analytics/utils/analyticsCardCsv', () => ({
  exportVoidedItemsCsv: exportVoids,
  exportTrendCsv: exportTrend,
}));

vi.mock('@/features/analytics/charts/TablesTrendChart', () => ({
  TablesTrendChart: (props: { data: Bucket[]; prev: Bucket[]; compare: boolean }) => (
    <div
      data-testid="tables-trend"
      data-compare={String(props.compare)}
      data-points={String(props.data.length)}
      data-prev={String(props.prev.length)}
    />
  ),
}));

const Q = { from: '2026-12-01', to: '2026-12-07' } as unknown as AnalyticsQuery;
const voids = (rows: { name: string; qty: number }[]) => rows as unknown as VoidedItemRow[];
const buckets = (rows: [string, number][]) =>
  rows.map(([label, value]) => ({ label, value })) as unknown as Bucket[];

beforeEach(() => {
  box.value = { data: null, prev: null, error: null };
  vi.clearAllMocks();
});

describe('VoidsCard — failed, loading, empty and compared reads', () => {
  const mount = () =>
    render(<VoidsCard q={Q} title="Voids" compare={undefined} expanded={undefined} />);

  it('reports a failed read with the localized copy, never the IPC text', () => {
    box.value = { data: null, prev: null, error: new Error('db is locked') };
    mount();
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toContain('analytics-card-error-load');
    expect(alert.textContent).not.toContain('db is locked');
  });

  it('draws the skeleton while the query is still in flight', () => {
    const { container } = mount();
    expect(container.querySelector('.analytics-card-skeleton')).not.toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(container.querySelector('.analytics-kpi')).toBeNull();
  });

  it('claims an empty period in words rather than an empty list', () => {
    box.value = { data: voids([]), prev: null, error: null };
    mount();
    expect(screen.getByText('analytics-empty-generic')).toBeTruthy();
    expect(screen.queryAllByRole('listitem')).toHaveLength(0);
  });

  it('ranks by quantity, attaches previous-period deltas and exports the rows', () => {
    const rows = voids([{ name: 'Burger', qty: 4 }, { name: 'Fries', qty: 2 }]);
    box.value = { data: rows, prev: voids([{ name: 'Burger', qty: 2 }]), error: null };
    const { container } = mount();

    // 6 voided items this period against 2 last period.
    expect(screen.getByText('6')).toBeTruthy();
    expect(screen.getByText('analytics-card-voids-count')).toBeTruthy();
    // The ROW delta comes from rowDeltas (4 vs 2 = +100%); the card-level chip
    // stays off while compare is off, which the next case pins.
    expect(container.textContent).toContain('100.0%');
    // The card-level pill is not rendered here; the row delta above is
    // RankedList's own, which is the proof rowDeltas mapped the previous row.
    expect(container.querySelector('.analytics-delta')).toBeNull();
    expect(screen.getAllByRole('listitem')).toHaveLength(2);

    fireEvent.click(screen.getByRole('button', { name: 'analytics-export-voids-aria' }));
    expect(exportVoids).toHaveBeenCalledTimes(1);
    expect(exportVoids.mock.calls[0]?.slice(0, 4)).toEqual([
      'voids',
      rows,
      '2026-12-01',
      '2026-12-07',
    ]);
  });

  it('withholds the CARD-level pill when comparison is off', () => {
    // A single row with no previous twin keeps rowDeltas from attaching one,
    // so the only chip that could render is the card's own compare pill.
    box.value = { data: voids([{ name: 'Burger', qty: 4 }]), prev: voids([{ name: 'Fries', qty: 2 }]), error: null };
    const { container } = render(<VoidsCard q={Q} title="Voids" compare={false} expanded={undefined} />);
    expect(container.querySelector('.analytics-delta')).toBeNull();
  });

  it('expanded drops the five-row cap so every voided item is listed', () => {
    const rows = voids([
      { name: 'A', qty: 6 }, { name: 'B', qty: 5 }, { name: 'C', qty: 4 },
      { name: 'D', qty: 3 }, { name: 'E', qty: 2 }, { name: 'F', qty: 1 },
    ]);
    box.value = { data: rows, prev: null, error: null };
    const capped = render(<VoidsCard q={Q} title="Voids" compare={undefined} expanded={undefined} />);
    expect(capped.getAllByRole('listitem')).toHaveLength(5);
    capped.unmount();

    render(<VoidsCard q={Q} title="Voids" compare={undefined} expanded />);
    expect(screen.getAllByRole('listitem')).toHaveLength(6);
  });

  it('adds the period-over-period pill when comparison is on', () => {
    box.value = { data: voids([{ name: 'Burger', qty: 6 }]), prev: voids([{ name: 'Fries', qty: 2 }]), error: null };
    const { container } = render(<VoidsCard q={Q} title="Voids" compare expanded={undefined} />);
    // 6 voided against 2 last period -> +200.0%, tone bad.
    expect(container.textContent).toContain('200.0%');
  });
});

describe('TablesCard — failed, loading, active-bucket and compared reads', () => {
  const mount = (compare?: boolean) =>
    render(<TablesCard q={Q} title="Tables" compare={compare} expanded={undefined} />);

  it('reports a failed read with the localized copy', () => {
    box.value = { data: null, prev: null, error: new Error('socket closed') };
    mount();
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toContain('analytics-card-error-load');
    expect(alert.textContent).not.toContain('socket closed');
  });

  it('draws the skeleton while the query is still in flight', () => {
    const { container } = mount();
    expect(container.querySelector('.analytics-card-skeleton')).not.toBeNull();
    expect(screen.queryByTestId('tables-trend')).toBeNull();
  });

  it('averages the ACTIVE buckets only and names the peak and the low', () => {
    box.value = { data: buckets([['Mon', 6], ['Tue', 0], ['Wed', 8]]), prev: null, error: null };
    const { container } = mount();

    // active = [6, 8] -> round(14 / 2) = 7; the zero-filled Tue is not a reading.
    expect(screen.getByText('analytics-unit-minutes:7')).toBeTruthy();
    expect(screen.getByText(/analytics-card-peak/)).toBeTruthy();
    expect(screen.getByText(/analytics-card-low/)).toBeTruthy();
    expect(container.querySelector('[data-testid="tables-trend"]')?.getAttribute('data-compare')).toBe('false');
  });

  it('compares against the previous period average when compare is on', () => {
    box.value = {
      data: buckets([['Mon', 6], ['Tue', 8]]),
      prev: buckets([['Mon', 2], ['Tue', 4]]),
      error: null,
    };
    const { container } = mount(true);

    // 7 vs 3 -> +133.3%.
    expect(container.textContent).toContain('133.3%');
    expect(container.querySelector('.analytics-delta')).not.toBeNull();
  });

  it('finds the peak and the low when the series runs downward', () => {
    // The ascending case above only ever takes the reduce's TRUE arm; a
    // descending series is what exercises the other side of both comparisons.
    box.value = { data: buckets([['Mon', 8], ['Tue', 6]]), prev: null, error: null };
    const { container } = mount();

    expect(container.textContent).toContain('analytics-card-peak');
    expect(container.textContent).toContain('analytics-card-low');
    expect(screen.getByText('analytics-unit-minutes:7')).toBeTruthy();
  });

  it('prints an em dash when every bucket is a zero-filled gap', () => {
    box.value = { data: buckets([['Mon', 0]]), prev: null, error: null };
    const { container } = mount();

    expect(screen.getByText('—')).toBeTruthy();
    expect(container.textContent).not.toContain('analytics-card-peak');
  });
});
