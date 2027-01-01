import { useState, useCallback, useEffect, useMemo, useRef, useContext } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { LocaleContext } from '@/i18n/locale-context';
import { openUpgradePricing as openUpgradePricingPage } from '@/utils/upgrade';
import {
  getSaleScoped,
  listSalesScoped,
  printSalesReceipt,
  listRefundsScoped,
  voidSaleScoped,
  stampFakturPajakScoped,
  createFakturPenggantiScoped,
  issueTaxInvoiceScoped,
  getSaleStatutoryNumberScoped,
  type SaleListItem,
  type SaleDetail,
  type RefundDto,
} from '@/api/sales';
import { listStaffScoped, type StaffMemberDto } from '@/api/staff';
import { getSaleLineMarginsScoped, type SaleLineMarginDto } from '@/api/reports';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { formatMoney } from '@/types/domain';
import { buildCsv } from '@/features/reports/csv';
import { buildReprintReceipt } from './payment/completedSale';
import { storeDayOf } from './eodReportRows';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Badge } from '@/components/Badge';
import { Skeleton } from '@/components/Skeleton';
import { useAuth } from '@/contexts/AuthContext';
import { useSwipe } from '@/hooks/useSwipe';
import { l10nErrorMessage, plainErrorMessage } from '@/utils/app-error';
import { settleRead, type SettledRead } from '@/utils/settle-read';
import { usePullToRefresh } from '@/hooks/usePullToRefresh';
import { useExitAnimation } from '@/hooks/useExitAnimation';
import { EmptyState, ErrorState, requiredLocalized } from '@/components';
import { useToast } from '@/components/Toast';
import Tooltip from '@/app/Tooltip';
import { NoSalesIcon, NotFoundIcon } from '@/components/EmptyStateIllustrations';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { formatStoreTimestamp } from './eodReportRows';
import { isoToday } from '@/features/analytics/analytics-data';
import RefundModal from './RefundModal';
import './SalesHistoryScreen.css';
import { isFullyRefunded } from './fullyRefunded';

const STATUS_OPTIONS = ['All', 'Completed', 'Pending', 'Voided'] as const;

type SalesSortKey = 'id' | 'createdAt' | 'total' | 'lineCount' | 'status' | 'paymentMethod';

/** Text search over sale ID, displayCode, payment method, faktur pajak and user_id. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function saleMatchesSearch(s: SaleListItem, q: string): boolean {
  return (
    s.id.toLowerCase().includes(q) ||
    (s.displayCode ?? '').toLowerCase().includes(q) ||
    (s.fakturPajak ?? '').toLowerCase().includes(q) ||
    (s.paymentMethod ?? '').toLowerCase().includes(q) ||
    (s.userId ?? '').toLowerCase().includes(q)
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function compareSales(a: SaleListItem, b: SaleListItem, sortKey: SalesSortKey, sortAsc: boolean): number {
  const dir = sortAsc ? 1 : -1;
  switch (sortKey) {
    case 'id':            return a.id.localeCompare(b.id) * dir;
    case 'createdAt':     return (new Date(a.createdAt).getTime() - new Date(b.createdAt).getTime()) * dir;
    case 'total':         return (a.total.minor_units - b.total.minor_units) * dir;
    case 'lineCount':     return (a.lineCount - b.lineCount) * dir;
    case 'status':        return a.status.localeCompare(b.status) * dir;
    case 'paymentMethod': return (a.paymentMethod ?? '').localeCompare(b.paymentMethod ?? '') * dir;
    default:              return 0;
  }
}

/**
 * R3: the ceiling on how many sale rows this screen fetches in one call.
 *
 * Deliberately a COUNT ceiling, NOT an `(offset, limit)` page window. Every
 * filter here — search, status, cashier, date range — and the column sort
 * run client-side over the fetched array: `filteredSales` derives from the
 * whole set, and only then does `paginatedSales` slice it. A server-side
 * offset would hand those filters a single page to work on, so searching for
 * a sale would only ever search the page the cashier is currently looking
 * at. The ceiling bounds the IPC payload and the renderer's copy — which is
 * what R3 asks for — without moving the filter/sort boundary.
 *
 * The tier's history window (`sales_history_days`, surfaced as
 * `salesHistoryCapped`) still caps by date underneath this.
 */
const SALES_FETCH_LIMIT = 500;

const PAGE_SIZE_OPTIONS = [10, 25, 50, 100] as const;

/** The four states `SaleStatus` serialises to -- see foundation/src/enums.rs:39-47.
 *  This screen compared against capitalised spellings ('Completed', 'Pending') while the
 *  wire value is lowercase, so nothing matched. Every sale therefore took the `default`
 *  branch: the badge fell to the neutral tone AND the label read "Completed" for sales that
 *  were pending or voided. The same mismatch silently disabled the `status === 'Completed'`
 *  guards that decide whether the refund action is offered at all.
 *
 *  `active` is listed too: SaleStatus has four members and this mapper had three, so even
 *  after fixing the case an in-progress sale had no label of its own. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function statusBadgeVariant(status: string): 'success' | 'warning' | 'danger' | 'info' {
  switch (status) {
    case 'completed': return 'success';
    case 'pending': return 'warning';
    case 'voided': return 'danger';
    default: return 'info';
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function statusFluentId(status: string): string {
  switch (status) {
    case 'completed': return 'sales-history-status-completed';
    case 'pending': return 'sales-history-status-pending';
    case 'voided': return 'sales-history-status-voided';
    case 'active': return 'sales-history-status-active';
    // An unrecognised status must NOT read as "Completed": this is a financial list, and a
    // sale the operator cannot identify is exactly the row they need to look at. The floor
    // falls back to an honest "Unknown status" the way TableManagementScreen does
    // (tables-status-unknown), rather than to the most reassuring of the four states.
    default: return 'sales-history-status-unknown';
  }
}

/** F2-7: whether the F2 audit stamp marks this sale's tax as estimated.
 *  The note is core-authored JSON (F2-5: client claim + core-verified
 *  delta); the badge keys off the `estimated` flag with minimal parsing —
 *  a non-JSON or absent note means NOT estimated, which is the honest
 *  default for legacy rows (NULL) whose tax was computed live. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function isTaxEstimated(note: string | null | undefined): boolean {
  if (!note) return false;
  try {
    return JSON.parse(note)?.estimated === true;
  } catch {
    return false;
  }
}

// ── Swipeable order row ──────────────────────────────────────────────

interface SwipeableOrderRowProps {
  sale: SaleListItem;
  /** `sales:void` — NOT the manager role; see `canVoidSale` on the screen. */
  canVoid: boolean;
  onView: (id: string) => void;
  onVoid: (sale: SaleListItem) => void;
  cashierName: string;
  storeTz: string | null;
  numLocale: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SwipeableOrderRow({
  sale,
  canVoid,
  onView,
  onVoid,
  cashierName,
  storeTz,
  numLocale,
}: SwipeableOrderRowProps) {
  const { l10n } = useLocalization();
  const [revealed, setRevealed] = useState(false);
  const swipe = useSwipe({
    onSwipeLeft: () => { if (canVoid) setRevealed(true); },
    onSwipeRight: () => setRevealed(false),
  });

  const handleRowClick = (e: React.MouseEvent<HTMLTableRowElement>) => {
    const target = e.target as HTMLElement;
    if (target.closest('button, a, input, select')) return;
    onView(sale.id);
  };

  const handleRowKeyDown = (e: React.KeyboardEvent<HTMLTableRowElement>) => {
    if (e.key === 'Enter' || e.key === ' ') {
      const target = e.target as HTMLElement;
      if (target.closest('button, a, input, select')) return;
      e.preventDefault();
      onView(sale.id);
    }
  };

  return (
    <tr
      className="sales-history-row-wrap"
      data-revealed={revealed ? 'true' : undefined}
      onClick={handleRowClick}
      onKeyDown={handleRowKeyDown}
      tabIndex={0}
      {...swipe}
    >
      <td className="sales-history-cell-receipt">
        <div className="sales-history-receipt-code">
          {sale.displayCode ?? `${sale.id.slice(0, 8)}\u2026`}
        </div>
        {sale.displayCode && (
          <div className="sales-history-cell-subid">
            ID: {sale.id.slice(0, 8)}&hellip;
          </div>
        )}
        {sale.fakturPajak && (
          // The native `title=` that used to sit on this span was a real a11y
          // defect, not just a lint hit: a browser tooltip is mouse-only, so the
          // NSFP it carried was unreachable by keyboard and invisible to screen
          // readers. The shared Tooltip + an explicit aria-label is what the rest
          // of the app uses for the same job (SettingsNavTree.tsx:625,
          // EmailReportSettings.tsx:853) and what the guard exists to enforce.
          <Tooltip content={`Faktur Pajak: ${sale.fakturPajak}`}>
            <span
              className="sales-history-faktur-badge"
              aria-label={`${l10n.getString('sales-history-efaktur')}: ${sale.fakturPajak}`}
            >
              <Badge variant="info" size="sm">{l10n.getString('sales-history-efaktur')}</Badge>
            </span>
          </Tooltip>
        )}
      </td>
      <td>{formatStoreTimestamp(sale.createdAt, storeTz, numLocale)}</td>
      <td className="sales-history-cell-total">{formatMoney(sale.total)}</td>
      <td>{sale.lineCount}</td>
      <td>
        <Badge variant={statusBadgeVariant(sale.status)}>
          <Localized id={statusFluentId(sale.status)}>
            <span>{sale.status}</span>
          </Localized>
        </Badge>
        {/* F2-7: the audit stamp is a DETAIL-level fact (the note rides the
            sale row, not the list projection), so the badge renders in the
            detail dialog only. */}
      </td>
      <td>{sale.paymentMethod ?? '\u2014'}</td>
      <td className="sales-history-cell-cashier">{cashierName}</td>
      <td className="sales-history-cell-actions">
        <div className="sales-history-cell-actions-inner">
          <Localized id="sales-history-action-view">
            <button
              type="button"
              className="sales-history-action-btn"
              onClick={() => onView(sale.id)}
              aria-label={`${l10n.getString('sales-history-view-aria', { id: sale.id })}`}
            >
              <span>View</span>
            </button>
          </Localized>
          {canVoid && revealed && (
            <Localized id="sales-history-action-void">
              <button
                type="button"
                className="sales-history-void-btn"
                onClick={() => {
                  onVoid(sale);
                  setRevealed(false);
                }}
                aria-label={l10n.getString('sales-history-void-aria', { id: sale.id })}
              >
                <span>Void</span>
              </button>
            </Localized>
          )}
        </div>
      </td>
    </tr>
  );
}

/** Sales history screen — filters by status, staff, and date range with swipable rows for manager void actions and detail drill-down. */
/**
 * C1.2: the Free tier's 3-month history window was applied — a blurred
 * teaser row at the bottom of the list with an upgrade CTA.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryCapTeaser({ onUpgrade }: { onUpgrade: () => void }) {
  const { l10n } = useLocalization();
  return (
    <div className="sales-history-cap-teaser" role="note">
      <div className="sales-history-cap-teaser-backdrop" aria-hidden="true" />
      <div className="sales-history-cap-teaser-content">
        <span>{l10n.getString('sales-history-cap-teaser')}</span>
        <Button variant="primary" size="sm" onClick={onUpgrade}>
          {l10n.getString('sales-history-cap-upgrade-cta')}
        </Button>
      </div>
    </div>
  );
}

export interface SalesHistoryScreenProps {
  /** Optional back button callback when hosted as an embedded sub-screen. */
  onBack?: () => void;
  /** Hide the screen's own <h1> when the host (e.g. the Store POS sub-view) already renders the page title in its header bar. */
  hideTitle?: boolean;
}


interface SalesHistoryPullIndicatorProps {
  pullState: ReturnType<typeof usePullToRefresh>['state'];
  pullDistance: number;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryPullIndicator({
  pullState,
  pullDistance,
}: SalesHistoryPullIndicatorProps) {
  return (
    <>
      {/* P7-3: Pull-to-refresh indicator */}
      {pullState !== 'idle' && (
        <div
          className="sales-history-pull-indicator"
          style={{
            transform: `translateY(${pullDistance}px)`,
            opacity: Math.min(1, pullDistance / 60),
          }}
        >
          {pullState === 'pulling' && (
            <Localized id="sales-history-pull-to-refresh">
              <span>Pull down to refresh</span>
            </Localized>
          )}
          {pullState === 'ready' && (
            <Localized id="sales-history-release-to-refresh">
              <span>Release to refresh</span>
            </Localized>
          )}
          {pullState === 'loading' && <span className="sales-history-refresh-spinner" />}
        </div>
      )}
    </>
  );
}

interface SalesHistoryHeaderProps {
  hideTitle: boolean | undefined;
  onBack: (() => void) | undefined;
  loading: boolean;
  filteredSales: SaleListItem[];
  pageSize: number;
  safePage: number;
  totalPages: number;
  csvExporting: boolean;
  handleExportCsv: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryHeader({
  hideTitle,
  onBack,
  loading,
  filteredSales,
  pageSize,
  safePage,
  totalPages,
  csvExporting,
  handleExportCsv,
}: SalesHistoryHeaderProps) {
  const { l10n } = useLocalization();
  return (
    <div className={`sales-history-header${hideTitle ? ' sales-history-header--toolbar' : ''}`}>
      <div className="sales-history-header-left">
        {onBack && (
          <button
            type="button"
            className="sales-history-back-btn"
            onClick={onBack}
            aria-label={requiredLocalized(l10n, 'back')}
            data-testid="sales-history-back-btn"
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
              <line x1="19" y1="12" x2="5" y2="12" />
              <polyline points="12 19 5 12 12 5" />
            </svg>
          </button>
        )}
        {!hideTitle && (
          <Localized id="sales-history-title">
            <h1 className="sales-history-title">Sales History</h1>
          </Localized>
        )}
        {!loading && (
          <span className="sales-history-count">
            <Localized id="sales-history-count" vars={{ count: filteredSales.length }}>
              <>{filteredSales.length} sale{filteredSales.length !== 1 ? 's' : ''}</>
            </Localized>
          </span>
        )}
        {!loading && filteredSales.length > pageSize && (
          <span className="sales-history-page-info">
            <Localized id="sales-history-page-info" vars={{ current: safePage, total: totalPages }}>
              <span>Page {safePage} of {totalPages}</span>
            </Localized>
          </span>
        )}
      </div>
      <div className="sales-history-header-actions">
        <Button
          variant="primary"
          size="sm"
          className="sales-history-export-btn"
          onClick={handleExportCsv}
          disabled={csvExporting}
          aria-label={l10n.getString('sales-history-export-csv')}
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
            <polyline points="7 10 12 15 17 10" />
            <line x1="12" y1="15" x2="12" y2="3" />
          </svg>
          {csvExporting ? (
            <Localized id="sales-history-exporting"><span>Exporting…</span></Localized>
          ) : (
            <Localized id="sales-history-export-csv"><span>Export CSV</span></Localized>
          )}
        </Button>
      </div>
    </div>
  );
}

interface SalesHistoryTruncatedNoteProps {
  loading: boolean;
  salesTruncated: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryTruncatedNote({
  loading,
  salesTruncated,
}: SalesHistoryTruncatedNoteProps) {
  return (
    <>
      {/* The FETCH ceiling — deliberately not folded into the tier teaser, which
          reports the date window instead. Both can be true at once, and only this one
          means "the list on screen is short". */}
      {!loading && salesTruncated && (
        <p className="sales-history-truncated" data-testid="sales-history-truncated" role="status">
          <Localized id="sales-history-truncated-note" vars={{ limit: SALES_FETCH_LIMIT }}>
            <span>
              Only the most recent {SALES_FETCH_LIMIT} sales are loaded. Older sales are not
              shown, so the filters and the CSV export cover these rows only.
            </span>
          </Localized>
        </p>
      )}
    </>
  );
}

interface SalesHistoryFilterBarProps {
  statusFilter: string;
  setStatusFilter: React.Dispatch<React.SetStateAction<string>>;
  dateFrom: string;
  setDateFrom: React.Dispatch<React.SetStateAction<string>>;
  dateTo: string;
  setDateTo: React.Dispatch<React.SetStateAction<string>>;
  cashierFilter: string;
  setCashierFilter: React.Dispatch<React.SetStateAction<string>>;
  staff: StaffMemberDto[];
  hasActiveFilters: boolean;
  handleClearFilters: () => void;
  searchQuery: string;
  setSearchQuery: React.Dispatch<React.SetStateAction<string>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryFilterBar({
  statusFilter,
  setStatusFilter,
  dateFrom,
  setDateFrom,
  dateTo,
  setDateTo,
  cashierFilter,
  setCashierFilter,
  staff,
  hasActiveFilters,
  handleClearFilters,
  searchQuery,
  setSearchQuery,
}: SalesHistoryFilterBarProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Filter bar ──────────────────────────────────────────── */}
      <Localized id="sales-history-filter-aria" attrs={{ 'aria-label': true }}>
        <div className="sales-history-filters" role="search" aria-label={l10n.getString('filter-sales-aria')}>
          {/* Status filter chips */}
          <Localized id="sales-history-status-label">
            <span className="sales-history-sr-only"><span>Status</span></span>
          </Localized>
          <Localized id="sales-history-status-filter-aria" attrs={{ 'aria-label': true }}>
            <div className="sales-history-filter-chips" role="radiogroup" aria-label={l10n.getString('filter-status-aria')}>
              {STATUS_OPTIONS.map((opt) => {
                const statusIds: Record<string, string> = {
                  'All': 'sales-history-status-all',
                  'Completed': 'sales-history-status-completed',
                  'Pending': 'sales-history-status-pending',
                  'Voided': 'sales-history-status-voided',
                };
                return (
                  <Localized id={statusIds[opt] ?? opt} key={opt}>
                    <button
                      type="button"
                      role="radio"
                      className={`sales-history-chip ${statusFilter === opt ? 'sales-history-chip--active' : ''}`}
                      onClick={() => setStatusFilter(opt)}
                      aria-checked={statusFilter === opt}
                    >
                      <span>{opt}</span>
                    </button>
                  </Localized>
                );
              })}
            </div>
          </Localized>

          {/* Cohesive date range pairing */}
          <div className="sales-history-date-range">
            <svg
              className="sales-history-date-icon"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              width="14"
              height="14"
              aria-hidden="true"
            >
              <rect x="3" y="4" width="18" height="18" rx="2" ry="2" />
              <line x1="16" y1="2" x2="16" y2="6" />
              <line x1="8" y1="2" x2="8" y2="6" />
              <line x1="3" y1="10" x2="21" y2="10" />
            </svg>
            <Localized id="sales-history-from-label">
              <label className="sales-history-sr-only" htmlFor="sh-date-from"><span>From</span></label>
            </Localized>
            <Localized id="sales-history-date-from-aria" attrs={{ 'aria-label': true }}>
              <input
                id="sh-date-from"
                type="date"
                className="sales-history-filter-date"
                value={dateFrom}
                onChange={(e) => setDateFrom(e.target.value)}
                aria-label={l10n.getString('from-date-aria')}
              />
            </Localized>
            <span className="sales-history-date-sep" aria-hidden="true">&ndash;</span>
            <Localized id="sales-history-to-label">
              <label className="sales-history-sr-only" htmlFor="sh-date-to"><span>To</span></label>
            </Localized>
            <Localized id="sales-history-date-to-aria" attrs={{ 'aria-label': true }}>
              <input
                id="sh-date-to"
                type="date"
                className="sales-history-filter-date"
                value={dateTo}
                onChange={(e) => setDateTo(e.target.value)}
                aria-label={l10n.getString('to-date-aria')}
              />
            </Localized>
          </div>

          {/* Cashier filter dropdown */}
          <div className="sales-history-select-wrap">
            <Localized id="sales-history-cashier-label">
              <label className="sales-history-sr-only" htmlFor="sh-cashier"><span>Cashier</span></label>
            </Localized>
            <Localized id="sales-history-cashier-aria" attrs={{ 'aria-label': true }}>
              <select
                id="sh-cashier"
                className="sales-history-filter-select"
                value={cashierFilter}
                onChange={(e) => setCashierFilter(e.target.value)}
                aria-label={l10n.getString('filter-cashier-aria')}
              >
                <Localized id="sales-history-cashier-all">
                  <option value=""><span>All Cashiers</span></option>
                </Localized>
                {staff.map((m) => (
                  <option key={m.id} value={m.id}>{m.display_name}</option>
                ))}
              </select>
            </Localized>
            <svg className="sales-history-select-chevron" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="14" height="14" aria-hidden="true">
              <polyline points="6 9 12 15 18 9" />
            </svg>
          </div>

          {/* Reset / Clear filters button */}
          {hasActiveFilters && (
            <button
              type="button"
              className="sales-history-clear-filters-btn"
              onClick={handleClearFilters}
              aria-label={requiredLocalized(l10n, 'sales-history-clear-filters')}
              data-testid="sales-history-clear-filters-btn"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="14" height="14" aria-hidden="true">
                <line x1="18" y1="6" x2="6" y2="18" />
                <line x1="6" y1="6" x2="18" y2="18" />
              </svg>
              <Localized id="sales-history-clear-filters">
                <span>Clear filters</span>
              </Localized>
            </button>
          )}

          {/* Search (moved to the right) */}
          <div className="sales-history-search-group">
            <Localized id="sales-history-search-label">
              <label className="sales-history-sr-only" htmlFor="sh-search"><span>Search</span></label>
            </Localized>
            <div className="sales-history-search-wrap">
              <svg
                className="sales-history-search-icon"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                width="15"
                height="15"
                aria-hidden="true"
              >
                <circle cx="11" cy="11" r="8" />
                <line x1="21" y1="21" x2="16.65" y2="16.65" />
              </svg>
              <Localized id="sales-history-search-placeholder" attrs={{ placeholder: true }}>
                <Localized id="sales-history-search-aria" attrs={{ 'aria-label': true }}>
                  <input
                    id="sh-search"
                    type="text"
                    className="sales-history-filter-input"
                    placeholder="Search sale ID, payment, cashier…"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    aria-label={l10n.getString('search-aria')}
                  />
                </Localized>
              </Localized>
              {searchQuery && (
                <button
                  type="button"
                  className="sales-history-search-clear-btn"
                  onClick={() => setSearchQuery('')}
                  aria-label={requiredLocalized(l10n, 'retail-search-clear-aria')}
                  data-testid="sales-history-search-clear-btn"
                >
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="13" height="13" aria-hidden="true">
                    <line x1="18" y1="6" x2="6" y2="18" />
                    <line x1="6" y1="6" x2="18" y2="18" />
                  </svg>
                </button>
              )}
            </div>
          </div>
        </div>
      </Localized>
    </>
  );
}

interface SalesHistoryStaffUnknownProps {
  staffUnknown: boolean;
  load: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryStaffUnknown({
  staffUnknown,
  load,
}: SalesHistoryStaffUnknownProps) {
  return (
    <>
      {/* ── The roster read that did not answer ────────────── */}
      {/* The Cashier filter and every cashier name on this screen are built from
           one list. A failed read emptied it silently, so the filter offered only
           'All Cashiers' -- a claim about the store's roster rather than about
           this screen's knowledge -- and the table fell back to truncated ids.
           list_staff_scoped requires STAFF_READ (crates/kasirmu-bridge/src/staff.rs:349),
           so a refused read is an expected outcome for a session that may still
           read sales history; it is not a malfunction to be papered over. */}
      {staffUnknown && (
        <div className="sales-history-staff-unknown" role="alert">
          <Localized id="sales-history-staff-unknown">
            <span>Cashier names could not be loaded</span>
          </Localized>
          <Button variant="secondary" size="sm" onClick={() => { void load(); }}>
            <Localized id="retry"><span>Retry</span></Localized>
          </Button>
        </div>
      )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryLoadingSkeleton() {
  return (
      <div className="sales-history-loading-skeleton" aria-hidden="true">
        <div className="sales-history-header">
          <Skeleton variant="block" width="10rem" height="1.75rem" />
          <Skeleton variant="block" width="7rem" height="2rem" />
        </div>
        <div className="sales-history-filters">
          <div>
            <Skeleton width="3rem" height="0.75rem" />
            <Skeleton variant="block" width="12.5rem" height="2.125rem" className="sales-history-skeleton-round" />
          </div>
          <div>
            <Skeleton width="3rem" height="0.75rem" />
            <div className="sales-history-skeleton-chips">
              {[0, 1, 2, 3].map((i) => (
                <Skeleton key={i} variant="block" width="4rem" height="1.75rem" className="sales-history-skeleton-pill" />
              ))}
            </div>
          </div>
          {[0, 1, 2].map((g) => (
            <div key={g}>
              <Skeleton width="2.5rem" height="0.75rem" />
              <Skeleton variant="block" width="7rem" height="2.125rem" className="sales-history-skeleton-round" />
            </div>
          ))}
        </div>
        <div className="sales-history-table-wrap">
          <table className="sales-history-table" aria-hidden="true">
            <thead>
              <tr>
                {['Receipt', 'Date', 'Total', 'Items', 'Status', 'Payment', 'Cashier', ''].map((_, i) => (
                  <th key={i}><Skeleton width="4rem" height="0.75rem" /></th>
                ))}
              </tr>
            </thead>
            <tbody>{Array.from({ length: 5 }, (_, r) => (
                <tr key={r}>
                  <td><Skeleton width="6rem" height="0.875rem" /></td>
                  <td><Skeleton width="7rem" height="0.875rem" /></td>
                  <td><Skeleton width="4rem" height="0.875rem" /></td>
                  <td><Skeleton width="2rem" height="0.875rem" /></td>
                  <td><Skeleton variant="block" width="4.5rem" height="1.125rem" className="sales-history-skeleton-pill" /></td>
                  <td><Skeleton width="4rem" height="0.875rem" /></td>
                  <td><Skeleton width="5rem" height="0.875rem" /></td>
                  <td className="sales-history-cell-actions">
                    <Skeleton variant="block" width="3rem" height="1.375rem" className="sales-history-skeleton-round" />
                  </td>
                </tr>
              ))}
</tbody>
          </table>
        </div>
      </div>
  );
}

interface SalesHistorySortHeaderCellProps {
  columnKey: SalesSortKey;
  labelId: string;
  fallback: string;
  sortKey: SalesSortKey;
  sortAsc: boolean;
  toggleSort: (key: SalesSortKey) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistorySortHeaderCell({
  columnKey,
  labelId,
  fallback,
  sortKey,
  sortAsc,
  toggleSort,
}: SalesHistorySortHeaderCellProps) {
  return (
    <th className="sales-history-th" aria-sort={sortKey === columnKey ? (sortAsc ? 'ascending' : 'descending') : 'none'}>
      <button type="button" className="sales-history-sort-btn" onClick={() => toggleSort(columnKey)}>
        <Localized id={labelId}><span>{fallback}</span></Localized>
        {sortKey === columnKey && <span className="sales-history-sort-arrow" aria-hidden="true">{sortAsc ? ' \u25B2' : ' \u25BC'}</span>}
      </button>
    </th>
  );
}

interface SalesHistoryTableSectionProps {
  loading: boolean;
  loadError: string | null;
  sales: SaleListItem[];
  filteredSales: SaleListItem[];
  salesHistoryCapped: boolean;
  openUpgradePricing: () => void;
  handleClearFilters: () => void;
  sortKey: SalesSortKey;
  sortAsc: boolean;
  toggleSort: (key: SalesSortKey) => void;
  paginatedSales: SaleListItem[];
  canVoidSale: boolean;
  openDetail: (id: string) => Promise<void>;
  handleOpenVoid: (sale: SaleListItem) => void;
  cashierName: (userId: string | null) => string;
  storeTz: string | null;
  numLocale: string;
  load: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryTableSection({
  loading,
  loadError,
  sales,
  filteredSales,
  salesHistoryCapped,
  openUpgradePricing,
  handleClearFilters,
  sortKey,
  sortAsc,
  toggleSort,
  paginatedSales,
  canVoidSale,
  openDetail,
  handleOpenVoid,
  cashierName,
  storeTz,
  numLocale,
  load,
}: SalesHistoryTableSectionProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Table ───────────────────────────────────────────────── */}
      {loading ? (
          <SalesHistoryLoadingSkeleton />
      ) : loadError && sales.length === 0 ? (
        <Card shadow="sm">
          <div className="sales-history-empty">
            <ErrorState
              title={loadError}
              headingLevel={2}
              onRetry={() => { load(); }}
              retryLabel={requiredLocalized(l10n, 'retry')}
            />
          </div>
        </Card>
      ) : filteredSales.length === 0 ? (
        <>
          <Card shadow="sm">
            <div className="sales-history-empty">
              {sales.length === 0 ? (
                <EmptyState
                  icon={<NoSalesIcon />}
                  headingLevel={2}
                  title={requiredLocalized(l10n, 'sales-history-empty')}
                />
              ) : (
                <EmptyState
                  icon={<NotFoundIcon />}
                  headingLevel={2}
                  title={requiredLocalized(l10n, 'sales-history-empty-filtered')}
                  action={{
                    label: requiredLocalized(l10n, 'sales-history-clear-filters'),
                    onClick: handleClearFilters,
                  }}
                />
              )}
            </div>
          </Card>
          {/* C1.2: history exists but everything fell outside the tier's
              window (Free = 3 months) — surface the upgrade teaser. */}
          {salesHistoryCapped && sales.length > 0 && (
            <SalesHistoryCapTeaser onUpgrade={openUpgradePricing} />
          )}
        </>
      ) : (
        <div className="sales-history-table-wrap">
          <Localized id="sales-history-table-aria" attrs={{ 'aria-label': true }}>
            <table className="sales-history-table" aria-label={l10n.getString('sales-history-aria')}>
            <thead>
              {/*
                ⚠️ Do NOT wrap these <th> cells in <Localized>, as the six sortable
                ones originally were: Fluent's Localized replaces an element child's
                CONTENT with the translation, so wrapping the <th> deleted the sort
                <button> inside it and column sorting was unreachable in the UI
                (the aria-sort attribute still moved, so nothing failed loudly).
                The label span is localized INSIDE the button instead — measured
                2026-12-26 while adding the sort cases.
              */}
              <tr>
                <SalesHistorySortHeaderCell
                  columnKey="id"
                  labelId="sales-history-col-receipt"
                  fallback="Receipt"
                  sortKey={sortKey}
                  sortAsc={sortAsc}
                  toggleSort={toggleSort}
                />
                <SalesHistorySortHeaderCell
                  columnKey="createdAt"
                  labelId="sales-history-col-date"
                  fallback="Date"
                  sortKey={sortKey}
                  sortAsc={sortAsc}
                  toggleSort={toggleSort}
                />
                <SalesHistorySortHeaderCell
                  columnKey="total"
                  labelId="sales-history-col-total"
                  fallback="Total"
                  sortKey={sortKey}
                  sortAsc={sortAsc}
                  toggleSort={toggleSort}
                />
                <SalesHistorySortHeaderCell
                  columnKey="lineCount"
                  labelId="sales-history-col-items"
                  fallback="Items"
                  sortKey={sortKey}
                  sortAsc={sortAsc}
                  toggleSort={toggleSort}
                />
                <SalesHistorySortHeaderCell
                  columnKey="status"
                  labelId="sales-history-col-status"
                  fallback="Status"
                  sortKey={sortKey}
                  sortAsc={sortAsc}
                  toggleSort={toggleSort}
                />
                <SalesHistorySortHeaderCell
                  columnKey="paymentMethod"
                  labelId="sales-history-col-payment"
                  fallback="Payment"
                  sortKey={sortKey}
                  sortAsc={sortAsc}
                  toggleSort={toggleSort}
                />
                <Localized id="sales-history-col-cashier">
                  <th><span>Cashier</span></th>
                </Localized>
                {/* The header cell must contain text a screen reader can see:
                    aria-label on an otherwise-empty <th> is reported by axe as
                    empty-table-header (measured live on the Store POS History
                    view, 1440x900). A visually hidden span labels the column
                    without opening a visible Actions column. */}
                <th>
                  <span className="sr-only">{l10n.getString('actions-aria')}</span>
                </th>
              </tr>
            </thead>
            <tbody>{paginatedSales.map((s) => (
                <SwipeableOrderRow
                  key={s.id}
                  sale={s}
                  canVoid={canVoidSale}
                  onView={openDetail}
                  onVoid={handleOpenVoid}
                  cashierName={cashierName(s.userId)}
                  storeTz={storeTz}
                  numLocale={numLocale}
                />
              ))}
  </tbody>
            </table>
          </Localized>
          {/* C1.2: the tier's history window truncated this list — blurred
              teaser row below the table with an upgrade CTA. */}
          {salesHistoryCapped && (
            <SalesHistoryCapTeaser onUpgrade={openUpgradePricing} />
          )}
        </div>
      )}
    </>
  );
}

interface SalesHistoryPaginationProps {
  loading: boolean;
  filteredSales: SaleListItem[];
  pageSize: number;
  safePage: number;
  totalPages: number;
  setPage: React.Dispatch<React.SetStateAction<number>>;
  setPageSize: React.Dispatch<React.SetStateAction<number>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryPagination({
  loading,
  filteredSales,
  pageSize,
  safePage,
  totalPages,
  setPage,
  setPageSize,
}: SalesHistoryPaginationProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Pagination controls ────────────────────────────── */}
      {!loading && filteredSales.length > pageSize && (
        <Localized id="sales-history-pagination-aria" attrs={{ 'aria-label': true }}>
        <nav className="sales-history-pagination" aria-label={l10n.getString('pagination-aria')}>
          <Localized id="sales-history-prev-aria" attrs={{ 'aria-label': true }}>
          <Localized id="sales-history-prev-page">
            <button
              type="button"
              className="sales-history-page-btn"
              disabled={safePage <= 1}
              onClick={() => setPage((p) => Math.max(1, p - 1))}
              aria-label={l10n.getString('previous-page-aria')}
            >
              <span>&larr; Prev</span>
            </button>
          </Localized>
          </Localized>
          <span className="sales-history-page-indicator">
            <Localized id="sales-history-page-info" vars={{ current: safePage, total: totalPages }}>
              <span>Page {safePage} of {totalPages}</span>
            </Localized>
          </span>
          <Localized id="sales-history-next-aria" attrs={{ 'aria-label': true }}>
          <Localized id="sales-history-next-page">
            <button
              type="button"
              className="sales-history-page-btn"
              disabled={safePage >= totalPages}
              onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
              aria-label={l10n.getString('next-page-aria')}
            >
              <span>Next &rarr;</span>
            </button>
          </Localized>
          </Localized>
          <span className="sales-history-page-size-group">
            <Localized id="sales-history-per-page-label">
              <label htmlFor="sh-page-size" className="sales-history-page-size-label"><span>Per page</span></label>
            </Localized>
            <Localized id="sales-history-per-page-aria" attrs={{ 'aria-label': true }}>
            <select
              id="sh-page-size"
              className="sales-history-page-size-select"
              value={pageSize}
              onChange={(e) => setPageSize(Number(e.target.value))}
              aria-label={l10n.getString('results-per-page-aria')}
            >
              {PAGE_SIZE_OPTIONS.map((size) => (
                <option key={size} value={size}>{size}</option>
              ))}
            </select>
            </Localized>
          </span>
        </nav>
        </Localized>
      )}
    </>
  );
}

interface SalesHistoryVoidModalProps {
  voidExit: ReturnType<typeof useExitAnimation>;
  voidTarget: SaleListItem | null;
  voidPanelRef: React.Ref<HTMLDivElement>;
  voidReason: string;
  setVoidReason: React.Dispatch<React.SetStateAction<string>>;
  voidError: string | null;
  voiding: boolean;
  handleConfirmVoid: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryVoidModal({
  voidExit,
  voidTarget,
  voidPanelRef,
  voidReason,
  setVoidReason,
  voidError,
  voiding,
  handleConfirmVoid,
}: SalesHistoryVoidModalProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Void Confirmation Modal ──────────────────────────── */}
      {voidExit.shouldRender && voidTarget && (
        <Localized id="sales-history-void-overlay-aria" attrs={{ 'aria-label': true }}>
        <div className={`sales-history-overlay${voidExit.exiting ? ' sales-history-overlay--exiting' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('void-order-aria')}>
          <div ref={voidPanelRef} className={`sales-history-modal sales-history-void-modal${voidExit.exiting ? ' sales-history-modal--exiting' : ''}`}>
            <div className="sales-history-modal-header">
              <Localized id="sales-history-void-title">
                <h2><span>Void Order</span></h2>
              </Localized>
              <Localized id="sales-history-void-close-aria" attrs={{ 'aria-label': true }}>
                <button
                  type="button"
                  className="sales-history-modal-close"
                  onClick={voidExit.requestClose}
                  aria-label={l10n.getString('close-void-aria')}
                >
                  &times;
                </button>
              </Localized>
            </div>
            <div className="sales-history-modal-body">
              <Localized id="sales-history-void-desc" vars={{ id: voidTarget.id.slice(0, 8), amount: formatMoney(voidTarget.total) }}>
                <p className="sales-history-void-desc">
                  <span>This will cancel order <strong>{voidTarget.id.slice(0, 8)}</strong>
                  {' '}for {formatMoney(voidTarget.total)} and restore inventory.
                  This action cannot be undone.</span>
                </p>
              </Localized>

              <div className="sales-history-void-field">
                <Localized id="sales-history-void-reason-label">
                  <label htmlFor="sh-void-reason" className="sales-history-void-label">
                    <span>Reason for void</span>
                  </label>
                </Localized>
                <Localized id="sales-history-void-reason-aria" attrs={{ 'aria-label': true }}>
                <Localized id="sales-history-void-reason-placeholder" attrs={{ placeholder: true }}>
                  <input
                    id="sh-void-reason"
                    type="text"
                    className="sales-history-void-input"
                    placeholder="e.g. Customer cancellation"
                    value={voidReason}
                    onChange={(e) => setVoidReason(e.target.value)}
                    aria-label={l10n.getString('void-reason-aria')}
                  />
                </Localized>
                </Localized>
              </div>

              {voidError && (
                <div className="sales-history-void-error" role="alert">
                  {voidError}
                </div>
              )}

              <div className="sales-history-modal-actions">
                <Localized id="sales-history-void-cancel">
                  <Button variant="ghost" onClick={voidExit.requestClose} disabled={voiding}>
                    <span>Cancel</span>
                  </Button>
                </Localized>
                <Localized id={voiding ? 'sales-history-void-progress' : 'sales-history-void-confirm'}>
                  <Button
                    variant="danger"
                    onClick={handleConfirmVoid}
                    loading={voiding}
                  >
                    <span>{voiding ? 'Voiding…' : 'Confirm Void'}</span>
                  </Button>
                </Localized>
              </div>
            </div>
          </div>
        </div>
        </Localized>
      )}
    </>
  );
}

interface SalesHistoryStampModalProps {
  stampExit: ReturnType<typeof useExitAnimation>;
  stampPanelRef: React.Ref<HTMLDivElement>;
  stampKodeTransaksi: string;
  setStampKodeTransaksi: React.Dispatch<React.SetStateAction<string>>;
  stampNsfp: string;
  setStampNsfp: React.Dispatch<React.SetStateAction<string>>;
  stampError: string | null;
  stamping: boolean;
  handleConfirmStamp: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryStampModal({
  stampExit,
  stampPanelRef,
  stampKodeTransaksi,
  setStampKodeTransaksi,
  stampNsfp,
  setStampNsfp,
  stampError,
  stamping,
  handleConfirmStamp,
}: SalesHistoryStampModalProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Stamp e-Faktur Modal (PER-11/PJ/2025) ──────────────────── */}
      {stampExit.shouldRender && (
        <div className={`sales-history-overlay${stampExit.exiting ? ' sales-history-overlay--exiting' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('sales-history-stamp-modal-aria')}>
          <div ref={stampPanelRef} className={`sales-history-modal sales-history-stamp-modal${stampExit.exiting ? ' sales-history-modal--exiting' : ''}`}>
            <div className="sales-history-modal-header">
              <h2>
                <Localized id="sales-history-stamp-title">
                  <span>Input e-Faktur NSFP (DJP Coretax)</span>
                </Localized>
              </h2>
              <button
                type="button"
                className="sales-history-modal-close"
                onClick={stampExit.requestClose}
                aria-label={l10n.getString('close')}
              >
                &times;
              </button>
            </div>
            <div className="sales-history-modal-body">
              <Localized id="sales-history-stamp-nsfp-desc">
                <p className="sales-history-stamp-desc">
                  Enter the 13-digit Tax Invoice Serial Number (NSFP) issued by DJP Coretax for this transaction.
                </p>
              </Localized>

              <div className="sales-history-stamp-field">
                <Localized id="sales-history-stamp-kode-label">
                  <label htmlFor="stamp-kode-transaksi" className="sales-history-stamp-label">
                    Transaction Code (PER-11/PJ/2025)
                  </label>
                </Localized>
                <select
                  id="stamp-kode-transaksi"
                  className="sales-history-stamp-select"
                  value={stampKodeTransaksi}
                  onChange={(e) => setStampKodeTransaksi(e.target.value)}
                >
                  <option value="01">01 - Penyerahan BKP/JKP kepada selain Pemungut PPN</option>
                  <option value="02">02 - Penyerahan BKP/JKP kepada Pemungut Bendaharawan Pemerintah</option>
                  <option value="03">03 - Penyerahan BKP/JKP kepada Pemungut selain Bendaharawan</option>
                  <option value="04">04 - Penyerahan BKP/JKP yang PPN-nya Dipungut dengan Besaran Tertentu</option>
                  <option value="05">05 - Penyerahan BKP/JKP Tertentu</option>
                  <option value="06">06 - Penyerahan Lainnya</option>
                  <option value="07">07 - Penyerahan BKP/JKP yang PPN-nya Tidak Dipungut</option>
                  <option value="08">08 - Penyerahan BKP/JKP yang Dibebaskan dari Pengenaan PPN</option>
                  <option value="09">09 - Penyerahan BKP berupa Aktiva (Pasal 16D UU PPN)</option>
                  <option value="10">10 - Penyerahan BKP/JKP dengan PPN Ditanggung Pemerintah (DTP)</option>
                </select>
              </div>

              <div className="sales-history-stamp-field">
                <label htmlFor="stamp-nsfp" className="sales-history-stamp-label">
                  13-Digit NSFP
                </label>
                <input
                  id="stamp-nsfp"
                  type="text"
                  maxLength={13}
                  placeholder={l10n.getString('sales-history-stamp-nsfp-placeholder')}
                  className="sales-history-stamp-input"
                  value={stampNsfp}
                  onChange={(e) => setStampNsfp(e.target.value.replace(/\D/g, ''))}
                />
                <div className="sales-history-stamp-preview">
                  {l10n.getString('sales-history-stamp-preview')}{' '}
                  <span className="sales-history-stamp-preview-code">{stampKodeTransaksi}00{stampNsfp.padEnd(13, '·')}</span>
                </div>
              </div>

              {stampError && (
                <div className="sales-history-void-error" role="alert">
                  {stampError}
                </div>
              )}

              <div className="sales-history-modal-actions">
                <Button variant="ghost" onClick={stampExit.requestClose} disabled={stamping}>
                  {l10n.getString('cancel')}
                </Button>
                <Button
                  variant="primary"
                  onClick={handleConfirmStamp}
                  loading={stamping}
                  disabled={stampNsfp.length !== 13}
                >
                  {l10n.getString('sales-history-stamp-confirm')}
                </Button>
              </div>
            </div>
          </div>
        </div>
      )}
    </>
  );
}

interface SalesDetailDiscountRowProps {
  detail: SaleDetail;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailDiscountRow({ detail }: SalesDetailDiscountRowProps) {
  const subtotalMinor = detail.subtotal?.minor_units ?? detail.total.minor_units;
  const taxMinor = detail.taxTotal?.minor_units ?? 0;
  const serviceChargeMinor = detail.serviceChargeMinor ?? 0;
  const tipMinor = detail.tipMinor ?? 0;
  const totalMinor = detail.total.minor_units;
  const calculatedDiscountMinor = Math.max(0, subtotalMinor + taxMinor + serviceChargeMinor + tipMinor - totalMinor);
  if (calculatedDiscountMinor > 0) {
    return (
      <div className="sales-history-detail-discount">
        <Localized id="sales-history-detail-discount">
          <strong><span>Discount:</span></strong>
        </Localized>
        {' '}
        {detail.discountLabel ? (
          <span className="sales-history-detail-discount-label">({detail.discountLabel}) </span>
        ) : detail.discountPercent ? (
          <span className="sales-history-detail-discount-label">({detail.discountPercent}%) </span>
        ) : null}
        -{formatMoney({ minor_units: calculatedDiscountMinor, currency: detail.total.currency })}
      </div>
    );
  }
  return null;
}

interface SalesDetailMetaProps {
  detail: SaleDetail;
  storeTz: string | null;
  numLocale: string;
  cashierName: (userId: string | null) => string;
  refunds: RefundDto[];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailMeta({
  detail,
  storeTz,
  numLocale,
  cashierName,
  refunds,
}: SalesDetailMetaProps) {
  return (
    <div className="sales-history-detail-meta">
      <div>
        <Localized id="sales-history-detail-receipt">
          <strong><span>Receipt:</span></strong>
        </Localized>
        {' '}{detail.displayCode ?? detail.id}
      </div>
      <div>
        <Localized id="sales-history-detail-id">
          <strong><span>ID:</span></strong>
        </Localized>
        {' '}{detail.id}
      </div>
      <div>
        <Localized id="sales-history-detail-date">
          <strong><span>Date:</span></strong>
        </Localized>
        {' '}{formatStoreTimestamp(detail.createdAt, storeTz, numLocale)}
      </div>
      <div>
        <Localized id="sales-history-detail-status">
          <strong><span>Status:</span></strong>
        </Localized>
        {' '}
        <Badge variant={statusBadgeVariant(detail.status)}>
          <Localized id={statusFluentId(detail.status)}>
            <span>{detail.status}</span>
          </Localized>
        </Badge>
      </div>
      <div>
        <Localized id="sales-history-detail-payment">
          <strong><span>Payment:</span></strong>
        </Localized>
        {' '}{detail.paymentMethod ?? '\u2014'}
      </div>
      <div>
        <Localized id="sales-history-detail-cashier">
          <strong><span>Cashier:</span></strong>
        </Localized>
        {' '}{cashierName(detail.userId)}
      </div>
      <div>
        <Localized id="sales-history-detail-subtotal">
          <strong><span>Subtotal:</span></strong>
        </Localized>
        {' '}{formatMoney(detail.subtotal ?? detail.total)}
      </div>
      {/* Financial breakdown: Discounts, Service Charge, Tips, Taxes */}
      <SalesDetailDiscountRow detail={detail} />
      {(detail.serviceChargeMinor ?? 0) > 0 && (
        <div className="sales-history-detail-service-charge">
          <Localized id="sales-history-detail-service-charge">
            <strong><span>Service Charge:</span></strong>
          </Localized>
          {' '}+{formatMoney({ minor_units: detail.serviceChargeMinor!, currency: detail.total.currency })}
        </div>
      )}
      {(detail.tipMinor ?? 0) > 0 && (
        <div className="sales-history-detail-tip">
          <Localized id="sales-history-detail-tip">
            <strong><span>Tip:</span></strong>
          </Localized>
          {' '}+{formatMoney({ minor_units: detail.tipMinor!, currency: detail.total.currency })}
        </div>
      )}
      {(detail.taxTotal?.minor_units ?? 0) > 0 && (
        <div>
          <Localized id="sales-history-detail-tax">
            <strong><span>Tax:</span></strong>
          </Localized>
          {' '}{detail.taxTotal ? formatMoney(detail.taxTotal) : '\u2014'}
          {isTaxEstimated(detail.taxEstimateNote) && (
            <span className="sales-history-badge-spacing">
              <Badge variant="warning">
                <Localized id="sales-history-tax-estimated-badge">
                  <span>Estimated</span>
                </Localized>
              </Badge>
            </span>
          )}
        </div>
      )}
      <div>
        <Localized id="sales-history-detail-total">
          <strong><span>Total:</span></strong>
        </Localized>
        {' '}{formatMoney(detail.total)}
        {/* Same as the Previous Refunds gate below: a failed read clears
            the list, so `refunds.length > 0` is already false. The flag is
            not repeated here. */}
        {refunds.length > 0 && (
          <span className="sales-history-badge-spacing">
            <Badge variant="warning">
              <Localized id="refund-status-refunded">
                <span>Refunded</span>
              </Localized>
            </Badge>
          </span>
        )}
      </div>
      {detail.tenderedMinor !== null && detail.tenderedMinor > 0 && (
        <>
          <div>
            <Localized id="sales-history-detail-tendered">
              <strong><span>Tendered:</span></strong>
            </Localized>
            {' '}{formatMoney({ minor_units: detail.tenderedMinor, currency: detail.total.currency })}
          </div>
          <div>
            <Localized id="sales-history-detail-change">
              <strong><span>Change:</span></strong>
            </Localized>
            {' '}{formatMoney({ minor_units: Math.max(0, detail.tenderedMinor - detail.total.minor_units), currency: detail.total.currency })}
          </div>
        </>
      )}
    </div>
  );
}

interface SalesDetailEfakturSectionProps {
  detail: SaleDetail;
  session: ReturnType<typeof useAuth>['session'];
  canCreatePengganti: boolean;
  penggantiLoading: boolean;
  handleCreatePengganti: () => Promise<void>;
  handleOpenStamp: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailEfakturSection({
  detail,
  session,
  canCreatePengganti,
  penggantiLoading,
  handleCreatePengganti,
  handleOpenStamp,
}: SalesDetailEfakturSectionProps) {
  return (
    <>
      {/* ── e-Faktur Section (DJP Coretax / PER-11/PJ/2025) ── */}
      <div className="sales-history-efaktur-section">
        <div className="sales-history-efaktur-header">
          <div>
            <div className="sales-history-efaktur-title">e-Faktur (DJP Coretax)</div>
            {detail.fakturPajak ? (
              <div className="sales-history-efaktur-content">
                <span className="sales-history-efaktur-code">{detail.fakturPajak.formatted}</span>
                <Badge variant="success">
                  {detail.fakturPajak.status === '00' ? 'Normal' : `Pengganti (${detail.fakturPajak.status})`}
                </Badge>
                <span className="sales-history-efaktur-meta">
                  <Localized
                    id="sales-history-efaktur-meta"
                    vars={{ nsfp: detail.fakturPajak.nsfp, kode: detail.fakturPajak.kodeTransaksi }}
                  >
                    <span>NSFP: {detail.fakturPajak.nsfp} | Kode: {detail.fakturPajak.kodeTransaksi}</span>
                  </Localized>
                </span>
              </div>
            ) : (
              <div className="sales-history-efaktur-empty">
                <Localized id="sales-history-efaktur-empty"><span>Belum ada e-Faktur (Unstamped)</span></Localized>
              </div>
            )}
          </div>
          {/* Only a settled sale can carry an e-Faktur: the NSFP is issued for a
              taxable supply, and the core refuses every other status
              (crates/kasirmu-core/src/db/faktur_pajak.rs). `detail.status` is the
              lowercase wire spelling — the same spelling mismatch that once left
              every badge on this screen's `default` branch (statusBadgeVariant
              above). A voided or open-bill sale still shows the section, it just
              offers no way to write a number onto one. */}
          {session && canCreatePengganti && detail.status === 'completed' && (
            <div className="sales-history-efaktur-actions">
              {detail.fakturPajak ? (
                <Button
                  variant="secondary"
                  onClick={handleCreatePengganti}
                  loading={penggantiLoading}
                >
                  <Localized id="sales-history-efaktur-create-pengganti"><span>Create Faktur Pengganti</span></Localized>
                </Button>
              ) : (
                <Button
                  variant="secondary"
                  onClick={handleOpenStamp}
                >
                  <Localized id="sales-history-efaktur-input-nsfp"><span>Input e-Faktur NSFP</span></Localized>
                </Button>
              )}
            </div>
          )}
        </div>
      </div>
    </>
  );
}

interface SalesDetailStatutorySectionProps {
  detail: SaleDetail;
  session: ReturnType<typeof useAuth>['session'];
  issuingInvoice: boolean;
  handleIssueTaxInvoice: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailStatutorySection({
  detail,
  session,
  issuingInvoice,
  handleIssueTaxInvoice,
}: SalesDetailStatutorySectionProps) {
  return (
    <>
      {/* ── Statutory Tax Invoice Section (Cross-border B2B Invoicing) ── */}
      <div className="sales-history-statutory-invoice-section">
        <div className="sales-history-statutory-invoice-header">
          <div>
            <div className="sales-history-statutory-invoice-title">
              <Localized id="sales-history-statutory-title"><span>Statutory Tax Invoice</span></Localized>
            </div>
            {detail.statutoryNumber ? (
              <div className="sales-history-statutory-invoice-content">
                <span className="sales-history-statutory-invoice-code">{detail.statutoryNumber}</span>
                <Badge variant="success">
                  <Localized id="sales-history-statutory-issued-badge"><span>Issued</span></Localized>
                </Badge>
              </div>
            ) : (
              <div className="sales-history-statutory-invoice-empty">
                <Localized id="sales-history-statutory-empty"><span>No statutory tax invoice issued</span></Localized>
              </div>
            )}
          </div>
          {session && detail.status === 'completed' && !detail.statutoryNumber && (
            <div className="sales-history-statutory-invoice-actions">
              <Button
                variant="secondary"
                onClick={handleIssueTaxInvoice}
                loading={issuingInvoice}
              >
                <Localized id="sales-history-statutory-issue"><span>Issue Tax Invoice</span></Localized>
              </Button>
            </div>
          )}
        </div>
      </div>
    </>
  );
}

interface SalesDetailLineModifiersProps {
  modifiersJson: SaleDetail['lines'][number]['modifiers_json'];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailLineModifiers({ modifiersJson }: SalesDetailLineModifiersProps) {
  if (!modifiersJson) return null;
  let mods: unknown;
  try {
    mods = JSON.parse(modifiersJson);
  } catch { /* ignore invalid json */ return null; }
  if (!Array.isArray(mods) || mods.length === 0) return null;
  return (
    <div className="sales-history-line-modifiers">
      {(mods as { name?: string; choice?: string }[]).map((m, idx) => (
        <span key={idx} className="sales-history-line-modifier-pill">
          {m.choice || m.name}
        </span>
      ))}
    </div>
  );
}

interface SalesDetailLineMarginCellsProps {
  line: SaleDetail['lines'][number];
  detail: SaleDetail;
  lineMargins: SaleLineMarginDto[];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailLineMarginCells({ line, detail, lineMargins }: SalesDetailLineMarginCellsProps) {
  const m = lineMargins.find((lm) => lm.sale_line_id === line.id);
  // The header declares THREE margin columns (Cost, Margin,
  // Margin %), so a line without a read must fill all three
  // cells. A single em-dash here shifted every following
  // column left on that row and made the table ragged.
  if (!m) {
    return (
      <>
        <td>{'\u2014'}</td>
        <td>{'\u2014'}</td>
        <td>{'\u2014'}</td>
      </>
    );
  }
  const lineCurrency = line.unit_price?.currency ?? detail.total?.currency ?? 'IDR';
  return (
    <>
      <td className="sales-history-cell-mono">{formatMoney({ minor_units: m.unit_cost_minor, currency: lineCurrency })}</td>
      <td className={`sales-history-cell-mono${m.margin_minor < 0 ? ' sales-history-cell-negative' : ''}`}>{formatMoney({ minor_units: m.margin_minor, currency: lineCurrency })}</td>
      <td className={`sales-history-cell-mono${(m.margin_percent ?? 0) < 0 ? ' sales-history-cell-negative' : ''}`}>{(m.margin_percent ?? 0).toFixed(1)}%</td>
    </>
  );
}

interface SalesDetailLineRowProps {
  line: SaleDetail['lines'][number];
  detail: SaleDetail;
  lineMargins: SaleLineMarginDto[];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailLineRow({
  line,
  detail,
  lineMargins,
}: SalesDetailLineRowProps) {
  return (
    <tr key={line.id}>
      <td className="sales-history-cell-mono">
        <div className="sales-history-line-name">
          {line.sku}
          {line.course && (
            <span className="sales-history-line-course">{line.course}</span>
          )}
        </div>
        <SalesDetailLineModifiers modifiersJson={line.modifiers_json} />
      </td>
      <td>{line.qty}</td>
      <td>{line.unit_price ? formatMoney(line.unit_price) : '\u2014'}</td>
      <td>{formatMoney({ minor_units: line.line_total?.minor_units ?? ((line.unit_price?.minor_units ?? 0) * (line.qty || 1)), currency: line.unit_price?.currency ?? detail.total?.currency ?? 'IDR' })}</td>
        {lineMargins.length > 0 && (
          <SalesDetailLineMarginCells line={line} detail={detail} lineMargins={lineMargins} />
        )}
      {/* The Tax header only exists when some line carries tax
          (see thead above); an unconditional cell painted a
          headerless em-dash column into every untaxed sale. */}
      {detail.lines.some((l) => l.tax_amount.minor_units > 0) && (
        <td>{formatMoney(line.tax_amount)}</td>
      )}
    </tr>
  );
}

interface SalesDetailLinesProps {
  detail: SaleDetail;
  lineMargins: SaleLineMarginDto[];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailLines({
  detail,
  lineMargins,
}: SalesDetailLinesProps) {
  const { l10n } = useLocalization();
  return (
    <>
      <Localized id="sales-history-lines-title">
        <h3><span>Line Items</span></h3>
      </Localized>
      <Localized id="sales-history-lines-aria" attrs={{ 'aria-label': true }}>
      <table className="sales-history-lines-table" aria-label={l10n.getString('sale-line-items-aria')}>
        <thead>
          <tr>
            <Localized id="sales-history-line-sku"><th><span>SKU</span></th></Localized>
            <Localized id="sales-history-line-qty"><th><span>Qty</span></th></Localized>
            <Localized id="sales-history-line-unit-price"><th><span>Unit Price</span></th></Localized>
            <Localized id="sales-history-line-total"><th><span>Total</span></th></Localized>
            {lineMargins.length > 0 && (
              <>
                <Localized id="sales-history-line-cost"><th><span>Cost</span></th></Localized>
                <Localized id="sales-history-line-margin"><th><span>Margin</span></th></Localized>
                <Localized id="sales-history-line-margin-pct"><th><span>Margin %</span></th></Localized>
              </>
            )}
            {detail.lines.some((l) => l.tax_amount.minor_units > 0) && (
              <Localized id="sales-history-line-tax"><th><span>Tax</span></th></Localized>
            )}
          </tr>
        </thead>
      <tbody>{detail.lines.map((line) => (
          <SalesDetailLineRow key={line.id} line={line} detail={detail} lineMargins={lineMargins} />
          ))}
  </tbody>
      </table>
      </Localized>
    </>
  );
}

interface SalesDetailRefundSectionsProps {
  detail: SaleDetail;
  marginsUnknown: boolean;
  loadMargins: (saleId: string) => Promise<void>;
  refundsUnknown: boolean;
  loadRefunds: (saleId: string) => Promise<void>;
  refunds: RefundDto[];
  storeTz: string | null;
  numLocale: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailRefundSections({
  detail,
  marginsUnknown,
  loadMargins,
  refundsUnknown,
  loadRefunds,
  refunds,
  storeTz,
  numLocale,
}: SalesDetailRefundSectionsProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Margin read did not answer ──────────────── */}
      {marginsUnknown && (
        /* The Cost / Margin / Margin % columns are gated on the LENGTH
           of this read, so a failed read removed three columns of a
           manager's profitability read and said nothing about it. The
           columns stay hidden -- a dash in a cost column is not a
           cheaper line -- and this is the only place the gap is named. */
        <div className="sales-history-margins-unknown" role="alert">
          <Localized id="margin-history-unknown">
            <span>Cost and margin for this sale could not be loaded</span>
          </Localized>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => detail && loadMargins(detail.id)}
          >
            <Localized id="retry"><span>Retry</span></Localized>
          </Button>
        </div>
      )}

      {/* ── Refund read did not answer ──────────────── */}
      {refundsUnknown && (
        /* An unanswered read is not "no refunds". Rendering it as the
           empty case would erase the evidence AND leave the Refund
           button below enabled against a sale whose refund total is
           unknown -- and `create_refund` bounds a refund by that
           cumulative total, so the attempt ends in a validation error
           the operator cannot predict from what is on screen. Reload
           is the only action that can change the answer. */
        <div className="sales-history-refunds-unknown" role="alert">
          <Localized id="refund-history-unknown">
            <span>Refunds for this sale could not be loaded</span>
          </Localized>
          <Button variant="secondary" size="sm" onClick={() => detail && loadRefunds(detail.id)}>
            <Localized id="retry"><span>Retry</span></Localized>
          </Button>
        </div>
      )}

      {/* ── Previous Refunds ──────────────────────── */}
      {/* No `!refundsUnknown` guard here, and deliberately: a failed read clears
          the list, so `refunds.length > 0` is already false. Adding the flag
          would be a dead condition -- mutations that removed it passed every
          test. The one gate that IS load-bearing is on the Refund button below,
          which is what the failed read would otherwise leave armed. */}
      {refunds.length > 0 && (
        <div className="sales-history-refunds">
          <Localized id="refund-previous-refunds">
            <h3><span>Previous Refunds</span></h3>
          </Localized>
          {refunds.map((rf) => (
            <div key={rf.id} className="sales-history-refund-item">
              <div className="sales-history-refund-meta">
                <span>{formatStoreTimestamp(rf.created_at, storeTz, numLocale)}</span>
                <span className="sales-history-refund-total">{formatMoney(rf.total)}</span>
              </div>
              <div className="sales-history-refund-reason">{rf.reason}</div>
              <Localized id="sales-history-refund-lines-aria" attrs={{ 'aria-label': true }}>
              <table className="sales-history-lines-table" aria-label={l10n.getString('refund-line-items-aria')}>
                <thead>
                  <tr>
                    <Localized id="refund-line-sku"><th><span>SKU</span></th></Localized>
                    <Localized id="refund-line-qty"><th><span>Qty</span></th></Localized>
                    <Localized id="refund-line-total"><th><span>Total</span></th></Localized>
                  </tr>
                </thead>
                <tbody>{rf.lines.map((rfl) => (
                    <tr key={rfl.id}>
                      <td>{rfl.sku}</td>
                      <td>{rfl.qty}</td>
                      <td>{formatMoney(rfl.line_total)}</td>
                    </tr>
                  ))}
  </tbody>
              </table>
              </Localized>
            </div>
          ))}
        </div>
      )
  }
    </>
  );
}

interface SalesDetailBodyProps {
  detail: SaleDetail;
  detailExit: ReturnType<typeof useExitAnimation>;
  storeTz: string | null;
  numLocale: string;
  cashierName: (userId: string | null) => string;
  refunds: RefundDto[];
  session: ReturnType<typeof useAuth>['session'];
  canCreatePengganti: boolean;
  penggantiLoading: boolean;
  handleCreatePengganti: () => Promise<void>;
  handleOpenStamp: () => void;
  issuingInvoice: boolean;
  handleIssueTaxInvoice: () => Promise<void>;
  lineMargins: SaleLineMarginDto[];
  marginsUnknown: boolean;
  loadMargins: (saleId: string) => Promise<void>;
  refundsUnknown: boolean;
  loadRefunds: (saleId: string) => Promise<void>;
  openRefund: () => void;
  handleReprint: () => Promise<void>;
  printing: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailBody({
  detail,
  detailExit,
  storeTz,
  numLocale,
  cashierName,
  refunds,
  session,
  canCreatePengganti,
  penggantiLoading,
  handleCreatePengganti,
  handleOpenStamp,
  issuingInvoice,
  handleIssueTaxInvoice,
  lineMargins,
  marginsUnknown,
  loadMargins,
  refundsUnknown,
  loadRefunds,
  openRefund,
  handleReprint,
  printing,
}: SalesDetailBodyProps) {
  return (
    <div className="sales-history-modal-body">
      <SalesDetailMeta
        detail={detail}
        storeTz={storeTz}
        numLocale={numLocale}
        cashierName={cashierName}
        refunds={refunds}
      />
      <SalesDetailEfakturSection
        detail={detail}
        session={session}
        canCreatePengganti={canCreatePengganti}
        penggantiLoading={penggantiLoading}
        handleCreatePengganti={handleCreatePengganti}
        handleOpenStamp={handleOpenStamp}
      />
      <SalesDetailStatutorySection
        detail={detail}
        session={session}
        issuingInvoice={issuingInvoice}
        handleIssueTaxInvoice={handleIssueTaxInvoice}
      />
      <SalesDetailLines detail={detail} lineMargins={lineMargins} />
      <SalesDetailRefundSections
        detail={detail}
        marginsUnknown={marginsUnknown}
        loadMargins={loadMargins}
        refundsUnknown={refundsUnknown}
        loadRefunds={loadRefunds}
        refunds={refunds}
        storeTz={storeTz}
        numLocale={numLocale}
      />
      <div className="sales-history-modal-actions">
        <Localized id="sales-history-detail-close">
          <Button variant="ghost" onClick={detailExit.requestClose}>Close</Button>
        </Localized>
        {/* Gated on the refund read having ANSWERED, not merely on the
            sale being completed: an unanswered read leaves the refunded
            total unknown, and offering the action is what turns a display
            gap into a wrong-reason refund rejection. */}
        {/* REFUND-ACTION-ALWAYS-OFFERED-01: a sale already refunded in
            full cannot be refunded again — the button only produced a
            server refusal. The Refunded badge above already says so. */}
        {detail.status === 'completed' && session && !refundsUnknown && !isFullyRefunded(detail.lines, refunds) && (
          <Localized id="refund-action-refund">
            <Button variant="secondary" onClick={openRefund}>Refund</Button>
          </Localized>
        )}
        <Localized id="sales-history-detail-print">
          <Button variant="secondary" onClick={handleReprint} loading={printing}>
            Reprint Receipt
          </Button>
        </Localized>
      </div>
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesDetailLoadingSkeleton() {
  return (
      <div className="sales-history-detail-skeleton" aria-hidden="true">
        <div className="sales-history-detail-meta">
          {Array.from({ length: 6 }, (_, i) => (
            <div key={i} className="sales-history-detail-skeleton-item">
              <Skeleton width="3rem" height="0.75rem" />
              <Skeleton width="70%" height="0.875rem" className="sales-history-detail-skeleton-val" />
            </div>
          ))}
        </div>
        <table className="sales-history-lines-table" aria-hidden="true">
          <thead>
            <tr>
              {['SKU', 'Name', 'Qty', 'Unit Price', 'Total'].map((_, i) => (
                <th key={i}><Skeleton width="3rem" height="0.75rem" /></th>
              ))}
            </tr>
          </thead>
          <tbody>{Array.from({ length: 4 }, (_, r) => (
              <tr key={r}>
                <td><Skeleton width="4rem" height="0.875rem" /></td>
                <td><Skeleton width="6rem" height="0.875rem" /></td>
                <td><Skeleton width="2rem" height="0.875rem" /></td>
                <td><Skeleton width="3rem" height="0.875rem" /></td>
                <td><Skeleton width="3rem" height="0.875rem" /></td>
              </tr>
            ))}
</tbody>
        </table>
      </div>
  );
}

interface SalesHistoryDetailModalProps {
  detailExit: ReturnType<typeof useExitAnimation>;
  detailLoading: boolean;
  detail: SaleDetail | null;
  detailPanelRef: React.Ref<HTMLDivElement>;
  storeTz: string | null;
  numLocale: string;
  cashierName: (userId: string | null) => string;
  refunds: RefundDto[];
  session: ReturnType<typeof useAuth>['session'];
  canCreatePengganti: boolean;
  penggantiLoading: boolean;
  handleCreatePengganti: () => Promise<void>;
  handleOpenStamp: () => void;
  issuingInvoice: boolean;
  handleIssueTaxInvoice: () => Promise<void>;
  lineMargins: SaleLineMarginDto[];
  marginsUnknown: boolean;
  loadMargins: (saleId: string) => Promise<void>;
  refundsUnknown: boolean;
  loadRefunds: (saleId: string) => Promise<void>;
  openRefund: () => void;
  handleReprint: () => Promise<void>;
  printing: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SalesHistoryDetailModal({
  detailExit,
  detailLoading,
  detail,
  detailPanelRef,
  storeTz,
  numLocale,
  cashierName,
  refunds,
  session,
  canCreatePengganti,
  penggantiLoading,
  handleCreatePengganti,
  handleOpenStamp,
  issuingInvoice,
  handleIssueTaxInvoice,
  lineMargins,
  marginsUnknown,
  loadMargins,
  refundsUnknown,
  loadRefunds,
  openRefund,
  handleReprint,
  printing,
}: SalesHistoryDetailModalProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Detail modal ────────────────────────────────────────── */}
      {/* The loading OR the open flag can carry this panel, not only the open flag.
          A cold open sets `detailLoading` at once but cannot set `detail` until the
          sale read answers, so gating on `detail` alone left the whole modal — header,
          skeleton and all — unmounted for the length of that read: the operator tapped
          a sale and nothing happened, with no difference between a slow answer and a
          dead control. The skeleton exists for exactly that window; it was unreachable
          until this gate let the panel open on the loading flag alone. */}
      {(detailExit.shouldRender || detailLoading) && (
        <Localized id="sales-history-detail-overlay-aria" attrs={{ 'aria-label': true }}>
        <div className={`sales-history-overlay${detailExit.exiting ? ' sales-history-overlay--exiting' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('sale-detail-aria')}>
          <div ref={detailPanelRef} className={`sales-history-modal${detailExit.exiting ? ' sales-history-modal--exiting' : ''}`}>
            <div className="sales-history-modal-header">
              <Localized id="sales-history-detail-title">
                <h2>Sale Detail</h2>
              </Localized>
              <Localized id="sales-history-detail-close-aria" attrs={{ 'aria-label': true }}>
              <Localized id="sales-history-detail-close">
                <button
                  type="button"
                  className="sales-history-modal-close"
                  onClick={detailExit.requestClose}
                  aria-label={l10n.getString('close-aria')}
                >
                  &times;
                </button>
              </Localized>
              </Localized>
              </div>
              {detailLoading ? (
                <SalesDetailLoadingSkeleton />
              ) : detail && (
                <SalesDetailBody
                  detail={detail}
                  detailExit={detailExit}
                  storeTz={storeTz}
                  numLocale={numLocale}
                  cashierName={cashierName}
                  refunds={refunds}
                  session={session}
                  canCreatePengganti={canCreatePengganti}
                  penggantiLoading={penggantiLoading}
                  handleCreatePengganti={handleCreatePengganti}
                  handleOpenStamp={handleOpenStamp}
                  issuingInvoice={issuingInvoice}
                  handleIssueTaxInvoice={handleIssueTaxInvoice}
                  lineMargins={lineMargins}
                  marginsUnknown={marginsUnknown}
                  loadMargins={loadMargins}
                  refundsUnknown={refundsUnknown}
                  loadRefunds={loadRefunds}
                  openRefund={openRefund}
                  handleReprint={handleReprint}
                  printing={printing}
                />
            )}
          </div>
        </div>
        </Localized>
      )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export default function SalesHistoryScreen({ onBack, hideTitle }: SalesHistoryScreenProps = {}) {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  // C1.2 upgrade link needs the active locale for the pricing URL; tests
  // render without LocaleContext, so default to English there.
  const locale = useContext(LocaleContext)?.locale ?? 'en';
  const [sales, setSales] = useState<SaleListItem[]>([]);
  /** C1.2: the backend capped this list to the tier's history window. */
  const [salesHistoryCapped, setSalesHistoryCapped] = useState(false);
  /**
   * TRUE when the read may have been cut off at `SALES_FETCH_LIMIT`.
   *
   * The bridge answers the NEWEST `limit` rows inside the tier window
   * (crates/kasirmu-core/src/db/sales_crud.rs:466-488 — `ORDER BY created_at DESC, id DESC
   * LIMIT n`), and this screen filters, sorts, paginates and EXPORTS that one array, so an
   * over-ceiling store gets a count, a filter result and a CSV that all describe a truncated
   * set while reading as complete. `salesHistoryCapped` cannot stand in for it: that flag
   * reports the tier's DATE window, which is why the teaser above stays silent here.
   *
   * `>=` rather than `>` because a full page cannot be told apart from a truncated one
   * without one extra row, and the honest direction is to say so when the ceiling was
   * reached at all.
   */
  const salesTruncated = sales.length >= SALES_FETCH_LIMIT;
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [staff, setStaff] = useState<StaffMemberDto[]>([]);
  // `[]` answers two questions here: 'this store has no other cashiers' and
  // 'we could not ask'. The second is an EXPECTED outcome, not an exceptional
  // one: list_staff_scoped requires permissions::STAFF_READ
  // (crates/kasirmu-bridge/src/staff.rs:349), so a cashier-role session that may
  // legitimately read sales history is refused this list. A silent `[]` leaves the
  // Cashier filter offering only 'All Cashiers' -- a roster claim -- and degrades
  // every cashier name in the table AND in the CSV export (cashierName falls back
  // to userId.slice(0, 8)) to a truncated id, with nothing on screen to say so.
  const [staffUnknown, setStaffUnknown] = useState(false);
  const [detail, setDetail] = useState<SaleDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  // Generation of the current detail open. Closing during the first
  // read bumps it, so the late answer cannot reopen a drawer the
  // operator already dismissed.
  const detailGenRef = useRef(0);
  /**
   * The open sale's PRIMARY read did not answer.
   *
   * The modal cannot render without a sale (the `detailExit.shouldRender && detail` guard), so
   * this flag is what keeps a failed open distinguishable from one that is still loading or
   * that the cashier never triggered. Without it a rejected getSaleScoped was an empty catch
   * and a tap that drew nothing at all.
   */
  const [detailLoadFailed, setDetailLoadFailed] = useState(false);
  const [printing, setPrinting] = useState(false);
  const [refundSaleId, setRefundSaleId] = useState<string | null>(null);
  const [refunds, setRefunds] = useState<RefundDto[]>([]);
  // `[]` answers two questions here: 'this sale was never refunded' and 'we
  // could not ask'. Those are not the same claim, and the difference is money:
  // the Refund button is offered off the back of this list, and
  // `create_refund` bounds a refund by the CUMULATIVE total already refunded
  // (crates/kasirmu-core/src/db/refunds.rs:366-385), so a cashier acting on a
  // failed read tries a refund the database will refuse for a reason the screen
  // has hidden. `refundsUnknown` keeps the three states apart.
  const [refundsUnknown, setRefundsUnknown] = useState(false);
  // A `_refundsLoading` flag lived here, set true/false around the read and never
  // READ by anything. `refundsUnknown` below carries the state that matters (the
  // three-way ok/empty/failed split), so the flag only bought two re-renders per
  // refunds load. Removed 2026-10-09; `refundsUnknown` is unchanged.
  const { session, isManager, hasPermission } = useAuth();

  // The pengganti action is NOT manager-only. `create_faktur_pengganti_scoped`
  // requires `sales:process` (the `require_session_permission(…, permissions::SALES_PROCESS)`
  // call in kasirmu-bridge/src/history.rs) — the permission the
  // STAFF preset holds and its description says it exists for ("Checkout-operations
  // role — processes sales… No management access", the STAFF preset in
  // platform/core/src/rbac_presets.rs). Gating it
  // on `isManager` hid a working action from exactly the people allowed to use it.
  //
  // The VOID action above is the opposite case and keeps `isManager`: voiding requires
  // `sales:void` (void.rs:56), which Staff does not hold — but even there the role is
  // only an approximation, so it is expressed as the permission with the role as the
  // no-grant-list fallback, matching `RestaurantSidebar` and the price override.
  const canVoidSale = hasPermission('sales:void', isManager);
  const canCreatePengganti = hasPermission('sales:process', isManager);
  const { sessionToken } = useWorkspace();
  // The store's REP-03 calendar for the export's filename — see the day it names below.
  const storeTz = useStoreTimezone(sessionToken);
  // Instant formatting follows the active Fluent locale AND the store's zone: a bare
  // toLocaleString() read the DEVICE zone, so the same sale printed a different wall
  // clock on every machine that exported it (r95).
  const numLocale = [...l10n.bundles][0]?.locales?.[0] ?? 'en-US';
  // ── Per-line cost / margin (HPP) for the open sale detail ──
  const [lineMargins, setLineMargins] = useState<SaleLineMarginDto[]>([]);
  // The same three-way split `refundsUnknown` makes above, and the same reason it
  // matters more here. `[]` answers 'this sale has no line costs' and 'we could
  // not ask', and the Cost / Margin / Margin % columns are gated on the LENGTH
  // of this list, so a failed read removes three columns of a manager's
  // profitability read without a word. Nothing downstream treats a missing
  // margin as zero -- the report layer prefers the per-line snapshot and falls
  // back to the product's CURRENT cost, and then to 0
  // (crates/kasirmu-reporting/src/margin.rs:93, `COALESCE(sl.cost_minor, p.cost_minor, 0)`),
  // so a genuinely-unknown cost is itself a number that reads as a real one.
  const [marginsUnknown, setMarginsUnknown] = useState(false);
  // ── e-Faktur state (DJP Coretax) ───────────────────────────────────
  const [showStampModal, setShowStampModal] = useState(false);
  const [stampNsfp, setStampNsfp] = useState('');
  const [stampKodeTransaksi, setStampKodeTransaksi] = useState('01');
  const [stamping, setStamping] = useState(false);
  /** Synchronous mirror of `stamping` — see the re-entry guard in `handleConfirmStamp`. */
  const stampingRef = useRef(false);
  const [stampError, setStampError] = useState<string | null>(null);
  const [penggantiLoading, setPenggantiLoading] = useState(false);

  // P2-4: Sale detail cache — avoids re-fetching the same sale on modal re-open.
  // Invalidated when a sale is voided or refunded (status-changing events).
  const detailCacheRef = useRef<Map<string, SaleDetail>>(new Map());

  // ── Evict detail cache on Android OS memory trim callbacks (Phase 2 audit) ─
  useEffect(() => {
    const handleMemoryTrim = () => {
      detailCacheRef.current.clear();
    };
    window.addEventListener('kasirmu:trimMemory', handleMemoryTrim);
    window.addEventListener('kasirmu:lowMemory', handleMemoryTrim);
    return () => {
      window.removeEventListener('kasirmu:trimMemory', handleMemoryTrim);
      window.removeEventListener('kasirmu:lowMemory', handleMemoryTrim);
    };
  }, []);

  const invalidateCache = useCallback((saleId: string) => {
    detailCacheRef.current.delete(saleId);
  }, []);

  // ── Filters ────────────────────────────────────────────────────
  const [searchQuery, setSearchQuery] = useState('');

  // ── Sorting ─────────────────────────────────────────────────────
  type SortKey = SalesSortKey;
  const [sortKey, setSortKey] = useState<SortKey>('createdAt');
  const [sortAsc, setSortAsc] = useState(false);

  const toggleSort = useCallback((key: SortKey) => {
    setSortKey((prev) => {
      if (prev === key) {
        setSortAsc((a) => !a);
        return prev;
      }
      setSortAsc(key === 'createdAt' ? false : true);
      return key;
    });
  }, []);
  const [statusFilter, setStatusFilter] = useState<string>('All');
  const [dateFrom, setDateFrom] = useState('');
  const [dateTo, setDateTo] = useState('');
  const [cashierFilter, setCashierFilter] = useState('');

  const hasActiveFilters = searchQuery !== '' || statusFilter !== 'All' || dateFrom !== '' || dateTo !== '' || cashierFilter !== '';

  const handleClearFilters = useCallback(() => {
    setSearchQuery('');
    setStatusFilter('All');
    setDateFrom('');
    setDateTo('');
    setCashierFilter('');
  }, []);

  // ── Pagination ────────────────────────────────────────────────────
  const [pageSize, setPageSize] = useState(25);
  const [page, setPage] = useState(1);

  // Reset to page 1 when filters or page size change.
  useEffect(() => { setPage(1); }, [searchQuery, statusFilter, dateFrom, dateTo, cashierFilter, pageSize]);

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      // The staff list is settled separately from the sales list on purpose.
      // `Promise.all` would let one refused read discard the other arm, and the
      // outer catch below stands the WHOLE screen down -- reporting a missing
      // roster by hiding sales that loaded perfectly well.
      //
      // ADR #7, matching the listStaffScoped call immediately below -- which already had the
      // conditional. Reading the ambient list here meant the cashier's own sales history could
      // come from a different store than the staff list rendered beside it.
      // R3: bounded. `SALES_FETCH_LIMIT` is a count ceiling rather than a
      // page window — see the constant for why an offset would break the
      // filters above. No session token rejects into the catch below:
      // the unscoped list_sales door was deleted with its wrapper
      // (92240ba7e), so there is no session-free read to fall back to.
      const response = await (sessionToken
        ? listSalesScoped(sessionToken, SALES_FETCH_LIMIT)
        : Promise.reject(new Error('sales read unavailable: no session token')));
      const staffRead = await (sessionToken
        ? settleRead('staff', listStaffScoped(sessionToken))
        : Promise.resolve({ ok: true, value: [] } as const satisfies SettledRead<StaffMemberDto[]>));
    setSales(response.sales);
    setSalesHistoryCapped(response.salesHistoryCapped);
    setStaff(staffRead.ok ? staffRead.value : []);
    setStaffUnknown(!staffRead.ok);
    } catch {
      // LOAD-02: an initial load failure must not look like an empty
      // database — surface the error and offer Retry instead.
      setLoadError(requiredLocalized(l10n, 'sales-history-error-load'));
    } finally {
      setLoading(false);
    }
  }, [sessionToken, l10n]);

  // P7-3: Pull-to-refresh gesture
  const { containerProps: pullRefreshProps, state: pullState, pullDistance } = usePullToRefresh({
    onRefresh: load,
  });

  useEffect(() => { load(); }, [load]);

  /** C1.2: open the website pricing page so the owner can upgrade the plan. */
  const openUpgradePricing = useCallback(() => {
    openUpgradePricingPage(locale, 'plus');
  }, [locale]);

  // ── Void state ──────────────────────────────────────────────────────
  const [voidTarget, setVoidTarget] = useState<SaleListItem | null>(null);
  const [voidReason, setVoidReason] = useState('');
  const [voiding, setVoiding] = useState(false);
  const [voidError, setVoidError] = useState<string | null>(null);

  const handleOpenVoid = useCallback((sale: SaleListItem) => {
    setVoidTarget(sale);
    setVoidReason('');
    setVoidError(null);
  }, []);

  const handleCloseVoid = useCallback(() => {
    setVoidTarget(null);
    setVoidReason('');
    setVoidError(null);
  }, []);

  const voidExit = useExitAnimation(!!voidTarget, handleCloseVoid);

  // Re-entry guard, the same one VoidOrdersScreen carries. `voiding` is React state and
  // commits on the NEXT render, so the second dispatch of a real double tap still enters
  // this handler. `void_sale` compare-and-sets on `status = 'active'`
  // (sales_lifecycle.rs:903-914), so the replay is REFUSED and the catch reports
  // `sales-history-void-error`: "failed to void" over a sale that was voided.
  const voidPendingRef = useRef(false);

  const handleConfirmVoid = useCallback(async () => {
    if (!voidTarget) return;
    if (voidPendingRef.current) return;
    voidPendingRef.current = true;
    setVoiding(true);
    setVoidError(null);
    try {
      await voidSaleScoped(sessionToken!, voidTarget.id, voidReason || l10n.getString('sales-history-void-default-reason'));
      invalidateCache(voidTarget.id);
      setVoidTarget(null);
      setVoidReason('');
      load();
    } catch (err) {
      setVoidError(l10nErrorMessage(err, l10n, 'sales-history-void-error'));
    } finally {
      voidPendingRef.current = false;
      setVoiding(false);
    }
  // sessionToken is read in this body and was missing from the deps. `session` was in
  // the array but is never read here -- eslint only reported the missing token, because
  // the rule surfaces one problem per hook, so the unnecessary dep was latent behind it.
  // `session` comes from `useAuth()` in the component body (staff identity) and is a
  // different value from `useWorkspace()`’s sessionToken, destructured there too;
  // listing one never covered the other. A void is an
  // audit-trail event: a stale token either fails the permission check outright or, if the old
  // session were still live, attributes the void to the previous cashier.
  }, [voidTarget, voidReason, load, l10n, invalidateCache, sessionToken]);

  // ── Client-side filtering + sorting ────────────────────────────
  const filteredSales = useMemo(() => {
    const filtered = sales.filter((s) => {
      // Text search: match against sale ID, displayCode, payment method, or user_id.
      if (searchQuery && !saleMatchesSearch(s, searchQuery.toLowerCase())) return false;

      // Status filter.
      // Status filter. `statusFilter` holds the chip's display value ('Completed') while
      // `s.status` is the wire value ('completed'), so comparing them directly matched
      // nothing and selecting any chip emptied the table. Comparing case-insensitively
      // keeps the chips and their STATUS_OPTIONS -> fluent-id map exactly as they were.
      if (statusFilter !== 'All' && s.status.toLowerCase() !== statusFilter.toLowerCase()) return false;

      // Cashier filter.
      if (cashierFilter && s.userId !== cashierFilter) return false;

      // Date range filter, on the STORE's calendar. Both bounds are YYYY-MM-DD days
      // picked in the filter, so the comparison belongs on the store's day rather
      // than on an instant: 'new Date('2026-07-08')' is UTC midnight, which in a
      // +07:00 store is 07:00 local, so every sale rung between the store's midnight
      // and 07:00 fell outside a range that named its own day (and the upper bound,
      // pushed to the LOCAL end of day, was already store-anchored: the two halves
      // disagreed about which calendar they were on). 'storeDayOf' is the helper the
      // printed report and the export filename were pinned to in rounds 54/55.
      if (dateFrom || dateTo) {
        const saleDay = storeDayOf(new Date(s.createdAt), storeTz);
        if (dateFrom && saleDay < dateFrom) return false;
        if (dateTo && saleDay > dateTo) return false;
      }

      return true;
    });

    filtered.sort((a, b) => compareSales(a, b, sortKey, sortAsc));

    return filtered;
  }, [sales, searchQuery, statusFilter, cashierFilter, dateFrom, dateTo, sortKey, sortAsc, storeTz]);

  // ── Pagination slice ────────────────────────────────────────────
  const totalPages = Math.max(1, Math.ceil(filteredSales.length / pageSize));
  const safePage = Math.min(page, totalPages);
  const paginatedSales = useMemo(() => {
    const from = (safePage - 1) * pageSize;
    return filteredSales.slice(from, from + pageSize);
  }, [filteredSales, safePage, pageSize]);

  // ── Detail modal (P2-4: cached) ────────────────────────────────
  const openDetail = useCallback(async (id: string) => {
    const gen = ++detailGenRef.current;
    // Check cache first to avoid re-fetching recently viewed sales
    const cached = detailCacheRef.current.get(id);
    if (cached) {
      setDetail(cached);
      setDetailLoading(false);
      // Still fetch refunds (they may have changed)
      const refundData = await settleRead('refunds', listRefundsScoped(sessionToken!, id));
      if (gen !== detailGenRef.current) return;
      setRefundsUnknown(!refundData.ok);
      setRefunds(refundData.ok ? refundData.value : []);
      // Margin is a live report (costs can change) — always refresh.
      const marginData = await settleRead(
        'sale_line_margins',
        sessionToken ? getSaleLineMarginsScoped(sessionToken, id) : Promise.resolve([]),
      );
      setMarginsUnknown(!marginData.ok);
      setLineMargins(marginData.ok ? marginData.value : []);
      return;
    }

    setDetailLoading(true);
    setDetailLoadFailed(false);
    setRefunds([]);
    setRefundsUnknown(false);
    setLineMargins([]);
    setMarginsUnknown(false);
    try {
      const [saleRead, refundData, marginData] = await Promise.all([
        // Three calls, three different scoping treatments in one expression: this one was
        // ambient, the next asserts a token with `!`, the third uses the ADR #7 conditional.
        // Now all three resolve from the session when one exists.
        //
        // THE PRIMARY READ GOES THROUGH settleRead LIKE ITS TWO SIBLINGS. It used to be a
        // bare await in a Promise.all whose catch was empty, so a rejected getSaleScoped
        // took the whole trio down, `detail` stayed null, and the modal's
        // `detailExit.shouldRender && detail` guard rendered nothing at all: the cashier
        // tapped a sale and the drawer never opened,
        // with no message to tell a dead tap from a slow one. Refunds and margins already
        // reported their own failures; the read that everything else depends on did not.
        settleRead(
          'sale',
          sessionToken ? getSaleScoped(sessionToken, id) : Promise.reject(new Error('sales read unavailable: no session token')),
        ),
        settleRead('refunds', listRefundsScoped(sessionToken!, id)),
        settleRead(
          'sale_line_margins',
          sessionToken
            ? getSaleLineMarginsScoped(sessionToken, id)
            : Promise.resolve([] as SaleLineMarginDto[]),
        ),
      ]);
      if (gen !== detailGenRef.current) return;
      if (!saleRead.ok) {
        // An UNANSWERED sale read is not an empty one. Say so: the modal cannot open, so
        // the toast is the only surface that can carry the news (detailLoadFailed below
        // drives it), and the operator needs to know to try again rather than keep tapping.
        setDetail(null);
        setDetailLoadFailed(true);
        addToast({
          message: requiredLocalized(l10n, 'sales-history-detail-load-failed'),
          type: 'error',
        });
        return;
      }
      const sale = saleRead.value;
      setDetailLoadFailed(false);
      // Cache the result for future re-opens (null-safe: getSaleScoped can return null)
      if (sale) {
        detailCacheRef.current.set(id, sale);
      }
      setDetail(sale);
      setRefundsUnknown(!refundData.ok);
      setRefunds(refundData.ok ? refundData.value : []);
      setMarginsUnknown(!marginData.ok);
      setLineMargins(marginData.ok ? marginData.value : []);
    } catch (err) {
      // Nothing above can reject now (all three reads are settled), so this is an
      // unexpected throw — report it rather than leaving the tap looking dead.
      console.error('openDetail failed', err);
      setDetailLoadFailed(true);
      addToast({
        message: requiredLocalized(l10n, 'sales-history-detail-load-failed'),
        type: 'error',
      });
    } finally {
      if (gen === detailGenRef.current) setDetailLoading(false);
    }
  }, [sessionToken, addToast, l10n]);

  const closeDetail = useCallback(() => {
    detailGenRef.current += 1;
    setDetailLoading(false);
    setDetail(null);
    setRefunds([]);
    setLineMargins([]);
  }, []);

  // The drawer is open from the first read, not only once it lands:
  // keying the exit on `detail` alone left Escape/close inert during
  // loading and the late answer reopened a dismissed drawer.
  const detailExit = useExitAnimation(!!detail || detailLoading, closeDetail);

  const handleReprint = useCallback(async () => {
    if (!detail) return;
    setPrinting(true);
    // ADR-74 D2 interim: stamped copy, tender rows omitted with the
    // unavailable line when the detail cannot prove the breakdown — see
    // buildReprintReceipt. The labels are resolved here because the print
    // path has no locale of its own.
    try {
      await printSalesReceipt(sessionToken!, buildReprintReceipt(detail, {
        reprintStamp: requiredLocalized(l10n, 'sales-history-reprint-stamp'),
        tendersUnavailableNote: requiredLocalized(l10n, 'sales-history-reprint-tenders-unavailable'),
        // A non-completed sale (voided above all) must say so on the paper:
        // its recorded tender survives the void, so an unstamped copy reads
        // as proof of a reversed payment. See buildReprintReceipt.
        ...(detail.status !== 'completed'
          ? { statusStamp: requiredLocalized(l10n, statusFluentId(detail.status)) }
          : {}),
        // A refunded sale still reads 'completed', so it needs its own stamp
        // word; buildReprintReceipt decides from the detail's refunded
        // quantities whether it applies (and whether the tender row goes).
        refundedStamp: requiredLocalized(l10n, 'refund-status-refunded'),
      }));
      addToast({
        message: requiredLocalized(l10n, 'sales-history-reprint-success'),
        type: 'success',
      });
    } catch (printErr) {
      // Was `catch { /* Ignore print errors. */ }` — the quietest failure on this
      // screen: the reprint button stopped doing anything and said nothing. On the
      // Android shell it could never do anything (the tablet registers no driver,
      // so the command always rejects), and a cashier reprinting a receipt needs to
      // know the printer, not the app, is what failed.
      console.error('printSalesReceipt (reprint) failed', printErr);
      addToast({
        message: requiredLocalized(l10n, 'payment-toast-print-failed'),
        type: 'warning',
      });
    } finally {
      setPrinting(false);
    }
  // sessionToken is read by the reprint call in this body. Because the catch above
  // deliberately swallows everything, this is the quietest failure in the set: after a
    // token, the call rejects, and the UI shows nothing at all -- no toast, no error, just a
    // button that stops doing anything. Listing the token at least makes the next attempt use
    // a live one.
  }, [detail, l10n, sessionToken, addToast]);

  // ── e-Faktur handlers (DJP Coretax / PER-11/PJ/2025) ──────────────
  const handleOpenStamp = useCallback(() => {
    setStampNsfp('');
    setStampKodeTransaksi('01');
    setStampError(null);
    setShowStampModal(true);
  }, []);

  const handleCloseStamp = useCallback(() => {
    setShowStampModal(false);
    setStampError(null);
  }, []);

  const stampExit = useExitAnimation(showStampModal, handleCloseStamp);

  const handleConfirmStamp = useCallback(async () => {
    if (!sessionToken) {
      // Reported, not dropped. `!detail` below stays silent — the screen renders its own
      // empty state — but a missing token means the stamp cannot be recorded, and the
      // operator has to know or they retry the same 13 digits.
      setStampError(requiredLocalized(l10n, 'pos-toast-auth-required'));
      return;
    }
    if (!detail) return;
    const cleanNsfp = stampNsfp.replace(/\D/g, '');
    if (cleanNsfp.length !== 13) {
      setStampError('NSFP must be exactly 13 digits (PER-11/PJ/2025)');
      return;
    }
    // Re-entry guard, taken AFTER the 13-digit validation so a refused attempt still runs.
    // stamp_faktur_pajak writes a legally numbered field: the second call re-reads the sale
    // and, on a sale already stamped with the same NSFP, the outcome is either a refusal
    // reported as 'sales-history-stamp-error' over a stamp that landed, or -- for a
    // DIFFERENT nsfp, which the operator can reach by typing while the first is in flight --
    // a second statutory number written under the first. The state flag is read from the
    // render that built this closure, so both taps see `stamping === false`.
    if (stampingRef.current) return;
    stampingRef.current = true;
    setStamping(true);
    setStampError(null);
    try {
      const updated = await stampFakturPajakScoped(sessionToken, {
        saleId: detail.id,
        nsfp: cleanNsfp,
        kodeTransaksi: stampKodeTransaksi,
      });
      setDetail((prev) => (prev ? { ...prev, fakturPajak: updated } : null));
      invalidateCache(detail.id);
      load();
      setShowStampModal(false);
      addToast({
        message: requiredLocalized(l10n, 'sales-history-nsfp-stamped'),
        type: 'success',
      });
    } catch (err) {
      // ERR-10: the raw backend message used to go straight into this state and
      // was then rendered inside the stamp modal, so a failed stamp showed the
      // operator backend text instead of a mapped, localized sentence. The
      // void path (`handleConfirmVoid`) already used l10nErrorMessage; this
      // arm and the pengganti toast below were the two that missed the sweep.
      setStampError(l10nErrorMessage(err, l10n, 'sales-history-stamp-error'));
    } finally {
      stampingRef.current = false;
      setStamping(false);
    }
  }, [detail, sessionToken, stampNsfp, stampKodeTransaksi, invalidateCache, load, addToast, l10n]);

  // Re-entry guard for the pengganti write. `penggantiLoading` is STATE -- React commits it
  // on its next render, after the second tap of a real double tap. MEASURED: two taps in one
  // act() batch both reach the handler
  // (SalesHistoryScreen.test.tsx 'creates one faktur pengganti for a double tap').
  //
  // This is not a duplicate-row defect and the backend does not refuse it -- it cannot: a
  // pengganti is a deliberate INCREMENT. `create_faktur_pengganti` reads the stored status,
  // refuses at MAX_PENGGANTI_STATUS and writes current_status + 1
  // (crates/kasirmu-core/src/db/faktur_pajak.rs:278-300), and its own test drives two calls in a
  // row on purpose, asserting 00 -> 01 -> 02 (faktur_pajak_tests.rs:195-205). So an accidental
  // second revision is indistinguishable from an intentional one.
  //
  // The consequence is therefore different in kind: the NSFP is preserved and no row is
  // duplicated, but the STATUS CODE is a finite sequential slot in a legally numbered series
  // and it only ever moves FORWARD. One extra tap advances the sale to 02 with no revision 01
  // ever intended, and there is no decrement path to undo it. A ref, not the state, because
  // only the ref is authoritative at the moment the second tap runs.
  const penggantiPendingRef = useRef(false);
  const handleCreatePengganti = useCallback(async () => {
    if (penggantiPendingRef.current) return;
    if (!sessionToken) {
      // Reported, not dropped. See handleConfirmStamp above.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!detail || !detail.fakturPajak) return;
    penggantiPendingRef.current = true;
    setPenggantiLoading(true);
    try {
      const updated = await createFakturPenggantiScoped(sessionToken, detail.id);
      setDetail((prev) => (prev ? { ...prev, fakturPajak: updated } : null));
      invalidateCache(detail.id);
      load();
      addToast({
        message: l10n.getString('sales-history-pengganti-created', { number: updated.formatted ?? '' }),
        type: 'success',
      });
    } catch (err) {
      addToast({
        // ERR-10: this arm used to interpolate the raw thrown message into the
        // toast, putting backend text in front of the operator. plainErrorMessage
        // maps a typed AppError to its user-safe sentence and falls back
        // otherwise — the same normalizer the rest of the swept screens use.
        message: plainErrorMessage(err, l10n.getString('sales-history-pengganti-error')),
        type: 'error',
      });
    } finally {
      penggantiPendingRef.current = false;
      setPenggantiLoading(false);
    }
  }, [detail, sessionToken, invalidateCache, load, addToast, l10n]);

  // ── Statutory Tax Invoice handler ──────────────────────────────────
  const [issuingInvoice, setIssuingInvoice] = useState(false);

  // Re-entry guard for the statutory invoice write -- the SAME defect round 148 fixed on
  // the receipt surface (PaymentModal, and ReceiptPreview.tsx:262-270 cross-disables its
  // buttons on `issuingTaxInvoice`). Here `issuingInvoice` drives only the button's
  // `loading`, and it is STATE: React commits it on its next render, after the second tap of
  // a real double tap. MEASURED: two taps in one act() batch both reach the handler
  // (SalesHistoryScreen.test.tsx 'issues a tax invoice once for a double tap').
  //
  // The backend does not fully absorb it. `issue_tax_invoice_for_sale` is idempotent ONCE A
  // NUMBER IS WRITTEN -- it reads `sales.statutory_number` and returns the existing value when
  // it already carries the series prefix (crates/kasirmu-core/src/db/fiscal.rs:572-587). But
  // that column is set by the SAME transaction, so two issues in one tick both read NULL and
  // both fall through to `claim_statutory_number_for_sale`, an atomic
  // `UPDATE document_number_sequences ... RETURNING` (fiscal.rs:438-455). The sequence
  // advances TWICE, leaving a gap or duplicate in a legally numbered series -- a compliance
  // defect, not a cosmetic one. A ref, not the state, because only the ref is
  // authoritative at the moment the second tap runs.
  const issueInvoicePendingRef = useRef(false);
  const handleIssueTaxInvoice = useCallback(async () => {
    if (issueInvoicePendingRef.current) return;
    if (!sessionToken) {
      // Reported, not dropped. See handleConfirmStamp above.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!detail) return;
    issueInvoicePendingRef.current = true;
    setIssuingInvoice(true);
    try {
      const invNumber = await issueTaxInvoiceScoped(sessionToken, detail.id);
      const verified = await getSaleStatutoryNumberScoped(sessionToken, detail.id);
      setDetail((prev) => (prev ? { ...prev, statutoryNumber: verified ?? invNumber } : null));
      invalidateCache(detail.id);
      load();
      addToast({
        message: l10n.getString('sales-history-statutory-issued', { number: invNumber }),
        type: 'success',
      });
    } catch (err) {
      addToast({
        message: plainErrorMessage(err, l10n.getString('sales-history-statutory-issue-failed')),
        type: 'error',
      });
    } finally {
      issueInvoicePendingRef.current = false;
      setIssuingInvoice(false);
    }
    // l10n is read by the e-Faktur outcome toasts this handler raises.
  }, [detail, sessionToken, invalidateCache, load, addToast, l10n]);

  // ── Refund handlers ──────────────────────────────────────────
  const openRefund = useCallback(() => {
    if (!detail) return;
    setRefundSaleId(detail.id);
  }, [detail]);

  const closeRefund = useCallback(() => {
    setRefundSaleId(null);
  }, []);

  const loadRefunds = useCallback(async (saleId: string) => {
    const data = await settleRead('refunds', listRefundsScoped(sessionToken!, saleId));
    setRefundsUnknown(!data.ok);
    setRefunds(data.ok ? data.value : []);
    // sessionToken is a free variable from `useWorkspace()` in the component body, read by
    // the `listRefundsScoped` call above. The sibling effect above already lists
    // [sessionToken, l10n] in its own deps, so the token was understood to change -- this
    // array just omitted it. With [] the callback kept the mount-time token, and because
    // `handleRefunded` lists loadRefunds in its own deps, the refund list for an opened
    // sale was fetched against whatever session was active when the screen mounted.
  }, [sessionToken]);

  // The margin read's own retry, deliberately NOT openDetail: the sale itself is
  // cached and unchanged, and re-opening it would also clear the refund state
  // the operator may still be reading next to this alert.
  const loadMargins = useCallback(async (saleId: string) => {
    const data = await settleRead(
      'sale_line_margins',
      sessionToken
        ? getSaleLineMarginsScoped(sessionToken, saleId)
        : Promise.resolve([] as SaleLineMarginDto[]),
    );
    setMarginsUnknown(!data.ok);
    setLineMargins(data.ok ? data.value : []);
  }, [sessionToken]);

  const handleRefunded = useCallback(() => {
    closeRefund();
    if (detail) {
      invalidateCache(detail.id);
      loadRefunds(detail.id);
    }
    load();
  }, [closeRefund, detail, loadRefunds, load, invalidateCache]);

  // ── Cashier display helper ─────────────────────────────────────
  // The em dash is reserved for the one claim we can actually make: the sale
  // records no cashier. When the roster did not load, `staff` is empty, and the
  // `userId.slice(0, 8)` fallback would then print a truncated id for EVERY
  // row -- a different name that looks like a real one, and it reaches the CSV
  // export too. The dash is a visible gap instead.
  const cashierName = useCallback((userId: string | null): string => {
    if (!userId) return '—';
    const s = staff.find((m) => m.id === userId);
    if (s) return s.display_name;
    return staffUnknown ? '—' : userId.slice(0, 8);
  }, [staff, staffUnknown]);

  const [csvExporting, setCsvExporting] = useState(false);
  /** Synchronous mirror of `csvExporting` — see the re-entry guard in `handleExportCsv`. */
  const csvExportExportingRef = useRef(false);

  const handleExportCsv = useCallback(async () => {
    // `if (csvExporting) return` above is STATE and is stale inside one tick, so two taps
    // exported two files to the same destination. The read is expensive (one margin call per
    // sale) and the second write can land on top of the first.
    if (csvExportExportingRef.current) return;
    csvExportExportingRef.current = true;
    setCsvExporting(true);
    try {
      const headers = [
        l10n.getString('sales-history-export-id'),
        l10n.getString('sales-history-export-date'),
        l10n.getString('sales-history-export-total'),
        l10n.getString('sales-history-export-items'),
        l10n.getString('sales-history-export-status'),
        l10n.getString('sales-history-export-payment'),
        l10n.getString('sales-history-export-cashier'),
        l10n.getString('sales-history-export-sku'),
        l10n.getString('sales-history-export-product'),
        l10n.getString('sales-history-export-qty'),
        l10n.getString('sales-history-export-unit-price'),
        l10n.getString('sales-history-export-unit-cost'),
        l10n.getString('sales-history-export-line-margin'),
        l10n.getString('sales-history-export-margin-pct'),
      ];
      // Export ALL filtered results, not just current page — one CSV row per
      // sale line, with per-line cost (HPP) and margin from the report layer.
      //
      // A sale whose margin read FAILED is exported with its per-line cells
      // blank, the same shape as a sale with no line data -- and the file that
      // leaves the machine then reads as though those costs were zero. So the
      // operator is told, by count, once for the whole file: the summary rows are
      // still worth having and the gap is still visible on the way out.
      const withLines = await Promise.all(
        filteredSales.map(async (s) => {
          const marginData = await settleRead(
            'sale_line_margins',
            sessionToken
              ? getSaleLineMarginsScoped(sessionToken, s.id)
              : Promise.resolve([] as SaleLineMarginDto[]),
          );
          return { sale: s, marginData };
        }),
      );
      const unanswered = withLines.filter((w) => !w.marginData.ok);
      if (unanswered.length > 0) {
        addToast({
          message: requiredLocalized(l10n, 'sales-history-export-margins-unknown', {
            count: String(unanswered.length),
          }),
          type: 'warning',
        });
      }
      // The count names SALES whose margins are missing, not lines: one sale can
      // carry many lines, and the operator needs to know how much of the file to
      // distrust before it leaves the machine.
      const rows: string[][] = [];
      for (const { sale: s, marginData } of withLines) {
        const margins = marginData.ok ? marginData.value : [];
        const context = [
          s.id,
          formatStoreTimestamp(s.createdAt, storeTz, numLocale),
          formatMoney(s.total),
          String(s.lineCount),
          s.status,
          s.paymentMethod ?? '',
          cashierName(s.userId),
        ];
        if (margins.length === 0) {
          // No per-line data: either the sale genuinely has none, or the read did
          // not answer (warned above). Either way the summary row stands alone.
          rows.push([...context, '', '', '', '', '', '', '']);
          continue;
        }
        for (const l of margins) {
          rows.push([
            ...context,
            l.sku,
            l.name,
            String(l.qty),
            formatMoney({ minor_units: l.unit_price_minor, currency: s.total.currency }),
            formatMoney({ minor_units: l.unit_cost_minor, currency: s.total.currency }),
            formatMoney({ minor_units: l.margin_minor, currency: s.total.currency }),
            `${(l.margin_percent ?? 0).toFixed(1)}%`,
          ]);
        }
      }
      // Delegate to the shared RFC 4180 escaper. The private copy wrapped each cell in
      // quotes but never DOUBLED a quote inside it, so a product named 'Monitor 24" FHD'
      // closed its cell early and shifted every later column of that row; it also let a
      // leading '=' through to be evaluated as a formula (OWASP CSV injection). buildCsv
      // owns the UTF-8 BOM too, which this screen used to prepend by hand.
      const csv = buildCsv(headers, rows);
      const blob = new Blob([csv], { type: 'text/csv;charset=utf-8;' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      // SALES-HISTORY-EXPORT-NAME-UTC-01: this named the UTC day. For a +07:00 store the
      // file lands dated YESTERDAY until the operator's local clock passes the offset, so a
      // shift's export files itself under the day before the shift ended — the same class
      // EOD-REPORT-DAY-THREE-CALENDARS-01 and PRINTED-REPORT-DATE-UTC-01 fixed on the
      // report surfaces. The day a store files a shift's sales under is the STORE's (REP-03).
      a.download = `sales-export-${isoToday(storeTz)}.csv`;
      a.click();
      URL.revokeObjectURL(url);
      a.remove();
    } finally {
      csvExportExportingRef.current = false;
      setCsvExporting(false);
    }
  }, [filteredSales, cashierName, l10n, sessionToken, addToast, storeTz, numLocale]);

  // ── Focus trap refs ───────────────────────────────
  const voidPanelRef = useRef<HTMLDivElement>(null);
  const detailPanelRef = useRef<HTMLDivElement>(null);
  const stampPanelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(voidPanelRef, voidExit.shouldRender && !voidExit.exiting, voidExit.requestClose);
  useFocusTrap(detailPanelRef, detailExit.shouldRender && !detailExit.exiting, detailExit.requestClose);
  useFocusTrap(stampPanelRef, stampExit.shouldRender && !stampExit.exiting, stampExit.requestClose);

  return (
    <div className="sales-history" {...pullRefreshProps}>
      <SalesHistoryPullIndicator pullState={pullState} pullDistance={pullDistance} />
      <SalesHistoryHeader
        hideTitle={hideTitle}
        onBack={onBack}
        loading={loading}
        filteredSales={filteredSales}
        pageSize={pageSize}
        safePage={safePage}
        totalPages={totalPages}
        csvExporting={csvExporting}
        handleExportCsv={handleExportCsv}
      />
      <SalesHistoryTruncatedNote loading={loading} salesTruncated={salesTruncated} />
      <SalesHistoryFilterBar
        statusFilter={statusFilter}
        setStatusFilter={setStatusFilter}
        dateFrom={dateFrom}
        setDateFrom={setDateFrom}
        dateTo={dateTo}
        setDateTo={setDateTo}
        cashierFilter={cashierFilter}
        setCashierFilter={setCashierFilter}
        staff={staff}
        hasActiveFilters={hasActiveFilters}
        handleClearFilters={handleClearFilters}
        searchQuery={searchQuery}
        setSearchQuery={setSearchQuery}
      />
      <SalesHistoryStaffUnknown staffUnknown={staffUnknown} load={load} />
      <SalesHistoryTableSection
        loading={loading}
        loadError={loadError}
        sales={sales}
        filteredSales={filteredSales}
        salesHistoryCapped={salesHistoryCapped}
        openUpgradePricing={openUpgradePricing}
        handleClearFilters={handleClearFilters}
        sortKey={sortKey}
        sortAsc={sortAsc}
        toggleSort={toggleSort}
        paginatedSales={paginatedSales}
        canVoidSale={canVoidSale}
        openDetail={openDetail}
        handleOpenVoid={handleOpenVoid}
        cashierName={cashierName}
        storeTz={storeTz}
        numLocale={numLocale}
        load={load}
      />
      <SalesHistoryPagination
        loading={loading}
        filteredSales={filteredSales}
        pageSize={pageSize}
        safePage={safePage}
        totalPages={totalPages}
        setPage={setPage}
        setPageSize={setPageSize}
      />

      {/* ── Refund modal ────────────────────────────────────────── */}
      {detail && refundSaleId === detail.id && (
        <RefundModal
          open
          sale={detail}
          onClose={closeRefund}
          onRefunded={handleRefunded}
        />
      )}
      <SalesHistoryVoidModal
        voidExit={voidExit}
        voidTarget={voidTarget}
        voidPanelRef={voidPanelRef}
        voidReason={voidReason}
        setVoidReason={setVoidReason}
        voidError={voidError}
        voiding={voiding}
        handleConfirmVoid={handleConfirmVoid}
      />
      <SalesHistoryStampModal
        stampExit={stampExit}
        stampPanelRef={stampPanelRef}
        stampKodeTransaksi={stampKodeTransaksi}
        setStampKodeTransaksi={setStampKodeTransaksi}
        stampNsfp={stampNsfp}
        setStampNsfp={setStampNsfp}
        stampError={stampError}
        stamping={stamping}
        handleConfirmStamp={handleConfirmStamp}
      />

      {/* ── Detail open failure ──────────────────────────────────── */}
      {/* The primary sale read did not answer, so the detail modal below cannot open.
          The toast is transient and the failure is not: without a banner the operator's
          only cue is a tap that does nothing. This stays until the next open attempt
          clears `detailLoadFailed`. */}
      {detailLoadFailed && (
        <div className="sales-history-void-error" role="alert" data-testid="sales-history-detail-load-failed">
          {requiredLocalized(l10n, 'sales-history-detail-load-failed')}
        </div>
      )}
      <SalesHistoryDetailModal
        detailExit={detailExit}
        detailLoading={detailLoading}
        detail={detail}
        detailPanelRef={detailPanelRef}
        storeTz={storeTz}
        numLocale={numLocale}
        cashierName={cashierName}
        refunds={refunds}
        session={session}
        canCreatePengganti={canCreatePengganti}
        penggantiLoading={penggantiLoading}
        handleCreatePengganti={handleCreatePengganti}
        handleOpenStamp={handleOpenStamp}
        issuingInvoice={issuingInvoice}
        handleIssueTaxInvoice={handleIssueTaxInvoice}
        lineMargins={lineMargins}
        marginsUnknown={marginsUnknown}
        loadMargins={loadMargins}
        refundsUnknown={refundsUnknown}
        loadRefunds={loadRefunds}
        openRefund={openRefund}
        handleReprint={handleReprint}
        printing={printing}
      />
    </div>
  );
}
