import { useState, useCallback, useEffect } from 'react';
import { requiredLocalized } from '@/components';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { Localized, useLocalization } from '@fluent/react';
import { getHourlyHeatmap } from '@/api/reports';
import { Skeleton } from '@/components/Skeleton';
import CanvasHeatmap from '@/components/charts/CanvasHeatmap';
import type { HeatmapCell } from '@/components/charts/CanvasHeatmap';
import { l10nErrorMessage } from '@/utils/app-error';
import { useCurrency } from '@/contexts/CurrencyContext';
import { minorUnitExponent } from '@/types/domain';
import { groupRowsByCurrency } from '@/utils/moneyByCurrency';
import { isoToday, isoDaysAgo } from '@/features/analytics/analytics-data';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';

/** Canvas 2D hourly heatmap widget for the reporting dashboard. */
export default function HourlyHeatmapWidget() {
  const { l10n } = useLocalization();
  const { currency } = useCurrency();
  // R36-07: read the token through the useWorkspace() hook rather than the
// raw context object. The global test harness mocks the hook, not the
// context, so the direct form silently yielded an empty token and skipped
// every token-gated effect. AppProviders wraps the routed tree in the
// provider, so the hook's throw-outside-provider path is unreachable here.
const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // One grid per currency. `get_hourly_heatmap` emits a row per
  // (day, hour, currency) (REP-06); one grid keyed by day/hour kept whichever
  // row landed last and formatted it in the workspace code.
  const [grids, setGrids] = useState<Array<{ currency: string; cells: HeatmapCell[] }>>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  // REP-03: one read of the store's calendar anchor, shared by every widget.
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
      // REP-03: the window is the STORE's last 8 days. The backend shifts
      // each cell's day-of-week AND hour by the store offset
      // (hourly_heatmap_shifts_hours_with_store_timezone in
      // crates/kasirmu-core/src/db/reports_tests.rs:2824), so the range asked
      // for here has to be the store's or the busiest cells fall outside it.
      const rows = await getHourlyHeatmap(
        isoDaysAgo(7, storeTz),
        isoToday(storeTz),
        sessionToken,
      );
      setGrids(
        groupRowsByCurrency(rows, currency).map((group) => ({
          currency: group.currency,
          cells: group.rows.map((r) => ({
            dayOfWeek: r.day_of_week,
            hour: r.hour,
            value: r.total_minor,
          })),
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

  if (loading && !hasLoaded) {
    return (
      <div className="reporting-widget" aria-hidden="true">
        <div className="reporting-widget-header">
          <Skeleton width="7rem" height="0.875rem" />
        </div>
        <Skeleton variant="block" width="100%" height="140px" style={{ borderRadius: 'var(--radius-md)' }} />
      </div>
    );
  }

  if (error) {
    return (
      <div className="reporting-widget">
        <div className="reporting-widget-header">
          <Localized id="sales-dashboard-heatmap-title">
            <h3 className="reporting-widget-title">Busiest Hours</h3>
          </Localized>
        </div>
        <p className="reporting-widget-no-data">{error}</p>
      </div>
    );
  }

  if (grids.length === 0) {
    return (
      <div className="reporting-widget">
        <div className="reporting-widget-header">
          <Localized id="sales-dashboard-heatmap-title">
            <h3 className="reporting-widget-title">Busiest Hours</h3>
          </Localized>
        </div>
        <p className="reporting-widget-no-data">
          <Localized id="sales-dashboard-no-data">
            <span>No data for this period</span>
          </Localized>
        </p>
      </div>
    );
  }

  return (
    <div className="reporting-widget reporting-widget--heatmap" aria-label={requiredLocalized(l10n, 'sales-dashboard-heatmap-aria')}>
      <div className="reporting-widget-header">
        <Localized id="sales-dashboard-heatmap-title">
          <h3 className="reporting-widget-title">Busiest Hours</h3>
        </Localized>
      </div>
      {grids.map((grid) => (
        <div
          key={grid.currency}
          data-testid="heatmap-grid"
          data-currency={grid.currency}
          className="reporting-widget-currency-group"
        >
          {grids.length > 1 && (
            <span className="reporting-widget-currency-label">{grid.currency}</span>
          )}
          <CanvasHeatmap
            data={grid.cells}
            label={`${requiredLocalized(l10n, 'sales-dashboard-heatmap-aria')} (${grid.currency})`}
            summary={requiredLocalized(l10n, 'sales-dashboard-heatmap-summary', {
              count: String(grid.cells.filter((c) => c.value > 0).length),
            })}
            formatValue={(v) =>
              new Intl.NumberFormat('en', {
                style: 'currency',
                currency: grid.currency,
                minimumFractionDigits: 0,
                maximumFractionDigits: minorUnitExponent(grid.currency),
              }).format(v / 10 ** minorUnitExponent(grid.currency))
            }
            minHeight="140px"
          />
        </div>
      ))}
    </div>
  );
}
