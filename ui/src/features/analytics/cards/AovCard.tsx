//! Average-order-value KPI + trend. Extracted from
//! `AnalyticsCardContent.tsx` (agents-2 Phase 2.3); the option builder
//! now lives in `charts/AovTrendChart`.

import { useLocalization } from '@fluent/react';
import { periodDelta, seriesDelta, type AnalyticsQuery, type AovTrend, type Bucket } from '../analytics-data';
import { exportTrendCsv } from '../utils/analyticsCardCsv';
import { AovTrendChart } from '../charts/AovTrendChart';
import { activeBuckets } from './shared/buckets';
import { NO_BUCKETS } from './shared/constants';
import { CardError, CardLoading } from './shared/CardStates';
import { DeltaChip } from './shared/DeltaChip';
import { ExportCsvButton } from './shared/ExportCsvButton';
import { Kpi } from './shared/Kpi';
import { Visual } from './shared/Visual';
import { useCardDataCompare } from './shared/useCardData';
import { useGetString } from './shared/useGetString';
import { useMoney } from './shared/useMoney';

/** Buckets split by their own code, first-seen order; a codeless bucket is skipped. */
function groupBucketsByCurrency(list: Bucket[]): Array<{ currency: string; buckets: Bucket[] }> {
  const groups = new Map<string, Bucket[]>();
  for (const b of list) {
    const code = b.currency?.trim();
    if (!code) continue;
    const existing = groups.get(code);
    if (existing) existing.push(b);
    else groups.set(code, [b]);
  }
  return [...groups.entries()].map(([currency, buckets]) => ({ currency, buckets }));
}

export function AovCard({ q, title, expanded, compare }: { q: AnalyticsQuery; title: string; expanded?: boolean | undefined; compare?: boolean | undefined }) {
  const { l10n } = useLocalization();
  const { fmt, fmtIn } = useMoney();
  const getString = useGetString();
  const { data, prev, error } = useCardDataCompare<AovTrend>('aov', q, compare ?? false);
  const buckets = data ? data.buckets : NO_BUCKETS;
  // REP-06: the AOV divides revenue by orders, so both sides must share one
  // denomination. Rows arrive per (key, currency); the KPI reads each code's
  // own weighted average, and the trend line is drawn for the primary code
  // (a multi-series line is recorded as the remaining OPEN sub-item).
  const groups = groupBucketsByCurrency(buckets);
  const primaryCode = groups.reduce<string | null>((best, g) => {
    const total = (data?.totalsByCurrency?.find((t) => t.currency === g.currency)?.total_minor ?? 0);
    if (!best) return g.currency;
    const bestTotal = data?.totalsByCurrency?.find((t) => t.currency === best)?.total_minor ?? 0;
    return total > bestTotal ? g.currency : best;
  }, null);
  const primaryBuckets = primaryCode ? (groups.find((g) => g.currency === primaryCode)?.buckets ?? NO_BUCKETS) : NO_BUCKETS;
  const prevPrimaryBuckets = primaryCode ? (prev ? groupBucketsByCurrency(prev.buckets).find((g) => g.currency === primaryCode)?.buckets ?? NO_BUCKETS : NO_BUCKETS) : NO_BUCKETS;
  const active = activeBuckets(primaryBuckets);
  const avgIn = (trend: AovTrend | null | undefined, code: string | null): number => {
    if (!trend || !code) return 0;
    const t = trend.totalsByCurrency?.find((x) => x.currency === code);
    return t && t.total_orders > 0 ? Math.round(t.total_minor / t.total_orders) : 0;
  };
  const multiCurrency = (data?.totalsByCurrency?.length ?? 0) > 1;
  // Weighted average per currency; joined so no code's money is mislabelled.
  const kpiLabel = data
    ? multiCurrency
      ? (data.totalsByCurrency ?? []).map((t) => fmtIn(t.total_orders > 0 ? Math.round(t.total_minor / t.total_orders) : 0, t.currency)).join(' · ')
      : fmt(avgIn(data, primaryCode))
    : '';
  const avg = avgIn(data, primaryCode);
  const prevAvg = avgIn(prev, primaryCode);
  // Peak/Low come from the active buckets — a zero-filled no-sales day is
  // not a $0 AOV reading.
  const peak = active.length ? active.reduce((a, b) => (b.value > a.value ? b : a)) : null;
  const low = active.length ? active.reduce((a, b) => (b.value < a.value ? b : a)) : null;
  // A percentage change between denominations is not a number.
  const delta = multiCurrency ? null : compare ? periodDelta(avg, prevAvg) : active.length ? seriesDelta(active) : null;
  if (error) return <CardError error={error} />;
  if (!data) return <CardLoading />;
  return (
    <Visual>
      <div className="analytics-kpi-row">
        <Kpi value={kpiLabel} label={l10n.getString('analytics-card-aov')} />
        <div className="analytics-kpi-actions">
          {delta !== null && <DeltaChip value={delta} compare={compare === true} />}
          <ExportCsvButton ariaLabel={l10n.getString('analytics-export-aov-aria')} onClick={() => exportTrendCsv('aov', l10n.getString('analytics-export-col-aov'), primaryBuckets, q.from, q.to, (id) => l10n.getString(id), primaryCode ? (minor: number) => fmtIn(minor, primaryCode) : fmt)} />
        </div>
      </div>
      <div className="analytics-card-chart" role="img" aria-label={title}>
        <AovTrendChart
          buckets={primaryBuckets}
          prevBuckets={prevPrimaryBuckets}
          compare={compare ?? false}
          expanded={expanded}
          fmt={primaryCode ? (minor: number) => fmtIn(minor, primaryCode) : fmt}
          getString={getString}
        />
      </div>
      {peak && <p className="analytics-card-insight">{l10n.getString('analytics-card-peak', { label: peak.label, value: fmt(peak.value) })}</p>}
      {low && <p className="analytics-card-insight">{l10n.getString('analytics-card-low', { label: low.label, value: fmt(low.value) })}</p>}
    </Visual>
  );
}
