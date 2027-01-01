//! Staff performance card — ranked by sales total. Extracted verbatim from
//! `AnalyticsCardContent.tsx` (agents-2 Phase 2.2). The waitstaff card
//! shares the loader type but ranks by covers, not revenue.

import { useLocalization } from '@fluent/react';
import { periodDelta, type AnalyticsQuery, type RankRow, type StaffAnalyticsRow } from '../analytics-data';
import { exportStaffCsv } from '../utils/analyticsCardCsv';
import { CardEmpty, CardError, CardLoading } from './shared/CardStates';
import { DeltaChip } from './shared/DeltaChip';
import { ExportCsvButton } from './shared/ExportCsvButton';
import { Kpi } from './shared/Kpi';
import { RankedList } from './shared/RankedList';
import { Visual } from './shared/Visual';
import { rowDeltas, useCardDataCompare } from './shared/useCardData';
import { useMoney } from './shared/useMoney';

// skipcq: JS-0067 -- ES module scope, not the global scope
// One ranked row per (staff, currency). A scalar total per staff member
// would add minor units of different currencies together — the defect
// ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01 reports — so the currency becomes
// part of the row identity.
function buildStaffRows(rows: StaffAnalyticsRow[], short: (minor: number) => string): RankRow[] {
  const flattened = rows.flatMap((row) =>
    [...row.sale_totals_by_currency]
      .sort((a, b) => a.currency.localeCompare(b.currency))
      .map((total) => ({ row, total })),
  );
  const mixed = new Set(flattened.map((f) => f.total.currency)).size > 1;
  return flattened
    .sort((a, b) => b.total.sale_total_minor - a.total.sale_total_minor)
    .map(({ row, total }) => ({
      name: mixed ? `${row.display_name} · ${total.currency}` : row.display_name,
      value: total.sale_total_minor,
      display: short(total.sale_total_minor),
    }));
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function staffTotals(
  staff: StaffAnalyticsRow[],
  prevStaff: StaffAnalyticsRow[] | null,
  compare: boolean | undefined,
  short: (minor: number) => string,
) {
  // KPI: never add across currencies. One currency renders its total; several
  // are joined per currency, ordered by code (e.g. "Rp 75.000 + $50").
  const byCurrency = new Map<string, number>();
  for (const row of staff) {
    for (const total of row.sale_totals_by_currency) {
      byCurrency.set(total.currency, (byCurrency.get(total.currency) ?? 0) + total.sale_total_minor);
    }
  }
  const currencyTotals = [...byCurrency.entries()].sort(([a], [b]) => a.localeCompare(b));
  const totalSales = currencyTotals.length === 0
    ? short(0)
    : currencyTotals.length === 1
      ? short(currencyTotals[0]![1])
      : currencyTotals.map(([, value]) => short(value)).join(' + ');
  // A period-over-period % only means something when both periods sit in one
  // and the same currency; a mixed-currency pair gets no delta rather than a
  // fabricated ratio.
  const singleCurrencyTotal = (list: StaffAnalyticsRow[]): number | null => {
    const codes = new Set(list.flatMap((row) => row.sale_totals_by_currency.map((total) => total.currency)));
    if (codes.size !== 1) return null;
    return list.reduce(
      (sum, row) => sum + row.sale_totals_by_currency.reduce((s, total) => s + total.sale_total_minor, 0),
      0,
    );
  };
  const curSingle = compare ? singleCurrencyTotal(staff) : null;
  const prevSingle = compare && prevStaff ? singleCurrencyTotal(prevStaff) : null;
  const delta = curSingle !== null && prevSingle !== null ? periodDelta(curSingle, prevSingle) : null;
  return { totalSales, delta };
}

export function StaffCard({ q, title, expanded, compare }: { q: AnalyticsQuery; title: string; expanded?: boolean | undefined; compare?: boolean | undefined }) {
  const { l10n } = useLocalization();
  const { short, fmt, fmtIn } = useMoney();
  const { data: staff, prev: prevStaff, error } = useCardDataCompare<StaffAnalyticsRow[]>('staff', q, compare ?? false);
  if (error) return <CardError error={error} />;
  if (!staff) return <CardLoading />;
  if (staff.length === 0) return <CardEmpty message={l10n.getString('analytics-empty-generic')} />;
  const rows = rowDeltas(buildStaffRows(staff, short), prevStaff ? buildStaffRows(prevStaff, short) : null);
  const { totalSales, delta } = staffTotals(staff, prevStaff, compare, short);
  return (
    <Visual>
      <div className="analytics-kpi-row">
        <Kpi value={totalSales} label={l10n.getString('analytics-card-staff-sales')} />
        <div className="analytics-kpi-actions">
          {delta !== null && <DeltaChip value={delta} compare={compare === true} />}
          <ExportCsvButton ariaLabel={l10n.getString('analytics-export-csv-aria')} onClick={() => exportStaffCsv('staff-performance', staff, q.from, q.to, fmt, fmtIn, (id) => l10n.getString(id))} />
        </div>
      </div>
      <RankedList rows={rows} ariaLabel={title} limit={expanded ? undefined : 5} />
    </Visual>
  );
}
