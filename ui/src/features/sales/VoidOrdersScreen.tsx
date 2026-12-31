import { useState, useCallback, useEffect, useMemo, useRef } from 'react';
import { useLocalization, type ReactLocalization } from '@fluent/react';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { formatStoreTimestamp } from './eodReportRows';
import { Localized } from '@/components/Localized';
import {
  listSalesScoped,
  getSaleScoped,
  voidSaleScoped,
  type SaleListItem,
  type SaleDetail,
} from '@/api/sales';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { usePagedList } from '@/hooks/usePagedList';
import { formatMoney } from '@/types/domain';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Badge } from '@/components/Badge';
import { Skeleton } from '@/components/Skeleton';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';
import './VoidOrdersScreen.css';

/**
 * Count ceiling for the void-orders list, matching `SALES_FETCH_LIMIT` in
 * SalesHistoryScreen (500). A ceiling, not a page: this screen filters and
 * sorts client-side, so an offset window would hide rows from its own search.
 * Both the store (clamp 1..1000) and this constant keep one read bounded.
 */
const VOID_ORDERS_FETCH_LIMIT = 500;

// ── Reason options ──────────────────────────────────────────────────

const VOID_REASONS = [
  { value: 'cancelled-by-customer', id: 'void-orders-reason-cancelled' },
  { value: 'wrong-items', id: 'void-orders-reason-wrong-items' },
  { value: 'duplicate-order', id: 'void-orders-reason-duplicate' },
  { value: 'price-dispute', id: 'void-orders-reason-price-dispute' },
  { value: 'payment-issue', id: 'void-orders-reason-payment-issue' },
  { value: 'customer-change-of-mind', id: 'void-orders-reason-changed-mind' },
  { value: 'manager-authorization', id: 'void-orders-reason-manager-override' },
  { value: 'other', id: 'void-orders-reason-other' },
] as const;

// ── Helpers ─────────────────────────────────────────────────────────

function statusBadgeVariant(status: string): 'success' | 'warning' | 'danger' | 'info' {
  switch (status) {
    case 'completed': return 'success';
    case 'active': return 'info';
    case 'pending': return 'warning';
    case 'voided': return 'danger';
    default: return 'info';
  }
}

function statusLabelFluentId(status: string): string {
  switch (status) {
    case 'active': return 'void-orders-status-active';
    case 'completed': return 'void-orders-status-completed';
    case 'voided': return 'void-orders-status-voided';
    case 'pending': return 'void-orders-status-pending';
    // An unrecognised status must not read as the screen's busiest label. `active` is the
    // voidable state this screen exists to surface, so falling back to it would present an
    // unidentifiable row as the one thing the operator is looking for -- and offer a Void
    // action for a state whose transition rules nobody checked. Same contract as
    // SalesHistoryScreen's statusFluentId and TableManagementScreen's tables-status-unknown.
    default: return 'void-orders-status-unknown';
  }
}

/**
 * Renders a request instant as the STORE's wall clock (round 96).
 *
 * This used to be a bare `new Date(iso).toLocaleString()`, which reads the DEVICE's
 * zone: the queue exists so a manager can match a void request against a printed
 * receipt and a shift, and on a machine set away from the store the clock it showed
 * was hours off the paper in their hand. The same two-step every store-calendar
 * helper here uses — shift by the store offset, then read on UTC — so the stamp
 * cannot disagree with the day the reports bucket the sale into.
 */
function formatDate(iso: string, storeTz: string | null, locale: string): string {
  return formatStoreTimestamp(iso, storeTz, locale);
}

// ── Localized field names ───────────────────────────────────────────

/**
 * Reads an ATTRIBUTE-ONLY Fluent message (`void-orders-search-aria = .aria-label = …`)
 * as a plain string.
 *
 * Both text fields on this screen carry their name in such a message, and neither can be
 * named the usual way: `<Localized id=… attrs={{ 'aria-label': true }}>` applies its attrs
 * to the ONE element it clones, so wrapping the input in a second Localized (the
 * placeholder's) hands the aria-label to a component that consumes it as a prop and drops
 * it — the field then has no accessible name at all, only a placeholder, which is a hint
 * and not a name. `l10n.getString` is no help either: an attributes-only message has an
 * empty value. Same access path as ThemeToggle (app/ThemeToggle.tsx:17-24).
 */
function attributeLabel(l10n: ReactLocalization, id: string): string | undefined {
  const bundle = l10n.getBundle(id);
  const attr = bundle?.getMessage(id)?.attributes?.['aria-label'];
  return attr ? bundle?.formatPattern(attr, null, []) : undefined;
}
// ── Component ───────────────────────────────────────────────────────

type ViewMode = 'list' | 'detail';
type FilterStatus = 'all' | 'active' | 'completed' | 'voided' | 'pending';

interface VoidOrdersScreenProps {
  /** ID of the sale to open directly (for navigating from POS after completion). */
  initialSaleId?: string;
}


// skipcq: JS-0067 -- ES module scope, not the global scope
function VoidOrdersListView({ l10n, searchAriaLabel, searchQuery, setSearchQuery, statusFilter, setStatusFilter, loading, error, sales, filteredSales, pageItems, page, total, setPage, openDetail, storeTz, numLocale, loadSales }: {
  l10n: ReactLocalization;
  searchAriaLabel: string | undefined;
  searchQuery: string;
  setSearchQuery: (value: string) => void;
  statusFilter: FilterStatus;
  setStatusFilter: (value: FilterStatus) => void;
  loading: boolean;
  error: string | null;
  sales: SaleListItem[];
  filteredSales: SaleListItem[];
  pageItems: SaleListItem[];
  page: number;
  total: number;
  setPage: (updater: (p: number) => number) => void;
  openDetail: (id: string) => void;
  storeTz: string | null;
  numLocale: string;
  loadSales: () => Promise<void>;
}) {
  return (
  <div className="void-orders">
    <div className="void-orders-header">
      <Localized id="void-orders-title">
        <h1 className="void-orders-title">Orders</h1>
      </Localized>
    </div>

    {/* Filters */}
    <div className="void-orders-filters">
      <div className="void-orders-search-wrap">
        <svg className="void-orders-search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <circle cx="11" cy="11" r="8" />
          <line x1="21" y1="21" x2="16.65" y2="16.65" />
        </svg>
        {/* The name goes on the input, not on a wrapper Localized. A Localized
            element hands its attrs to the child element it CLONES, and when that child
            is another Localized the attr is consumed as a prop and dropped — the input
            then has no accessible name at all, only a placeholder (which is a hint, not
            a name). Both fields in this screen were unnamed for that reason. */}
        <Localized id="void-orders-search-placeholder" attrs={{ placeholder: true }}>
          <input
            type="search"
            className="void-orders-search"
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            data-1p-ignore="true"
            data-lpignore="true"
            data-bwignore="true"
            placeholder="Search by order ID or payment method…"
            aria-label={searchAriaLabel}
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
          />
        </Localized>
      </div>

      <Localized id="void-orders-filter-status-aria" attrs={{ 'aria-label': true }}>
      <div className="void-orders-status-filters" role="radiogroup">
        {/* Filter values are the wire spellings, matching SaleStatus::as_stored_str
            (foundation/src/enums.rs:40). They were capitalised while `s.status` is not, so
            :196's equality test filtered every row out the moment a chip was selected. */}
        {(['all', 'active', 'completed', 'voided', 'pending'] as FilterStatus[]).map((status) => (
          <button
            key={status}
            type="button"
            className={`void-orders-status-chip ${statusFilter === status ? 'void-orders-status-chip--active' : ''}`}
            onClick={() => setStatusFilter(status)}
            role="radio"
            aria-checked={statusFilter === status}
          >
            {status === 'all' ? (
              <Localized id="void-orders-status-all">
                <span>All</span>
              </Localized>
            ) : (
              <Localized id={statusLabelFluentId(status)}>
                <span>{status}</span>
              </Localized>
            )}
          </button>
        ))}
      </div>
      </Localized>
    </div>

    {/* The read is capped at VOID_ORDERS_FETCH_LIMIT and every chip, the search,
        the pager and the empty state run over that array. A supervisor's void trail
        loses every void older than the 500th sale, and "No orders recorded yet" then
        reads as an empty database rather than an unloaded one. */}
    {!loading && !error && sales.length >= VOID_ORDERS_FETCH_LIMIT && (
      <p className="void-orders-truncated" data-testid="void-orders-truncated" role="status">
        <Localized id="void-orders-truncated-note" vars={{ limit: VOID_ORDERS_FETCH_LIMIT }}>
          <span>
            Only the most recent {VOID_ORDERS_FETCH_LIMIT} orders are loaded. Older orders
            — including older voids — are not shown, so the filters cover these rows only.
          </span>
        </Localized>
      </p>
    )}

    {/* Content */}
    {loading ? (
      <div className="void-orders-loading-skeleton" aria-hidden="true">
        {/* Header */}
        <div className="void-orders-header">
          <Skeleton width="8rem" height="1.75rem" />
        </div>
        {/* Filter bar: search + status chips */}
        <div className="void-orders-filters">
          <div className="void-orders-search-wrap">
            <Skeleton width="100%" height="2.25rem" style={{ borderRadius: 'var(--radius-lg)' }} />
          </div>
          <div className="void-orders-status-filters">
            <Skeleton width="3rem" height="1.75rem" style={{ borderRadius: 'var(--radius-full)' }} />
            <Skeleton width="4rem" height="1.75rem" style={{ borderRadius: 'var(--radius-full)' }} />
            <Skeleton width="4.5rem" height="1.75rem" style={{ borderRadius: 'var(--radius-full)' }} />
            <Skeleton width="3.5rem" height="1.75rem" style={{ borderRadius: 'var(--radius-full)' }} />
            <Skeleton width="4rem" height="1.75rem" style={{ borderRadius: 'var(--radius-full)' }} />
          </div>
        </div>
        {/* 7-column table with 5 skeleton rows */}
        <div className="void-orders-table-wrap">
          <table className="void-orders-table">
            <thead>
              <tr>
                <Localized id="void-orders-col-order-id"><th>Order ID</th></Localized>
                <Localized id="void-orders-col-date"><th>Date</th></Localized>
                <Localized id="void-orders-col-status"><th>Status</th></Localized>
                <Localized id="void-orders-col-total"><th>Total</th></Localized>
                <Localized id="void-orders-col-items"><th>Items</th></Localized>
                <Localized id="void-orders-col-payment"><th>Payment</th></Localized>
                <Localized id="void-orders-col-actions-aria" attrs={{ 'aria-label': true }}><th aria-label={l10n.getString('actions-aria')}> </th></Localized>
              </tr>
            </thead>
            <tbody>{Array.from({ length: 5 }).map((_, i) => (
                <tr key={i}>
                  <td><Skeleton width="5rem" height="1rem" /></td>
                  <td><Skeleton width="8rem" height="1rem" /></td>
                  <td><Skeleton width="4.5rem" height="1.25rem" style={{ borderRadius: 'var(--radius-full)' }} /></td>
                  <td><Skeleton width="5rem" height="1rem" /></td>
                  <td><Skeleton width="2rem" height="1rem" /></td>
                  <td><Skeleton width="5rem" height="1rem" /></td>
                  <td><Skeleton width="3rem" height="1.25rem" style={{ borderRadius: 'var(--radius-md)' }} /></td>
                </tr>
              ))}
</tbody>
          </table>
        </div>
      </div>
    ) : error ? (
      <Card shadow="sm">
        <div className="void-orders-error">
          <p>{error}</p>
          <Localized id="void-orders-retry">
            <Button variant="secondary" onClick={loadSales}>Retry</Button>
          </Localized>
        </div>
      </Card>
    ) : filteredSales.length === 0 ? (
      <Card shadow="sm">
        <div className="void-orders-empty">
          {searchQuery || statusFilter !== 'all' ? (
            <Localized id="void-orders-empty-filtered">
              <span>No orders match the current filters.</span>
            </Localized>
          ) : (
            <Localized id="void-orders-empty-none">
              <span>No orders recorded yet.</span>
            </Localized>
          )}
        </div>
      </Card>
    ) : (
      <div className="void-orders-table-wrap">
        <Localized id="void-orders-table-aria" attrs={{ 'aria-label': true }}>
          <table className="void-orders-table" aria-label={l10n.getString('orders-aria')}>
            <thead>
              <tr>
                <Localized id="void-orders-col-order-id">
                  <th>Order ID</th>
                </Localized>
                <Localized id="void-orders-col-date">
                  <th>Date</th>
                </Localized>
                <Localized id="void-orders-col-status">
                  <th>Status</th>
                </Localized>
                <Localized id="void-orders-col-total">
                  <th>Total</th>
                </Localized>
                <Localized id="void-orders-col-items">
                  <th>Items</th>
                </Localized>
                <Localized id="void-orders-col-payment">
                  <th>Payment</th>
                </Localized>
                <Localized id="void-orders-col-actions-aria" attrs={{ 'aria-label': true }}>
                  <th aria-label={l10n.getString('actions-aria')}> </th>
                </Localized>
              </tr>
            </thead>
            <tbody>{pageItems.map((sale) => (
                <tr key={sale.id} className={sale.status === 'active' ? 'void-orders-row--active' : ''}>
                  <td className="void-orders-cell-id">{sale.id.slice(0, 8)}&hellip;</td>
                  <td>{formatDate(sale.createdAt, storeTz, numLocale)}</td>
                  { }
                  <td>
                    <Badge variant={statusBadgeVariant(sale.status)}>
                      <Localized id={statusLabelFluentId(sale.status)}>
                        <span>{sale.status}</span>
                      </Localized>
                    </Badge>
                  </td>
                  <td className="void-orders-cell-total">{formatMoney(sale.total)}</td>
                  <td>{sale.lineCount}</td>
                  <td>{sale.paymentMethod ?? '\u2014'}</td>
                  <td className="void-orders-cell-actions">
                    <Localized id="void-orders-view-aria" attrs={{ 'aria-label': true }} vars={{ id: sale.id }}>
                      <button
                        type="button"
                        className="void-orders-action-btn"
                        onClick={() => openDetail(sale.id)}
                        aria-label={`View order ${sale.id}`}
                      >
                        <Localized id="void-orders-view">
                          <span>View</span>
                        </Localized>
                      </button>
                    </Localized>
                    {sale.status === 'active' && (
                      <Localized id="void-orders-void-aria" attrs={{ 'aria-label': true }} vars={{ id: sale.id }}>
                        <button
                          type="button"
                          className="void-orders-action-btn void-orders-action-btn--void"
                          onClick={() => openDetail(sale.id)}
                          aria-label={`Void order ${sale.id}`}
                        >
                          <Localized id="void-orders-void">
                            <span>Void</span>
                          </Localized>
                        </button>
                      </Localized>
                    )}
                  </td>
                </tr>
              ))}
</tbody>
          </table>
        </Localized>
      </div>
    )}
    {/* R3: page navigation for the bounded table above. */}
    {total > 1 && (
      <nav className="pager-nav" aria-label={l10n.getString('pagination-aria')}>
        <Button
          unstyled
          className="pager-btn"
          disabled={page === 0}
          onClick={() => setPage((p) => p - 1)}
          aria-label={l10n.getString('previous-page-aria')}
        >
          &lsaquo;
        </Button>
        <span className="pager-info" aria-current="true">{page + 1} / {total}</span>
        <Button
          unstyled
          className="pager-btn"
          disabled={page >= total - 1}
          onClick={() => setPage((p) => p + 1)}
          aria-label={l10n.getString('next-page-aria')}
        >
          &rsaquo;
        </Button>
      </nav>
    )}
  </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function VoidOrdersDetailView({ l10n, backToList, detailLoading, detailError, detail, storeTz, numLocale, canVoid, voidReason, setVoidReason, customReason, setCustomReason, voiding, voidError, setVoidError, voidSuccess, handleVoid, reasonAriaLabel }: {
  l10n: ReactLocalization;
  backToList: () => void;
  detailLoading: boolean;
  detailError: string | null;
  detail: SaleDetail | null;
  storeTz: string | null;
  numLocale: string;
  canVoid: boolean;
  voidReason: string;
  setVoidReason: (value: string) => void;
  customReason: string;
  setCustomReason: (value: string) => void;
  voiding: boolean;
  voidError: string | null;
  setVoidError: (value: string | null) => void;
  voidSuccess: string | null;
  handleVoid: () => Promise<void>;
  reasonAriaLabel: string | undefined;
}) {
  return (
  <div className="void-orders">
    <div className="void-orders-header">
      <Localized id="void-orders-back-aria" attrs={{ 'aria-label': true }}>
        <button
          type="button"
          className="void-orders-back-btn"
          onClick={backToList}
          aria-label={l10n.getString('back-to-orders-aria')}
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="20" height="20" aria-hidden="true">
            <line x1="19" y1="12" x2="5" y2="12" />
            <polyline points="12 19 5 12 12 5" />
          </svg>
          <Localized id="void-orders-back">
            <span>Back to Orders</span>
          </Localized>
        </button>
      </Localized>
    </div>

    {detailLoading ? (
      <div className="void-orders-detail-skeleton" aria-hidden="true">
        {/* Back button skeleton */}
        <div className="void-orders-header">
          <Skeleton width="7rem" height="1.5rem" />
        </div>
        {/* Summary card */}
        <Card shadow="sm">
          <div className="void-orders-detail-summary">
            <div className="void-orders-detail-header">
              <Skeleton width="8rem" height="1.5rem" />
              <Skeleton width="4rem" height="1.25rem" style={{ borderRadius: 'var(--radius-full)' }} />
            </div>
            <div className="void-orders-detail-meta">
              <div className="void-orders-meta-item">
                <span className="void-orders-meta-label"><Skeleton width="3rem" height="0.75rem" /></span>
                <Skeleton width="7rem" height="1rem" />
              </div>
              <div className="void-orders-meta-item">
                <span className="void-orders-meta-label"><Skeleton width="4rem" height="0.75rem" /></span>
                <Skeleton width="5rem" height="1rem" />
              </div>
              <div className="void-orders-meta-item">
                <span className="void-orders-meta-label"><Skeleton width="3rem" height="0.75rem" /></span>
                <Skeleton width="5rem" height="1rem" />
              </div>
              <div className="void-orders-meta-item">
                <span className="void-orders-meta-label"><Skeleton width="3rem" height="0.75rem" /></span>
                <Skeleton width="2rem" height="1rem" />
              </div>
            </div>
          </div>
        </Card>
        {/* Line items card */}
        <Card shadow="sm" className="void-orders-section">
          <Skeleton width="6rem" height="1.25rem" />
          <table className="void-orders-lines-table">
            <thead>
              <tr>
                <Localized id="void-orders-line-sku"><th>SKU</th></Localized>
                <Localized id="void-orders-line-name"><th>Name</th></Localized>
                <Localized id="void-orders-line-qty"><th>Qty</th></Localized>
                <Localized id="void-orders-line-unit-price"><th>Unit Price</th></Localized>
                <Localized id="void-orders-line-total"><th>Total</th></Localized>
              </tr>
            </thead>
            <tbody>{Array.from({ length: 4 }).map((_, i) => (
                <tr key={i}>
                  <td><Skeleton width="4rem" height="1rem" /></td>
                  <td><Skeleton width="8rem" height="1rem" /></td>
                  <td><Skeleton width="2rem" height="1rem" /></td>
                  <td><Skeleton width="4rem" height="1rem" /></td>
                  <td><Skeleton width="4rem" height="1rem" /></td>
                </tr>
              ))}
</tbody>
          </table>
        </Card>
      </div>
    ) : detailError ? (
      // NOT "Order not found." — the read never answered, so the sale may well exist.
      <Card shadow="sm">
        <div className="void-orders-error" role="alert">
          <p>{detailError}</p>
          <Localized id="void-orders-go-back">
            <Button variant="secondary" onClick={backToList}>Go back</Button>
          </Localized>
        </div>
      </Card>
    ) : !detail ? (
      <Card shadow="sm">
        <div className="void-orders-error">
          <Localized id="void-orders-not-found">
            <p>Order not found.</p>
          </Localized>
          <Localized id="void-orders-go-back">
            <Button variant="secondary" onClick={backToList}>Go back</Button>
          </Localized>
        </div>
      </Card>
    ) : (
      <div className="void-orders-detail">
        {/* Order summary card */}
        <Card shadow="sm">
          <div className="void-orders-detail-summary">
            <div className="void-orders-detail-header">
              <Localized id="void-orders-detail-heading" vars={{ id: detail.id.slice(0, 8) }}>
                <h2 className="void-orders-detail-id">Order {detail.id.slice(0, 8)}</h2>
              </Localized>
              <Badge variant={statusBadgeVariant(detail.status)}>
                <Localized id={statusLabelFluentId(detail.status)}>
                  <span>{detail.status}</span>
                </Localized>
              </Badge>
            </div>

            <div className="void-orders-detail-meta">
              <div className="void-orders-meta-item">
                <Localized id="void-orders-meta-date">
                  <span className="void-orders-meta-label">Date</span>
                </Localized>
                <span className="void-orders-meta-value">{formatDate(detail.createdAt, storeTz, numLocale)}</span>
              </div>
              <div className="void-orders-meta-item">
                <Localized id="void-orders-meta-payment">
                  <span className="void-orders-meta-label">Payment</span>
                </Localized>
                <span className="void-orders-meta-value">{detail.paymentMethod ?? '\u2014'}</span>
              </div>
              <div className="void-orders-meta-item">
                <Localized id="void-orders-meta-total">
                  <span className="void-orders-meta-label">Total</span>
                </Localized>
                <span className="void-orders-meta-value void-orders-meta-value--total">{formatMoney(detail.total)}</span>
              </div>
              <div className="void-orders-meta-item">
                <Localized id="void-orders-meta-items">
                  <span className="void-orders-meta-label">Items</span>
                </Localized>
                <span className="void-orders-meta-value">{detail.lineCount}</span>
              </div>
            </div>
          </div>
        </Card>

        {/* Line items */}
        <Card shadow="sm" className="void-orders-section">
          <Localized id="void-orders-line-items-title">
            <h3 className="void-orders-section-title">Line Items</h3>
          </Localized>
          <Localized id="void-orders-line-items-aria" attrs={{ 'aria-label': true }}>
            <table className="void-orders-lines-table" aria-label={l10n.getString('order-line-items-aria')}>
              <thead>
                <tr>
                  <Localized id="void-orders-line-sku">
                    <th>SKU</th>
                  </Localized>
                  <Localized id="void-orders-line-qty">
                    <th>Qty</th>
                  </Localized>
                  <Localized id="void-orders-line-unit-price">
                    <th>Unit Price</th>
                  </Localized>
                  <Localized id="void-orders-line-total">
                    <th>Total</th>
                  </Localized>
                </tr>
              </thead>
              <tbody>{detail.lines.map((line, i) => (
                  <tr key={i}>
                    <td className="void-orders-cell-mono">{line.sku}</td>
                    <td>{line.qty}</td>
                    <td>{formatMoney(line.unit_price)}</td>
                    <td className="void-orders-cell-total">
                      {formatMoney({
                        minor_units: line.line_total.minor_units,
                        currency: line.unit_price.currency,
                      })}
                    </td>
                  </tr>
                ))}
</tbody>
            </table>
          </Localized>
        </Card>

        {/* Void action (only for Active sales) */}
        {canVoid && (
          <Card shadow="sm" className="void-orders-section void-orders-void-section">
            <Localized id="void-orders-void-section-title">
              <h3 className="void-orders-section-title void-orders-section-title--danger">
                Void Order
              </h3>
            </Localized>
            <Localized id="void-orders-void-description">
              <p className="void-orders-void-desc">
                This will cancel the order, restore all items to inventory,
                and create an immutable audit log entry. This action cannot
                be undone.
              </p>
            </Localized>

            {/* Reason picker */}
            <div className="void-orders-reason-group">
              <Localized id="void-orders-reason-label">
                <label className="void-orders-reason-label" htmlFor="void-reason-select">
                  Reason for void
                </label>
              </Localized>
              <select
                id="void-reason-select"
                className="void-orders-reason-select"
                value={voidReason}
                onChange={(e) => {
                  setVoidReason(e.target.value);
                  setVoidError(null);
                }}
                aria-describedby="void-reason-desc"
              >
                <Localized id="void-orders-reason-select">
                  <option value="">Select a reason…</option>
                </Localized>
                {VOID_REASONS.map((r) => (
                  <option key={r.value} value={r.value}>
                    {l10n.getString(r.id)}
                  </option>
                ))}
              </select>

              {voidReason === 'other' && (
                 
                <Localized id="void-orders-reason-placeholder" attrs={{ placeholder: true }}>
                  <input
                    type="text"
                    className="void-orders-reason-input"
                    placeholder="Enter the reason for voiding this order…"
                    aria-label={reasonAriaLabel}
                    value={customReason}
                    onChange={(e) => {
                      setCustomReason(e.target.value);
                      setVoidError(null);
                    }}
                  />
                </Localized>
              )}
            </div>

            {voidError && (
              <div className="void-orders-void-error" role="alert">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="16" height="16" aria-hidden="true">
                  <circle cx="12" cy="12" r="10" />
                  <line x1="15" y1="9" x2="9" y2="15" />
                  <line x1="9" y1="9" x2="15" y2="15" />
                </svg>
                {voidError}
              </div>
            )}

            {voidSuccess && (
              <div className="void-orders-void-success" role="status">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="16" height="16" aria-hidden="true">
                  <path d="M22 11.08V12a10 10 0 1 1-5.93-9.14" />
                  <polyline points="22 4 12 14.01 9 11.01" />
                </svg>
                {voidSuccess}
              </div>
            )}

            <div className="void-orders-void-actions">
              <Localized id="void-orders-cancel">
                <Button variant="ghost" onClick={backToList}>
                  <span>Cancel</span>
                </Button>
              </Localized>
              <Button
                variant="danger"
                onClick={handleVoid}
                loading={voiding}
                disabled={!voidReason || (voidReason === 'other' && !customReason.trim())}
              >
                {voiding ? (
                  <Localized id="void-orders-confirm-voiding">
                    <span>Voiding…</span>
                  </Localized>
                ) : (
                  <Localized id="void-orders-confirm">
                    <span>Confirm Void</span>
                  </Localized>
                )}
              </Button>
            </div>
          </Card>
        )}

        {/* Already voided notice */}
        {detail.status === 'voided' && (
          <Card shadow="sm" className="void-orders-section">
            <div className="void-orders-voided-notice">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="20" height="20" aria-hidden="true">
                <circle cx="12" cy="12" r="10" />
                <line x1="15" y1="9" x2="9" y2="15" />
                <line x1="9" y1="9" x2="15" y2="15" />
              </svg>
              <Localized id="void-orders-voided-notice">
                <span>This order has been voided.</span>
              </Localized>
            </div>
          </Card>
        )}
      </div>
    )}
  </div>
  );
}

/** Void orders screen — lists active, completed, and pending sales with reason selection and manager-authorised voiding. */
export default function VoidOrdersScreen({ initialSaleId }: VoidOrdersScreenProps) {
  const { l10n } = useLocalization();
  const { sessionToken } = useWorkspace();
  // REP-03 anchor: the store's zone, never the device's (round 96).
  const storeTz = useStoreTimezone(sessionToken);
  const numLocale = Array.from((l10n.bundles ?? []) as Iterable<{ locales?: string[] }>)[0]?.locales?.[0] ?? 'en-US';
  // Field names live in attribute-only messages; see attributeLabel above.
  const searchAriaLabel = attributeLabel(l10n, 'void-orders-search-aria');
  const reasonAriaLabel = attributeLabel(l10n, 'void-orders-reason-aria');

  // Data
  const [sales, setSales] = useState<SaleListItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Filters
  const [searchQuery, setSearchQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<FilterStatus>('all');

  // Detail view
  const [viewMode, setViewMode] = useState<ViewMode>(initialSaleId ? 'detail' : 'list');
  const [activeSaleId, setActiveSaleId] = useState<string | null>(initialSaleId ?? null);
  const [detail, setDetail] = useState<SaleDetail | null>(null);
  // The DETAIL read's own failure. `detail === null` alone cannot tell "this sale does
  // not exist" from "we could not read it", and the render turns null into the
  // authoritative sentence "Order not found." — a claim about the database made from a
  // read that never answered.
  const [detailError, setDetailError] = useState<string | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);

  // Void flow
  const [voidReason, setVoidReason] = useState('');
  const [customReason, setCustomReason] = useState('');
  const [voiding, setVoiding] = useState(false);
  const [voidError, setVoidError] = useState<string | null>(null);
  const [voidSuccess, setVoidSuccess] = useState<string | null>(null);

  // ── Load sales ──────────────────────────────────────────────────

  const loadSales = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      // ADR #7: with a workspace session, read through the session's store. This screen already
      // voided through voidSaleScoped, so before this the write and the read could resolve to
      // different stores -- the cashier acted as one workspace and saw another's order list.
      // R3 bounded, matching SalesHistoryScreen. Omitting `limit` here sent
      // `None` down to `list_sales_with_history_cap_bounded`, whose LIMIT is
      // only appended when a limit is given (sales_crud.rs:308-314) -- so the
      // session path read EVERY sale inside the tier window into memory, while
      // the same store's history screen read at most 500. The store clamps to
      // 1000, so this is a count ceiling, not a page: no offset, and the list
      // still renders complete up to the ceiling.
      // No session token rejects into the catch below: the unscoped
      // list_sales door was deleted with its wrapper (92240ba7e), so
      // there is no session-free read to fall back to.
      const { sales: items } = sessionToken
        ? await listSalesScoped(sessionToken, VOID_ORDERS_FETCH_LIMIT)
        : await Promise.reject(new Error('sales read unavailable: no session token'));
      setSales(asArray<typeof items[number]>(items));
    } catch (err) {
      setError(l10nErrorMessage(err, l10n, 'void-orders-error-load'));
    } finally {
      setLoading(false);
    }
  }, [l10n, sessionToken]);

  useEffect(() => { loadSales(); }, [loadSales]);

  // Load detail when a sale is selected.
  useEffect(() => {
    if (!activeSaleId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setDetailLoading(true);
    (async () => {
      try {
        // ADR #7, same reason as loadSales. sessionToken joins the deps so a workspace switch
        // re-reads the detail from the newly-resolved store instead of leaving the old one on
        // screen -- without it the effect would keep showing a sale from the previous workspace.
        const sale = sessionToken
          ? await getSaleScoped(sessionToken, activeSaleId)
          : await Promise.reject(new Error('sales read unavailable: no session token'));
        if (!cancelled) {
          setDetail(sale);
          setDetailError(null);
        }
      } catch (err) {
        if (!cancelled) {
          setDetail(null);
          setDetailError(l10nErrorMessage(err, l10n, 'void-orders-error-load'));
        }
      } finally {
        if (!cancelled) setDetailLoading(false);
      }
    })();
    return () => { cancelled = true; };
  }, [activeSaleId, sessionToken, l10n]);

  // ── Open initial sale if provided ────────────────────────────────

  useEffect(() => {
    if (initialSaleId && sales.length > 0) {
      const exists = sales.some((s) => s.id === initialSaleId);
      if (exists) {
        setActiveSaleId(initialSaleId);
        setViewMode('detail');
      }
    }
  }, [initialSaleId, sales]);

  // ── Filtered sales ──────────────────────────────────────────────

  const filteredSales = useMemo(() => {
    let items = sales;

    if (statusFilter !== 'all') {
      items = items.filter((s) => s.status === statusFilter);
    }

    if (searchQuery.trim()) {
      const q = searchQuery.trim().toLowerCase();
      items = items.filter(
        (s) =>
          s.id.toLowerCase().includes(q) ||
          (s.paymentMethod ?? '').toLowerCase().includes(q),
      );
    }

    return items;
  }, [sales, statusFilter, searchQuery]);

  // R3: bounded list data path — the table below renders one page of the
  // filtered set through the shared policy, not every fetched sale.
  const { page, total, pageItems, setPage, resetPage } = usePagedList(filteredSales);

  // A new filter or query is a new result set, so the pager returns to page 1.
  useEffect(() => { resetPage(); }, [statusFilter, searchQuery, resetPage]);

  // ── Void handler ────────────────────────────────────────────────

  // Re-entry guard. `voiding` is React state and commits on the NEXT render, so the second
  // dispatch of a real double tap still enters this handler. `void_sale` is a compare-and-set
  // (`WHERE id = ?2 AND status = 'active'`, rows == 0 -> Conflict, sales_lifecycle.rs:903-914),
  // so the replay is REFUSED -- and the catch reports `void-orders-error-void`, i.e. "failed to
  // void" over a sale that was voided. Taken AFTER the reason validation above, which returns
  // before the `finally` that clears the flag.
  const voidPendingRef = useRef(false);

  const handleVoid = useCallback(async () => {
    if (!activeSaleId || !detail) return;

    const reason = voidReason === 'other' ? customReason.trim() : voidReason;
    if (!reason) {
      setVoidError(l10n.getString('void-orders-error-reason'));
      return;
    }

    if (voidPendingRef.current) return;
    voidPendingRef.current = true;
    setVoiding(true);
    setVoidError(null);
    setVoidSuccess(null);

    try {
      await voidSaleScoped(sessionToken!, activeSaleId, reason);
      setVoidSuccess(l10n.getString('void-orders-success-voided'));
      setVoidError(null);
      setVoidReason('');
      setCustomReason('');
      // Refresh just the detail without a full list reload to avoid flicker. Scoped, so the
      // row the cashier just voided is re-read from the same store the void was written to.
      const updated = await getSaleScoped(sessionToken!, activeSaleId);
      if (updated) setDetail(updated);
    } catch (err) {
      setVoidError(l10nErrorMessage(err, l10n, 'void-orders-error-void'));
    } finally {
      voidPendingRef.current = false;
      setVoiding(false);
    }
    // sessionToken is read by the voidSaleScoped call above and was missing from these deps;
    // session?.user_id was listed but is never read anywhere in this body, so it is dropped --
    // eslint only reported the missing token until the token was added, because the rule
    // surfaces one problem per hook. Same shape as SalesHistoryScreen.handleConfirmVoid, and
    // the same audit-trail consequence: a void presented under a stale session is recorded
    // against the wrong cashier.
    //
    // The gap this comment used to leave open -- the post-void refresh calling the UNSCOPED
    // getSale() while the write beside it was scoped -- is closed: reads now follow ADR #7 in
    // loadSales, the detail effect, and here. It understated the problem too, describing one
    // unscoped call when the screen had three (list, initial detail, refresh), so the write
    // was scoped while everything the cashier could see came from the ambient store.
    // Line numbers are deliberately not cited: they had already drifted by six.
  }, [activeSaleId, detail, voidReason, customReason, l10n, sessionToken]);


  const openDetail = useCallback((id: string) => {
    setActiveSaleId(id);
    setViewMode('detail');
    setVoidError(null);
    setVoidSuccess(null);
    setVoidReason('');
    setCustomReason('');
  }, []);

  const backToList = useCallback(() => {
    setViewMode('list');
    setActiveSaleId(null);
    setDetail(null);
    setVoidError(null);
    setVoidSuccess(null);
    setVoidReason('');
    setCustomReason('');
  }, []);

  // ── Render: List view ──────────────────────────────────────────

  if (viewMode === 'list') {
    return (
      <VoidOrdersListView
        l10n={l10n}
        searchAriaLabel={searchAriaLabel}
        searchQuery={searchQuery}
        setSearchQuery={setSearchQuery}
        statusFilter={statusFilter}
        setStatusFilter={setStatusFilter}
        loading={loading}
        error={error}
        sales={sales}
        filteredSales={filteredSales}
        pageItems={pageItems}
        page={page}
        total={total}
        setPage={setPage}
        openDetail={openDetail}
        storeTz={storeTz}
        numLocale={numLocale}
        loadSales={loadSales}
      />
    );
  }

  // ── Render: Detail view ────────────────────────────────────────

  const canVoid = detail?.status === 'active';

  return (
    <VoidOrdersDetailView
      l10n={l10n}
      backToList={backToList}
      detailLoading={detailLoading}
      detailError={detailError}
      detail={detail}
      storeTz={storeTz}
      numLocale={numLocale}
      canVoid={canVoid}
      voidReason={voidReason}
      setVoidReason={setVoidReason}
      customReason={customReason}
      setCustomReason={setCustomReason}
      voiding={voiding}
      voidError={voidError}
      setVoidError={setVoidError}
      voidSuccess={voidSuccess}
      handleVoid={handleVoid}
      reasonAriaLabel={reasonAriaLabel}
    />
  );
}
