//! Top products card — ranks product sales; the loader may return plain
//! top-product rows or menu-engineering rows (rows carrying `total_qty`
//! are the former). Extracted verbatim from `AnalyticsCardContent.tsx`
//! (agents-2 Phase 2.2).

import { useLocalization } from '@fluent/react';
import type { MenuEngineeringRow } from '@/api/reports';
import { periodDeltaByCurrency, type AnalyticsQuery, type RankRow, type TopProductRow } from '../analytics-data';
import { exportTopItemsCsv } from '../utils/analyticsCardCsv';
import { CardEmpty, CardError, CardLoading } from './shared/CardStates';
import { DeltaChip } from './shared/DeltaChip';
import { ExportCsvButton } from './shared/ExportCsvButton';
import { Kpi } from './shared/Kpi';
import { RankedList } from './shared/RankedList';
import { Visual } from './shared/Visual';
import { rowDeltas, useCardDataCompare } from './shared/useCardData';
import { useMoney } from './shared/useMoney';

export function TopItemsCard({ q, title, expanded, compare }: { q: AnalyticsQuery; title: string; expanded?: boolean | undefined; compare?: boolean | undefined }) {
  const { l10n } = useLocalization();
  // `fmtIn` — rows are per (product, currency) (REP-06) and the API type says so
  // in as many words: "Format with THIS code, never the workspace default — that
  // is what previously labelled a USD row as Rp." The workspace's `short` was
  // doing exactly that, understating a USD 50.00 row as "Rp 50" under IDR.
  const { fmtIn, fmt } = useMoney();
  const { data: raw, prev: prevRaw, error } = useCardDataCompare<(TopProductRow | MenuEngineeringRow)[]>('top-items', q, compare ?? false);
  if (error) return <CardError error={error} />;
  if (!raw) return <CardLoading />;
  if (raw.length === 0) return <CardEmpty message={l10n.getString('analytics-empty-generic')} />;
  const buildRows = (list: (TopProductRow | MenuEngineeringRow)[]): RankRow[] => list.map((r) => {
    if ('total_qty' in r) {
      return { name: r.name, value: r.total_minor, display: `${fmtIn(r.total_minor, r.currency)} · ${r.total_qty}×` };
    }
    return { name: r.name, value: r.total_revenue_minor, display: `${fmtIn(r.total_revenue_minor, r.currency)} · ${r.total_volume}×` };
  });
  // Ranking lives inside ONE denomination. Rows are per (product, currency)
  // (REP-06) and arrive ordered by minor value, so a shared list compares
  // 1.000.000 rupiah minor units against 500.000 dollar minor units: the
  // rupiah line ranks first, the bar is twice as long, and the 'Top Product'
  // KPI names a product that earned less. Each currency gets its own list,
  // its own bars and its own winner.
  const codeOf = (r: TopProductRow | MenuEngineeringRow): string => r.currency ?? '';
  const currencies = Array.from(new Set(raw.map(codeOf))).sort();
  const multi = currencies.length > 1;
  const groups = currencies.map((code) => {
    const current = raw.filter((r) => codeOf(r) === code);
    const previous = prevRaw ? prevRaw.filter((r) => codeOf(r) === code) : null;
    return {
      code,
      rows: rowDeltas(buildRows(current), previous ? buildRows(previous) : null),
    };
  });
  const rows = groups.flatMap((g) => g.rows);
  const total = rows.reduce((s, r) => s + r.value, 0);
  // REP-06, the delta side: rows are per (product, currency), so `total` is a
  // sum across denominations and comparing it to the baseline's sum is a
  // percentage of two numbers that are not money in any one currency. The rule
  // lives in `periodDeltaByCurrency` (round 224): one currency on BOTH sides,
  // and the same one.
  const prevTotal = prevRaw
    ? prevRaw.reduce((s, r) => s + ('total_qty' in r ? r.total_minor : r.total_revenue_minor), 0)
    : 0;
  // One winner per currency, each naming its code, rather than whichever row
  // happened to carry the larger integer.
  const topLabel = multi
    ? groups.map((g) => (g.rows[0] ? `${g.rows[0].name} (${g.code})` : null)).filter((v): v is string => !!v).join(' · ')
    : rows[0]?.name;
  const delta = compare ? periodDeltaByCurrency(raw, prevRaw ?? [], total, prevTotal) : null;
  return (
    <Visual>
      <div className="analytics-kpi-row">
        {topLabel && <Kpi value={topLabel} label={l10n.getString('analytics-card-top-product')} />}
        <div className="analytics-kpi-actions">
          {delta !== null && <DeltaChip value={delta} compare={compare === true} />}
          <ExportCsvButton ariaLabel={l10n.getString('analytics-export-top-items-aria')} onClick={() => exportTopItemsCsv(raw, q.from, q.to, fmt, (id) => l10n.getString(id))} />
        </div>
      </div>
      {groups.map((group) => (
        <div key={group.code}>
          {multi && <span className="analytics-rank-currency">{group.code}</span>}
          <RankedList
            rows={group.rows}
            ariaLabel={multi ? `${title} (${group.code})` : title}
            limit={expanded ? undefined : 5}
          />
        </div>
      ))}
    </Visual>
  );
}
