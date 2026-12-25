import { useEffect, useRef, useState } from 'react';
import AdminLockedFeature from '@/components/AdminLockedFeature';
import { useAdminGate } from '@/contexts/SubscriptionContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { Localized, useLocalization } from '@fluent/react';
import { printSalesReceipt } from '@/api/sales';
import { getLowStockAlerts, type LowStockAlert } from '@/api/reports';
import { formatMoney } from '@/types/domain';
import { buildCsv, downloadCsv } from './csv';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { useOptionalCurrency } from '@/contexts/CurrencyContext';
import { isoToday } from '@/features/analytics/analytics-data';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Skeleton } from '@/components/Skeleton';
import { requiredLocalized } from '@/components';
import { useToast } from '@/components/Toast';
import { l10nErrorMessage } from '@/utils/app-error';
import './InventoryReportScreen.css';

/** Inventory report screen — view and export low-stock alerts with configurable threshold, CSV download, and print support. */
/** §B administrative gate — Reports lock while the subscription is not `active`. */
export default function InventoryReportScreen() {
  const { locked } = useAdminGate();
  if (locked) return <AdminLockedFeature />;
  return <InventoryReportScreenContent />;
}

function InventoryReportScreenContent() {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  // R36-07: read the token through the useWorkspace() hook rather than the
// raw context object. The global test harness mocks the hook, not the
// context, so the direct form silently yielded an empty token and skipped
// every token-gated effect. AppProviders wraps the routed tree in the
// provider, so the hook's throw-outside-provider path is unreachable here.
const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // REP-03: both the CSV filename and the printed report's date line name the
  // day the export happened, so they must name the STORE's day. They used
  // `new Date().toISOString().slice(0, 10)` -- the UTC day -- which for a +07:00
  // store has not turned over until 07:00 local: a stock take taken at 06:00 was
  // filed under yesterday's date while the dashboard and EOD exports beside it
  // were already store-anchored.
  const storeTz = useStoreTimezone(sessionToken);
  const currencyCtx = useOptionalCurrency();
  // The printed sheet is a SALES-RECEIPT wrapper (the printer only speaks receipts),
  // so it must still name a currency for the zero placeholders it carries -- and the
  // HAL formatter prints SUBTOTAL:/TOTAL: straight from those values
  // (crates/kasirmu-hal/src/drivers/receipt.rs:773-783). It used to hardcode 'USD',
  // so an IDR store printed a dollar footer under rupiah rows. Name the currency of
  // the rows being printed, falling back to the store's own.
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [items, setItems] = useState<LowStockAlert[]>([]);
  const [threshold, setThreshold] = useState(10);
  // Stale-response guard: a slow read for an earlier threshold must not paint
  // rows the operator already moved past. Same generation-counter shape as
  // SalesReportScreen (REP-06).
  const fetchGenerationRef = useRef(0);
  // The first read owns the full-screen skeleton; later reads keep the controls
  // mounted so the threshold input does not unmount (and lose focus) mid-typing.
  const [hasLoaded, setHasLoaded] = useState(false);

  useEffect(() => {
    const currentGeneration = ++fetchGenerationRef.current;
    setLoading(true);
    // The error was never cleared, so ONE failed read stuck a red banner on the
    // report for the rest of the session -- even after a later read succeeded.
    setError(null);
    getLowStockAlerts(threshold, sessionToken)
      .then((rows) => {
        if (currentGeneration !== fetchGenerationRef.current) return;
        setItems(rows);
      })
      .catch((e) => {
        if (currentGeneration !== fetchGenerationRef.current) return;
        // Was `e.message ?? String(e)`: a raw IPC rejection was rendered inside
        // the banner, which app-error.ts forbids outright -- typed AppErrors map to
        // the shared app-error-* copy and anything untyped falls back to this
        // screen's own message, so backend text never reaches the operator.
        setError(l10nErrorMessage(e, l10n, 'inventory-report-error-load'));
        // Clear the rows too: they describe the PREVIOUS threshold, so keeping
        // them beside an error attributes old numbers to the new filter.
        setItems([]);
      })
      .finally(() => {
        if (currentGeneration !== fetchGenerationRef.current) return;
        setLoading(false);
        setHasLoaded(true);
      });
    // `l10n` is a real dependency: the catch resolves the message through it.
  }, [threshold, sessionToken, l10n]);

  const exportCsv = () => {
    const headers = [
      l10n.getString('inv-report-csv-header-sku'),
      l10n.getString('inv-report-csv-header-product'),
      l10n.getString('inv-report-csv-header-stock'),
      l10n.getString('inv-report-csv-header-threshold'),
      l10n.getString('inv-report-csv-header-unit-price'),
      l10n.getString('inv-report-csv-header-unit-cost'),
      l10n.getString('inv-report-csv-header-unit-margin'),
      l10n.getString('inv-report-csv-header-margin'),
      l10n.getString('inv-report-csv-header-stock-value'),
    ];
    const rows = items.map((i) => {
      const money = { minor_units: i.price_minor, currency: i.currency };
      const unitMargin = i.price_minor - i.cost_minor;
      const marginPct = i.price_minor > 0
        ? `${((unitMargin / i.price_minor) * 100).toFixed(1)}%`
        : '0.0%';
      return [
        i.sku,
        i.name,
        String(i.current_qty),
        String(i.threshold),
        formatMoney(money),
        formatMoney({ minor_units: i.cost_minor, currency: i.currency }),
        formatMoney({ minor_units: unitMargin, currency: i.currency }),
        marginPct,
        formatMoney({ minor_units: i.cost_minor * i.current_qty, currency: i.currency }),
      ];
    });
    const csv = buildCsv(headers, rows);
    downloadCsv(csv, `inventory-report-${isoToday(storeTz)}.csv`);
  };

  const printReport = async () => {
    const sheetCurrency = items[0]?.currency ?? currencyCtx?.currency ?? 'IDR';
    await printSalesReceipt(sessionToken, {
      date: isoToday(storeTz),
      receiptNumber: `INV-${Date.now()}`,
      items: items.map((i) => ({
        name: i.name,
        quantity: i.current_qty,
        unitPrice: { minorUnits: 0, currency: i.currency ?? sheetCurrency },
        totalPrice: { minorUnits: 0, currency: i.currency ?? sheetCurrency },
      })),
      subtotal: { minorUnits: 0, currency: sheetCurrency },
      total: { minorUnits: 0, currency: sheetCurrency },
      payments: [{ method: 'Report', amount: { minorUnits: 0, currency: sheetCurrency }, change: null }],
    }).catch((printErr) => {
      // This call had no catch at all, so the rejection escaped to the global
      // handler and surfaced to the cashier as "Unexpected error" -- on the Android
      // shell that was every tap, since the tablet registers no printer driver and
      // the command always rejects with "no receipt printer registered".
      console.error('inventory report print failed', printErr);
      addToast({
        message: requiredLocalized(l10n, 'payment-toast-print-failed'),
        type: 'warning',
      });
    });
  };

  if (loading && !hasLoaded) {
    return (
      <div className="inventory-report-loading-skeleton" aria-hidden="true">
        {/* Header: title + controls */}
        <div className="inventory-report-header">
          <Skeleton width="10rem" height="1.75rem" />
          <div className="inventory-report-controls">
            <Skeleton width="4rem" height="2rem" />
            <Skeleton width="4rem" height="2rem" />
            <Skeleton width="6rem" height="2rem" />
          </div>
        </div>
        {/* Table card */}
        <Card shadow="sm" className="inventory-report-table-card">
          <div className="inventory-report-table-header">
            <Skeleton width="5rem" height="0.75rem" />
            <Skeleton width="4rem" height="0.75rem" />
            <Skeleton width="3rem" height="0.75rem" />
          </div>
          {Array.from({ length: 6 }).map((_, i) => (
            <div key={i} className="inventory-report-row">
              <Skeleton width="4rem" height="0.875rem" />
              <Skeleton width="7rem" height="0.875rem" />
              <Skeleton width="2rem" height="0.875rem" />
            </div>
          ))}
        </Card>
      </div>
    );
  }

  return (
    <div className="inventory-report" role="region" aria-label={l10n.getString('inv-report-region-aria')}>
      <div className="inventory-report-header">
        <Localized id="inv-report-title">
          <h1 className="inventory-report-title">Inventory Report</h1>
        </Localized>
        <div className="inventory-report-controls">
          <Localized id="inv-report-threshold">
            <label htmlFor="threshold-input" className="inventory-report-label">
              Threshold
            </label>
          </Localized>
          <input
            id="threshold-input"
            type="number"
            min={0}
            value={threshold}
            onChange={(e) => setThreshold(Number(e.target.value))}
            className="inventory-report-input"
            aria-label={l10n.getString('inv-report-threshold-aria')}
          />
          <Button
            variant="secondary"
            onClick={printReport}
            aria-label={l10n.getString('inv-report-print-aria')}
          >
            <Localized id="print">Print</Localized>
          </Button>
          <Button
            variant="secondary"
            onClick={exportCsv}
            aria-label={l10n.getString('inv-report-export-aria')}
          >
            <Localized id="inv-report-export-csv">Export CSV</Localized>
          </Button>
        </div>
      </div>

      {error && <p className="inventory-report-error">{error}</p>}

      <Card shadow="sm" className="inventory-report-table-card">
        <div className="inventory-report-table">
          <div className="inventory-report-table-header">
            <span>
              <Localized id="inv-report-sku">SKU</Localized>
            </span>
            <span>
              <Localized id="inv-report-product">Product</Localized>
            </span>
            <span>
              <Localized id="inv-report-current-stock">Stock</Localized>
            </span>
          </div>
          {items.length === 0 && error ? null : items.length === 0 ? (
            <div className="inventory-report-empty">
              <Localized id="inv-report-no-results">
                <p>No results found</p>
              </Localized>
            </div>
          ) : (
            items.map((item) => {
              const qty = item.current_qty;
              const isCritical = qty === 0;
              const isLow = qty > 0 && qty <= threshold;
              return (
                <div
                  key={item.product_id}
                  className={`inventory-report-row ${isCritical ? 'critical' : isLow ? 'low' : ''}`}
                >
                  <span className="inventory-report-sku">{item.sku}</span>
                  <span className="inventory-report-name">{item.name}</span>
                  <span
                    className={`inventory-report-qty ${isCritical ? 'critical' : isLow ? 'low' : ''}`}
                  >
                    {qty}
                  </span>
                </div>
              );
            })
          )}
        </div>
      </Card>
    </div>
  );
}
