import { useState, useCallback, useEffect, useRef } from 'react';
import { requiredLocalized } from '@/components';
import { Localized, useLocalization } from '@fluent/react';
import { exportDailySummaryScoped, type DailySummaryRow } from '@/api/sales';
import { formatMoney, type Money } from '@/types/domain';
import { joinPerCurrency, sumRowsByCurrency } from '@/utils/moneyByCurrency';
import { Skeleton } from '@/components/Skeleton';
import TierLockedFeature from '@/components/TierLockedFeature';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useOptionalCurrency } from '@/contexts/CurrencyContext';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { useStoreDay } from '@/hooks/useStoreDay';
/**
 * Daily Total Widget — shows revenue, sales count, and item count
 * for the current day. Registered with the WidgetRegistry so it
 * can be rendered on any dashboard page.
 *
 * This widget is designed to be rendered inside a container Card
 * provided by the host dashboard page.
 *
 * ACCESS: this component renders, it does not decide. `requiredPermission:
 * 'reports:export'` on the `daily-total` registration (features/sales/widgets/
 * index.ts) is enforced by the widget registry via `passesGate`, so SalesDashboardScreen
 * never mounts this tile for a session that lacks the key - and therefore never
 * calls `export_daily_summary_scoped`, which would refuse it.
 */
export default function DailyTotalWidget() {
  const { l10n } = useLocalization();
  const { caps } = useSubscription();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // DASHBOARD-ZERO-DAY-USD-01: the zero-day branch below used to stamp a hardcoded
  // 'USD' on an empty day, so every IDR store opened each morning to
  // 'Daily Total: $ 0,00'. A zero is still this store's money — read the store's own
  // currency (optional context, so a preview outside the provider still renders).
  const storeCurrency = useOptionalCurrency()?.currency ?? 'IDR';
  // `null` = the read never answered; `[]` = the ANSWER that nothing was sold. They used
  // to be the same value, and this widget renders a money KPI — so a failed export
  // printed "… 0" as the day's revenue, the single most load-bearing number on the
  // dashboard. `failed` carries the third state to the render below.
  // This read has NO date argument: the backend answers for ITS current store day.
  // So the only way the tile can stop showing yesterday is to ask again when the
  // store's day turns over — see useStoreDay.
  const storeTz = useStoreTimezone();
  const storeDay = useStoreDay(storeTz);
  const [summary, setSummary] = useState<DailySummaryRow[]>([]);
  const [failed, setFailed] = useState(false);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const s = await exportDailySummaryScoped(sessionToken);
      setSummary(s);
      setFailed(false);
    } catch {
      setSummary([]);
      setFailed(true);
    } finally {
      setLoading(false);
    }
  }, [sessionToken]);

  useEffect(() => { load(); }, [load]);

  // A NEW STORE DAY IS A REFETCH TRIGGER, not an input: the read above names no date,
  // so the day cannot be passed to it — it can only invalidate the answer.
  const lastDayRef = useRef(storeDay);
  useEffect(() => {
    if (lastDayRef.current === storeDay) return;
    lastDayRef.current = storeDay;
    void load();
  }, [storeDay, load]);

  // One total per currency. `summary` holds one row per sale, each with its OWN
  // currency, so `reduce` into a single number and stamping it with the first
  // row's code printed IDR 100 000 + USD 5 000 as one "Rp 105.000" -- the KPI
  // most likely to be read as the day's takings.
  // A blank currency on a row is not a denomination to invent -- but it is real
  // money, so it is attributed to the first code the day actually used (USD when
  // the day used none), which is the fallback this tile always had.
  const fallbackCode = summary.find((r) => r.currency)?.currency ?? 'USD';
  const dailyTotals = sumRowsByCurrency(
    summary.map((r) => ({ total_minor: r.total_minor, currency: r.currency || fallbackCode })),
  );
  const totalSales = summary.length;
  const totalItems = summary.reduce((acc, r) => acc + r.line_count, 0);
  const formatTotal = (minor: number, code: string) =>
    formatMoney({ minor_units: minor, currency: code } as Money);

  // C2.2: Free tier sees a blurred teaser with upgrade CTA (§3, §6).
  //
  // DELIBERATELY LITERAL, and a localization sweep should not "fix" it. The
  // whole preview is aria-hidden (TierLockedFeature.tsx:47) and blurred: it
  // ILLUSTRATES the widget rather than reporting anything, so its three labels
  // and its invented figures are sample content, not copy. Keying the labels
  // would also make the teaser read as this tenant's currency with this
  // tenant's wording while showing a total for no day that ever happened.
  if (caps && !caps.supportsDailyDashboard) {
    return (
      <TierLockedFeature
        titleKey="daily-dashboard-locked-title"
        messageKey="daily-dashboard-locked-message"
        ctaKey="daily-dashboard-locked-cta"
        target="plus"
      >
        <div className="reporting-widget reporting-widget--daily-total" aria-hidden="true">
          <div className="reporting-widget-kpi-row">
            <div className="reporting-widget-kpi">
              <span className="reporting-widget-kpi-label">Daily Total</span>
              <span className="reporting-widget-kpi-value">Rp 1.250.000</span>
            </div>
            <div className="reporting-widget-kpi">
              <span className="reporting-widget-kpi-label">Sales</span>
              <span className="reporting-widget-kpi-value">12</span>
            </div>
            <div className="reporting-widget-kpi">
              <span className="reporting-widget-kpi-label">Items</span>
              <span className="reporting-widget-kpi-value">34</span>
            </div>
          </div>
        </div>
      </TierLockedFeature>
    );
  }

  if (loading) {
    return (
      <div className="reporting-widget" aria-hidden="true">
        <div className="reporting-widget-kpi-row">
          {Array.from({ length: 3 }).map((_, i) => (
            <div key={i} className="reporting-widget-kpi">
              <Skeleton width="4rem" height="0.75rem" />
              <Skeleton width="5rem" height="1.5rem" style={{ marginTop: '4px' }} />
            </div>
          ))}
        </div>
      </div>
    );
  }

  // An UNANSWERED read is not a zero day. Say so rather than printing 0 as revenue.
  if (failed) {
    return (
      <div className="reporting-widget reporting-widget--daily-total">
        <div className="reporting-widget-header">
          <Localized id="sales-dashboard-daily-total">
            <h3 className="reporting-widget-title">Daily Summary</h3>
          </Localized>
        </div>
        {/* Keyed, like every other failure sentence in the app: this one shipped as
            hardcoded English and check-hardcoded-copy.py could not see it, since its
            TEXT_RE only matches copy that starts on the same line as the opening tag. */}
        <Localized id="sales-dashboard-daily-failed">
          <p className="reporting-widget-error" role="alert">
            Could not load today&apos;s figures.
          </p>
        </Localized>
      </div>
    );
  }

  return (
    <div className="reporting-widget reporting-widget--daily-total" aria-label={requiredLocalized(l10n, 'sales-dashboard-daily-aria')}>
      <div className="reporting-widget-header">
        <Localized id="sales-dashboard-daily-total">
          <h3 className="reporting-widget-title">Daily Summary</h3>
        </Localized>
      </div>
      <div className="reporting-widget-kpi-row">
        <div className="reporting-widget-kpi">
          <Localized id="sales-dashboard-daily-total">
            <span className="reporting-widget-kpi-label">Daily Total</span>
          </Localized>
          <span className="reporting-widget-kpi-value reporting-widget-kpi-value--primary">
            {dailyTotals.length > 0 ? joinPerCurrency(dailyTotals, formatTotal) : formatTotal(0, storeCurrency)}
          </span>
        </div>
        <div className="reporting-widget-kpi">
          <Localized id="sales-dashboard-total-sales">
            <span className="reporting-widget-kpi-label">Sales</span>
          </Localized>
          <span className="reporting-widget-kpi-value">{totalSales}</span>
        </div>
        <div className="reporting-widget-kpi">
          <Localized id="sales-dashboard-total-items">
            <span className="reporting-widget-kpi-label">Items</span>
          </Localized>
          <span className="reporting-widget-kpi-value">{totalItems}</span>
        </div>
      </div>
    </div>
  );
}
