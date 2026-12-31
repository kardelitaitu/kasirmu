import { useState, useCallback, useEffect, useRef } from 'react';
import {
  exportEodReportScoped,
  type EodReport,
  type SalesByHourRow,
} from '@/api/sales';
import { closeShiftScoped, listShiftsScoped, type ShiftDto } from '@/api/shifts';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { EOD_TAG_KEYS, closedShiftsOnStoreDay, formatPaymentMethodLabel, formatStoreDay, formatStoreTimestamp, printHourlyGroups, storeDayOf } from './eodReportRows';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { formatMoney, minorUnitExponent, parseBalanceInput } from '@/types/domain';
import { buildCsv, downloadCsv } from '../reports/csv';
import { Button } from '@/components/Button';
import { Card } from '@/components/Card';
import { Modal } from '@/components/Modal';
import { Skeleton } from '@/components/Skeleton';
import { Localized } from '@/components/Localized';
import { useLocalization } from '@fluent/react';
import { printReceiptScoped } from '@/api/hardware';
import { l10nErrorMessage } from '@/utils/app-error';
import { requiredLocalized } from '@/components';
import { useToast } from '@/components/Toast';
import './EodReportScreen.css';

/**
 * Format human-readable payment method label, localized when available.
 */
interface ShiftSummaryProps {
  shifts: ShiftDto[];
  currency: string;
  /** The store's UTC offset; see closedShiftsOnStoreDay for why this is needed. */
  storeTz: string | null;
  onCloseShift?: (shift: ShiftDto) => void;
}

interface ActiveShiftCardProps {
  activeShift: ShiftDto | undefined;
  storeTz: string | null;
  numLocale: string;
  fmt: (minor: number) => string;
  onCloseShift?: ((shift: ShiftDto) => void) | undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ActiveShiftCard({ activeShift, storeTz, numLocale, fmt, onCloseShift }: ActiveShiftCardProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Active shift card ────────────────────── */}
      {activeShift && (
        <div className="eod-report-active-shift">
          <div className="eod-report-active-shift-row">
            <Localized id="eod-shift-active-since">
              <span className="eod-report-active-shift-label">Active shift since</span>
            </Localized>
            <span className="eod-report-active-shift-value">
              {/* A drawer is opened in the STORE, so its clock is the store's wall
                  clock: a bare toLocaleTimeString read the DEVICE's zone, which is
                  a different hour (or day) the moment the app runs anywhere else. */}
              {formatStoreTimestamp(activeShift.openedAt, storeTz, numLocale, {
                hour: '2-digit',
                minute: '2-digit',
              })}
            </span>
          </div>
          <div className="eod-report-active-shift-row">
            <Localized id="eod-opening-balance">
              <span className="eod-report-active-shift-label">Opening balance</span>
            </Localized>
            <span className="eod-report-active-shift-value">
              {fmt(activeShift.openingBalanceMinor)}
            </span>
          </div>
          <div className="eod-report-active-shift-row">
            <Localized id="eod-sales-this-shift">
              <span className="eod-report-active-shift-label">Sales this shift</span>
            </Localized>
            <span className="eod-report-active-shift-value">
              {fmt(activeShift.totalSalesMinor)}
            </span>
          </div>
          {onCloseShift && (
            <div className="eod-report-active-shift-actions">
              <button
                type="button"
                className="eod-report-close-shift-btn"
                onClick={() => onCloseShift(activeShift)}
                aria-label={l10n.getString('eod-close-shift-aria') ?? undefined}
                data-testid="eod-close-shift-btn"
              >
                <Localized id="eod-close-shift-btn">
                  <span>Close Shift</span>
                </Localized>
              </button>
            </div>
          )}
        </div>
      )}

    </>
  );
}

interface ClosedShiftsSectionProps {
  todayClosed: ShiftDto[];
  storeTz: string | null;
  numLocale: string;
  fmt: (minor: number) => string;
  totalOpening: number;
  totalClosing: number;
  totalExpected: number;
  totalCashDiff: number;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ClosedShiftsSection({
  todayClosed,
  storeTz,
  numLocale,
  fmt,
  totalOpening,
  totalClosing,
  totalExpected,
  totalCashDiff,
}: ClosedShiftsSectionProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Closed shifts list ──────────────────── */}
      {todayClosed.length > 0 && (
        <>
          <div className="eod-report-shift-list-header">
            <Localized id="eod-closed-shifts">
              <span>Closed Shifts Today</span>
            </Localized>
            <span className="eod-report-shift-count">{todayClosed.length}</span>
          </div>

          <div className="eod-report-shift-table">
            <div className="eod-report-shift-table-header">
              <Localized id="eod-col-opened"><span>Opened</span></Localized>
              <Localized id="eod-col-closed"><span>Closed</span></Localized>
              <Localized id="eod-col-opening"><span>Opening</span></Localized>
              <Localized id="eod-col-counted"><span>Counted</span></Localized>
              <Localized id="eod-col-expected"><span>Expected</span></Localized>
              <Localized id="eod-col-diff"><span>Diff</span></Localized>
            </div>
            {todayClosed.map((s) => {
              const diff = s.cashDifferenceMinor;
              const diffClass =
                diff !== null && diff < 0
                  ? 'eod-report-shift-diff--negative'
                  : diff !== null && diff > 0
                    ? 'eod-report-shift-diff--positive'
                    : '';
              return (
                <div key={s.id} className="eod-report-shift-row">
                  <span className="eod-report-shift-cell">
                    {formatStoreTimestamp(s.openedAt, storeTz, numLocale, {
                      hour: '2-digit',
                      minute: '2-digit',
                    })}
                  </span>
                  <span className="eod-report-shift-cell">
                    {s.closedAt
                      ? formatStoreTimestamp(s.closedAt, storeTz, numLocale, {
                          hour: '2-digit',
                          minute: '2-digit',
                        })
                      : '—'}
                  </span>
                  <span className="eod-report-shift-cell eod-report-shift-cell--mono">
                    {fmt(s.openingBalanceMinor)}
                  </span>
                  <span className="eod-report-shift-cell eod-report-shift-cell--mono">
                    {s.closingBalanceMinor !== null
                      ? fmt(s.closingBalanceMinor)
                      : '—'}
                  </span>
                  <span className="eod-report-shift-cell eod-report-shift-cell--mono">
                    {s.expectedCashMinor !== null
                      ? fmt(s.expectedCashMinor)
                      : '—'}
                  </span>
                  <span className={`eod-report-shift-cell eod-report-shift-cell--mono ${diffClass}`}>
                    {diff !== null ? fmt(diff) : '—'}
                    {diff !== null && diff !== 0 && (
                      <span className="eod-report-shift-tag">
                        {diff > 0 ? l10n.getString(EOD_TAG_KEYS.over) : l10n.getString(EOD_TAG_KEYS.short)}
                      </span>
                    )}
                  </span>
                </div>
              );
            })}

            {/* ── Totals row ──────────────────────── */}
            <div className="eod-report-shift-row eod-report-shift-row--total">
              <span className="eod-report-shift-cell" />
              <Localized id="eod-total">
                <span className="eod-report-shift-cell">Total</span>
              </Localized>
              <span className="eod-report-shift-cell eod-report-shift-cell--mono">
                {fmt(totalOpening)}
              </span>
              <span className="eod-report-shift-cell eod-report-shift-cell--mono">
                {fmt(totalClosing)}
              </span>
              <span className="eod-report-shift-cell eod-report-shift-cell--mono">
                {fmt(totalExpected)}
              </span>
              <span className={`eod-report-shift-cell eod-report-shift-cell--mono ${
                totalCashDiff < 0
                  ? 'eod-report-shift-diff--negative'
                  : totalCashDiff > 0
                    ? 'eod-report-shift-diff--positive'
                    : ''
              }`}>
                {fmt(totalCashDiff)}
                {totalCashDiff !== 0 && (
                  <span className="eod-report-shift-tag">
                    {totalCashDiff > 0
                      ? l10n.getString(EOD_TAG_KEYS.over)
                      : l10n.getString(EOD_TAG_KEYS.short)}
                  </span>
                )}
              </span>
            </div>
          </div>
        </>
      )}

    </>
  );
}

interface CashReconciliationSectionProps {
  todayClosed: ShiftDto[];
  fmt: (minor: number) => string;
  totalOpening: number;
  totalClosing: number;
  totalExpected: number;
  totalCashDiff: number;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CashReconciliationSection({
  todayClosed,
  fmt,
  totalOpening,
  totalClosing,
  totalExpected,
  totalCashDiff,
}: CashReconciliationSectionProps) {
  return (
    <>
      {/* ── Combined cash summary ───────────────── */}
      {todayClosed.length > 1 && (
        <div className="eod-report-shift-cash-summary">
          <Localized id="eod-cash-reconciliation">
            <span className="eod-report-shift-cash-summary-label">Cash Reconciliation</span>
          </Localized>
          <div className="eod-report-shift-cash-grid">
            <div className="eod-report-shift-cash-item">
              <Localized id="eod-cash-total-opening">
                <span className="eod-report-shift-cash-label">Total opening</span>
              </Localized>
              <span className="eod-report-shift-cash-value">{fmt(totalOpening)}</span>
            </div>
            <div className="eod-report-shift-cash-item">
              <Localized id="eod-cash-total-counted">
                <span className="eod-report-shift-cash-label">Total counted</span>
              </Localized>
              <span className="eod-report-shift-cash-value">{fmt(totalClosing)}</span>
            </div>
            <div className="eod-report-shift-cash-item">
              <Localized id="eod-cash-total-expected">
                <span className="eod-report-shift-cash-label">Total expected</span>
              </Localized>
              <span className="eod-report-shift-cash-value">{fmt(totalExpected)}</span>
            </div>
            <div className="eod-report-shift-cash-item">
              <Localized id="eod-cash-net-diff">
                <span className="eod-report-shift-cash-label">Net difference</span>
              </Localized>
              <span
                className={`eod-report-shift-cash-value ${
                  totalCashDiff < 0
                    ? 'eod-report-shift-diff--negative'
                    : totalCashDiff > 0
                      ? 'eod-report-shift-diff--positive'
                      : ''
                }`}
              >
                {fmt(totalCashDiff)}
              </span>
            </div>
          </div>
        </div>
      )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ShiftSummarySection({ shifts, currency, storeTz, onCloseShift }: ShiftSummaryProps) {
  const { l10n } = useLocalization();
  // Times follow the active Fluent locale (not the browser default).
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  const todayClosed = closedShiftsOnStoreDay(shifts, storeTz);
  const activeShift = shifts.find((s) => s.status === 'open');

  if (todayClosed.length === 0 && !activeShift) {
    return null;
  }

  const fmt = (minor: number) => formatMoney({ minor_units: minor, currency });
  const totalOpening = todayClosed.reduce((acc, s) => acc + s.openingBalanceMinor, 0);
  const totalClosing = todayClosed.reduce((acc, s) => acc + (s.closingBalanceMinor ?? 0), 0);
  const totalExpected = todayClosed.reduce((acc, s) => acc + (s.expectedCashMinor ?? 0), 0);
  const totalCashDiff = todayClosed.reduce((acc, s) => acc + (s.cashDifferenceMinor ?? 0), 0);

  return (
    <Card shadow="sm" className="eod-report-section-card">
      {/* ── Section header ──────────────────────── */}
      <div className="eod-report-shift-header">
        <Localized id="eod-cashier-shifts">
          <h2 className="eod-report-section-title" style={{ margin: 0 }}>Cashier Shifts</h2>
        </Localized>
        {activeShift && (
          <span className="eod-report-shift-active-badge">
            <span className="eod-report-shift-active-dot" />
            <Localized id="eod-shift-active">Shift in progress</Localized>
          </span>
        )}
      </div>

      <ActiveShiftCard
        activeShift={activeShift}
        storeTz={storeTz}
        numLocale={numLocale}
        fmt={fmt}
        onCloseShift={onCloseShift}
      />
      <ClosedShiftsSection
        todayClosed={todayClosed}
        storeTz={storeTz}
        numLocale={numLocale}
        fmt={fmt}
        totalOpening={totalOpening}
        totalClosing={totalClosing}
        totalExpected={totalExpected}
        totalCashDiff={totalCashDiff}
      />
      <CashReconciliationSection
        todayClosed={todayClosed}
        fmt={fmt}
        totalOpening={totalOpening}
        totalClosing={totalClosing}
        totalExpected={totalExpected}
        totalCashDiff={totalCashDiff}
      />
    </Card>
  );
}

type EodL10n = ReturnType<typeof useLocalization>['l10n'];

interface EodPrintContext {
  r: EodReport;
  shifts: ShiftDto[];
  lastRefresh: Date;
  storeTz: string | null;
  numLocale: string;
  l10n: EodL10n;
  line: (text?: string) => string;
  sep: string;
  money: (minor: number) => string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function eodPrintHeaderAndKpis({r, lastRefresh, storeTz, numLocale, line, sep, money}: EodPrintContext): string {
  let body = '';
      // Header.
      body += line('    END-OF-DAY REPORT');
      // The STORE's day, formatted without the device zone: the sheet reconciles the
      // store's drawers below, so its date line must name that same day.
      body += line(`    ${formatStoreDay(storeDayOf(lastRefresh, storeTz), numLocale)}`);
      body += sep;

      // Revenue KPIs.
      body += line(`Total Revenue        ${money(r.total_revenue).padStart(14)}`);
      body += line(`Completed Sales      ${String(r.total_sales).padStart(14)}`);
      if (r.total_sales > 0) {
        body += line(`Average Sale         ${money(Math.round(r.total_revenue / r.total_sales)).padStart(14)}`);
      }
      body += line(`Voids                ${String(r.void_count).padStart(8)}  ${money(r.void_total).padStart(10)}`);
      body += line(`Discounts Applied    ${String(r.discount_count).padStart(14)}`);
      body += sep;

  return body;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function eodPrintPaymentBreakdown({r, l10n, line, sep, money}: EodPrintContext): string {
  let body = '';
      // Payment breakdown.
      body += line('  PAYMENT BREAKDOWN');
      body += line('');
      for (const pmt of r.payment_breakdown) {
        const pct = r.total_revenue > 0 ? Math.round((pmt.total / r.total_revenue) * 100) : 0;
        const label = formatPaymentMethodLabel(pmt.method, l10n);
        body += line(`${label.padEnd(12)} ${String(pmt.count).padStart(3)} tx  ${money(pmt.total).padStart(12)}  ${String(pct).padStart(2)}%`);
      }
      if ((r.receivable_collections_total ?? 0) > 0) {
        body += sep;
        body += line('  PIUTANG COLLECTIONS');
        const colLabel = requiredLocalized(l10n, 'eod-payment-piutang-collections');
        body += line(`${colLabel.padEnd(12)} ${String(r.receivable_collections_count ?? 1).padStart(3)} tx  ${money(r.receivable_collections_total ?? 0).padStart(12)}`);
      }
      body += sep;

  return body;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function eodPrintShifts({shifts, storeTz, numLocale, line, sep, money}: EodPrintContext): string {
  let body = '';
      // Shift summary.
      const activeShift = shifts.find((s) => s.status === 'open');
      if (activeShift) {
        body += line('  ACTIVE SHIFT IN PROGRESS');
        // The sheet is the day's record, so its clocks are the store's, in the
        // operator's locale — the device's zone and default locale are neither.
        body += line(`  Since: ${formatStoreTimestamp(activeShift.openedAt, storeTz, numLocale, { hour: '2-digit', minute: '2-digit' })}`);
        body += line(`  Opening: ${money(activeShift.openingBalanceMinor)}`);
        body += line(`  Sales: ${money(activeShift.totalSalesMinor)}`);
        body += sep;
      }

      // The SAME filter the on-screen section uses -- one definition, so the
      // printed sheet cannot reconcile a different set of drawers than the one
      // on screen (that disagreement is what build_eod_report's C5 comment
      // calls "the header and the body of one sheet describing two days").
      const todayClosed = closedShiftsOnStoreDay(shifts, storeTz);
      if (todayClosed.length > 0) {
        body += line('  CLOSED SHIFTS');
        for (const s of todayClosed) {
          const diff = s.cashDifferenceMinor;
          const diffStr = diff !== null ? `${diff > 0 ? '+' : ''}${money(diff)}` : '—';
          body += line(`  ${formatStoreTimestamp(s.openedAt, storeTz, numLocale, { hour: '2-digit', minute: '2-digit' })}  ${money(s.openingBalanceMinor).padStart(10)}  ${diffStr.padStart(12)}`);
        }
        body += sep;
      }

  return body;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function eodPrintHourlyAndFooter({r, line, sep}: EodPrintContext): string {
  let body = '';
      // Hourly breakdown (condensed) — one block per currency. Rows are per
      // (hour, currency) since HOURLY-EXPORT-MIXED-CURRENCY-01; a single block
      // would print rupiah and dollars as one column of takings.
      for (const group of printHourlyGroups(r.hourly_breakdown, (m, code) => formatMoney({ minor_units: m, currency: code }))) {
        if (r.hourly_breakdown.length === 0) break;
        body += line('  HOURLY BREAKDOWN');
        if (group.showCode) body += line(`  ${group.currency}`);
        body += line('');
        for (let hour = 0; hour < 24; hour++) {
          const h = group.rows.find((row) => row.hour === hour);
          if (h) {
            const barLen = Math.round((h.total_minor / group.peak) * 12);
            const bar = '█'.repeat(Math.max(barLen, 1));
            body += line(`${String(hour).padStart(2)}:00 ${bar.padEnd(14)} ${group.money(h.total_minor).padStart(10)}`);
          }
        }
        body += sep;
      }

      // Footer.
      body += line('           *** END ***');
      body += line('');

  return body;
}

interface BuildEodPrintBodyParams {
  r: EodReport;
  shifts: ShiftDto[];
  lastRefresh: Date;
  storeTz: string | null;
  numLocale: string;
  l10n: EodL10n;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function buildEodPrintBody(params: BuildEodPrintBodyParams): string {
  const cur = params.r.currency ?? 'USD';
  const line = (text = '') => `${text}\n`;
  const sep = line('─'.repeat(38));
  const money = (minor: number) => formatMoney({ minor_units: minor, currency: cur });
  const ctx: EodPrintContext = { ...params, line, sep, money };
  // Build a hard-wrapped receipt body (~38 chars wide for 58mm paper).
  return eodPrintHeaderAndKpis(ctx)
    + eodPrintPaymentBreakdown(ctx)
    + eodPrintShifts(ctx)
    + eodPrintHourlyAndFooter(ctx);
}

interface BuildEodCsvParams {
  r: EodReport;
  shifts: ShiftDto[];
  lastRefresh: Date;
  storeTz: string | null;
  l10n: EodL10n;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function buildEodCsv({ r, shifts, lastRefresh, storeTz, l10n }: BuildEodCsvParams): string {
      const cur = r.currency ?? 'USD';
      const money = (minor: number) => formatMoney({ minor_units: minor, currency: cur });

      // Every label comes from the bundle. These were raw English literals while the
      // screen beside them rendered the same facts through eod-summary-* / eod-* keys,
      // so the file a restaurant hands its accountant was English-only in every locale
      // -- and the two surfaces could disagree on wording that is meant to be one
      // string. The row VALUES reuse those existing keys; only the four column and
      // label keys above are new.
      const t = (id: string, args?: Record<string, string | number>) =>
        requiredLocalized(l10n, id, args);

      const headers = [
        t('eod-csv-col-metric'), t('eod-csv-col-value'),
      ];
      const rows: string[][] = [
        // Store-anchored like the cash section below it: `toISOString()` here named the
        // UTC day, so a +07:00 store exporting at 01:00 produced a file dated yesterday.
        [t('eod-csv-row-date'), storeDayOf(lastRefresh, storeTz)],
        [t('eod-summary-revenue'), money(r.total_revenue)],
        [t('eod-summary-completed'), String(r.total_sales)],
        [t('eod-summary-voided-sales'), String(r.void_count)],
        [t('eod-summary-voided-value'), money(r.void_total)],
        [t('eod-kpi-discounts'), String(r.discount_count)],
      ];

      // Payment breakdown
      for (const pmt of r.payment_breakdown) {
        rows.push([t('eod-csv-row-payment', { method: formatPaymentMethodLabel(pmt.method, l10n) }), money(pmt.total)]);
      }
      if ((r.receivable_collections_total ?? 0) > 0) {
        rows.push([t('eod-summary-piutang-collections'), money(r.receivable_collections_total ?? 0)]);
      }

      // Hourly breakdown — each row formatted in its OWN code
      // (HOURLY-EXPORT-MIXED-CURRENCY-01); the report-level `money` would stamp
      // a second currency's takings with the first one's symbol.
      for (const h of r.hourly_breakdown) {
        const code = h.currency?.trim() || r.currency;
        rows.push([
          t('eod-csv-row-hour', { hour: String(h.hour).padStart(2, '0') }),
          code === r.currency ? money(h.total_minor) : formatMoney({ minor_units: h.total_minor, currency: code }),
        ]);
      }

      // ── Cash reconciliation ─────────────────────────────────────────────
      // The screen renders this section and the PRINT path reconciles it from the
      // same filter below, with a comment saying so. The CSV omitted it, which made
      // the one export a restaurant hands its accountant the only surface that did
      // not reconcile the drawer. The data was already in scope: the parent derives
      // `todayClosed` for print (the parent's `closedShiftsOnStoreDay` derivation), and this
      // reuses the same call so
      // the CSV cannot reconcile a different set of drawers than the sheet.
      const closed = closedShiftsOnStoreDay(shifts, storeTz);
      if (closed.length > 0) {
        const sum = (pick: (s: (typeof closed)[number]) => number | null) =>
          closed.reduce((acc, s) => acc + (pick(s) ?? 0), 0);
        rows.push([t('eod-cash-total-opening'), money(sum((s) => s.openingBalanceMinor))]);
        rows.push([t('eod-cash-total-counted'), money(sum((s) => s.closingBalanceMinor))]);
        rows.push([t('eod-cash-total-expected'), money(sum((s) => s.expectedCashMinor))]);
        rows.push([t('eod-cash-net-diff'), money(sum((s) => s.cashDifferenceMinor))]);
      }

      return buildCsv(headers, rows);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function eodHourlyGroups(hourlyBreakdown: SalesByHourRow[]) {
    const groups = new Map<string, SalesByHourRow[]>();
    for (const row of hourlyBreakdown) {
      const code = row.currency?.trim();
      if (!code) continue;
      const existing = groups.get(code);
      if (existing) existing.push(row);
      else groups.set(code, [row]);
    }
    return [...groups.entries()].map(([code, rows]) => ({
      currency: code,
      rows,
      peak: Math.max(...rows.map((h) => h.total_minor), 1),
    }));
}

interface EodReportHeaderProps {
  lastRefresh: Date;
  storeTz: string | null;
  numLocale: string;
  load: () => void;
  loading: boolean;
  handlePrint: () => void;
  printing: boolean;
  hasReport: boolean;
  exportCsv: () => void;
  csvExporting: boolean;
  l10n: EodL10n;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EodReportHeader({
  lastRefresh,
  storeTz,
  numLocale,
  load,
  loading,
  handlePrint,
  printing,
  hasReport,
  exportCsv,
  csvExporting,
  l10n,
}: EodReportHeaderProps) {
  return (
      <div className="eod-report-header">
        <Localized id="eod-title">
          <h1 className="eod-report-title">End-of-Day Report</h1>
        </Localized>
        <div className="eod-report-header-right">
          <span className="eod-report-date">
            {/* The store's day, not the device's: a tablet in a +07:00 store set to UTC
                showed yesterday's date over today's takings. */}
            {formatStoreDay(storeDayOf(lastRefresh, storeTz), numLocale)}
          </span>
          <button
            type="button"
            className="eod-report-refresh-btn"
            onClick={load}
            disabled={loading}
            aria-label={l10n.getString('eod-refresh-aria')}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <polyline points="23 4 23 10 17 10" />
              <path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10" />
            </svg>
            <Localized id="eod-refresh">Refresh</Localized>
          </button>
          <button
            type="button"
            className="eod-report-refresh-btn eod-report-print-btn"
            onClick={handlePrint}
            disabled={printing || !hasReport}
            aria-label={l10n.getString('eod-print-aria')}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <polyline points="6 9 6 2 18 2 18 9" />
              <path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2" />
              <rect x="6" y="14" width="12" height="8" />
            </svg>
            {printing ? <Localized id="eod-printing">Printing…</Localized> : <Localized id="eod-print">Print</Localized>}
          </button>
          <button
            type="button"
            className="eod-report-refresh-btn"
            onClick={exportCsv}
            disabled={csvExporting || !hasReport}
            aria-label={l10n.getString('export-csv-aria')}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
              <polyline points="7 10 12 15 17 10" />
              <line x1="12" y1="15" x2="12" y2="3" />
            </svg>
            <Localized id="inv-report-export-csv">Export CSV</Localized>
          </button>
        </div>
      </div>

  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EodLoadingSkeleton() {
  return (
        <div className="eod-report-loading-skeleton" aria-hidden="true">
          {/* KPI row: 4 cards */}
          <div className="eod-report-kpi-row">
            {Array.from({ length: 4 }).map((_, i) => (
              <Card key={i} shadow="sm" className="eod-report-kpi-card">
                <div className="eod-report-kpi">
                  <Skeleton width="5rem" height="0.75rem" />
                  <Skeleton width="7rem" height="1.75rem" style={{ marginTop: 'var(--space-1)' }} />
                  <Skeleton width="4rem" height="0.75rem" style={{ marginTop: 'var(--space-1)' }} />
                </div>
              </Card>
            ))}
          </div>
          {/* Two-column layout */}
          <div className="eod-report-columns">
            {/* Left: Payment Breakdown */}
            <Card shadow="sm" className="eod-report-section-card">
              <Skeleton width="8rem" height="1.25rem" />
              <div className="eod-report-payment-list" style={{ marginTop: 'var(--space-3)' }}>
                {Array.from({ length: 3 }).map((_, i) => (
                  <div key={i} className="eod-report-payment-row">
                    <div className="eod-report-payment-info">
                      <Skeleton width="5rem" height="0.875rem" />
                      <Skeleton width="4rem" height="0.75rem" />
                    </div>
                    <div className="eod-report-payment-bar-wrap">
                      <Skeleton width="100%" height="0.5rem" style={{ borderRadius: 'var(--radius-full)' }} />
                    </div>
                    <div className="eod-report-payment-amount">
                      <Skeleton width="4rem" height="0.875rem" />
                      <Skeleton width="2rem" height="0.75rem" />
                    </div>
                  </div>
                ))}
              </div>
            </Card>
            {/* Right: Hourly Sales */}
            <Card shadow="sm" className="eod-report-section-card">
              <Skeleton width="7rem" height="1.25rem" />
              <div className="eod-report-hourly-chart" style={{ marginTop: 'var(--space-3)' }}>
                {['60%', '40%', '80%', '30%', '70%', '50%', '90%', '45%'].map((w, i) => (
                  <div key={i} className="eod-report-hour-bar-row">
                    <Skeleton width="1.75rem" height="0.75rem" />
                    <div className="eod-report-hour-bar-track">
                      <Skeleton width={w} height="0.875rem" style={{ borderRadius: 'var(--radius-sm)' }} />
                    </div>
                    <Skeleton width="3rem" height="0.75rem" />
                  </div>
                ))}
              </div>
            </Card>
          </div>
          {/* Summary grid: 6 items */}
          <Card shadow="sm" className="eod-report-section-card">
            <Skeleton width="7rem" height="1.25rem" />
            <div className="eod-report-summary-grid" style={{ marginTop: 'var(--space-3)' }}>
              {Array.from({ length: 6 }).map((_, i) => (
                <div key={i} className="eod-report-summary-item">
                  <Skeleton width="4rem" height="0.75rem" />
                  <Skeleton width="3rem" height="1rem" />
                </div>
              ))}
            </div>
          </Card>
        </div>
  );
}

interface EodErrorCardProps {
  error: string;
  load: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EodErrorCard({ error, load }: EodErrorCardProps) {
  return (
        <Card shadow="sm">
          <div className="eod-report-error">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="24" height="24" aria-hidden="true">
              <circle cx="12" cy="12" r="10" />
              <line x1="12" y1="8" x2="12" y2="12" />
              <line x1="12" y1="16" x2="12.01" y2="16" />
            </svg>
            <p><Localized id="eod-error" vars={{ error }} /></p>
            <button type="button" className="eod-report-retry-btn" onClick={load}>
              <Localized id="eod-retry">Retry</Localized>
            </button>
          </div>
        </Card>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EodEmptyCard() {
  return (
        <Card shadow="sm">
          <div className="eod-report-empty">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="32" height="32" aria-hidden="true">
              <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
              <polyline points="14 2 14 8 20 8" />
              <line x1="12" y1="18" x2="12" y2="12" />
              <line x1="9" y1="15" x2="15" y2="15" />
            </svg>
            <Localized id="eod-empty-title">
              <p>No sales data available for today.</p>
            </Localized>
            <Localized id="eod-empty-sub">
              <p className="eod-report-empty-sub">Sales will appear here once transactions are completed.</p>
            </Localized>
          </div>
        </Card>
  );
}

interface EodReportBodyProps {
  report: EodReport;
  money: (minor: number) => string;
  hourlyGroups: ReturnType<typeof eodHourlyGroups>;
  l10n: EodL10n;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EodReportBody({ report, money, hourlyGroups, l10n }: EodReportBodyProps) {
  return (
        <>
          {/* ── KPI Cards ─────────────────────────────── */}
          <div className="eod-report-kpi-row">
            <Card shadow="sm" className="eod-report-kpi-card">
              <div className="eod-report-kpi">
                <Localized id="eod-kpi-revenue">
                  <span className="eod-report-kpi-label">Total Revenue</span>
                </Localized>
                <span className="eod-report-kpi-value eod-report-kpi-value--primary">
                  {money(report.total_revenue)}
                </span>
                <Localized id="eod-kpi-revenue-sub" vars={{ count: report.total_sales }}>
                  <span className="eod-report-kpi-sub">{report.total_sales} completed sales</span>
                </Localized>
              </div>
            </Card>
            <Card shadow="sm" className="eod-report-kpi-card">
              <div className="eod-report-kpi">
                <Localized id="eod-kpi-average">
                  <span className="eod-report-kpi-label">Average Sale</span>
                </Localized>
                <span className="eod-report-kpi-value">
                  {report.total_sales > 0
                    ? money(Math.round(report.total_revenue / report.total_sales))
                    : money(0)}
                </span>
                <Localized id="eod-kpi-average-sub">
                  <span className="eod-report-kpi-sub">per transaction</span>
                </Localized>
              </div>
            </Card>
            <Card shadow="sm" className="eod-report-kpi-card">
              <div className="eod-report-kpi">
                <Localized id="eod-kpi-voids">
                  <span className="eod-report-kpi-label">Voids</span>
                </Localized>
                <span className="eod-report-kpi-value eod-report-kpi-value--danger">
                  {report.void_count}
                </span>
                <Localized id="eod-kpi-voids-sub" vars={{ amount: money(report.void_total) }}>
                  <span className="eod-report-kpi-sub">{money(report.void_total)} voided</span>
                </Localized>
              </div>
            </Card>
            <Card shadow="sm" className="eod-report-kpi-card">
              <div className="eod-report-kpi">
                <Localized id="eod-kpi-discounts">
                  <span className="eod-report-kpi-label">Discounts Applied</span>
                </Localized>
                <span className="eod-report-kpi-value eod-report-kpi-value--warning">
                  {report.discount_count}
                </span>
                <span className="eod-report-kpi-sub">
                  {report.discount_count > 0
                    ? <Localized id="eod-kpi-discounts-sub" vars={{ count: report.discount_count }}>
                        <span>{report.discount_count} sales with discount</span>
                      </Localized>
                    : <Localized id="eod-kpi-discounts-none">
                        <span>No discounts applied</span>
                      </Localized>}
                </span>
              </div>
            </Card>
          </div>

          {/* ── Two-column layout ─────────────────────── */}
          <div className="eod-report-columns">
            {/* Left: Payment Breakdown */}
            <Card shadow="sm" className="eod-report-section-card">
              <Localized id="eod-payment-breakdown">
                <h2 className="eod-report-section-title">Payment Breakdown</h2>
              </Localized>
              {report.payment_breakdown.length === 0 ? (
                <Localized id="eod-payment-empty">
                  <p className="eod-report-no-data">No payment data</p>
                </Localized>
              ) : (
                <div className="eod-report-payment-list">
                  {report.payment_breakdown.map((pmt) => {
                    const pct = report.total_revenue > 0
                      ? Math.round((pmt.total / report.total_revenue) * 100)
                      : 0;
                    return (
                      <div key={pmt.method} className="eod-report-payment-row">
                        <div className="eod-report-payment-info">
                          <span className="eod-report-payment-method">
                            {formatPaymentMethodLabel(pmt.method, l10n)}
                          </span>
                          <Localized id="eod-payment-count" vars={{ count: pmt.count }}>
                            <span className="eod-report-payment-count">{pmt.count} transactions</span>
                          </Localized>
                        </div>
                        <div className="eod-report-payment-bar-wrap">
                          <div
                            className="eod-report-payment-bar"
                            style={{ width: `${pct}%` }}
                            role="progressbar"
                            aria-valuenow={pct}
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-label={l10n.getString('eod-payment-bar-aria', { method: pmt.method, pct })}
                          />
                        </div>
                        <div className="eod-report-payment-amount">
                          <span className="eod-report-payment-total">{money(pmt.total)}</span>
                          <span className="eod-report-payment-pct">{pct}%</span>
                        </div>
                      </div>
                    );
                  })}
                  {(report.receivable_collections_total ?? 0) > 0 && (
                    <div className="eod-report-payment-row eod-report-payment-row--receivable">
                      <div className="eod-report-payment-info">
                        <span className="eod-report-payment-method">
                          <Localized id="eod-payment-piutang-collections">
                            <span>Piutang Collections</span>
                          </Localized>
                        </span>
                        <Localized id="eod-payment-count" vars={{ count: report.receivable_collections_count ?? 0 }}>
                          <span className="eod-report-payment-count">{report.receivable_collections_count ?? 0} transactions</span>
                        </Localized>
                      </div>
                      <div className="eod-report-payment-amount">
                        <span className="eod-report-payment-total">{money(report.receivable_collections_total ?? 0)}</span>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </Card>

            {/* Right: Hourly Sales (bar chart) */}
            <Card shadow="sm" className="eod-report-section-card">
              <Localized id="eod-hourly-title">
                <h2 className="eod-report-section-title">Sales by Hour</h2>
              </Localized>
              {report.hourly_breakdown.length === 0 ? (
                <Localized id="eod-hourly-empty">
                  <p className="eod-report-no-data">No hourly data</p>
                </Localized>
              ) : (
                <div className="eod-report-hourly-chart" aria-label={l10n.getString('eod-hourly-chart-aria')}>
                  {hourlyGroups.map((group) => (
                    <div key={group.currency} data-testid="eod-hourly-group" data-currency={group.currency}>
                      {hourlyGroups.length > 1 && (
                        <p className="eod-report-hourly-currency">{group.currency}</p>
                      )}
                      {Array.from({ length: 24 }, (_, hour) => {
                    const h = group.rows.find((r) => r.hour === hour);
                    const barPct = h ? Math.round((h.total_minor / group.peak) * 100) : 0;
                    return (
                      <div key={hour} className="eod-report-hour-bar-row" aria-label={
                        h
                          ? l10n.getString('eod-hour-bar-aria-sales', {
                              hour: String(hour).padStart(2, '0'),
                              count: h.sale_count,
                              amount: money(h.total_minor),
                            })
                          : l10n.getString('eod-hour-bar-aria-none', { hour: String(hour).padStart(2, '0') })
                      }>
                        <span className="eod-report-hour-label">{String(hour).padStart(2, '0')}</span>
                        <div className="eod-report-hour-bar-track">
                          <div
                            className={`eod-report-hour-bar ${barPct > 0 ? 'eod-report-hour-bar--active' : ''}`}
                            style={{ width: `${Math.max(barPct, h ? 4 : 0)}%` }}
                          />
                        </div>
                        <span className="eod-report-hour-value">
                          {h ? money(h.total_minor) : ''}
                        </span>
                      </div>
                    );
                  })}
                    </div>
                  ))}
                </div>
              )}
            </Card>
          </div>

          {/* ── Summary table ─────────────────────────── */}
          {report.total_sales > 0 && (
            <Card shadow="sm" className="eod-report-section-card">
              <Localized id="eod-summary-title">
                <h2 className="eod-report-section-title">Today&apos;s Summary</h2>
              </Localized>
              <div className="eod-report-summary-grid">
                <div className="eod-report-summary-item">
                  <Localized id="eod-summary-completed">
                    <span className="eod-report-summary-label">Completed Sales</span>
                  </Localized>
                  <span className="eod-report-summary-value">{report.total_sales}</span>
                </div>
                <div className="eod-report-summary-item">
                  <Localized id="eod-summary-revenue">
                    <span className="eod-report-summary-label">Total Revenue</span>
                  </Localized>
                  <span className="eod-report-summary-value">{money(report.total_revenue)}</span>
                </div>
                <div className="eod-report-summary-item">
                  <Localized id="eod-summary-voided-sales">
                    <span className="eod-report-summary-label">Voided Sales</span>
                  </Localized>
                  <span className="eod-report-summary-value eod-report-summary-value--danger">{report.void_count}</span>
                </div>
                <div className="eod-report-summary-item">
                  <Localized id="eod-summary-voided-value">
                    <span className="eod-report-summary-label">Voided Value</span>
                  </Localized>
                  <span className="eod-report-summary-value eod-report-summary-value--danger">{money(report.void_total)}</span>
                </div>
                <div className="eod-report-summary-item">
                  <Localized id="eod-summary-discounts">
                    <span className="eod-report-summary-label">Sales with Discounts</span>
                  </Localized>
                  <span className="eod-report-summary-value">{report.discount_count}</span>
                </div>
                <div className="eod-report-summary-item">
                  <Localized id="eod-summary-payment-methods">
                    <span className="eod-report-summary-label">Payment Methods Used</span>
                  </Localized>
                  <span className="eod-report-summary-value">{report.payment_breakdown.length}</span>
                </div>
                {(report.receivable_collections_total ?? 0) > 0 && (
                  <div className="eod-report-summary-item">
                    <Localized id="eod-summary-piutang-collections">
                      <span className="eod-report-summary-label">Piutang Collections</span>
                    </Localized>
                    <span className="eod-report-summary-value">{money(report.receivable_collections_total ?? 0)}</span>
                  </div>
                )}
              </div>
            </Card>
          )}
        </>
  );
}

interface EodCloseShiftModalProps {
  showCloseModal: boolean;
  closingShift: boolean;
  setShowCloseModal: (show: boolean) => void;
  setCloseShiftError: (error: string | null) => void;
  l10n: EodL10n;
  closeShiftTarget: ShiftDto | null;
  closeShiftError: string | null;
  storeTz: string | null;
  numLocale: string;
  money: (minor: number) => string;
  currency: string;
  closingBalance: string;
  setClosingBalance: (balance: string) => void;
  shiftNotes: string;
  setShiftNotes: (notes: string) => void;
  handleConfirmCloseShift: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EodCloseShiftModal({
  showCloseModal,
  closingShift,
  setShowCloseModal,
  setCloseShiftError,
  l10n,
  closeShiftTarget,
  closeShiftError,
  storeTz,
  numLocale,
  money,
  currency,
  closingBalance,
  setClosingBalance,
  shiftNotes,
  setShiftNotes,
  handleConfirmCloseShift,
}: EodCloseShiftModalProps) {
  return (
      <Modal
        open={showCloseModal}
        onClose={() => {
          if (!closingShift) {
            setShowCloseModal(false);
            setCloseShiftError(null);
          }
        }}
        title={requiredLocalized(l10n, 'eod-close-modal-title')}
      >
        {closeShiftTarget && (
          <div>
            {closeShiftError && (
              <div className="eod-close-shift-error" role="alert">
                {closeShiftError}
              </div>
            )}

            <div className="eod-close-shift-info">
              <div className="eod-close-shift-info-row">
                <Localized id="pos-close-shift-opened">
                  <span>Opened</span>
                </Localized>
                <span>{formatStoreTimestamp(closeShiftTarget.openedAt, storeTz, numLocale)}</span>
              </div>
              <div className="eod-close-shift-info-row">
                <Localized id="pos-close-shift-opening-balance">
                  <span>Opening balance</span>
                </Localized>
                <span>{money(closeShiftTarget.openingBalanceMinor)}</span>
              </div>
            </div>

            <div className="eod-close-shift-field">
              <Localized id="eod-close-counted-label">
                <label htmlFor="eod-closing-balance" className="eod-close-shift-label">
                  Counted cash in drawer
                </label>
              </Localized>
              <Localized id="eod-close-counted-placeholder" attrs={{ placeholder: true }}>
                <input
                  id="eod-closing-balance"
                  type="number"
                  step="any"
                  min="0"
                  className="eod-close-shift-input"
                  placeholder={minorUnitExponent(currency) > 0 ? 'e.g. 150.00' : 'e.g. 150000'}
                  value={closingBalance}
                  onChange={(e) => setClosingBalance(e.target.value)}
                  disabled={closingShift}
                />
              </Localized>
            </div>

            <div className="eod-close-shift-field">
              <Localized id="eod-close-notes-label">
                <label htmlFor="eod-shift-notes" className="eod-close-shift-label">
                  Notes (optional)
                </label>
              </Localized>
              <Localized id="eod-close-notes-placeholder" attrs={{ placeholder: true }}>
                <textarea
                  id="eod-shift-notes"
                  rows={3}
                  className="eod-close-shift-textarea"
                  placeholder="Any notes about this shift…"
                  value={shiftNotes}
                  onChange={(e) => setShiftNotes(e.target.value)}
                  disabled={closingShift}
                />
              </Localized>
            </div>

            <div className="eod-close-shift-footer">
              <Button
                variant="secondary"
                onClick={() => {
                  setShowCloseModal(false);
                  setCloseShiftError(null);
                }}
                disabled={closingShift}
              >
                <Localized id="cancel">Cancel</Localized>
              </Button>
              <Button
                variant="danger"
                onClick={handleConfirmCloseShift}
                disabled={
                  closingShift ||
                  !closingBalance.trim() ||
                  parseBalanceInput(closingBalance, currency) === null ||
                  (parseBalanceInput(closingBalance, currency) ?? -1) < 0
                }
              >
                <Localized id={closingShift ? 'eod-close-closing' : 'eod-close-confirm'}>
                  <span>{closingShift ? 'Closing…' : 'Close Shift'}</span>
                </Localized>
              </Button>
            </div>
          </div>
        )}
      </Modal>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function eodNumLocale(l10n: EodL10n): string {
  return [...l10n.bundles][0]?.locales[0] ?? 'en-US';
}

/** End-of-day report screen — payment summary, cashier shift reconciliation, totals by method, and printable receipt. */
export default function EodReportScreen() {
  const { l10n } = useLocalization();
  const numLocale = eodNumLocale(l10n);
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // REP-03: the shift reconciliation below is compared against the STORE's
  // calendar day, because every figure in the report it sits under is bucketed
  // that way by the backend. See closedShiftsOnStoreDay.
  const storeTz = useStoreTimezone();
  const { addToast } = useToast();
  const [report, setReport] = useState<EodReport | null>(null);
  const [shifts, setShifts] = useState<ShiftDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [lastRefresh, setLastRefresh] = useState<Date>(new Date());
  const [printing, setPrinting] = useState(false);
  const [csvExporting, setCsvExporting] = useState(false);

  // Close active shift modal state
  const [showCloseModal, setShowCloseModal] = useState(false);
  const [closeShiftTarget, setCloseShiftTarget] = useState<ShiftDto | null>(null);
  const [closingBalance, setClosingBalance] = useState('');
  const [shiftNotes, setShiftNotes] = useState('');
  const [closingShift, setClosingShift] = useState(false);
  const [closeShiftError, setCloseShiftError] = useState<string | null>(null);

  const reportRef = useRef(report);
  const shiftsRef = useRef(shifts);

  // Keep refs in sync for the print callback to access latest values.
  reportRef.current = report;
  shiftsRef.current = shifts;

  const handlePrint = useCallback(async () => {
    const r = reportRef.current;
    if (!r) return;
    setPrinting(true);
    try {
      const body = buildEodPrintBody({
        r,
        shifts: shiftsRef.current,
        lastRefresh,
        storeTz,
        numLocale,
        l10n,
      });

      await printReceiptScoped(sessionToken, { body });
      addToast({
        message: requiredLocalized(l10n, 'eod-print-success'),
        type: 'success',
      });
    } catch (printErr) {
      // Was `catch {}` — "Printing error — silently handled". A print button that
      // prints nothing and says nothing is indistinguishable from one that worked,
      // and on the Android shell it failed every time (no driver is ever registered
      // there, so the command rejects with "no receipt printer registered").
      console.error('EOD report print failed', printErr);
      addToast({
        message: requiredLocalized(l10n, 'payment-toast-print-failed'),
        type: 'warning',
      });
    } finally {
      setPrinting(false);
    }
  }, [lastRefresh, sessionToken, l10n, addToast, storeTz, numLocale]);

  const exportCsv = useCallback(() => {
    const r = reportRef.current;
    if (!r) return;
    setCsvExporting(true);
    try {
      const csv = buildEodCsv({ r, shifts: shiftsRef.current, lastRefresh, storeTz, l10n });
      downloadCsv(csv, `end-of-day-${storeDayOf(lastRefresh, storeTz)}.csv`);
    } finally {
      setCsvExporting(false);
    }
  }, [lastRefresh, l10n, storeTz]);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [data, shiftData] = await Promise.all([
        // ADR #7, matching the listShiftsScoped call beside it. The unscoped
        // export_eod_report door was deleted with its wrapper (92240ba7e);
        // with no session the token is '' and the scoped call rejects into
        // the catch below, exactly like listShiftsScoped('') beside it.
        exportEodReportScoped(sessionToken),
        listShiftsScoped(sessionToken),
      ]);
      setReport(data);
      setShifts(shiftData);
      setLastRefresh(new Date());
    } catch (err) {
      setError(l10nErrorMessage(err, l10n, 'eod-error-fallback'));
    } finally {
      setLoading(false);
    }
  }, [l10n, sessionToken]);

  useEffect(() => { load(); }, [load]);

  const handleInitiateCloseShift = useCallback((shift: ShiftDto) => {
    setCloseShiftTarget(shift);
    setClosingBalance('');
    setShiftNotes('');
    setCloseShiftError(null);
    setShowCloseModal(true);
  }, []);

  // Re-entry guard. `closingShift` is React state and commits on the NEXT render, so the
  // second dispatch of a real double tap still enters this handler. `close_shift` refuses a
  // shift that is already closed under an IMMEDIATE transaction (db/shifts.rs:263-269,
  // "shift is already closed"), so the replay is REFUSED -- and the catch reports
  // `pos-close-shift-failed`, telling the cashier the close FAILED over a shift that closed.
  // Taken after the balance validation above, which returns before the `finally` that clears
  // it.
  const closeShiftPendingRef = useRef(false);

  const handleConfirmCloseShift = useCallback(async () => {
    if (!closeShiftTarget) return;
    const cur = report?.currency ?? 'USD';
    const balance = parseBalanceInput(closingBalance, cur);
    if (balance === null || balance < 0) {
      setCloseShiftError(requiredLocalized(l10n, 'shift-invalid-balance'));
      return;
    }
    if (closeShiftPendingRef.current) return;
    closeShiftPendingRef.current = true;
    setClosingShift(true);
    setCloseShiftError(null);
    try {
      await closeShiftScoped(
        sessionToken,
        closeShiftTarget.id,
        balance,
        shiftNotes.trim() || null,
      );
      setShowCloseModal(false);
      setCloseShiftTarget(null);
      addToast({
        message: requiredLocalized(l10n, 'eod-shift-closed-success'),
        type: 'success',
      });
      await load();
    } catch (err) {
      setCloseShiftError(l10nErrorMessage(err, l10n, 'pos-close-shift-failed'));
    } finally {
      closeShiftPendingRef.current = false;
      setClosingShift(false);
    }
  }, [closeShiftTarget, report?.currency, closingBalance, sessionToken, shiftNotes, l10n, addToast, load]);

  const currency = report?.currency ?? 'USD';
  const money = (minor: number) => formatMoney({ minor_units: minor, currency });

  // HOURLY-EXPORT-MIXED-CURRENCY-01: rows are per (hour, currency), so the bars
  // are drawn once per currency — one 24-hour strip each, formatted in its own
  // code. Summing them produced a bar that was true in neither denomination.
  const hourlyGroups = eodHourlyGroups(report?.hourly_breakdown ?? []);

  return (
    <div className="eod-report">
      <EodReportHeader
        lastRefresh={lastRefresh}
        storeTz={storeTz}
        numLocale={numLocale}
        load={load}
        loading={loading}
        handlePrint={handlePrint}
        printing={printing}
        hasReport={!!report}
        exportCsv={exportCsv}
        csvExporting={csvExporting}
        l10n={l10n}
      />

      {/* ── Shift Summary Section ────────────────── */}
      {!loading && !error && report && (
        <ShiftSummarySection
          shifts={shifts}
          currency={currency}
          storeTz={storeTz}
          onCloseShift={handleInitiateCloseShift}
        />
      )}

      {loading && !report ? (
        <EodLoadingSkeleton />
      ) : error ? (
        <EodErrorCard error={error} load={load} />
      ) : !report ? (
        <EodEmptyCard />
      ) : (
        <EodReportBody report={report} money={money} hourlyGroups={hourlyGroups} l10n={l10n} />
      )}

      {/* ── Close Shift Modal ─────────────────────── */}
      <EodCloseShiftModal
        showCloseModal={showCloseModal}
        closingShift={closingShift}
        setShowCloseModal={setShowCloseModal}
        setCloseShiftError={setCloseShiftError}
        l10n={l10n}
        closeShiftTarget={closeShiftTarget}
        closeShiftError={closeShiftError}
        storeTz={storeTz}
        numLocale={numLocale}
        money={money}
        currency={currency}
        closingBalance={closingBalance}
        setClosingBalance={setClosingBalance}
        shiftNotes={shiftNotes}
        setShiftNotes={setShiftNotes}
        handleConfirmCloseShift={handleConfirmCloseShift}
      />
    </div>
  );
}
