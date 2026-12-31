//! Revenue KPI + trend chart. Extracted from `AnalyticsCardContent.tsx`
//! (agents-2 Phase 2.3); the option builder now lives in
//! `charts/RevenueTrendChart`. The shell keeps loading/error gates, the
//! KPI row, the chart wrapper (accessibility stays with the shell) and
//! the peak/low insights.

import { useLocalization } from '@fluent/react';
import { periodDeltaByCurrency, seriesDelta, type AnalyticsQuery, type Bucket } from '../analytics-data';
import { exportTrendCsv } from '../utils/analyticsCardCsv';
import { RevenueTrendChart } from '../charts/RevenueTrendChart';
import { NO_BUCKETS } from './shared/constants';
import { CardError, CardLoading } from './shared/CardStates';
import { DeltaChip } from './shared/DeltaChip';
import { ExportCsvButton } from './shared/ExportCsvButton';
import { Kpi } from './shared/Kpi';
import { Visual } from './shared/Visual';
import { useCardDataCompare } from './shared/useCardData';
import { useGetString } from './shared/useGetString';
import { useMoney } from './shared/useMoney';
import { joinPerCurrency } from '@/utils/moneyByCurrency';

// skipcq: JS-0067 -- ES module scope, not the global scope
function deriveRevenue(
  data: Bucket[] | null | undefined,
  prevData: Bucket[],
  compare: boolean | undefined,
  fmt: (minor: number) => string,
  fmtIn: (minor: number, code: string) => string,
) {
  // REP-06: buckets carry their own currency. Summing them into one `total` and
  // formatting it in the workspace code printed IDR 100 000 + USD 50 as one
  // figure true in neither, so the KPI is now one label per currency.
  const totalsByCurrency = (data ?? []).reduce<Array<{ currency: string; total_minor: number }>>(
    (acc, b) => {
      const code = b.currency ?? '';
      const found = acc.find((t) => t.currency === code);
      if (found) found.total_minor += b.value;
      else acc.push({ currency: code, total_minor: b.value });
      return acc;
    },
    [],
  );
  const multiCurrency = totalsByCurrency.length > 1;
  const totalLabel = multiCurrency
    ? joinPerCurrency(totalsByCurrency, (minor, code) => (code ? fmtIn(minor, code) : fmt(minor)))
    : null;
  // Peak/low read a single series; with more than one currency they are
  // reported for the first (the one the KPI shows first) and the chart shows
  // the full breakdown.
  const primary = multiCurrency ? (data ?? []).filter((b) => b.currency === totalsByCurrency[0]?.currency) : (data ?? []);
  const primaryTotal = primary.reduce((s, b) => s + b.value, 0);
  // REP-06, the baseline side (round 223's `PaymentsCard` defect repeated):
  // `multiCurrency` looks only at the CURRENT buckets, so a USD-only window
  // compared against a baseline holding a second denomination summed every
  // previous bucket into `prevTotal` and drew a % true in no currency. The
  // rule lives in `periodDeltaByCurrency` (round 224 consolidated the three
  // copies): one currency on BOTH sides, and the same one.
  const prevTotal = prevData.reduce((s, b) => s + b.value, 0);
  const peak = primary.length ? primary.reduce((a, b) => (b.value > a.value ? b : a)) : null;
  const low = primary.length ? primary.reduce((a, b) => (b.value < a.value ? b : a)) : null;
  // Compare mode replaces the in-period trend with the true period-over-
  // period change; off-mode keeps the existing series delta. A period spanning
  // currencies has no single percentage change, so the chip is withheld.
  const delta = multiCurrency
    ? null
    : compare
      ? periodDeltaByCurrency(primary, prevData, primaryTotal, prevTotal)
      : data
        ? seriesDelta(primary)
        : null;
  return { totalLabel, primaryTotal, peak, low, delta };
}

export function RevenueCard({ q, title, expanded, compare }: { q: AnalyticsQuery; title: string; expanded?: boolean | undefined; compare?: boolean | undefined }) {
  const { l10n } = useLocalization();
  const { fmt, fmtIn, short } = useMoney();
  const getString = useGetString();
  const { data, prev, error } = useCardDataCompare<Bucket[]>('revenue', q, compare ?? false);
  const prevData = prev ?? NO_BUCKETS;
  const { totalLabel, primaryTotal, peak, low, delta } = deriveRevenue(data, prevData, compare, fmt, fmtIn);
  if (error) return <CardError error={error} />;
  if (!data) return <CardLoading />;
  return (
    <Visual className="analytics-card-visual--revenue">
      <div className="analytics-kpi-row">
        <Kpi value={totalLabel ?? short(primaryTotal)} label={l10n.getString('analytics-card-total-revenue')} />
        <div className="analytics-kpi-actions">
          {delta !== null && <DeltaChip value={delta} compare={compare === true} />}
          <ExportCsvButton ariaLabel={l10n.getString('analytics-export-revenue-aria')} onClick={() => exportTrendCsv('revenue', l10n.getString('analytics-export-col-revenue'), data, q.from, q.to, (id) => l10n.getString(id), fmt)} />
        </div>
      </div>
      <div className="analytics-card-chart" role="img" aria-label={title}>
        <RevenueTrendChart data={data} prev={prevData} compare={compare ?? false} expanded={expanded} fmt={fmt} getString={getString} />
      </div>
      {peak && <p className="analytics-card-insight">{l10n.getString('analytics-card-peak', { label: peak.label, value: short(peak.value) })}</p>}
      {low && <p className="analytics-card-insight">{l10n.getString('analytics-card-low', { label: low.label, value: short(low.value) })}</p>}
    </Visual>
  );
}
