import { useState, useEffect, useRef } from 'react';
import { Button } from '@/components/Button';
import { Localized, useLocalization } from '@fluent/react';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { useExitAnimation } from '@/hooks/useExitAnimation';
import { useAuth } from '@/contexts/AuthContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { formatStoreTimestamp } from '@/features/sales/eodReportRows';
import { l10nErrorMessage } from '@/utils/app-error';
import { transactionTypeLabel } from './transactionTypeLabel';
import {
  startInventoryShift,
  endInventoryShift,
  getActiveInventoryShift,
  listInventoryLocations,
  listInventoryTransactionsForShift,
  type InventoryShift,
  type InventoryLocation,
  type InventoryTransaction,
} from '@/api/inventory';
import './ShiftBar.css';

interface ShiftBarProps {
  onShiftChange?: (shift: InventoryShift | null) => void;
}

export default function ShiftBar({ onShiftChange }: ShiftBarProps) {
  const { l10n } = useLocalization();
  const l10nRef = useRef(l10n);
  l10nRef.current = l10n;
  // Date/number formatting follows the active Fluent locale.
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  // INVENTORY-STAMPS-DEVICE-ZONE-01: a stock count and an inventory cash movement
  // are STORE events, so their stamps follow the store calendar (the same rule
  // rounds 95/96/114 applied to sales, shifts and the EOD sheet). Unknown zone is
  // UTC, never this machine's.
  const { session } = useAuth();
  const { sessionToken } = useWorkspace();
  const storeTz = useStoreTimezone(sessionToken);
  const { addToast } = useToast();

  const [activeShift, setActiveShift] = useState<InventoryShift | null>(null);
  const [locations, setLocations] = useState<InventoryLocation[]>([]);
  const [selectedLocationId, setSelectedLocationId] = useState('');
  const [notes, setNotes] = useState('');

  // A monotonic token, so a store switch cannot let the PREVIOUS store's reads
  // land afterwards. Same shape as CurrencyContext.refresh (51c86e9e8),
  // SettingsContext (09ac4df43) and BrandContext (184fcc75e) needed.
  //
  // The effect below depends on sessionToken, so switching stores starts a second
  // pair of reads while the first is in flight. Without this, a slower earlier
  // `listInventoryLocations` would leave `selectedLocationId` pointing at a location
  // in the store the cashier just LEFT -- and that id is what
  // `handleStartShift` passes to `startInventoryShift`, so the operator would be
  // offered a location from the wrong store.
  //
  // CORRECTION (round 123): this used to end "...so the bad id reaches the write", on the
  // grounds that core opens the store DB from the session without verifying the location
  // belongs to it. Core still does not verify it -- but the FOREIGN KEY does. The schema is
  // `location_id TEXT NOT NULL REFERENCES inventory_locations(id) ON DELETE RESTRICT`, and
  // `open_store(store_id)` opens a SEPARATE database per store
  // (platform/core/src/database/manager.rs:73). A location id from another store therefore
  // does not exist in this store's inventory_locations and the INSERT is REJECTED.
  //
  // So the real consequence is a constraint error at open-shift time, not a shift written
  // against a foreign location. The guard is still worth keeping -- the user is offered a
  // location they cannot use and gets an opaque error instead of a correct list -- but the
  // severity was overstated here, and that matters to anyone weighing whether to keep it.
  const loadSeq = useRef(0);
  
  // Timer state
  const [elapsedText, setElapsedText] = useState('00:00:00');
  
  // Summary modal state
  const [showSummary, setShowSummary] = useState(false);
  const [shiftSummaryTxs, setShiftSummaryTxs] = useState<InventoryTransaction[]>([]);
  const summaryRef = useRef<HTMLDivElement | null>(null);

  const timerRef = useRef<NodeJS.Timeout | null>(null);

  // Re-entry guard for the shift write. `handleEndShift` awaits a transaction read
  // before it writes, so the End button is live for that whole window; a double tap
  // sent TWO `endInventoryShift` calls. core's `end_inventory_shift` updates
  // `WHERE status = 'active'` and returns NotFound when 0 rows change
  // (crates/kasirmu-core/src/db/inventory.rs:536), so the shift is not closed twice --
  // but the replay's rejection lands in this handler's catch and raises an ERROR toast
  // reading as a failed close on an operation that succeeded. The ref makes the guard
  // synchronous (a `useState` flag updates too late), and `endShiftPending` drives the
  // button's `disabled` so the operator sees the state instead of a no-op tap.
  // Same re-entry class as useAutoQr.handleAutoReissue (round 124) and
  // usePosHeldCarts.handleOpenBill (round 126).
  const endShiftPendingRef = useRef(false);
  const [endShiftPending, setEndShiftPending] = useState(false);

  // The same guard for the OPEN path, and for the same reason: `handleStartShift`
  // awaits the create, and core's `start_inventory_shift` refuses a duplicate (it
  // counts this user's active shifts at the location and returns Validation,
  // crates/kasirmu-core/src/db/inventory.rs:396-408, backed by the partial unique
  // index idx_inv_shifts_active_per_user_location). So a double submit does not open
  // two shifts -- the replay is rejected, and that rejection is reported as "Failed to
  // start shift" for a shift that DID open, leaving the operator on the start form
  // for a shift that is running.
  const startShiftPendingRef = useRef(false);
  const [startShiftPending, setStartShiftPending] = useState(false);

  // Exit-animation-pattern: hold the modal in the DOM through a mirrored
  // fade-out before unmounting (exit-animation-pattern skill; timing
  // matches the 200ms entry animation of .shift-summary-overlay).
  const summaryExit = useExitAnimation(showSummary, () => setShowSummary(false), 200);
  const trapActive = summaryExit.shouldRender && !summaryExit.exiting;

  // A11Y-02: complete dialog semantics for the shift-summary modal.
  // Focus trap suspends while the exit fade plays (trapActive == !exiting).
  useFocusTrap(summaryRef, trapActive, summaryExit.requestClose);

  // Load locations and active shift
  useEffect(() => {
    if (!sessionToken || !session?.user_id) return;

    const seq = ++loadSeq.current;
    const stale = () => loadSeq.current !== seq;

    listInventoryLocations(sessionToken)
      .then(locs => {
        if (stale()) return;
        const activeLocs = locs.filter(l => l.is_active);
        setLocations(activeLocs);
        // Unconditional, including the empty case: a store with no active
        // locations must CLEAR the selection, not keep the previous store's
        // id invisibly behind an empty picker for handleStartShift to send.
        setSelectedLocationId(activeLocs[0]?.id ?? '');
      })
      .catch(() => {
        if (stale()) return;
        addToast({ message: requiredLocalized(l10nRef.current, 'inv-shift-error-locations'), type: 'error' });
      });

    getActiveInventoryShift(sessionToken)
      .then(shift => {
        if (stale()) return;
        setActiveShift(shift);
        onShiftChange?.(shift);
      })
      .catch(() => {
        if (stale()) return;
        addToast({ message: requiredLocalized(l10nRef.current, 'inv-shift-error-active'), type: 'error' });
      });

    return () => { loadSeq.current += 1; };
  }, [sessionToken, session?.user_id, onShiftChange, addToast]); // l10n via ref — stable dep chain

  // Handle timer tick
  useEffect(() => {
    if (activeShift) {
      const start = new Date(activeShift.started_at).getTime();
      if (!Number.isFinite(start)) {
        // An unparseable started_at (corrupt row, partial sync) is NaN, and
        // Math.max(0, NaN) stays NaN -- the clock read "NaN:NaN:NaN" and kept
        // ticking. Unknown start reads as unknown; no interval to churn.
        setElapsedText('--:--:--');
        return () => {
          if (timerRef.current) clearInterval(timerRef.current);
        };
      }
      const updateTimer = () => {
        const now = Date.now();
        const diff = Math.max(0, now - start);
        
        const hrs = Math.floor(diff / 3600000);
        const mins = Math.floor((diff % 3600000) / 60000);
        const secs = Math.floor((diff % 60000) / 1000);
        
        const pad = (n: number) => n.toString().padStart(2, '0');
        setElapsedText(`${pad(hrs)}:${pad(mins)}:${pad(secs)}`);
      };

      updateTimer();
      timerRef.current = setInterval(updateTimer, 1000);
    } else {
      setElapsedText('00:00:00');
    }

    return () => {
      if (timerRef.current) clearInterval(timerRef.current);
    };
  }, [activeShift]);

  const handleStartShift = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!sessionToken || !session?.user_id || !selectedLocationId) return;
    if (startShiftPendingRef.current) return;
    startShiftPendingRef.current = true;
    setStartShiftPending(true);

    try {
      const shift = await startInventoryShift(sessionToken, selectedLocationId, notes);
      setActiveShift(shift);
      setNotes('');
      if (onShiftChange) onShiftChange(shift);
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10nRef.current, 'inv-shift-error-start'), type: 'error' });
    } finally {
      startShiftPendingRef.current = false;
      setStartShiftPending(false);
    }
  };

  const handleEndShift = async () => {
    if (!sessionToken || !activeShift) return;
    if (endShiftPendingRef.current) return;
    endShiftPendingRef.current = true;
    setEndShiftPending(true);

    try {
      // Fetch transactions server-side for this shift window.
      const since = activeShift.started_at;
      // `list_inventory_transactions_for_shift` filters on
      // `staff_id = ?1 AND location_id = ?2 AND created_at >= ?3`
      // (crates/kasirmu-core/src/db/inventory.rs:973), so the bridge fills staff_id from
      // the SESSION (crates/kasirmu-bridge/src/inventory.rs:572) -- this read is "MY movements at THIS location
      // since I clocked in", not "the location's movements". The summary copy below says
      // so, because a second cashier on the same location is outside it.
      const filtered = await listInventoryTransactionsForShift(
        sessionToken, activeShift.location_id, since,
      );

      await endInventoryShift(sessionToken, activeShift.id);
      setShiftSummaryTxs(filtered);
      setShowSummary(true);
      setActiveShift(null);
      if (onShiftChange) onShiftChange(null);
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10nRef.current, 'inv-shift-error-end'), type: 'error' });
    } finally {
      endShiftPendingRef.current = false;
      setEndShiftPending(false);
    }
  };

  const activeLocationName = locations.find(l => l.id === activeShift?.location_id)?.name ?? activeShift?.location_id ?? '';

  return (
    <>
      <div className="inventory-shift-bar" data-testid="shift-bar" role="region" aria-label={requiredLocalized(l10n, 'inv-shift-bar-aria')}>
        {activeShift ? (
          <div className="shift-status-active" aria-live="polite">
            <div className="status-indicator" />
            <span className="shift-info-text">
              <Localized
                id="inv-shift-active-info"
                vars={{
                  user: session?.display_name ?? '',
                  location: activeLocationName ?? '',
                  time: elapsedText,
                }}
              >
                <span>Active Shift</span>
              </Localized>
            </span>
            <Button
              variant="danger"
              size="sm"
              className="shift-btn shift-btn-danger"
              onClick={handleEndShift}
              disabled={endShiftPending}
            >
              <Localized id="inv-shift-end-btn">
                <span>End Shift</span>
              </Localized>
            </Button>
          </div>
        ) : (
          <form className="shift-start-form" onSubmit={handleStartShift}>
            <span className="shift-form-title">
              <Localized id="inv-shift-start-title">
                <span>Start Inventory Shift</span>
              </Localized>
            </span>
            
            <select
              className="shift-select"
              value={selectedLocationId}
              onChange={e => setSelectedLocationId(e.target.value)}
              aria-label={requiredLocalized(l10n, 'inv-shift-location-aria')}
            >
              {locations.map(loc => (
                <option key={loc.id} value={loc.id}>
                  {loc.name}
                </option>
              ))}
            </select>

            <Localized id="inv-shift-notes-placeholder" attrs={{ placeholder: true }}>
              <input
                className="shift-input"
                type="text"
                value={notes}
                onChange={e => setNotes(e.target.value)}
                placeholder="Shift Notes"
                aria-label={requiredLocalized(l10n, 'inv-shift-notes-aria')}
              />
            </Localized>

            <Button
              type="submit"
              variant="primary"
              size="sm"
              className="shift-btn shift-btn-primary"
              disabled={startShiftPending}
            >
              <Localized id="inv-shift-start-btn">
                <span>Start Shift</span>
              </Localized>
            </Button>
          </form>
        )}
      </div>

      {summaryExit.shouldRender && (
        <div className={`shift-summary-overlay${summaryExit.exiting ? ' shift-summary-overlay--exiting' : ''}`}>
          <div className={`shift-summary-modal${summaryExit.exiting ? ' shift-summary-modal--exiting' : ''}`} ref={summaryRef} role="dialog" aria-modal="true">
            <Localized id="inv-shift-summary-title">
              <h3>Shift Summary</h3>
            </Localized>
            {/* The copy names the SCOPE, not just the window. The read behind this
                list is filtered by staff_id (the session's user) as well as by
                location and start time, so "during this shift" would promise a
                whole-location register the backend does not return. */}
            <Localized id="inv-shift-summary-performed">
              <p>Your transactions at this location since this shift started:</p>
            </Localized>
            
            <ul className="summary-list">
              {shiftSummaryTxs.length > 0 ? (
                shiftSummaryTxs.map(tx => (
                  <li key={tx.id} className="summary-item">
                    <span className="summary-item-type">
                      {transactionTypeLabel(l10n, tx.type)}
                    </span>
                    <span>{formatStoreTimestamp(tx.created_at, storeTz, numLocale, { hour: '2-digit', minute: '2-digit' })}</span>
                  </li>
                ))
              ) : (
                <Localized id="inv-shift-no-transactions">
                  <li className="summary-item summary-item-empty">
                    No transactions recorded.
                  </li>
                </Localized>
              )}
            </ul>

            <Button variant="primary" size="sm" className="shift-btn shift-btn-primary summary-close-btn" onClick={summaryExit.requestClose}>
              <Localized id="inv-cancel">
                <span>Close</span>
              </Localized>
            </Button>
          </div>
        </div>
      )}
    </>
  );
}
