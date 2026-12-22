import { useState, useCallback, useEffect, useMemo } from 'react';
import { requiredLocalized } from '@/components';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { Localized, useLocalization } from '@fluent/react';
import { getDailyRevenue } from '@/api/reports';
import { l10nErrorMessage } from '@/utils/app-error';
import { Skeleton } from '@/components/Skeleton';
import CanvasLineChart from '@/components/charts/CanvasLineChart';
import type { LineChartPoint } from '@/components/charts/CanvasLineChart';
import { useCurrency } from '@/contexts/CurrencyContext';
import { minorUnitExponent } from '@/types/domain';
import { groupRowsByCurrency, joinPerCurrency } from '@/utils/moneyByCurrency';
import { isoToday, isoDaysAgo } from '@/features/analytics/analytics-data';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';

/** Exponent-driven currency formatting for widget KPIs (shared by the canvas widgets). */
function fmtWidgetMoney(minor: number, currency: string): string {
  const exp = minorUnitExponent(currency);
  return new Intl.NumberFormat('en', {
    style: 'currency',
    currency,
    minimumFractionDigits: exp,
    maximumFractionDigits: exp,
  }).format(minor / 10 ** exp);
}

/** Canvas 2D revenue line chart widget for the reporting dashboard. */
export default function RevenueLineChartWidget() {
  const { l10n } = useLocalization();
  const { currency } = useCurrency();
  // R36-07: read the token through the useWorkspace() hook rather than the
// raw context object. The global test harness mocks the hook, not the
// context, so the direct form silently yielded an empty token and skipped
// every token-gated effect. AppProviders wraps the routed tree in the
// provider, so the hook's throw-outside-provider path is unreachable here.
const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // One series per currency. `get_daily_revenue` emits a row per (date,
  // currency) (REP-06), and a single series both drew two points under one
  // MM-DD label and formatted both with the workspace code.
  const [series, setSeries] = useState<
    Array<{ currency: string; points: LineChartPoint[]; totalMinor: number }>
  >([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  // REP-03: read once, use everywhere — a per-widget copy of the fetch is what
  // let the window drift out of the store's calendar in the first place.
  const storeTz = useStoreTimezone();
  // The store zone lands AFTER the first fetch, so the window is refetched once
  // it arrives. Without this the second load blanks the tile to a skeleton and the
  // user watches the chart they were already reading disappear — the same reason
  // DashboardScreen keeps `hasLoaded` separate from `loading` (DashboardScreen.tsx:169,
  // :427) and shows a 'Refreshing…' line instead of the full-screen spinner.
  const [hasLoaded, setHasLoaded] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      // REP-03: the window is the STORE's last 14 days, not the UTC days.
      // The backend buckets each row by the store's offset
      // (DATE(s1.created_at, tz_modifier)), so a UTC-anchored end date silently
      // drops the store's current trading day for every store that has already
      // crossed midnight. See useStoreTimezone for the measurement.
      const rows = await getDailyRevenue(
        isoDaysAgo(13, storeTz), // 14-day window, inclusive
        isoToday(storeTz),
        sessionToken,
      );
      // Convert to chart points — show MM/DD labels, one series per currency.
      setSeries(
        groupRowsByCurrency(rows, currency).map((group) => ({
          currency: group.currency,
          points: group.rows.map((r) => ({
            label: r.date.slice(5), // "MM-DD"
            value: r.total_minor,
          })),
          totalMinor: group.rows.reduce((sum, r) => sum + r.total_minor, 0),
        })),
      );
    } catch (e) {
      // ERR-05: never render raw backend messages — map to user-safe copy.
      setError(l10nErrorMessage(e, l10n, 'app-error-generic'));
    } finally {
      setLoading(false);
      setHasLoaded(true);
    }
  }, [sessionToken, l10n, storeTz, currency]);

  useEffect(() => { load(); }, [load]);

  const totals = useMemo(
    () => series.map((s) => ({ currency: s.currency, total_minor: s.totalMinor })),
    [series],
  );
  const totalLabel = useMemo(
    () => joinPerCurrency(totals, (minor, code) => fmtWidgetMoney(minor, code)),
    [totals],
  );

  if (loading && !hasLoaded) {
    return (
      <div className="reporting-widget" aria-hidden="true">
        <div className="reporting-widget-header">
          <Skeleton width="7rem" height="0.875rem" />
        </div>
        <Skeleton variant="block" width="100%" height="200px" style={{ borderRadius: 'var(--radius-md)' }} />
      </div>
    );
  }

  if (error) {
    return (
      <div className="reporting-widget">
        <div className="reporting-widget-header">
          <Localized id="sales-dashboard-revenue-title">
            <h3 className="reporting-widget-title">Revenue (14d)</h3>
          </Localized>
        </div>
        <p className="reporting-widget-no-data">{error}</p>
      </div>
    );
  }

  return (
    <div className="reporting-widget reporting-widget--revenue" aria-label={requiredLocalized(l10n, 'sales-dashboard-revenue-aria')}>
      <div className="reporting-widget-header">
        <Localized id="sales-dashboard-revenue-title">
          <h3 className="reporting-widget-title">Revenue (14d)</h3>
        </Localized>
        <span className="reporting-widget-kpi-value reporting-widget-kpi-value--primary" style={{ fontSize: 'var(--text-base)', marginTop: 'var(--space-1)' }}>
          {totalLabel || fmtWidgetMoney(0, currency)}
        </span>
      </div>
      {series.map((s) => (
        <div
          key={s.currency}
          data-testid="revenue-series"
          data-currency={s.currency}
          className="reporting-widget-currency-group"
        >
          {series.length > 1 && (
            <span className="reporting-widget-currency-label">{s.currency}</span>
          )}
          <CanvasLineChart
            data={s.points}
            label={`${requiredLocalized(l10n, 'sales-dashboard-revenue-aria')} (${s.currency})`}
            summary={requiredLocalized(l10n, 'sales-dashboard-revenue-summary', {
              total: fmtWidgetMoney(s.totalMinor, s.currency),
              days: String(s.points.length),
            })}
            formatValue={(v) =>
              new Intl.NumberFormat('en', {
                style: 'currency',
                currency: s.currency,
                minimumFractionDigits: 0,
                maximumFractionDigits: minorUnitExponent(s.currency),
              }).format(v / 10 ** minorUnitExponent(s.currency))
            }
            minHeight="200px"
          />
        </div>
      ))}
    </div>
  );
}
