//! Staff performance card (round 126).
//!
//! The card's money rules are the reason it exists: one row per (staff,
//! currency) so different currencies are never added together
//! (ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01), a KPI that joins per-currency
//! totals, and a period delta that is withheld whenever either period spans
//! more than one currency. The shared children are stubbed to probes so the
//! assertions read the PROPS the card computes.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, screen, within } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';

import type * as CardDataSurface from '@/features/analytics/cards/shared/useCardData';

type CardDataModule = typeof CardDataSurface;

const mocks = vi.hoisted(() => ({
  compareResult: { data: null as unknown, prev: null as unknown, error: null as unknown },
  exportStaffCsv: vi.fn(),
  delta: null as number | null,
}));

vi.mock('@/features/analytics/cards/shared/useCardData', async (importOriginal) => {
  const actual = await importOriginal<CardDataModule>();
  return {
    ...actual,
    useCardDataCompare: () => mocks.compareResult,
  };
});

vi.mock('@/features/analytics/cards/shared/useMoney', () => ({
  useMoney: () => ({
    short: (minor: number) => 'S' + String(minor),
    fmt: (minor: number) => 'F' + String(minor),
    fmtIn: (minor: number, code: string) => 'F' + String(minor) + code,
  }),
}));

vi.mock('@/features/analytics/utils/analyticsCardCsv', () => ({
  exportStaffCsv: mocks.exportStaffCsv,
}));

vi.mock('@/features/analytics/cards/shared/CardStates', () => ({
  CardLoading: () => <div data-testid="card-loading" />,
  CardEmpty: ({ message }: { message: string }) => <div data-testid="card-empty">{message}</div>,
  CardError: ({ error }: { error: unknown }) => <div data-testid="card-error">{String(error)}</div>,
}));

vi.mock('@/features/analytics/cards/shared/Visual', () => ({
  Visual: ({ children }: { children: React.ReactNode }) => <div data-testid="visual">{children}</div>,
}));

vi.mock('@/features/analytics/cards/shared/Kpi', () => ({
  Kpi: ({ value, label }: { value: string; label: string }) => (
    <div data-testid="kpi" data-label={label}>{value}</div>
  ),
}));

vi.mock('@/features/analytics/cards/shared/DeltaChip', () => ({
  DeltaChip: ({ value, compare }: { value: number; compare: boolean }) => (
    <div data-testid="delta" data-compare={String(compare)}>{String(value)}</div>
  ),
}));

vi.mock('@/features/analytics/cards/shared/ExportCsvButton', () => ({
  ExportCsvButton: ({ onClick }: { onClick: () => void }) => (
    <button type="button" data-testid="export" onClick={onClick}>export</button>
  ),
}));

vi.mock('@/features/analytics/cards/shared/RankedList', () => ({
  RankedList: ({ rows, limit }: { rows: Array<{ name: string; display: string; delta: unknown }>; limit?: number | undefined }) => (
    <ul data-testid="rows" data-limit={limit === undefined ? 'all' : String(limit)}>
      {rows.map((row) => (
        <li key={row.name} data-delta={row.delta === null ? 'none' : 'set'}>{row.name}|{row.display}</li>
      ))}
    </ul>
  ),
}));

import { StaffCard } from '@/features/analytics/cards/StaffCard';
import type { AnalyticsQuery, StaffAnalyticsRow } from '@/features/analytics/analytics-data';

const FTL = 'analytics-empty-generic = Nothing yet\nanalytics-card-staff-sales = Staff sales\nanalytics-export-csv-aria = Export CSV';
const QUERY: AnalyticsQuery = { from: '2026-12-01', to: '2026-12-31', granularity: 'daily' } as AnalyticsQuery;

function staffRow(over: Partial<StaffAnalyticsRow>): StaffAnalyticsRow {
  return {
    staff_id: 's-1',
    display_name: 'Siti',
    sale_count: 3,
    sale_totals_by_currency: [],
    ...over,
  } as StaffAnalyticsRow;
}

const twoCurrencies = [
  staffRow({ display_name: 'Siti', sale_totals_by_currency: [
    { currency: 'USD', sale_total_minor: 5000, sale_count: 1 },
    { currency: 'IDR', sale_total_minor: 75000, sale_count: 2 },
  ] }),
];

const singleCurrency = [
  staffRow({ display_name: 'Siti', sale_totals_by_currency: [{ currency: 'IDR', sale_total_minor: 75000, sale_count: 3 }] }),
];

function renderCard(props: Partial<Parameters<typeof StaffCard>[0]> = {}) {
  return renderWithFluentSync(
    <StaffCard q={QUERY} title="Staff" {...props} />,
    FTL,
  );
}

beforeEach(() => {
  mocks.exportStaffCsv.mockClear();
  mocks.compareResult = { data: null, prev: null, error: null };
});

describe('StaffCard', () => {
  it('keeps the loading, empty and error states ahead of any ranking', () => {
    mocks.compareResult = { data: null, prev: null, error: null };
    renderCard();
    expect(screen.getByTestId('card-loading')).toBeTruthy();

    mocks.compareResult = { data: [], prev: null, error: null };
    renderCard();
    expect(screen.getByTestId('card-empty').textContent).toBe('Nothing yet');

    mocks.compareResult = { data: null, prev: null, error: new Error('boom') };
    renderCard();
    expect(screen.getByTestId('card-error').textContent).toContain('boom');
  });

  it('names the currency on every row only when the report is mixed', () => {
    mocks.compareResult = { data: twoCurrencies, prev: null, error: null };
    const mixed = renderCard();
    // Rows rank by sale total, so IDR 75000 leads USD 5000.
    const names = within(mixed.container)
      .getAllByRole('listitem')
      .map((li) => li.textContent);
    expect(names).toEqual(['Siti · IDR|S75000', 'Siti · USD|S5000']);

    mocks.compareResult = { data: singleCurrency, prev: null, error: null };
    const single = renderCard();
    const rows = within(single.container)
      .getAllByRole('listitem')
      .map((li) => li.textContent);
    expect(rows).toEqual(['Siti|S75000']);
  });

  it('joins the KPI per currency instead of summing across them', () => {
    mocks.compareResult = { data: twoCurrencies, prev: null, error: null };
    const mixed = renderCard();
    // IDR before USD by code.
    expect(within(mixed.container).getByTestId('kpi').textContent).toBe('S75000 + S5000');

    mocks.compareResult = { data: singleCurrency, prev: null, error: null };
    const single = renderCard();
    expect(within(single.container).getByTestId('kpi').textContent).toBe('S75000');
  });

  it('withholds the delta unless both periods sit in one currency', () => {
    mocks.compareResult = { data: twoCurrencies, prev: twoCurrencies, error: null };
    renderCard({ compare: true });
    expect(screen.queryByTestId('delta')).toBeNull();

    mocks.compareResult = { data: singleCurrency, prev: twoCurrencies, error: null };
    renderCard({ compare: true });
    expect(screen.queryByTestId('delta')).toBeNull();

    mocks.compareResult = { data: singleCurrency, prev: singleCurrency, error: null };
    renderCard({ compare: true });
    expect(screen.getByTestId('delta').getAttribute('data-compare')).toBe('true');
  });

  it('offers no delta at all without compare', () => {
    mocks.compareResult = { data: singleCurrency, prev: singleCurrency, error: null };
    renderCard();
    expect(screen.queryByTestId('delta')).toBeNull();
  });

  it('exports the ordered rows and lifts the ranking cap when expanded', () => {
    mocks.compareResult = { data: singleCurrency, prev: null, error: null };
    renderCard({ expanded: true });
    expect(screen.getByTestId('rows').getAttribute('data-limit')).toBe('all');

    fireEvent.click(screen.getByTestId('export'));
    expect(mocks.exportStaffCsv).toHaveBeenCalledWith(
      'staff-performance',
      singleCurrency,
      QUERY.from,
      QUERY.to,
      expect.any(Function),
      expect.any(Function),
      expect.any(Function),
    );
  });

  it('falls back to a zero KPI when no staff member carries a currency total', () => {
    mocks.compareResult = { data: [staffRow({ sale_totals_by_currency: [] })], prev: null, error: null };
    const view = renderCard();
    expect(within(view.container).getByTestId('kpi').textContent).toBe('S0');
    expect(within(view.container).queryAllByRole('listitem')).toHaveLength(0);
  });

  it('caps the ranking at five rows unless expanded', () => {
    mocks.compareResult = { data: singleCurrency, prev: null, error: null };
    renderCard();
    expect(screen.getByTestId('rows').getAttribute('data-limit')).toBe('5');
  });
});
