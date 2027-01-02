//! Shift Management Screen
//!
//! Displays the active shift status, a list of all shifts with
//! reconciliation details, and allows opening/closing shifts.

import { useState, useCallback, useEffect, useRef, type RefObject } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import { l10nErrorMessage } from '@/utils/app-error';
import { useCurrency } from '@/contexts/CurrencyContext';
import { useAnimatedModal } from '@/hooks/useAnimatedModal';
import { useFocusTrap } from '@/hooks/useFocusTrap';
// The shared answered-or-unknown read contract. Four screens each grew their own copy
// before this moved to ui/src/utils/settle-read.ts.
import { settleRead } from '@/utils/settle-read';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { EmptyState } from '@/components';
import { NoShiftsIcon } from '@/components/EmptyStateIllustrations';
import { Skeleton } from '@/components/Skeleton';
import { formatMoney, minorUnitExponent, parseBalanceInput } from '@/types/domain';
import {
  listShiftsScoped,
  openShiftScoped,
  closeShiftScoped,
  getActiveShiftScoped,
  getShiftReportScoped,
  getShiftExpectedCashScoped,
  createCashPayoutScoped,
  type ShiftDto,
  type ShiftExpectedCashDto,
  type ShiftReportDto,

} from '@/api/shifts';
import './ShiftManagementScreen.css';

// ── Format helper ───────────────────────────────────────────────────

const fmt = (minor: number, currency = 'USD') =>
  formatMoney({ minor_units: minor, currency });

// ── Presentational subcomponents ────────────────────────────────────
//
// Extracted from the screen component so each piece owns its own
// conditional rendering; the screen keeps state, reads, writes and the
// superseded-load guard, and passes plain props down. DOM, class names,
// Fluent ids and handler behaviour are unchanged by the move.

type L10n = ReturnType<typeof useLocalization>['l10n'];
type PanelRef = RefObject<HTMLDivElement | null>;
type FormatDate = (iso: string) => string;

/** Animation phase of one modal, as `useAnimatedModal` reports it. */
interface ModalPhase {
  mounted: boolean;
  exiting: boolean;
}

/** A nullable money figure, or the dash the screen prints for "no figure". */
const moneyOrDash = (minor: number | null, currency: string) =>
  minor !== null ? fmt(minor, currency) : '—';

/** Colour class for a cash difference: short, over, or neither. */
function diffClassName(diff: number | null): string {
  if (diff !== null && diff < 0) return 'shift-mgmt-diff--negative';
  if (diff !== null && diff > 0) return 'shift-mgmt-diff--positive';
  return '';
}

/** The Over/Short tag beside a non-zero cash difference. */
function CashDifferenceTag({ diff }: { diff: number | null }) {
  if (diff === null || diff === 0) return null;
  return (
    <span className="shift-mgmt-tag">
      <Localized id={diff > 0 ? 'shift-tag-over' : 'shift-tag-short'}>
        <span>{diff > 0 ? 'Over' : 'Short'}</span>
      </Localized>
    </span>
  );
}

/** Open/Closed status pill, shared by the history table and the detail grid. */
function ShiftStatusBadge({ status }: { status: string }) {
  return (
    <span className={`shift-mgmt-status-badge shift-mgmt-status-badge--${status}`}>
      <Localized id={status === 'open' ? 'shift-status-open' : 'shift-status-closed'}>
        <span>{status === 'open' ? 'Open' : 'Closed'}</span>
      </Localized>
    </span>
  );
}

/** Amount placeholder in the active currency's precision. */
const amountPlaceholder = (currency: string, withDecimals: string, wholeUnits: string) =>
  minorUnitExponent(currency) > 0 ? withDecimals : wholeUnits;

/**
 * Whether the close submit is disabled: no count typed, an unparseable
 * count, or a negative one. Parsed once here; the button used to parse
 * the same input twice inline.
 */
function closeShiftSubmitDisabled(closingBalance: string, currency: string): boolean {
  const trimmed = closingBalance.trim();
  if (!trimmed) return true;
  const parsed = parseBalanceInput(trimmed, currency);
  return parsed === null || parsed < 0;
}

const localeOf = (l10n: L10n) => [...l10n.bundles][0]?.locales[0] ?? 'en-US';

const formatShiftTime = (iso: string, locale: string) =>
  new Date(iso).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' });

const formatShiftDateTime = (iso: string, locale: string) =>
  new Date(iso).toLocaleString(locale, {
    month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit',
  });

interface ShiftModalFocusTraps {
  open: ModalPhase;
  payout: ModalPhase;
  close: ModalPhase;
  closedSummary: ModalPhase;
  detail: ModalPhase;
  onEscapeOpen: () => void;
  onEscapePayout: () => void;
  onEscapeClose: () => void;
  onEscapeClosedSummary: () => void;
  onEscapeDetail: () => void;
}

/**
 * Panel refs and focus traps for the screen's five modals. A trap is
 * active only while its modal is mounted and not exiting, exactly as
 * the inline `useFocusTrap` calls this replaces had it.
 */
function useShiftModalFocusTraps(args: ShiftModalFocusTraps) {
  const openPanelRef = useRef<HTMLDivElement>(null);
  const payoutPanelRef = useRef<HTMLDivElement>(null);
  const closePanelRef = useRef<HTMLDivElement>(null);
  const closedSumPanelRef = useRef<HTMLDivElement>(null);
  const detailPanelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(openPanelRef, args.open.mounted && !args.open.exiting, args.onEscapeOpen);
  useFocusTrap(payoutPanelRef, args.payout.mounted && !args.payout.exiting, args.onEscapePayout);
  useFocusTrap(closePanelRef, args.close.mounted && !args.close.exiting, args.onEscapeClose);
  useFocusTrap(closedSumPanelRef, args.closedSummary.mounted && !args.closedSummary.exiting, args.onEscapeClosedSummary);
  useFocusTrap(detailPanelRef, args.detail.mounted && !args.detail.exiting, args.onEscapeDetail);
  return { openPanelRef, payoutPanelRef, closePanelRef, closedSumPanelRef, detailPanelRef };
}

function ShiftLoadingSkeleton({ loading }: { loading: boolean }) {
  if (!loading) return null;
  return (
    <div className="shift-mgmt-loading-skeleton">
      {/* Active shift card skeleton */}
      <Card shadow="md" className="shift-mgmt-active-card">
        <div className="shift-mgmt-active-header">
          <Skeleton variant="block" width="7rem" height="1.25rem" />
          <div style={{ display: 'flex', gap: 'var(--space-2)' }}>
            <Skeleton variant="block" width="7rem" height="2rem" />
            <Skeleton variant="block" width="7rem" height="2rem" />
          </div>
        </div>
        <div className="shift-mgmt-active-details">
          {Array.from({ length: 6 }).map((_, i) => (
            <div key={i} className="shift-mgmt-active-stat">
              <Skeleton variant="text" width="3rem" />
              <Skeleton variant="text" width="5rem" />
            </div>
          ))}
        </div>
      </Card>

      {/* Table skeleton */}
      <Card shadow="sm" className="shift-mgmt-table-card">
        <Skeleton variant="block" width="8rem" height="1.25rem" style={{ marginBottom: 'var(--space-3)' }} />
        <div className="shift-mgmt-table-wrap">
          <table className="shift-mgmt-table" aria-hidden="true">
            <thead>
              <tr>
                <Localized id="shift-table-status"><th>Status</th></Localized>
                <Localized id="shift-table-opened"><th>Opened</th></Localized>
                <Localized id="shift-table-closed"><th>Closed</th></Localized>
                <Localized id="shift-table-opening"><th>Opening</th></Localized>
                <Localized id="shift-table-counted"><th>Counted</th></Localized>
                <Localized id="shift-table-expected"><th>Expected</th></Localized>
                <Localized id="shift-table-diff"><th>Diff</th></Localized>
                <Localized id="shift-table-sales"><th>Sales</th></Localized>
                <Localized id="shift-table-actions"><th>Actions</th></Localized>
              </tr>
            </thead>
            <tbody>{Array.from({ length: 4 }).map((_, i) => (
                <tr key={i}>
                  <td><Skeleton variant="block" width="3.5rem" height="1.25rem" /></td>
                  <td><Skeleton variant="text" width="7rem" /></td>
                  <td><Skeleton variant="text" width="7rem" /></td>
                  <td><Skeleton variant="text" width="4rem" /></td>
                  <td><Skeleton variant="text" width="4rem" /></td>
                  <td><Skeleton variant="text" width="4rem" /></td>
                  <td><Skeleton variant="text" width="4rem" /></td>
                  <td><Skeleton variant="text" width="4rem" /></td>
                  <td><Skeleton variant="block" width="2.5rem" height="1.25rem" /></td>
                </tr>
              ))}
</tbody>
          </table>
        </div>
      </Card>
    </div>
  );
}

interface ActiveShiftCardProps {
  shift: ShiftDto | null;
  /** A closed-shift summary is showing; the active card stands down for it. */
  hidden: boolean;
  l10n: L10n;
  currency: string;
  time: FormatDate;
  onRecordPayout: () => void;
  onCloseShift: () => void;
}

function ActiveShiftCard({ shift, hidden, l10n, currency, time, onRecordPayout, onCloseShift }: ActiveShiftCardProps) {
  if (!shift || hidden) return null;
  const activeShift = shift;
  return (
    <Card shadow="md" className="shift-mgmt-active-card">
      <div className="shift-mgmt-active-header">
        <div className="shift-mgmt-active-info">
          <span className="shift-mgmt-active-dot" />
          <Localized id="shift-active-label">
            <span className="shift-mgmt-active-label">Active Shift</span>
          </Localized>
        </div>
        <div className="shift-mgmt-active-actions">
          <Localized id="shift-btn-payout">
            <button
              type="button"
              className="shift-mgmt-payout-btn"
              onClick={onRecordPayout}
              aria-label={l10n.getString('shift-btn-payout-label')}
            >
              Record Payout
            </button>
          </Localized>
          <Localized id="shift-btn-close">
            <button
              type="button"
              className="shift-mgmt-close-btn"
              onClick={onCloseShift}
              aria-label={l10n.getString('shift-btn-close-label')}
            >
              Close Shift
            </button>
          </Localized>
        </div>
      </div>
      <div className="shift-mgmt-active-details">
        <div className="shift-mgmt-active-stat">
          <Localized id="shift-stat-since">
            <span className="shift-mgmt-stat-label">Since</span>
          </Localized>
          <span className="shift-mgmt-stat-value">
            {time(activeShift.openedAt)}
          </span>
        </div>
        <div className="shift-mgmt-active-stat">
          <Localized id="shift-opening-balance">
            <span className="shift-mgmt-stat-label">Opening Balance</span>
          </Localized>
          <span className="shift-mgmt-stat-value">
            {fmt(activeShift.openingBalanceMinor, currency)}
          </span>
        </div>
        <div className="shift-mgmt-active-stat">
          <Localized id="shift-stat-sales">
            <span className="shift-mgmt-stat-label">Sales</span>
          </Localized>
          <span className="shift-mgmt-stat-value">
            {fmt(activeShift.totalSalesMinor, currency)}
          </span>
        </div>
        <div className="shift-mgmt-active-stat">
          <Localized id="shift-stat-cash-sales">
            <span className="shift-mgmt-stat-label">Cash Sales</span>
          </Localized>
          <span className="shift-mgmt-stat-value">
            {fmt(activeShift.totalCashMinor, currency)}
          </span>
        </div>
        <div className="shift-mgmt-active-stat">
          <Localized id="shift-stat-card-sales">
            <span className="shift-mgmt-stat-label">Card Sales</span>
          </Localized>
          <span className="shift-mgmt-stat-value">
            {fmt(activeShift.totalCardMinor, currency)}
          </span>
        </div>
        <div className="shift-mgmt-active-stat">
          <Localized id="shift-stat-transactions">
            <span className="shift-mgmt-stat-label">Transactions</span>
          </Localized>
          <span className="shift-mgmt-stat-value">
            <Localized id={activeShift.totalSalesMinor > 0 ? 'shift-stat-active' : 'shift-stat-none'}>{activeShift.totalSalesMinor > 0 ? 'Active' : 'None'}</Localized>
          </span>
        </div>
      </div>
    </Card>
  );
}

interface ActiveShiftUnknownCardProps {
  unknown: boolean;
  hidden: boolean;
  onRetry: () => void;
}

function ActiveShiftUnknownCard({ unknown, hidden, onRetry }: ActiveShiftUnknownCardProps) {
  if (!unknown || hidden) return null;
  /* The screen does NOT know whether a shift is open. That is not the
     same claim as "none is open", so this branch is deliberately
     separate from the banner below and offers Reload rather than Open
     Shift -- opening here would be the exact wrong action. Reuses the
     copy the screen already ships and the one error class it already
     owns, so no new Fluent key and no new sheet rule. */
  return (
    <Card shadow="sm" className="shift-mgmt-no-active">
      <div className="shift-mgmt-no-active-content">
        <div className="shift-mgmt-modal-error" role="alert">
          <Localized id="shift-load-error">
            <span>Failed to load shifts</span>
          </Localized>
        </div>
        {/* Direct child of the flex row so the sheet's existing
            `.shift-mgmt-no-active-content > button { margin-left: auto }`
            pushes it right with no new rule. */}
        <Button variant="secondary" onClick={onRetry}>
          <Localized id="retry"><span>Retry</span></Localized>
        </Button>
      </div>
    </Card>
  );
}

interface NoActiveShiftBannerProps {
  shift: ShiftDto | null;
  unknown: boolean;
  hidden: boolean;
  onOpenShift: () => void;
}

function NoActiveShiftBanner({ shift, unknown, hidden, onOpenShift }: NoActiveShiftBannerProps) {
  if (shift || unknown || hidden) return null;
  return (
    <Card shadow="sm" className="shift-mgmt-no-active">
      <div className="shift-mgmt-no-active-content">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" width="32" height="32" aria-hidden="true">
          <circle cx="12" cy="12" r="10" />
          <line x1="12" y1="8" x2="12" y2="12" />
          <line x1="12" y1="16" x2="12.01" y2="16" />
        </svg>
        <div>
          <Localized id="shift-no-active-title">
            <p className="shift-mgmt-no-active-title">No active shift</p>
          </Localized>
          <Localized id="shift-no-active-sub">
            <p className="shift-mgmt-no-active-sub">
              Open a shift to start tracking cashier sessions.
            </p>
          </Localized>
        </div>
        <Localized id="shift-btn-open">
          <Button onClick={onOpenShift}>
            Open Shift
          </Button>
        </Localized>
      </div>
    </Card>
  );
}

interface ShiftHistoryRowProps {
  shift: ShiftDto;
  l10n: L10n;
  currency: string;
  dateTime: FormatDate;
  onView: (shift: ShiftDto) => void;
}

function ShiftHistoryRow({ shift: s, l10n, currency, dateTime, onView }: ShiftHistoryRowProps) {
  const diff = s.cashDifferenceMinor;
  return (
    <tr className={s.status === 'open' ? 'shift-mgmt-row--open' : ''}>
      <td>
        <ShiftStatusBadge status={s.status} />
      </td>
      <td className="shift-mgmt-cell-date">{dateTime(s.openedAt)}</td>
      <td className="shift-mgmt-cell-date">
        {s.closedAt ? dateTime(s.closedAt) : '—'}
      </td>
      <td className="shift-mgmt-cell-mono">{fmt(s.openingBalanceMinor, currency)}</td>
      <td className="shift-mgmt-cell-mono">
        {moneyOrDash(s.closingBalanceMinor, currency)}
      </td>
      <td className="shift-mgmt-cell-mono">
        {moneyOrDash(s.expectedCashMinor, currency)}
      </td>
      <td className={`shift-mgmt-cell-mono ${diffClassName(diff)}`}>
        {moneyOrDash(diff, currency)}
        <CashDifferenceTag diff={diff} />
      </td>
      <td className="shift-mgmt-cell-mono">{fmt(s.totalSalesMinor, currency)}</td>
      <td>
        <Localized id="shift-btn-view">
          <button
            type="button"
            className="shift-mgmt-view-btn"
            onClick={() => onView(s)}
            aria-label={l10n.getString('shift-btn-view')}
          >
            View
          </button>
        </Localized>
      </td>
    </tr>
  );
}

interface ShiftHistoryCardProps {
  shifts: ShiftDto[];
  shiftsUnknown: boolean;
  l10n: L10n;
  currency: string;
  dateTime: FormatDate;
  onView: (shift: ShiftDto) => void;
  onRetry: () => void;
}

function ShiftHistoryCard({ shifts, shiftsUnknown, l10n, currency, dateTime, onView, onRetry }: ShiftHistoryCardProps) {
  return (
    <Card shadow="sm" className="shift-mgmt-table-card">
      <Localized id="shift-table-title">
        <h2 className="shift-mgmt-table-title">Shift History</h2>
      </Localized>

      {/* An unanswered list read must not render the empty state: "no shifts"
          is a claim about the store, and "we could not ask" is a different one. */}
      {shiftsUnknown ? (
        <div className="shift-mgmt-empty">
          <div className="shift-mgmt-modal-error" role="alert">
            <Localized id="shift-load-error">
              <span>Failed to load shifts</span>
            </Localized>
          </div>
          <Button variant="secondary" onClick={onRetry}>
            <Localized id="retry"><span>Retry</span></Localized>
          </Button>
        </div>
      ) : shifts.length === 0 ? (
        <div className="shift-mgmt-empty">
          <EmptyState
            icon={<NoShiftsIcon />}
            title={requiredLocalized(l10n, 'shift-empty')}
          />
        </div>
      ) : (
        <div className="shift-mgmt-table-wrap">
          <table className="shift-mgmt-table" aria-label={l10n.getString('shift-table-label')}>
            <thead>
              <tr>
                <Localized id="shift-table-status"><th>Status</th></Localized>
                <Localized id="shift-table-opened"><th>Opened</th></Localized>
                <Localized id="shift-table-closed"><th>Closed</th></Localized>
                <Localized id="shift-table-opening"><th>Opening</th></Localized>
                <Localized id="shift-table-counted"><th>Counted</th></Localized>
                <Localized id="shift-table-expected"><th>Expected</th></Localized>
                <Localized id="shift-table-diff"><th>Diff</th></Localized>
                <Localized id="shift-table-sales"><th>Sales</th></Localized>
                <Localized id="shift-table-actions"><th>Actions</th></Localized>
              </tr>
            </thead>
            <tbody>
              {shifts.map((s) => (
                <ShiftHistoryRow
                  key={s.id}
                  shift={s}
                  l10n={l10n}
              currency={currency}
                  dateTime={dateTime}
                  onView={onView}
                />
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  );
}

interface OpenShiftModalProps {
  phase: ModalPhase;
  panelRef: PanelRef;
  l10n: L10n;
  error: string | null;
  saving: boolean;
  openingBalance: string;
  onOpeningBalanceChange: (value: string) => void;
  onClose: () => void;
  onSubmit: () => void;
}

function OpenShiftModal({ phase, panelRef, l10n, error, saving, openingBalance, onOpeningBalanceChange, onClose, onSubmit }: OpenShiftModalProps) {
  if (!phase.mounted) return null;
  return (
    <div className={`shift-mgmt-overlay${phase.exiting ? ' shift-overlay-exit' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('shift-modal-open-label')}>
      <div ref={panelRef} className={`shift-mgmt-modal${phase.exiting ? ' shift-modal-exit' : ''}`}>
        <div className="shift-mgmt-modal-header">
          <Localized id="shift-modal-open-title">
            <h2>Open Shift</h2>
          </Localized>
          <button
            type="button"
            className="shift-mgmt-modal-close"
            onClick={onClose}
            aria-label={l10n.getString('close')}
            disabled={saving}
          >
            &times;
          </button>
        </div>
        <div className="shift-mgmt-modal-body">
          {error && (
            <div className="shift-mgmt-modal-error" role="alert">{error}</div>
          )}
          <div className="shift-mgmt-field shift-mgmt-field--horizontal">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- @fluent/react Localized wrapper */}
            <label htmlFor="open-balance" className="shift-mgmt-label">
              <Localized id="shift-open-balance-label">
                <span>Opening balance</span>
              </Localized>
            </label>
            <Localized id="shift-open-balance-placeholder" attrs={{ placeholder: true }}>
              <input
                id="open-balance"
                type="number"
                step="any"
                className="shift-mgmt-input"
                min="0"
                value={openingBalance}
                onChange={(e) => onOpeningBalanceChange(e.target.value)}
                aria-label={l10n.getString('shift-field-opening-balance')}
                disabled={saving}
              />
            </Localized>
          </div>
        </div>
        <div className="shift-mgmt-modal-actions">
          <Localized id="shift-btn-cancel">
            <Button variant="ghost" onClick={onClose} disabled={saving}>
              Cancel
            </Button>
          </Localized>
          <Localized id="shift-btn-open">
            <Button variant="primary" onClick={onSubmit} loading={saving}>
              Open Shift
            </Button>
          </Localized>
        </div>
      </div>
    </div>
  );
}

interface PayoutModalProps {
  phase: ModalPhase;
  panelRef: PanelRef;
  /** The modal only exists against an open shift. */
  hasActiveShift: boolean;
  l10n: L10n;
  error: string | null;
  saving: boolean;
  currency: string;
  payoutAmount: string;
  payoutReason: string;
  parsedPayout: number | null;
  onAmountChange: (value: string) => void;
  onReasonChange: (value: string) => void;
  onClose: () => void;
  onSubmit: () => void;
}

function PayoutModal({ phase, panelRef, hasActiveShift, l10n, error, saving, currency, payoutAmount, payoutReason, parsedPayout, onAmountChange, onReasonChange, onClose, onSubmit }: PayoutModalProps) {
  if (!phase.mounted || !hasActiveShift) return null;
  return (
    <div className={`shift-mgmt-overlay${phase.exiting ? ' shift-overlay-exit' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('shift-modal-payout-label')}>
      <div ref={panelRef} className={`shift-mgmt-modal${phase.exiting ? ' shift-modal-exit' : ''}`}>
        <div className="shift-mgmt-modal-header">
          <Localized id="shift-modal-payout-title">
            <h2>Record Cash Payout</h2>
          </Localized>
          <button
            type="button"
            className="shift-mgmt-modal-close"
            onClick={onClose}
            aria-label={l10n.getString('close')}
            disabled={saving}
          >
            &times;
          </button>
        </div>
        <div className="shift-mgmt-modal-body">
          {error && (
            <div className="shift-mgmt-modal-error" role="alert">{error}</div>
          )}
          <Localized id="shift-payout-hint">
            <p className="shift-mgmt-payout-hint">
              Record cash removed from the drawer (safe drop, manager pickup, etc.).
            </p>
          </Localized>
          <div className="shift-mgmt-field shift-mgmt-field--horizontal">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- @fluent/react Localized wrapper */}
            <label htmlFor="payout-amount" className="shift-mgmt-label">
              <Localized id="shift-payout-amount-label">
                <span>Amount</span>
              </Localized>
            </label>
            <Localized id="shift-payout-amount-placeholder" attrs={{ placeholder: true }}>
              <input
                id="payout-amount"
                type="number"
                step="any"
                className="shift-mgmt-input"
                min="1"
                placeholder={amountPlaceholder(currency, 'e.g. 200.00', 'e.g. 200000')}
                value={payoutAmount}
                onChange={(e) => onAmountChange(e.target.value)}
                aria-label={l10n.getString('shift-field-payout-amount')}
                disabled={saving}
              />
            </Localized>
          </div>
          <div className="shift-mgmt-field shift-mgmt-field--horizontal">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- @fluent/react Localized wrapper */}
            <label htmlFor="payout-reason" className="shift-mgmt-label">
              <Localized id="shift-payout-reason-label">
                <span>Reason</span>
              </Localized>
            </label>
            <Localized id="shift-payout-reason-placeholder" attrs={{ placeholder: true }}>
              <input
                id="payout-reason"
                type="text"
                className="shift-mgmt-input"
                placeholder="e.g. bank drop, manager pickup"
                value={payoutReason}
                onChange={(e) => onReasonChange(e.target.value)}
                aria-label={l10n.getString('shift-field-payout-reason')}
                disabled={saving}
              />
            </Localized>
          </div>
        </div>
        <div className="shift-mgmt-modal-actions">
          <Localized id="shift-btn-cancel">
            <Button variant="ghost" onClick={onClose} disabled={saving}>
              Cancel
            </Button>
          </Localized>
          <Localized id="shift-btn-payout">
            <Button
              variant="primary"
              onClick={onSubmit}
              loading={saving}
              disabled={parsedPayout === null || parsedPayout <= 0}
            >
              Record Payout
            </Button>
          </Localized>
        </div>
      </div>
    </div>
  );
}

interface ShiftReconciliationProps {
  expectedCash: ShiftExpectedCashDto | null;
  expectedCashFailed: boolean;
  l10n: L10n;
  currency: string;
  activeShift: ShiftDto;
  dateTime: FormatDate;
}

function ShiftReconciliation({ expectedCash, expectedCashFailed, l10n, currency, activeShift, dateTime }: ShiftReconciliationProps) {
  return (
    <>
    {/* Reconciliation breakdown */}
    <div className="shift-mgmt-recon">
      <Localized id="shift-recon-title">
        <h3 className="shift-mgmt-recon-title">Cash Reconciliation</h3>
      </Localized>
      {/* Every figure below is one of the terms the backend close actually
          uses, and the total is the backend's own figure. Deriving any of
          them here is how this modal used to print 600 000 for a drawer the
          close would record at 750 000 (SHIFT-EXPECTED-CASH-MISSING-TERMS-01). */}
      {expectedCash ? (
        <>
          <div className="shift-mgmt-recon-row">
            <Localized id="shift-recon-opening">
              <span>Opening balance</span>
            </Localized>
            <span className="shift-mgmt-cell-mono">{fmt(expectedCash.openingBalanceMinor, currency)}</span>
          </div>
          <div className="shift-mgmt-recon-row">
            <Localized id="shift-recon-cash-sales">
              <span>+ Cash sales</span>
            </Localized>
            <span className="shift-mgmt-cell-mono">{fmt(expectedCash.totalCashMinor, currency)}</span>
          </div>
          <div className="shift-mgmt-recon-row" data-testid="shift-recon-receivable-cash">
            <Localized id="shift-recon-receivable-cash">
              <span>+ Kasbon cash collected</span>
            </Localized>
            <span className="shift-mgmt-cell-mono">{fmt(expectedCash.receivableCashMinor, currency)}</span>
          </div>
          <div className="shift-mgmt-recon-row" data-testid="shift-recon-cash-refunds">
            <Localized id="shift-recon-cash-refunds">
              <span>− Cash refunds</span>
            </Localized>
            <span className="shift-mgmt-cell-mono">−{fmt(expectedCash.cashRefundsMinor, currency)}</span>
          </div>
          <div className="shift-mgmt-recon-row">
            <Localized id="shift-recon-payouts">
              <span>− Payouts</span>
            </Localized>
            <span className="shift-mgmt-cell-mono">−{fmt(expectedCash.totalPayoutsMinor, currency)}</span>
          </div>
          <div className="shift-mgmt-recon-row shift-mgmt-recon-row--total" data-testid="shift-recon-expected-cash">
            <Localized id="shift-recon-expected">
              <span>Expected in drawer</span>
            </Localized>
            <span className="shift-mgmt-cell-mono">{fmt(expectedCash.expectedCashMinor, currency)}</span>
          </div>
        </>
      ) : (
        <>
          {expectedCashFailed && (
            <div className="shift-mgmt-modal-error" role="alert" data-testid="shift-recon-expected-unavailable">
              {l10n.getString('shift-recon-expected-unavailable')}
            </div>
          )}
          <div className="shift-mgmt-recon-row shift-mgmt-recon-row--total" data-testid="shift-recon-expected-cash">
            <Localized id="shift-recon-expected">
              <span>Expected in drawer</span>
            </Localized>
            {/* No number: the two terms this screen cannot read (kasbon
                collections, cash refunds) are exactly the ones that make a
                derived figure wrong, and the cashier counts against this. */}
            <span className="shift-mgmt-cell-mono" aria-label={l10n.getString('shift-recon-expected-unavailable-short')}>—</span>
          </div>
        </>
      )}
      <div className="shift-mgmt-recon-divider" />
      <div className="shift-mgmt-close-info-row">
        <Localized id="shift-recon-opened">
          <span>Shift opened</span>
        </Localized>
        <span>{dateTime(activeShift.openedAt)}</span>
      </div>
      <div className="shift-mgmt-close-info-row">
        <Localized id="shift-recon-sales">
          <span>Sales this shift</span>
        </Localized>
        <span>{fmt(activeShift.totalSalesMinor, currency)}</span>
      </div>
    </div>
    </>
  );
}

interface CloseShiftModalProps {
  phase: ModalPhase;
  panelRef: PanelRef;
  l10n: L10n;
  error: string | null;
  saving: boolean;
  activeShift: ShiftDto | null;
  currency: string;
  expectedCash: ShiftExpectedCashDto | null;
  expectedCashFailed: boolean;
  dateTime: FormatDate;
  closingBalance: string;
  shiftNotes: string;
  onClosingBalanceChange: (value: string) => void;
  onShiftNotesChange: (value: string) => void;
  onClose: () => void;
  onSubmit: () => void;
}

function CloseShiftModal({ phase, panelRef, l10n, error, saving, activeShift, currency, expectedCash, expectedCashFailed, dateTime, closingBalance, shiftNotes, onClosingBalanceChange, onShiftNotesChange, onClose, onSubmit }: CloseShiftModalProps) {
  if (!phase.mounted || !activeShift) return null;
  return (
    <div className={`shift-mgmt-overlay${phase.exiting ? ' shift-overlay-exit' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('shift-modal-close-label')}>
      <div ref={panelRef} className={`shift-mgmt-modal shift-mgmt-modal--wide${phase.exiting ? ' shift-modal-exit' : ''}`}>
        <div className="shift-mgmt-modal-header">
          <Localized id="shift-modal-close-title">
            <h2>Close Shift</h2>
          </Localized>
          <button
            type="button"
            className="shift-mgmt-modal-close"
            onClick={onClose}
            aria-label={l10n.getString('close')}
            disabled={saving}
          >
            &times;
          </button>
        </div>
        <div className="shift-mgmt-modal-body">
          {error && (
            <div className="shift-mgmt-modal-error" role="alert">{error}</div>
          )}


              <ShiftReconciliation
                expectedCash={expectedCash}
                expectedCashFailed={expectedCashFailed}
                l10n={l10n}
            currency={currency}
                activeShift={activeShift}
                dateTime={dateTime}
              />

          <div className="shift-mgmt-field shift-mgmt-field--horizontal">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- @fluent/react Localized wrapper */}
            <label htmlFor="close-balance" className="shift-mgmt-label">
              <Localized id="shift-close-counted-label">
                <span>Counted cash in drawer</span>
              </Localized>
            </label>
            <Localized id="shift-close-counted-placeholder" attrs={{ placeholder: true }}>
              <input
                id="close-balance"
                type="number"
                step="any"
                className="shift-mgmt-input"
                min="0"
                placeholder={amountPlaceholder(currency, 'e.g. 150.00', 'e.g. 150000')}
                value={closingBalance}
                onChange={(e) => onClosingBalanceChange(e.target.value)}
                aria-label={l10n.getString('shift-field-closing-balance')}
                disabled={saving}
              />
            </Localized>
          </div>

          <div className="shift-mgmt-field shift-mgmt-field--horizontal">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- @fluent/react Localized wrapper */}
            <label htmlFor="close-notes" className="shift-mgmt-label">
              <Localized id="shift-close-notes-label">
                <span>Notes (optional)</span>
              </Localized>
            </label>
            <Localized id="shift-close-notes-placeholder" attrs={{ placeholder: true }}>
              <textarea
                id="close-notes"
                className="shift-mgmt-textarea"
                rows={2}
                placeholder="Any notes about this shift…"
                value={shiftNotes}
                onChange={(e) => onShiftNotesChange(e.target.value)}
                aria-label={l10n.getString('shift-field-notes')}
                disabled={saving}
              />
            </Localized>
          </div>
        </div>
        <div className="shift-mgmt-modal-actions">
          <Localized id="shift-btn-cancel">
            <Button variant="ghost" onClick={onClose} disabled={saving}>
              Cancel
            </Button>
          </Localized>
          <Localized id="shift-btn-close">
            <Button
              variant="primary"
              onClick={onSubmit}
              loading={saving}
              disabled={closeShiftSubmitDisabled(closingBalance, currency)}
            >
              Close Shift
            </Button>
          </Localized>
        </div>
      </div>
    </div>
  );
}

interface ClosedShiftSummaryModalProps {
  phase: ModalPhase;
  panelRef: PanelRef;
  l10n: L10n;
  currency: string;
  summary: ShiftDto | null;
  onDone: () => void;
}

function ClosedShiftSummaryModal({ phase, panelRef, l10n, currency, summary, onDone }: ClosedShiftSummaryModalProps) {
  if (!phase.mounted || !summary) return null;
  const s = summary;
  return (
    <div className={`shift-mgmt-overlay${phase.exiting ? ' shift-overlay-exit' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('shift-modal-closed-label')}>
      <div ref={panelRef} className={`shift-mgmt-modal${phase.exiting ? ' shift-modal-exit' : ''}`}>
        <div className="shift-mgmt-modal-header">
          <Localized id="shift-modal-closed-title">
            <h2>Shift Closed</h2>
          </Localized>
        </div>
        <div className="shift-mgmt-modal-body">
          <div className="shift-mgmt-summary-grid">
            <div className="shift-mgmt-summary-item">
              <Localized id="shift-summary-total-sales">
                <span className="shift-mgmt-summary-label">Total Sales</span>
              </Localized>
              <span className="shift-mgmt-summary-value">{fmt(s.totalSalesMinor, currency)}</span>
            </div>
            <div className="shift-mgmt-summary-item">
              <Localized id="shift-summary-cash-sales">
                <span className="shift-mgmt-summary-label">Cash Sales</span>
              </Localized>
              <span className="shift-mgmt-summary-value">{fmt(s.totalCashMinor, currency)}</span>
            </div>
            <div className="shift-mgmt-summary-item">
              <Localized id="shift-summary-card-sales">
                <span className="shift-mgmt-summary-label">Card Sales</span>
              </Localized>
              <span className="shift-mgmt-summary-value">{fmt(s.totalCardMinor, currency)}</span>
            </div>
            <div className="shift-mgmt-summary-item">
              <Localized id="shift-summary-expected-cash">
                <span className="shift-mgmt-summary-label">Expected Cash</span>
              </Localized>
              <span className="shift-mgmt-summary-value">
                {moneyOrDash(s.expectedCashMinor, currency)}
              </span>
            </div>
            <div className="shift-mgmt-summary-item">
              <Localized id="shift-summary-counted">
                <span className="shift-mgmt-summary-label">Counted</span>
              </Localized>
              <span className="shift-mgmt-summary-value">
                {moneyOrDash(s.closingBalanceMinor, currency)}
              </span>
            </div>
            <div className="shift-mgmt-summary-item">
              <Localized id="shift-summary-difference">
                <span className="shift-mgmt-summary-label">Difference</span>
              </Localized>
              <span className={`shift-mgmt-summary-value ${diffClassName(s.cashDifferenceMinor)}`}>
                {moneyOrDash(s.cashDifferenceMinor, currency)}
                <CashDifferenceTag diff={s.cashDifferenceMinor} />
              </span>
            </div>
          </div>

          {s.notes && (
            <div className="shift-mgmt-summary-notes">
              <Localized id="shift-summary-notes">
                <span className="shift-mgmt-summary-label">Notes</span>
              </Localized>
              <p>{s.notes}</p>
            </div>
          )}
        </div>
        <div className="shift-mgmt-modal-actions">
          <Localized id="shift-btn-done">
            <Button variant="primary" onClick={onDone}>
              Done
            </Button>
          </Localized>
        </div>
      </div>
    </div>
  );
}

function PaymentBreakdownSection({ report, currency }: { report: ShiftReportDto; currency: string }) {
  if (report.paymentBreakdown.length === 0) return null;
  return (
    <div className="shift-mgmt-report-section">
      <Localized id="shift-report-payment-breakdown">
        <h3 className="shift-mgmt-report-title">Payment Breakdown</h3>
      </Localized>
      <div className="shift-mgmt-report-table">
        <div className="shift-mgmt-report-table-header">
          <Localized id="shift-report-col-method">
            <span>Method</span>
          </Localized>
          <Localized id="shift-report-col-transactions">
            <span>Transactions</span>
          </Localized>
          <Localized id="shift-report-col-total">
            <span>Total</span>
          </Localized>
        </div>
        {report.paymentBreakdown.map((pmt) => (
          <div key={pmt.method} className="shift-mgmt-report-row">
            <span>{pmt.method.charAt(0).toUpperCase() + pmt.method.slice(1)}</span>
            <span className="shift-mgmt-cell-mono">{pmt.count}</span>
            <span className="shift-mgmt-cell-mono">{fmt(pmt.totalMinor, currency)}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

function HourlyBreakdownSection({ report, currency }: { report: ShiftReportDto; currency: string }) {
  if (report.hourlyBreakdown.length === 0) return null;
  return (
    <div className="shift-mgmt-report-section">
      <Localized id="shift-report-hourly-sales">
        <h3 className="shift-mgmt-report-title">Hourly Sales</h3>
      </Localized>
      <div className="shift-mgmt-report-table">
        <div className="shift-mgmt-report-table-header">
          <Localized id="shift-report-col-hour">
            <span>Hour</span>
          </Localized>
          <Localized id="shift-report-col-sales">
            <span>Sales</span>
          </Localized>
          <Localized id="shift-report-col-total">
            <span>Total</span>
          </Localized>
        </div>
        {report.hourlyBreakdown.map((h) => (
          <div key={h.hour} className="shift-mgmt-report-row">
            <span>{String(h.hour).padStart(2, '0')}:00</span>
            <span className="shift-mgmt-cell-mono">{h.saleCount}</span>
            <span className="shift-mgmt-cell-mono">{fmt(h.totalMinor, currency)}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

function TransactionSummarySection({ report }: { report: ShiftReportDto }) {
  if (!(report.saleCount > 0 || report.voidCount > 0 || report.refundCount > 0)) return null;
  return (
    <div className="shift-mgmt-report-section">
      <Localized id="shift-report-transaction-summary">
        <h3 className="shift-mgmt-report-title">Transaction Summary</h3>
      </Localized>
      <div className="shift-mgmt-report-table">
        <div className="shift-mgmt-report-table-header">
          <Localized id="shift-report-col-type">
            <span>Type</span>
          </Localized>
          <Localized id="shift-report-col-count">
            <span>Count</span>
          </Localized>
        </div>
        <div className="shift-mgmt-report-row">
          <Localized id="shift-report-completed-sales">
            <span>Completed sales</span>
          </Localized>
          <span className="shift-mgmt-cell-mono">{report.saleCount}</span>
        </div>
        <div className="shift-mgmt-report-row">
          <Localized id="shift-report-voids">
            <span>Voids</span>
          </Localized>
          <span className="shift-mgmt-cell-mono">{report.voidCount}</span>
        </div>
        <div className="shift-mgmt-report-row">
          <Localized id="shift-report-refunds">
            <span>Refunds</span>
          </Localized>
          <span className="shift-mgmt-cell-mono">{report.refundCount}</span>
        </div>
      </div>
    </div>
  );
}

function GrossProfitSection({ report, currency }: { report: ShiftReportDto; currency: string }) {
  if (!(report.saleCount > 0)) return null;
  return (
    <div className="shift-mgmt-report-section">
      <Localized id="shift-report-gross-profit">
        <h3 className="shift-mgmt-report-title">Gross Profit</h3>
      </Localized>
      <div className="shift-mgmt-report-table">
        <div className="shift-mgmt-report-table-header">
          <Localized id="shift-report-col-metric">
            <span>Metric</span>
          </Localized>
          <Localized id="shift-report-col-total">
            <span>Total</span>
          </Localized>
        </div>
        <div className="shift-mgmt-report-row">
          <Localized id="shift-report-cogs">
            <span>Cost of Goods Sold (HPP)</span>
          </Localized>
          <span className="shift-mgmt-cell-mono">{fmt(report.cogsMinor, currency)}</span>
        </div>
        <div className="shift-mgmt-report-row">
          <Localized id="shift-report-gross-profit-value">
            <span>Gross Profit</span>
          </Localized>
          <span className={`shift-mgmt-cell-mono${report.grossProfitMinor < 0 ? ' shift-mgmt-cell-negative' : ''}`}>{fmt(report.grossProfitMinor, currency)}</span>
        </div>
        <div className="shift-mgmt-report-row">
          <Localized id="shift-report-gross-margin-pct">
            <span>Gross Margin</span>
          </Localized>
          <span className="shift-mgmt-cell-mono">{(report.grossMarginPercent ?? 0).toFixed(1)}%</span>
        </div>
      </div>
    </div>
  );
}

function CashPayoutsSection({ report, currency, time }: { report: ShiftReportDto; currency: string; time: FormatDate }) {
  if (report.cashPayouts.length === 0) return null;
  return (
    <div className="shift-mgmt-report-section">
      <Localized id="shift-report-cash-payouts">
        <h3 className="shift-mgmt-report-title">Cash Payouts (Safe Drops)</h3>
      </Localized>
      <div className="shift-mgmt-report-table">
        <div className="shift-mgmt-report-table-header">
          <Localized id="shift-report-col-amount">
            <span>Amount</span>
          </Localized>
          <Localized id="shift-report-col-reason">
            <span>Reason</span>
          </Localized>
          <Localized id="shift-report-col-time">
            <span>Time</span>
          </Localized>
        </div>
        {report.cashPayouts.map((p) => (
          <div key={p.id} className="shift-mgmt-report-row">
            <span className="shift-mgmt-cell-mono">{fmt(p.amountMinor, currency)}</span>
            <span>{p.reason}</span>
            <span className="shift-mgmt-cell-date">{time(p.createdAt)}</span>
          </div>
        ))}
        <div className="shift-mgmt-report-row shift-mgmt-report-row--total">
          <span className="shift-mgmt-cell-mono">
            <Localized id="shift-report-total">
              <strong>Total: </strong>
            </Localized>
            {fmt(
              report.cashPayouts.reduce((s, p) => s + p.amountMinor, 0),
              currency,
            )}
          </span>
          <span />
          <span />
        </div>
      </div>
    </div>
  );
}

interface ShiftReportSectionsProps {
  report: ShiftReportDto;
  currency: string;
  time: FormatDate;
}

function ShiftReportSections({ report, currency, time }: ShiftReportSectionsProps) {
  return (
    <>
      {/* Payment breakdown */}
      <PaymentBreakdownSection report={report} currency={currency} />

      {/* Hourly breakdown */}
      <HourlyBreakdownSection report={report} currency={currency} />

      {/* Counts summary */}
      <TransactionSummarySection report={report} />

      {/* Gross profit summary (HPP) */}
      <GrossProfitSection report={report} currency={currency} />

      {/* Cash payouts */}
      <CashPayoutsSection report={report} currency={currency} time={time} />
    </>
  );
}

interface ShiftReportPanelProps {
  report: ShiftReportDto | null;
  reportLoading: boolean;
  reportUnknown: boolean;
  currency: string;
  time: FormatDate;
  onRetry: () => void;
}

/**
 * The report half of the detail modal: skeleton while the read is out,
 * the unanswered-read banner with its retry, then the report sections.
 */
function ShiftReportPanel({ report, reportLoading, reportUnknown, currency, time, onRetry }: ShiftReportPanelProps) {
  return (
    <>
      {/* ── Shift Report sections ──────────────── */}
      {reportLoading && (
        <div className="shift-mgmt-report-skeleton" aria-hidden="true">
          <Skeleton variant="block" width="8rem" height="0.875rem" style={{ marginBottom: 'var(--space-2)' }} />
          {Array.from({ length: 4 }, (_, i) => (
            <div key={i} className="shift-mgmt-report-skeleton-row">
              <Skeleton width="40%" height="0.75rem" />
              <Skeleton width="30%" height="0.75rem" />
            </div>
          ))}
        </div>
      )}

      {/* ── Unanswered report read ──────────────────── */}
      {reportUnknown && !reportLoading && (
        <div className="shift-mgmt-report-unknown" role="alert">
          <Localized id="shift-report-unknown">
            <span>Could not load this shift report</span>
          </Localized>
          {/* A DIRECT child of the flex row, so the `> button` rule in
              .shift-mgmt-report-unknown pushes the retry right without
              a wrapper. The round-9 banner is the same shape, in its own
              class -- the rule is per-class, not inherited. */}
          <Button variant="secondary" onClick={onRetry}>
            <Localized id="retry">
              <span>Retry</span>
            </Localized>
          </Button>
        </div>
      )}

      {report && !reportLoading && (
        <ShiftReportSections report={report} currency={currency} time={time} />
      )}
    </>
  );
}

interface ShiftDetailGridProps {
  shift: ShiftDto;
  currency: string;
  dateTime: FormatDate;
}

function ShiftDetailGrid({ shift: s, currency, dateTime }: ShiftDetailGridProps) {
  return (
    <div className="shift-mgmt-detail-grid">
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-status">
          <span>Status</span>
        </Localized>
        <ShiftStatusBadge status={s.status} />
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-opened">
          <span>Opened</span>
        </Localized>
        <span>{dateTime(s.openedAt)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-closed">
          <span>Closed</span>
        </Localized>
        <span>{s.closedAt ? dateTime(s.closedAt) : '—'}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-opening-balance">
          <span>Opening Balance</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.openingBalanceMinor, currency)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-closing-balance">
          <span>Closing Balance</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">
          {moneyOrDash(s.closingBalanceMinor, currency)}
        </span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-expected-cash">
          <span>Expected Cash</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">
          {moneyOrDash(s.expectedCashMinor, currency)}
        </span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-difference">
          <span>Difference</span>
        </Localized>
        <span className={`shift-mgmt-cell-mono ${diffClassName(s.cashDifferenceMinor)}`}>
          {moneyOrDash(s.cashDifferenceMinor, currency)}
          <CashDifferenceTag diff={s.cashDifferenceMinor} />
        </span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-total-sales">
          <span>Total Sales</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.totalSalesMinor, currency)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-cash-sales">
          <span>Cash Sales</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.totalCashMinor, currency)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-card-sales">
          <span>Card Sales</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.totalCardMinor, currency)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-other-sales">
          <span>Other Sales</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.totalOtherMinor, currency)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-voids">
          <span>Voids</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.totalVoidsMinor, currency)}</span>
      </div>
      <div className="shift-mgmt-detail-row">
        <Localized id="shift-detail-refunds">
          <span>Refunds</span>
        </Localized>
        <span className="shift-mgmt-cell-mono">{fmt(s.totalRefundsMinor, currency)}</span>
      </div>
    </div>
  );
}

interface ShiftDetailModalProps {
  phase: ModalPhase;
  panelRef: PanelRef;
  l10n: L10n;
  currency: string;
  dateTime: FormatDate;
  time: FormatDate;
  shift: ShiftDto | null;
  report: ShiftReportDto | null;
  reportLoading: boolean;
  reportUnknown: boolean;
  onRetryReport: () => void;
  onClose: () => void;
}

function ShiftDetailModal({ phase, panelRef, l10n, currency, dateTime, time, shift, report, reportLoading, reportUnknown, onRetryReport, onClose }: ShiftDetailModalProps) {
  if (!phase.mounted || !shift) return null;
  const s = shift;
  return (
    <div className={`shift-mgmt-overlay${phase.exiting ? ' shift-overlay-exit' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('shift-modal-detail-label')}>
      <div ref={panelRef} className={`shift-mgmt-modal shift-mgmt-modal--wide${phase.exiting ? ' shift-modal-exit' : ''}`}>
        <div className="shift-mgmt-modal-header">
          <Localized id="shift-modal-detail-title">
            <h2>Shift Details</h2>
          </Localized>
          <button
            type="button"
            className="shift-mgmt-modal-close"
            onClick={onClose}
            aria-label={l10n.getString('close')}
          >
            &times;
          </button>
        </div>
        <div className="shift-mgmt-modal-body">
          <ShiftDetailGrid shift={s} currency={currency} dateTime={dateTime} />

          <ShiftReportPanel
            report={report}
            reportLoading={reportLoading}
            reportUnknown={reportUnknown}
            currency={currency}
            time={time}
            onRetry={onRetryReport}
              />

          {s.notes && (
            <div className="shift-mgmt-summary-notes">
              <Localized id="shift-detail-notes">
                <span className="shift-mgmt-summary-label">Notes</span>
              </Localized>
              <p>{s.notes}</p>
            </div>
          )}
        </div>
        <div className="shift-mgmt-modal-actions">
          <Localized id="close">
            <Button variant="ghost" onClick={onClose}>
              Close
            </Button>
          </Localized>
        </div>
      </div>
    </div>
  );
}

// ── Component ───────────────────────────────────────────────────────

/** Shift management screen — view active shift status, open and close shifts, record cash payouts, and display reconciliation reports. */
export default function ShiftManagementScreen() {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  const { currency } = useCurrency();
  const [shifts, setShifts] = useState<ShiftDto[]>([]);
  const [activeShift, setActiveShift] = useState<ShiftDto | null>(null);
  // `null` is the honest answer to BOTH 'no open shift' and 'we could not ask',
  // so the screen needs a third state to tell them apart. `unknown` means the
  // read failed; it must never reach the no-active banner below, which invites
  // the cashier to open a second shift while the first may still be open. The
  // partial unique index (migrations/20261011_open_shift_uniqueness.sql) would
  // refuse that write, but the operator would be told the wrong reason.
  const [activeShiftUnknown, setActiveShiftUnknown] = useState(false);
  // The drawer expectation the close is about to record, read from the backend that
  // writes it (SHIFT-EXPECTED-CASH-MISSING-TERMS-01). This screen used to derive the
  // figure itself as opening + cash sales − payouts, which is short by every kasbon
  // collection and long by every cash refund — a phantom overage on a normal shift.
  // Without the backend read there is no honest number to print, so the row shows
  // no figure rather than a narrower sum.
  const [expectedCash, setExpectedCash] = useState<ShiftExpectedCashDto | null>(null);
  const [expectedCashFailed, setExpectedCashFailed] = useState(false);
/**
 * The shift-LIST read did not answer.
 *
 * Same contract as `activeShiftUnknown`, one read over: `[]` answers both "no shifts have
 * ever been opened" and "we could not ask", and only the flag keeps them apart. The list
 * read is what feeds the history table, so without it an unanswered read would render an
 * empty history -- a claim that the store has no history.
 */
const [shiftsUnknown, setShiftsUnknown] = useState(false);
  const [loading, setLoading] = useState(true);

  // ── Modals ────────────────────────────────────────────────────────
  const [showOpenModal, setShowOpenModal] = useState(false);
  const [showCloseModal, setShowCloseModal] = useState(false);
  const [showDetailModal, setShowDetailModal] = useState<ShiftDto | null>(null);
  const [shiftReport, setShiftReport] = useState<ShiftReportDto | null>(null);
  const [reportLoading, setReportLoading] = useState(false);
  // Same contract as `activeShiftUnknown` above, one level down. `null` is the
  // honest answer to BOTH 'this shift has no report' and 'we could not ask',
  // and the report is what a manager balances a drawer against: the payment
  // breakdown, the hourly sales, the gross profit and the cash payouts. A read
  // that failed used to render NOTHING, so a drawer short of cash and a drawer
  // that never reconciled looked identical. `unknown` is the third state.
  const [reportUnknown, setReportUnknown] = useState(false);
  // Re-issuing the read is a new request, not a re-render, so the retry is a
  // nonce in the effect's dependency list rather than a function call.
  const [reportNonce, setReportNonce] = useState(0);
  const [openingBalance, setOpeningBalance] = useState('');
  const [closingBalance, setClosingBalance] = useState('');
  const [shiftNotes, setShiftNotes] = useState('');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [closedShiftSummary, setClosedShiftSummary] = useState<ShiftDto | null>(null);

  // ── Payout modal state ─────────────────────────────
  const [showPayoutModal, setShowPayoutModal] = useState(false);
  const [payoutAmount, setPayoutAmount] = useState('');
  const [payoutReason, setPayoutReason] = useState('');

  // ── Load data ─────────────────────────────────────────────────────

  // Sequence guard, same shape as usePosShifts: a session switch (or a
  // write's re-read racing an earlier one) starts a second load while the
  // first is in flight, and a slower earlier answer landing last would
  // resurrect the previous session's active shift -- whose Payout/Close
  // actions would then act on a shift the signed-in session does not own.
  // The spinner is guarded too: a superseded load must not clear it while
  // the current load is still reading.
  const loadSeq = useRef(0);

  // Identity of the session currently on screen, for the write handlers
  // below -- same shape as usePosShifts' session-identity ref. The READ
  // is sequence-guarded above, but a write started under session A that
  // resolves after a hot-swap to session B used to apply A's outcome to
  // B's till: a late open/payout called the load captured under A,
  // re-reading with A's token and installing A's shift on B's screen; a
  // late close nulled B's genuinely open shift and showed A's summary; a
  // late refusal bannered B with A's error. The write itself already
  // happened server-side under A; only its adoption by B's screen is
  // refused. The pending/saving flags still clear in `finally` either
  // way, so B's buttons re-arm.
  const sessionTokenRef = useRef(sessionToken);
  sessionTokenRef.current = sessionToken;
  const writeSuperseded = useCallback(
    (token: string) => sessionTokenRef.current !== token,
    [],
  );

  // Dialog state belongs to the session that opened it, same as the reads
  // and writes above. `writeSuperseded` refuses to ADOPT a write that was
  // already in flight across a hot-swap, but a dialog merely OPEN across
  // the swap kept its typed figures while `activeShift` underneath became
  // the new session's shift -- so submitting it started a NEW write under
  // the new token, removing the previous session's payout amount (or
  // closing with its counted cash) against a drawer it was never typed
  // for. The closed-shift summary and detail dialog carried over the same
  // way, the summary also gating the new session's active/no-active
  // banners behind the previous session's reconciliation. A session
  // change therefore closes every dialog and clears its form. `saving`
  // is deliberately left alone: an in-flight handler's `finally` clears
  // it, and the pending refs keep guarding re-entry until it does.
  const dialogSessionRef = useRef(sessionToken);
  useEffect(() => {
    if (dialogSessionRef.current === sessionToken) return;
    dialogSessionRef.current = sessionToken;
    setShowOpenModal(false);
    setShowPayoutModal(false);
    setShowCloseModal(false);
    setShowDetailModal(null);
    setClosedShiftSummary(null);
    setOpeningBalance('');
    setClosingBalance('');
    setShiftNotes('');
    setPayoutAmount('');
    setPayoutReason('');
    setError(null);
  }, [sessionToken]);

  const load = useCallback(async () => {
    const seq = ++loadSeq.current;
    const stale = () => loadSeq.current !== seq;
    setLoading(true);
    setShiftsUnknown(false);
    try {
      const [allShiftsRead, active] = await Promise.all([
        // The LIST read goes through settleRead like its sibling below. As a bare await it
        // could reject the whole Promise.all, which aborted this try block BEFORE
        // `active.ok` was ever evaluated -- so `activeShiftUnknown` stayed false and the
        // screen fell through to the no-active banner below (the `shift-mgmt-no-active`
        // card), whose only affordance is
        // Open Shift. That is the exact wrong action the guard above exists to prevent:
        // opening a second shift against one the database still holds open. A failed list
        // read says nothing about the drawer, so it must not be read as a claim about it.
        settleRead('shifts', listShiftsScoped(sessionToken)),
        settleRead('active_shift', getActiveShiftScoped(sessionToken)),
      ]);
      if (stale()) return;
      if (!allShiftsRead.ok) {
        // The list could not be asked. `shiftsUnknown` names that below; the
        // active-shift read still answers on its own and is applied here so the
        // drawer state the screen DOES know about is not thrown away with the list.
        setShiftsUnknown(true);
        setShifts([]);
      } else {
        setShiftsUnknown(false);
        setShifts(allShiftsRead.value);
      }
      if (active.ok) {
        setActiveShift(active.value);
        setActiveShiftUnknown(false);
      } else {
        // `null` is what BOTH answers look like from here: a read that found
        // nothing, and a read that failed. Only the flag keeps them apart, and
        // the no-active banner below is gated on it so a transient failure can
        // never invite the cashier to open a shift that is already open.
        //
        // DROP THE OLD FIGURES. The active-shift card (gated on `activeShift`) and the
        // unknown card (gated on `activeShiftUnknown`) are INDEPENDENT, so setting the
        // flag alone stacked a stale "Active Shift" card — opening balance, sales, cash —
        // above a "Failed to load shifts" card. Those numbers read as current exactly when
        // the screen has just admitted it cannot read them. The list branch above clears
        // its own value for the same reason; this branch did not.
        setActiveShift(null);
        setActiveShiftUnknown(true);
      }
    } catch {
      if (!stale()) {
        // A synchronous throw while building the Promise.all argument (the
        // call itself, before any promise exists for settleRead to settle)
        // leaves NEITHER read answered -- including the sibling whose
        // promise was already created, whose answer is discarded unapplied.
        // Record both as unknown, exactly as the settled-failure branches
        // above do, and drop the stale figures the same way: the toast alone
        // left the no-active banner offering Open Shift and the empty
        // history claiming no shifts, the two claims the unknown flags
        // exist to keep this screen from making unanswered.
        setShifts([]);
        setShiftsUnknown(true);
        setActiveShift(null);
        setActiveShiftUnknown(true);
        addToast({ message: requiredLocalized(l10n, 'shift-load-error'), type: 'error' });
      }
    } finally {
      if (!stale()) setLoading(false);
    }
  }, [sessionToken, l10n, addToast]);

  useEffect(() => { load(); }, [load]);

  // Load shift report when detail modal opens.
  useEffect(() => {
    if (!showDetailModal) {
      setShiftReport(null);
      setReportUnknown(false);
      return;
    }
    let cancelled = false;
    setReportLoading(true);
    settleRead('shift_report', getShiftReportScoped(sessionToken, showDetailModal.id)).then((read) => {
      if (cancelled) { return; }
      if (read.ok) {
        setShiftReport(read.value);
        setReportUnknown(false);
      } else {
        // A refusal is an expected outcome, not a malfunction:
        // `Store::get_shift_report` in crates/kasirmu-core/src/db/shifts.rs answers NotFound when
        // the shift row is gone, and the bridge passes that through
        // (`get_shift_report_scoped` in crates/kasirmu-bridge/src/shifts.rs). It is still not an
        // answer about the drawer, so it becomes `unknown` rather than `null`.
        setShiftReport(null);
        setReportUnknown(true);
      }
      setReportLoading(false);
    });
    return () => { cancelled = true; };
  }, [showDetailModal, sessionToken, reportNonce]);

  // Read the drawer expectation when the close modal opens. The read is the backend's
  // own close path (SHIFT-EXPECTED-CASH-MISSING-TERMS-01), so this is the figure the
  // close will store, not a second opinion about it. A refusal is a third state: the
  // modal keeps its count/notes inputs but prints NO drawer total, because every
  // narrower sum this screen could compute is wrong on a shift with kasbon
  // collections or cash refunds — the two terms it cannot see.
  useEffect(() => {
    if (!showCloseModal || !activeShift) {
      setExpectedCash(null);
      setExpectedCashFailed(false);
      return;
    }
    let cancelled = false;
    setExpectedCash(null);
    setExpectedCashFailed(false);
    getShiftExpectedCashScoped(sessionToken, activeShift.id)
      .then((read) => {
        if (cancelled) { return; }
        setExpectedCash(read);
      })
      .catch(() => {
        if (cancelled) { return; }
        setExpectedCashFailed(true);
      });
    return () => { cancelled = true; };
  }, [showCloseModal, activeShift, sessionToken]);

  // The retry is a new READ, not a re-render, so it bumps the nonce the effect
  // above depends on. Calling the read directly from the handler instead would
  // duplicate the settle/guard logic in a second place, where the next change
  // to it would reach only one of the two.
  const retryReportRead = useCallback(() => setReportNonce((n) => n + 1), []);

  // ── Open shift ────────────────────────────────────────────────────

  // Re-entry guard. NOTE, and it is a correction to this commit's own premise: the
  // backend ALREADY refuses a second open -- the partial unique index
  // `idx_shifts_open_per_user` (migrations/20261011_open_shift_uniqueness.sql) holds one
  // open row per user, and `open_shift` counts before inserting. So this is
  // defence-in-depth, NOT the fix for a live defect. What it does remove is the
  // ERROR the replay would otherwise raise on a shift that opened fine.
  const openShiftPendingRef = useRef(false);

  const handleOpenShift = useCallback(async () => {
    // SHIFT-03 + MONEY-02 + MONEY-05: opening balance is entered in major units
    // scaled by the active currency's exponent. Reject fractional input for
    // 0-decimal currencies (like IDR) or fractional input exceeding currency precision.
    const trimmed = openingBalance.trim();
    const balance = trimmed === '' ? 0 : parseBalanceInput(trimmed, currency);
    if (balance === null || balance < 0) {
      setError(requiredLocalized(l10n, 'shift-invalid-opening-balance'));
      return;
    }
    const safeBalance = balance;

    if (openShiftPendingRef.current) return;
    openShiftPendingRef.current = true;
    setSaving(true);
    setError(null);
    try {
      await openShiftScoped(sessionToken, safeBalance);
      if (writeSuperseded(sessionToken)) return;
      setShowOpenModal(false);
      setOpeningBalance('');
      await load();
    } catch (err) {
      if (writeSuperseded(sessionToken)) return;
      setError(l10nErrorMessage(err, l10n, 'shift-open-error'));
    } finally {
      openShiftPendingRef.current = false;
      setSaving(false);
    }
  }, [openingBalance, currency, sessionToken, writeSuperseded, load, l10n]);

  // ── Close shift ───────────────────────────────────────────────────

  // Re-entry guard, and again defence-in-depth rather than a defect fix:
  // `close_shift` updates `WHERE id = ?14` with no status predicate
  // (crates/kasirmu-core/src/db/shifts.rs:312-319), so a replay OVERWRITES the same
  // row instead of creating a second one -- idempotent by construction. The guard
  // removes a redundant round trip, not a duplicate.
  const closeShiftPendingRef = useRef(false);

  const handleCloseShift = useCallback(async () => {
    if (!activeShift) return;
    const trimmed = closingBalance.trim();
    const balance = trimmed === '' ? null : parseBalanceInput(trimmed, currency);
    if (balance === null || balance < 0) {
      setError(requiredLocalized(l10n, 'shift-invalid-balance'));
      return;
    }

    if (closeShiftPendingRef.current) return;
    closeShiftPendingRef.current = true;
    setSaving(true);
    setError(null);
    try {
      const closed = await closeShiftScoped(
        sessionToken,
        activeShift.id,
        balance,
        shiftNotes.trim() || null,
      );
      if (writeSuperseded(sessionToken)) return;
      setShowCloseModal(false);
      setClosedShiftSummary(closed);
      setActiveShift(null);
    } catch (err) {
      if (writeSuperseded(sessionToken)) return;
      setError(l10nErrorMessage(err, l10n, 'shift-close-error'));
    } finally {
      closeShiftPendingRef.current = false;
      setSaving(false);
    }
  }, [activeShift, closingBalance, currency, shiftNotes, sessionToken, writeSuperseded, l10n]);


  const dismissCloseSummary = useCallback(async () => {
    setClosedShiftSummary(null);
    setShowCloseModal(false);
    setClosingBalance('');
    setShiftNotes('');
    setError(null);
    await load();
  }, [load]);

  // ── Create payout ─────────────────────────────────────────────────

  // Parsed ONCE and shared with the button's disabled state. The button used to
  // call `parseBalanceInput` twice and coalesce the second to 0 -- a branch that
  // can never be taken, because the line above already rejects `null`. TypeScript
  // also refuses to narrow across two separate calls, so the `?? 0` was there to
  // satisfy the checker rather than to describe a real case.
  const parsedPayout = parseBalanceInput(payoutAmount.trim(), currency);

  // Re-entry guard for the payout write. `handleCreatePayout` awaits the IPC call and
  // shares one `saving` flag with the open/close handlers, so nothing in the handler itself
  // stops a second submit. Core's compare-and-set refuses a payout only against a CLOSED
  // shift (crates/kasirmu-core/src/db/cash_payouts.rs:60-73), so two submits against an
  // OPEN shift BOTH succeed, and `CashPayout::new` mints a fresh UUID per call
  // (crates/kasirmu-core/src/cash_payout.rs:35): the drawer ends short by DOUBLE the
  // removal, with no row to reconcile the duplicate against.
  //
  // A ref, not the `saving` state: React commits a useState flag on its next render, which is
  // AFTER the second dispatch in the same task. MEASURED -- two clicks in one batch both
  // reach this handler (ShiftManagementScreen.test.tsx 'records a safe drop once').
  const payoutPendingRef = useRef(false);

  const handleCreatePayout = useCallback(async () => {
    if (!activeShift) return;
    const trimmed = payoutAmount.trim();
    const amount = trimmed === '' ? null : parseBalanceInput(trimmed, currency);
    if (amount === null || amount <= 0) {
      setError(requiredLocalized(l10n, 'shift-invalid-payout-amount'));
      return;
    }
    const reason = payoutReason.trim() || 'safe drop';

    if (payoutPendingRef.current) return;
    payoutPendingRef.current = true;
    setSaving(true);
    setError(null);
    try {
      await createCashPayoutScoped(sessionToken, activeShift.id, amount, reason);
      if (writeSuperseded(sessionToken)) return;
      setShowPayoutModal(false);
      setPayoutAmount('');
      setPayoutReason('');
      await load();
    } catch (err) {
      if (writeSuperseded(sessionToken)) return;
      setError(l10nErrorMessage(err, l10n, 'shift-payout-error'));
    } finally {
      payoutPendingRef.current = false;
      setSaving(false);
    }
    // sessionToken is read by the `createCashPayoutScoped` call in this handler -- this moves
    // cash out of a shift, so it is the most consequential of the remaining sites. With the
    // token missing, a payout submitted after a cashier hot-swap presented the destroyed
    // session: the write failed and surfaced as a generic retryable error, so the operator
    // would press Save again on a form that could not succeed until the screen remounted.
    // The `await load()` after it now refreshes against the same session as the write.
    // (Anchored by expression: the numbers this note carried pointed at comments.)
    //
    // ⚠️ The sibling cites in this file are Rust paths at specific lines, and they were NOT
    // re-measured in this pass — they name `crates/kasirmu-core/src/db/shifts.rs`,
    // `kasirmu-bridge/src/shifts.rs`, `db/cash_payouts.rs` and `cash_payout.rs`, which a
    // line-guard cannot check across the language boundary. They need a Rust-side audit.
  }, [activeShift, payoutAmount, payoutReason, currency, load, l10n, sessionToken, writeSuperseded]);

  // ── Format time/date helpers ───────────────────────────────────────

  const numLocale = localeOf(l10n);

  const time = (iso: string) => formatShiftTime(iso, numLocale);

  const dateTime = (iso: string) => formatShiftDateTime(iso, numLocale);

  // ── Modal animation states ────────────────────────
  const openModal = useAnimatedModal(showOpenModal);
  const payoutModal = useAnimatedModal(showPayoutModal);
  const closeModal = useAnimatedModal(showCloseModal);
  const closedSumModal = useAnimatedModal(!!closedShiftSummary);
  const detailModal = useAnimatedModal(!!showDetailModal);

  // ── Focus trap refs ───────────────────────────────
  // Escape is a dismissal path like the X and Cancel, and those are disabled
  // while `saving` -- but it reaches these callbacks directly, so it bypassed
  // that rule. The payout/close callbacks also clear the typed figures, so an
  // Escape during an in-flight write discarded the amount/count and closed
  // the dialog the failure error would have been shown in: cash removed from
  // the drawer, no payout row, and no message saying the write failed. Guard
  // all three write dialogs the same way their buttons are guarded. The hook
  // keeps the callback in a ref refreshed every render, so `saving` is current.
  const panelRefs = useShiftModalFocusTraps({
    open: openModal,
    payout: payoutModal,
    close: closeModal,
    closedSummary: closedSumModal,
    detail: detailModal,
    onEscapeOpen: () => { if (saving) return; setShowOpenModal(false); setError(null); },
    onEscapePayout: () => { if (saving) return; setShowPayoutModal(false); setPayoutAmount(''); setPayoutReason(''); setError(null); },
    onEscapeClose: () => { if (saving) return; setShowCloseModal(false); setClosingBalance(''); setShiftNotes(''); setError(null); },
    onEscapeClosedSummary: dismissCloseSummary,
    onEscapeDetail: () => setShowDetailModal(null),
  });

  // ── Render ────────────────────────────────────────────────────────

  return (
    <div className="shift-mgmt">
      <div className="shift-mgmt-header">
        <Localized id="shift-title">
          <h1 className="shift-mgmt-title">Shift Management</h1>
        </Localized>
      </div>

      <ShiftLoadingSkeleton loading={loading} />

      {!loading && (
        <>
          {/* ── Active shift card ──────────────────────── */}
          <ActiveShiftCard
            shift={activeShift}
            hidden={!!closedShiftSummary}
            l10n={l10n}
            currency={currency}
            time={time}
            onRecordPayout={() => {
              setPayoutAmount('');
              setPayoutReason('');
              setError(null);
              setShowPayoutModal(true);
            }}
            onCloseShift={() => {
              setClosingBalance('');
              setShiftNotes('');
              setError(null);
              setShowCloseModal(true);
            }}
          />

          {/* ── Unanswered active-shift read ──────────────────── */}
          <ActiveShiftUnknownCard
            unknown={activeShiftUnknown}
            hidden={!!closedShiftSummary}
            onRetry={load}
          />

          {/* ── No active shift banner ──────────────────── */}
          <NoActiveShiftBanner
            shift={activeShift}
            unknown={activeShiftUnknown}
            hidden={!!closedShiftSummary}
            onOpenShift={() => { setOpeningBalance(''); setError(null); setShowOpenModal(true); }}
          />

          {/* ── Shifts table ───────────────────────────── */}
          <ShiftHistoryCard
            shifts={shifts}
            shiftsUnknown={shiftsUnknown}
            l10n={l10n}
            currency={currency}
            dateTime={dateTime}
            onView={setShowDetailModal}
            onRetry={load}
          />
        </>
      )}

      {/* ── Open Shift Modal ──────────────────────────── */}
      <OpenShiftModal
        phase={openModal}
        panelRef={panelRefs.openPanelRef}
        l10n={l10n}
        error={error}
        saving={saving}
        openingBalance={openingBalance}
        onOpeningBalanceChange={setOpeningBalance}
        onClose={() => setShowOpenModal(false)}
        onSubmit={handleOpenShift}
      />

      {/* ── Payout Modal ─────────────────────────────── */}
      <PayoutModal
        phase={payoutModal}
        panelRef={panelRefs.payoutPanelRef}
        hasActiveShift={!!activeShift}
        l10n={l10n}
        error={error}
        saving={saving}
        currency={currency}
        payoutAmount={payoutAmount}
        payoutReason={payoutReason}
        parsedPayout={parsedPayout}
        onAmountChange={setPayoutAmount}
        onReasonChange={setPayoutReason}
        onClose={() => setShowPayoutModal(false)}
        onSubmit={handleCreatePayout}
      />

      {/* ── Close Shift Modal ─────────────────────────── */}
      <CloseShiftModal
        phase={closeModal}
        panelRef={panelRefs.closePanelRef}
        l10n={l10n}
        error={error}
        saving={saving}
        activeShift={activeShift}
        currency={currency}
        expectedCash={expectedCash}
        expectedCashFailed={expectedCashFailed}
        dateTime={dateTime}
        closingBalance={closingBalance}
        shiftNotes={shiftNotes}
        onClosingBalanceChange={setClosingBalance}
        onShiftNotesChange={setShiftNotes}
        onClose={() => setShowCloseModal(false)}
        onSubmit={handleCloseShift}
      />

      {/* ── Closed Shift Summary ──────────────────────── */}
      <ClosedShiftSummaryModal
        phase={closedSumModal}
        panelRef={panelRefs.closedSumPanelRef}
        l10n={l10n}
        currency={currency}
        summary={closedShiftSummary}
        onDone={dismissCloseSummary}
      />

      {/* ── Shift Detail Modal ────────────────────────── */}
      <ShiftDetailModal
        phase={detailModal}
        panelRef={panelRefs.detailPanelRef}
        l10n={l10n}
        currency={currency}
        dateTime={dateTime}
        time={time}
        shift={showDetailModal}
        report={shiftReport}
        reportLoading={reportLoading}
        reportUnknown={reportUnknown}
        onRetryReport={retryReportRead}
        onClose={() => setShowDetailModal(null)}
      />
    </div>
  );
}
