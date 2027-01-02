import { useEffect, useState, useCallback } from 'react';
import { Localized } from '@fluent/react';
import { Card } from '@/components/Card';
import { listReceivablesScoped, getArAgingReportScoped, type Receivable } from '@/api/receivables';
import { listPayablesScoped, getApAgingReportScoped, type PayableDto } from '@/api/payables';
import { joinPerCurrency, sumRowsByCurrency } from '@/utils/moneyByCurrency';
import { formatMoney } from '@/types/domain';
import { buildCsv, downloadCsv } from './csv';
import { isTabletShell } from '@/utils/shellKind';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { isoDaysAgo, isoToday } from '@/features/analytics/analytics-data';

interface DebtRemindersCardProps {
  sessionToken: string;
  currency: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function deriveDebtSummary(
  receivables: Receivable[],
  payables: PayableDto[],
  storeTz: string | null,
) {
  // Both bounds used to be read from `new Date().toISOString().slice(0, 10)` — the UTC
  // day. ui/src/hooks/useStoreTimezone.ts:11-17 documents that defect: for a store that
  // has crossed midnight the window ends YESTERDAY and a bill due on the third day is
  // never counted; for a store behind UTC it starts tomorrow, so a bill due TODAY is in
  // neither the overdue nor the due-soon set. Anchor to the store's day instead, the
  // same way the analytics tiles do. `isoDaysAgo` takes a signed offset: -3 is ahead.
  const todayStr = isoToday(storeTz);
  const threeDaysFromNow = isoDaysAgo(-3, storeTz);

  const activeRecs = receivables.filter((r) => r.status === 'open' || r.status === 'partial');
  const recOverdue = activeRecs.filter((r) => r.isOverdue);
  const recDueSoon = activeRecs.filter(
    (r) => !r.isOverdue && r.dueDate && r.dueDate >= todayStr && r.dueDate <= threeDaysFromNow,
  );
  // One outstanding total per currency. Each receivable carries its own balance
  // currency, so a single `reduce` stamped with the workspace code reported a sum
  // of rupiah and dollars as if it were rupiah.
  const recTotals = sumRowsByCurrency(
    activeRecs.map((r) => ({ total_minor: r.balance.minor_units, currency: r.balance.currency })),
  );

  const activePays = payables.filter((p) => p.status === 'open' || p.status === 'partial');
  const payOverdue = activePays.filter((p) => p.isOverdue);
  const payDueSoon = activePays.filter(
    (p) => !p.isOverdue && p.dueDate && p.dueDate >= todayStr && p.dueDate <= threeDaysFromNow,
  );
  const payTotals = sumRowsByCurrency(
    activePays.map((p) => ({ total_minor: p.balance.minor_units, currency: p.balance.currency })),
  );

  const isAllHealthy =
    recOverdue.length === 0 &&
    recDueSoon.length === 0 &&
    payOverdue.length === 0 &&
    payDueSoon.length === 0;

  return { recOverdue, recDueSoon, recTotals, payOverdue, payDueSoon, payTotals, isAllHealthy };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DebtBadges({
  overdueCount,
  dueSoonCount,
  failed,
  failedId,
  failedText,
}: {
  overdueCount: number;
  dueSoonCount: number;
  failed: boolean;
  failedId: string;
  failedText: string;
}) {
  return (
    <div className="dashboard-debt-badges">
      {overdueCount > 0 && (
        <span className="dashboard-debt-badge dashboard-debt-badge--danger">
          <Localized id="dashboard-overdue-count" vars={{ count: overdueCount }}>
            <span>{overdueCount} overdue</span>
          </Localized>
        </span>
      )}
      {dueSoonCount > 0 && (
        <span className="dashboard-debt-badge dashboard-debt-badge--warning">
          <Localized id="dashboard-due-soon-count" vars={{ count: dueSoonCount }}>
            <span>{dueSoonCount} due soon</span>
          </Localized>
        </span>
      )}
      {failed ? (
        <span className="dashboard-debt-badge dashboard-debt-badge--warning" role="alert">
          <Localized id={failedId}>{failedText}</Localized>
        </span>
      ) : overdueCount === 0 && dueSoonCount === 0 ? (
        <span className="dashboard-debt-badge dashboard-debt-badge--ok">
          <Localized id="dashboard-debt-panel-ok">Up to date</Localized>
        </span>
      ) : null}
    </div>
  );
}

/**
 * Debt & Credit Reminders card for Dashboard — surfaces overdue and due-soon
 * customer kasbon (AR) and vendor bills (AP) with one-click navigation.
 */
export function DebtRemindersCard({ sessionToken, currency }: DebtRemindersCardProps) {
  const [receivables, setReceivables] = useState<Receivable[]>([]);
  const [payables, setPayables] = useState<PayableDto[]>([]);
  const [loading, setLoading] = useState(true);
  // AP aging is a desktop-only command (`get_ap_aging_report_scoped` is registered
  // by apps/desktop-tauri alone). Derived into a named const rather than tested
  // inline at the JSX, because a shell-derived BOOLEAN is the form the gates
  // recognise -- verify-scoped-reads.py needs the guard to name the shell, and
  // verify-ipc-parity.py needs the handler's references to sit near it.
  const canExportApAging = !isTabletShell();
  // Render-only mirror of the guard in `loadDebts`. Payables is a desktop-only
  // command module, so on a tablet this panel has NO DATA to speak for -- and it used
  // to speak anyway: "Outstanding: <currency> 0.00" plus the affirmative "Up to date"
  // over vendor bills it never asked for. That is the same false-affirmation class
  // this card already refuses for a FAILED read (recsFailed/paysFailed), one step
  // worse: the arm was never attempted. `loadDebts` keeps the literal
  // `if (!isTabletShell())`, because verify-scoped-reads.py reads that brace form and
  // a hoisted boolean is one of the shapes it documents as invisible.
  const canReadPayables = !isTabletShell();
  // Per side: the two reads fail independently (see `loadDebts`).
  const [recsFailed, setRecsFailed] = useState(false);
  const [paysFailed, setPaysFailed] = useState(false);
  // An export that fails is not the same as an export that did nothing. The handlers
  // below used to swallow the rejection into `console.error`, so a merchant who
  // clicked Export on a tablet -- where the aging report command is not registered --
  // got NO feedback and no file, which reads as a broken button. Surface it per side.
  const [exportFailed, setExportFailed] = useState<'ar' | 'ap' | null>(null);
  // The due-soon window is a calendar question, and the calendar is the STORE's
  // (REP-03), never UTC. The hook is in-flight-deduped across siblings, so the
  // dashboard's analytics tiles and this card share one store read.
  const storeTz = useStoreTimezone(sessionToken);

  const loadDebts = useCallback(async () => {
    if (!sessionToken) return;
    setLoading(true);
    try {
      // `list_payables_scoped` is not registered on the tablet shell -- payables are a
      // desktop-only authoring surface (apps/desktop-tauri/src/commands/payables.rs,
      // and the `payables` note in scripts/ipc-parity-allowlist.json). Invoicing it
      // there rejects with `command not found`, and `allSettled` below turns that
      // into `paysFailed` -- so the card reported a failed AP read for a command
      // the shell was never meant to carry. Read it only where it exists, and
      // leave `paysFailed` false rather than blaming a door the tablet never had.
      // Both reads still go out together, but the payables arm is settled here when
      // the command has no door in this shell: the tablet never registers
      // `list_payables_scoped`, so calling it would reject and `allSettled` would
      // report `paysFailed` for a back-office door the tablet was never given.
      const recsPromise = listReceivablesScoped(sessionToken);
      let paysResult: PromiseSettledResult<PayableDto[]> = { status: 'fulfilled', value: [] };
      if (!isTabletShell()) {
        [paysResult] = await Promise.allSettled([listPayablesScoped(sessionToken)]);
      }
      const [recsResult] = await Promise.allSettled([recsPromise]);
      // A REJECTED ARM IS NOT "NOTHING OWED". `allSettled` was chosen so one read could
      // fail without taking the other down — but the failure was then dropped on the
      // floor, leaving the array at its `[]` initial value. The card turns "no overdue
      // rows" into the affirmative badge "Up to date", so one failed receivables read
      // told the merchant their debtors were settled. Track the failures and say so.
      setRecsFailed(recsResult.status === 'rejected');
      setPaysFailed(paysResult.status === 'rejected');
      if (recsResult.status === 'fulfilled') {
        setReceivables(recsResult.value ?? []);
      }
      if (paysResult.status === 'fulfilled') {
        setPayables(paysResult.value ?? []);
      }
    } finally {
      setLoading(false);
    }
  }, [sessionToken]);

  useEffect(() => {
    loadDebts();
  }, [loadDebts]);

  if (loading) {
    return null;
  }

  // Both bounds used to be read from `new Date().toISOString().slice(0, 10)` — the UTC
  // day. ui/src/hooks/useStoreTimezone.ts:11-17 documents that defect: for a store that
  // has crossed midnight the window ends YESTERDAY and a bill due on the third day is
  // never counted; for a store behind UTC it starts tomorrow, so a bill due TODAY is in
  // neither the overdue nor the due-soon set. Anchor to the store's day instead, the
  // same way the analytics tiles do. `isoDaysAgo` takes a signed offset: -3 is ahead.
  const {
    recOverdue,
    recDueSoon,
    recTotals,
    payOverdue,
    payDueSoon,
    payTotals,
    isAllHealthy,
  } = deriveDebtSummary(receivables, payables, storeTz);

  const fmt = (minor: number) => formatMoney({ minor_units: minor, currency });
  // Aging rows and buckets carry their OWN currency (AR-AGING-MIXED-CURRENCY-01),
  // so the export must format with that code -- `fmt` stays for the workspace-code
  // surfaces that genuinely hold one currency.
  const fmtIn = (minor: number, code: string) => formatMoney({ minor_units: minor, currency: code });
  const fmtTotals = (sums: ReturnType<typeof sumRowsByCurrency>) =>
    sums.length > 0 ? joinPerCurrency(sums, (minor, code) => formatMoney({ minor_units: minor, currency: code })) : fmt(0);

  const handleExportArAging = async () => {
    try {
      const report = await getArAgingReportScoped(sessionToken);
      const headers = [
        'Customer Name',
        'Currency',
        'Phone',
        'Current (0-30 days)',
        '31-60 days',
        '61-90 days',
        '> 90 days',
        'Total Outstanding',
        'Open Receivables Count',
      ];
      const rows = report.customers.map((c) => [
        c.customerName,
        c.currency,
        c.customerPhone ?? '',
        fmtIn(c.currentMinor, c.currency),
        fmtIn(c.days3160Minor, c.currency),
        fmtIn(c.days6190Minor, c.currency),
        fmtIn(c.daysOver90Minor, c.currency),
        fmtIn(c.totalMinor, c.currency),
        String(c.openCount),
      ]);
      // One TOTAL line per currency: a single line would have had to add the
      // buckets together, which is the defect this column exists to prevent.
      for (const bucket of report.summary) {
        rows.push([
          'TOTAL',
          bucket.currency,
          '',
          fmtIn(bucket.currentMinor, bucket.currency),
          fmtIn(bucket.days3160Minor, bucket.currency),
          fmtIn(bucket.days6190Minor, bucket.currency),
          fmtIn(bucket.daysOver90Minor, bucket.currency),
          fmtIn(bucket.totalOutstandingMinor, bucket.currency),
          String(
            report.customers
              .filter((c) => c.currency === bucket.currency)
              .reduce((sum, c) => sum + c.openCount, 0),
          ),
        ]);
      }
      const csv = buildCsv(headers, rows);
      downloadCsv(csv, `ar-aging-report-${report.asOfDate}.csv`);
      setExportFailed(null);
    } catch (err) {
      console.error('Failed to export AR aging report', err);
      setExportFailed('ar');
    }
  };

  const handleExportApAging = async () => {
    // TWO guards, at two levels, for two different reasons (measured 2026-10-25).
    //
    // 1. The BUTTON is withheld on the tablet, because get_ap_aging_report_scoped
    //    is registered by the desktop shell alone -- an affordance that cannot
    //    work should not be shown.
    // 2. The CALL is guarded too, in the positive/else form the gates read. An
    //    early `return` inside the try does NOT register as a guard: the walk
    //    needs the call inside the block an `if` opened, and `} else {` keeps the
    //    condition armed for the other arm. Without this, a withheld button still
    //    leaves the invoke looking unconditional to verify-scoped-reads.py -- and
    //    the invoke is what would throw if a refactor ever re-showed the control.
    if (isTabletShell()) {
      return;
    } else {
      try {
      const report = await getApAgingReportScoped(sessionToken);
      const headers = [
        'Vendor / Supplier Name',
        'Currency',
        'Current (0-30 days)',
        '31-60 days',
        '61-90 days',
        '> 90 days',
        'Total Outstanding',
        'Open Bills Count',
      ];
      const rows = report.vendors.map((v) => [
        v.vendorName,
        v.currency,
        fmtIn(v.currentMinor, v.currency),
        fmtIn(v.days3160Minor, v.currency),
        fmtIn(v.days6190Minor, v.currency),
        fmtIn(v.daysOver90Minor, v.currency),
        fmtIn(v.totalMinor, v.currency),
        String(v.openCount),
      ]);
      for (const bucket of report.summary) {
        rows.push([
          'TOTAL',
          bucket.currency,
          fmtIn(bucket.currentMinor, bucket.currency),
          fmtIn(bucket.days3160Minor, bucket.currency),
          fmtIn(bucket.days6190Minor, bucket.currency),
          fmtIn(bucket.daysOver90Minor, bucket.currency),
          fmtIn(bucket.totalOutstandingMinor, bucket.currency),
          String(
            report.vendors
              .filter((v) => v.currency === bucket.currency)
              .reduce((sum, v) => sum + v.openCount, 0),
          ),
        ]);
      }
      const csv = buildCsv(headers, rows);
      downloadCsv(csv, `ap-aging-report-${report.asOfDate}.csv`);
      setExportFailed(null);
    } catch (err) {
      console.error('Failed to export AP aging report', err);
      setExportFailed('ap');
    }
    }
  };

  return (
    <Card shadow="sm" className="dashboard-section" data-testid="dashboard-debt-reminders">
      <div className="dashboard-debt-header">
        <Localized id="dashboard-debt-reminders">
          <h2 className="dashboard-section-title">Debt & Credit Reminders</h2>
        </Localized>
        {isAllHealthy &&
          (canReadPayables ? (
            <span className="dashboard-debt-badge dashboard-debt-badge--ok">
              <Localized id="dashboard-debt-ok">All credit & bills are up to date.</Localized>
            </span>
          ) : (
            // The bills half of this claim is unknown on a tablet, where the payables
            // read never runs. Narrow it to the half that was actually read; the
            // receivables panel states its own answer either way.
            <span className="dashboard-debt-badge dashboard-debt-badge--ok">
              <Localized id="dashboard-debt-ok-credit-only">
                All customer credit is up to date.
              </Localized>
            </span>
          ))}
      </div>

      <div className="dashboard-debt-grid">
        {/* ── Customer Receivables (Piutang) ───────────────── */}
        <div className="dashboard-debt-panel" data-testid="receivables-reminder-panel">
          <div className="dashboard-debt-panel-header">
            <Localized id="dashboard-receivables-title">
              <h3 className="dashboard-debt-panel-title">Customer Receivables (Piutang)</h3>
            </Localized>
          </div>

          <div className="dashboard-debt-panel-outstanding">
            <Localized id="dashboard-outstanding" vars={{ amount: fmtTotals(recTotals) }}>
              <span>Outstanding: {fmtTotals(recTotals)}</span>
            </Localized>
          </div>

          {/* "Up to date" is an affirmative claim about the merchant's debtors. It was
              reachable from a receivables read that never answered. */}
          <DebtBadges
            overdueCount={recOverdue.length}
            dueSoonCount={recDueSoon.length}
            failed={recsFailed}
            failedId="dashboard-debt-receivables-failed"
            failedText="Could not load receivables"
          />

          <div className="dashboard-debt-actions">
            <button
              type="button"
              className="dashboard-debt-btn"
              onClick={() => {
                window.location.hash = '#customers';
              }}
            >
              <Localized id="dashboard-view-customers">
                <span>View Customers</span>
              </Localized>
            </button>
            <button
              type="button"
              className="dashboard-debt-btn dashboard-debt-btn--secondary"
              onClick={handleExportArAging}
            >
              <Localized id="dashboard-export-ar-aging">
                <span>Export AR Aging</span>
              </Localized>
            </button>
            {exportFailed === 'ar' && (
              <span
                className="dashboard-debt-badge dashboard-debt-badge--warning"
                role="alert"
                data-testid="ar-aging-export-failed"
              >
                <Localized id="dashboard-export-aging-failed">
                  <span>Export failed</span>
                </Localized>
              </span>
            )}
          </div>
        </div>

        {/* ── Vendor Bills (Hutang) ─────────────────────────── */}
        <div className="dashboard-debt-panel" data-testid="payables-reminder-panel">
          <div className="dashboard-debt-panel-header">
            <Localized id="dashboard-payables-title">
              <h3 className="dashboard-debt-panel-title">Vendor Bills (Hutang)</h3>
            </Localized>
          </div>

          {canReadPayables ? (
            <>
              <div className="dashboard-debt-panel-outstanding">
                <Localized id="dashboard-outstanding" vars={{ amount: fmtTotals(payTotals) }}>
                  <span>Outstanding: {fmtTotals(payTotals)}</span>
                </Localized>
              </div>

                <DebtBadges
                  overdueCount={payOverdue.length}
                  dueSoonCount={payDueSoon.length}
                  failed={paysFailed}
                  failedId="dashboard-debt-payables-failed"
                  failedText="Could not load payables"
                />
              </>
            ) : (
              // No payables read ran on this shell, so there is no figure and no badge
              // to show. Point at where the bills live instead of implying there are
              // none -- "0" over an unasked question is the defect, not the layout.
              <p className="dashboard-debt-panel-notice" data-testid="payables-tablet-unavailable">
                <Localized id="dashboard-payables-tablet-unavailable">
                  Vendor bills are managed in the desktop app.
                </Localized>
              </p>
            )}

          <div className="dashboard-debt-actions">
            {/* The door, not the read. The vendor-bills ROUTE is still registered on
                both shells, but on a tablet VendorBillsScreen renders
                VendorBillsTabletNotice (round 51) because every command behind it is
                desktop-only -- so this button walked a tablet merchant from one panel
                that had just told them bills live on the desktop to a screen saying the
                same thing. It reuses the payables shell flag deliberately: the same
                reason that skips the read (no payables commands on this shell) is the
                reason there is no screen to open. The receivables door stays, because
                its screen works on both shells. */}
            {canReadPayables && (
              <button
                type="button"
                className="dashboard-debt-btn"
                onClick={() => {
                  window.location.hash = '#vendor-bills';
                }}
              >
                <Localized id="dashboard-view-vendor-bills">
                  <span>View Vendor Bills</span>
                </Localized>
              </button>
            )}
            {/* The dashboard is a tablet-reachable route (requiredPermission
                reports:view, and TabletAppShell resolves it through the same page
                registry), but get_ap_aging_report_scoped is registered by the
                DESKTOP shell alone (apps/desktop-tauri/src/lib.rs:1832 AS OF 749a9fa19; there is no
                tablet twin). Unconditional, this button fired a command that does
                not exist on the tablet and surfaced only as an "export failed"
                badge -- a broken affordance rather than an absent one. The AR half
                above still works there, so only this control is withheld. C47 idiom. */}
            {canExportApAging && (
              <button
                type="button"
                className="dashboard-debt-btn dashboard-debt-btn--secondary"
                onClick={handleExportApAging}
              >
                <Localized id="dashboard-export-ap-aging">
                  <span>Export AP Aging</span>
                </Localized>
              </button>
            )}
            {exportFailed === 'ap' && (
              <span
                className="dashboard-debt-badge dashboard-debt-badge--warning"
                role="alert"
                data-testid="ap-aging-export-failed"
              >
                <Localized id="dashboard-export-aging-failed">
                  <span>Export failed</span>
                </Localized>
              </span>
            )}
          </div>
        </div>
      </div>
    </Card>
  );
}
