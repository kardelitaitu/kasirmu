//! Payment-method mix card. Extracted from `AnalyticsCardContent.tsx`
//! (agents-2 Phase 2.3); the stacked bar now lives in
//! `charts/PaymentMixChart`. The segment derivation (largest-remainder
//! percentages) stays HERE — the Legend and the chart render the same
//! segs, and the split is the card's reading, not the chart's.

import { useMemo } from 'react';
import { useLocalization } from '@fluent/react';
import { periodDelta, type AnalyticsQuery, type PaymentMethodRow } from '../analytics-data';
import { exportPaymentsCsv } from '../utils/analyticsCardCsv';
import { PaymentMixChart, type PaymentSeg } from '../charts/PaymentMixChart';
import { PALETTE } from '../charts/chartTheme';
import { largestRemainderPcts, PAYMENT_NAMES } from './shared/constants';
import { CardEmpty, CardError, CardLoading } from './shared/CardStates';
import { DeltaChip } from './shared/DeltaChip';
import { ExportCsvButton } from './shared/ExportCsvButton';
import { Kpi } from './shared/Kpi';
import { Legend } from './shared/Legend';
import { Visual } from './shared/Visual';
import { useCardDataCompare } from './shared/useCardData';
import { useGetString } from './shared/useGetString';
import { useMoney } from './shared/useMoney';
import { groupRowsByCurrency, joinPerCurrency } from '../../../utils/moneyByCurrency';

/** One currency's slice of the payment mix: its own total, segments and 100 %. */
interface PaymentCurrencyGroup {
  currency: string;
  total: number;
  segs: PaymentSeg[];
  pcts: number[];
}

export function PaymentsCard({ q, title, expanded, compare }: { q: AnalyticsQuery; title: string; expanded?: boolean | undefined; compare?: boolean | undefined }) {
  const { l10n } = useLocalization();
  const { fmt, fmtIn } = useMoney();
  const getString = useGetString();
  const { data: rows, prev: prevRows, error } = useCardDataCompare<PaymentMethodRow[]>('payments', q, compare ?? false);
  // REP-06: `PaymentMethodRow` is per (method, currency). Adding the rows into
  // one figure — and then taking each method's share of it — produced a total
  // true in no currency and percentages that divided rupiah by dollars. Each
  // currency now gets its own bar, its own 100 %, and its own legend.
  const groups = useMemo(() => {
    if (!rows) return [] as PaymentCurrencyGroup[];
    return groupRowsByCurrency(rows).map(({ currency, rows: groupRows }) => {
      const groupTotal = groupRows.reduce((sum, r) => sum + r.total_minor, 0);
      // Largest-remainder rounding so each bar sums to 100. Segments and
      // percentages are derived together so the chart's memo sees one pair.
      const pctByMethod = largestRemainderPcts(groupRows.map((r) => r.total_minor), groupTotal);
      const segs: PaymentSeg[] = groupRows.map((r, i) => ({
        key: r.payment_method,
        name: PAYMENT_NAMES[r.payment_method] ? l10n.getString(PAYMENT_NAMES[r.payment_method]!) : r.payment_method,
        pct: pctByMethod[i] ?? 0,
      }));
      return { currency, total: groupTotal, segs, pcts: segs.map((seg) => seg.pct) };
    });
  }, [rows, l10n]);
  const multiCurrency = groups.length > 1;
  const primary = groups.reduce<PaymentCurrencyGroup | null>((best, g) => (!best || g.total > best.total ? g : best), null);
  const totalLabel = multiCurrency ? joinPerCurrency(groups.map((g) => ({ currency: g.currency, total_minor: g.total })), fmtIn) : null;
  // REP-06, the baseline side: the currency guard used to look only at the
  // CURRENT period's groups, so a single-currency current window compared
  // against a rupiah-plus-dollar baseline divided dollar minor units by a sum
  // of two denominations and drew a % true in no currency. Take the delta only
  // when the baseline is one currency too — and the same one — which is what
  // `StaffCard.singleCurrencyTotal` already does for both periods.
  const prevGroups = useMemo(() => (prevRows ? groupRowsByCurrency(prevRows) : []), [prevRows]);
  const prevPrimary = prevGroups.length === 1 ? prevGroups[0]! : null;
  // `groupRowsByCurrency` yields {currency, rows}; the card's own `groups` carry
  // the per-currency total, the baseline has to sum its one group here.
  const prevTotal = prevPrimary
    ? prevPrimary.rows.reduce((sum, r) => sum + r.total_minor, 0)
    : null;
  const topPct = primary && primary.pcts.length ? Math.max(...primary.pcts) : 0;
  const topSeg = primary?.segs[primary.pcts.indexOf(topPct)];
  // A period-over-period percentage between denominations is not a number.
  const delta =
    compare && !multiCurrency && primary && prevPrimary && prevPrimary.currency === primary.currency
      ? periodDelta(primary.total, prevTotal ?? 0)
      : null;
  if (error) return <CardError error={error} />;
  if (!rows) return <CardLoading />;
  if (rows.length === 0) return <CardEmpty message={l10n.getString('analytics-empty-generic')} />;
  return (
    <Visual className="analytics-card-visual--split">
      <div className="analytics-kpi-row">
        {multiCurrency && totalLabel
          ? <Kpi value={totalLabel} label={l10n.getString('analytics-card-total-revenue')} />
          : topSeg && <Kpi value={`${topSeg.name} · ${topPct}%`} label={l10n.getString('analytics-card-payments-top')} />}
        <div className="analytics-kpi-actions">
          {delta !== null && <DeltaChip value={delta} compare={compare === true} />}
          <ExportCsvButton ariaLabel={l10n.getString('analytics-export-payments-aria')} onClick={() => exportPaymentsCsv(rows, q.from, q.to, fmt, (id) => l10n.getString(id))} />
        </div>
      </div>
      <div className="analytics-card-chart" role="img" aria-label={title}>
        {groups.map((g) => (
          <div key={g.currency} data-testid="payment-mix" data-currency={g.currency}>
            <PaymentMixChart segs={g.segs} pcts={g.pcts} expanded={expanded} getString={getString} />
          </div>
        ))}
      </div>
      {groups.map((g) => (
        <Legend
          key={g.currency}
          items={g.segs.map((s, i) => ({ name: multiCurrency ? `${s.name} (${g.currency})` : s.name, value: `${s.pct}%`, color: PALETTE[i % PALETTE.length]! }))}
        />
      ))}
    </Visual>
  );
}
