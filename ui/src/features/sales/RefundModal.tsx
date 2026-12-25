import { useState, useCallback, useRef } from 'react';
import { useLocalization } from '@fluent/react';
import { Localized } from '@/components/Localized';
import { processRefundScoped, type ProcessRefundScopedArgs, type SaleDetail } from '@/api/sales';
import { useAuth } from '@/contexts/AuthContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { formatMoney, type Money } from '@/types/domain';
import { Button } from '@/components/Button';
import { useExitAnimation } from '@/hooks/useExitAnimation';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { l10nErrorMessage } from '@/utils/app-error';
import { paidShareMinor, prorateRefundClaims } from './refundProration';
import { formatStoreTimestamp } from './eodReportRows';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import './RefundModal.css';

interface RefundModalProps {
  open: boolean;
  sale: SaleDetail;
  onClose: () => void;
  onRefunded: () => void;
}

/** Refund modal — select line items to refund with quantity, reason, and note. Dispatches the refund to the backend on confirm. */
export default function RefundModal({ open, sale, onClose, onRefunded }: RefundModalProps) {
  const { l10n } = useLocalization();
  // Date follows the active Fluent locale (not the browser default).
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  const { session } = useAuth();
  const { sessionToken } = useWorkspace();
  // The sale being refunded is a STORE event, so its date is the store's calendar
  // day. A bare toLocaleDateString read the DEVICE's zone: a sale rung at 00:30 in
  // a +08:00 store showed the previous day on a +07:00 terminal, which is the day
  // the cashier compares against the paper receipt (STORE-EVENT-STAMP class).
  const storeTz = useStoreTimezone(sessionToken);
  const [selectedLines, setSelectedLines] = useState<Record<string, number>>({});
  const [reason, setReason] = useState('');
  const [note, setNote] = useState('');
  const [processing, setProcessing] = useState(false);
  const [result, setResult] = useState<{ refundId: string; totalMinor: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const toggleLine = useCallback((lineId: string, maxQty: number) => {
    setSelectedLines((prev) => {
      const current = prev[lineId] ?? 0;
      if (current > 0) {
        const next = { ...prev };
        delete next[lineId];
        return next;
      }
      return { ...prev, [lineId]: maxQty };
    });
  }, []);

  /**
   * Step one line's refunded quantity by `delta`, resolving the sum INSIDE the
   * updater so it reads the value the previous step actually committed.
   *
   * WHY A DELTA AND NOT AN ABSOLUTE `qty`: the stepper used to call
   * `changeQty(line.id, selectedQty + 1)` where `selectedQty` came from the render
   * snapshot (`selectedLines[line.id] ?? 0`, :257). Two clicks landing in the same
   * React batch both closed over that one snapshot, both computed the same sum, and
   * `{ ...prev, [lineId]: qty }` wrote it twice -- the second tap vanished.
   *
   * THE MONEY IS WHY THIS MATTERS MORE THAN THE STEPPER LOOKING RIGHT: the refunded
   * amount is derived from `selectedQty` itself (:295), so a lost tap refunds a
   * CASH amount smaller than the operator asked for. The `disabled` guard at the
   * ceiling can only catch a tap at the maximum; every tap below it is exposed.
   *
   * Same defect and same remedy as the retail till, the shared POS cart and the KDS
   * picker (rounds 89-91).
   */
  const changeQty = useCallback((lineId: string, delta: number) => {
    setSelectedLines((prev) => {
      const next = (prev[lineId] ?? 0) + delta;
      if (next <= 0) {
        const cleared = { ...prev };
        delete cleared[lineId];
        return cleared;
      }
      return { ...prev, [lineId]: next };
    });
  }, []);

  /**
   * The refundable share of one sale line, in minor units.
   *
   * THE CONTRACT with the server, which is not arbitrary. For a refund of
   * `qty` units from a line booked at `total_minor` for `line.qty` units:
   *
   *   client sends   round(total_minor * qty / line.qty)
   *   server accepts <= floor(total_minor * qty / line.qty) + 1
   *
   * because round(x) <= floor(x) + 1 for every x >= 0 the client can never
   * exceed the ceiling. Verified exhaustively for total_minor 0..=400,
   * line.qty 1..=12, qty 1..=line.qty: zero overshoots.
   *
   * That inequality is also exactly why the server tolerance is ONE minor unit
   * rather than an equality -- see
   * crates/kasirmu-core/src/db/refunds.rs:283-294, which names this client
   * and explains the margin. The previous unit-price-then-multiply form
   * overshot by up to qty-1 units and needed the whole tolerance to absorb it;
   * this form needs none, so the margin is now belt-and-braces.
   *
   * Why pro-rata on the LINE rather than unit_minor * qty: a price override is
   * legitimate and stores line_minor != unit_minor * qty, so an equality against
   * the unit price would refuse refunds the server itself sold at a changed
   * price (crates/kasirmu-core/src/db/refunds_tests.rs:1483-1501 seeds it).
   *
   * ONE rule, used by both the displayed total and the submitted payload.
   * The two used to disagree: the total showed the exact fraction
   * `total_minor * qty / line.qty` while the payload rounded a UNIT price
   * first and multiplied it back, so a 100-minor line taken as 2 of 3
   * displayed 66.67 and refunded 66, and 1000 taken as 3 of 7 displayed
   * 428.57 and refunded 429 -- the error ran both ways.
   *
   * Rounding a unit price and multiplying it back is also wrong on its own:
   * a FULL line of 999 over 7 refunds 1001, which is more than the line
   * originally sold. Prorating the line total and rounding ONCE cannot
   * over-refund, because selecting every unit reproduces the line total
   * exactly.
   *
   * @param totalMinor the line total as sold
   * @param lineQty units on the line
   * @param selectedQty units being refunded
   */
  const lineShare = (totalMinor: number, lineQty: number, selectedQty: number): number => {
    if (selectedQty <= 0) return 0;
    // A zero-quantity line cannot be prorated; refund it whole, which is what
    // the old `(line.qty ?? 1)` division by 1 did.
    if (lineQty <= 0) return Math.round(totalMinor);
    return Math.round((totalMinor * selectedQty) / lineQty);
  };

  /**
   * Units of a line that can still come back: sold minus already refunded.
   *
   * REFUND-MODAL-NO-CUMULATIVE-CAP-01: the checkbox and the `+` stepper were
   * capped at `line.qty`, the SOLD quantity, so a line already partly refunded
   * looked fully refundable and the operator learned the real ceiling only from a
   * server refusal at submit. The detail door now carries the refunded units.
   */
  const refundableQty = (line: { id: string; qty?: number | null }): number => {
    const sold = line.qty ?? 1;
    const returned = sale.refundedQtyByLine?.[line.id] ?? 0;
    return Math.max(0, sold - returned);
  };

  // The claim per selected line is the PAID share of what the customer paid, not the
  // line's gross total (see refundProration.ts for why: the core bounds the refund by
  // sales.total_minor, which discount, tax, tip and service charge all move away from
  // the line sum). One derivation feeds the displayed total and the payload.
  const selectedDetail = sale.lines
    .map((line) => ({ line, qty: selectedLines[line.id] ?? 0 }))
    .filter((s) => s.qty > 0)
    .map((s) => ({
      ...s,
      grossShare: lineShare(s.line.total_minor ?? 0, s.line.qty ?? 1, s.qty),
    }));
  const paidTotalMinor = sale.total.minor_units;
  const subtotalMinor = sale.subtotal?.minor_units ?? paidTotalMinor;
  const claims = prorateRefundClaims(
    selectedDetail.map((s) => s.grossShare),
    paidTotalMinor,
    subtotalMinor,
  );
  const totalRefund = claims.reduce((sum, v) => sum + v, 0);
  // Charges this command cannot carry back: the paid total is the larger figure and each
  // line claim is capped at its own gross share, so the difference stays with the store
  // unless the operator is told. Disclosed rather than silently dropped.
  const grossSelected = selectedDetail.reduce((sum, s) => sum + s.grossShare, 0);
  const chargesNotRefunded = Math.max(
    0,
    paidShareMinor(grossSelected, paidTotalMinor, subtotalMinor) - totalRefund,
  );

  const hasSelection = Object.values(selectedLines).some((q) => q > 0);

  // Re-entry guard for the refund write, and this one is the MONEY arm of the class.
  // `processing` is STATE: React commits it on its next render, after the second click of a
  // real double tap. MEASURED: two clicks in one act() batch both reach the handler
  // (RefundModal.test.tsx 'sends one refund for a double click while the first is in
  // flight'), and both are SENT.
  //
  // Unlike the refused-replay screens (suppliers, purchase orders, staff, shift
  // open/close, stock-count complete), the backend does NOT refuse this. `process_refund`
  // bounds a refund only by the CUMULATIVE refundable balance --
  //   SELECT COALESCE(SUM(total_minor), 0) FROM refunds WHERE sale_id = ?1
  //   if already_refunded + refund.total > sale_total { Err }
  // (crates/kasirmu-core/src/db/refunds.rs:119-142) -- so refunding part of a sale accepts
  // BOTH writes as long as the total stays under the sale total. Refund 7000 of a 35000
  // sale twice and 14000 <= 35000 passes: the customer is refunded twice, and the modal
  // closes on the FIRST success so the second is invisible. A ref, not the state, for the
  // reason every sibling guard records.
  const refundPendingRef = useRef(false);
  const handleRefund = useCallback(async () => {
    // Validate BEFORE latching, never after: the latch is released only in the
    // `finally` of the real write. An early return taken while it is already true
    // (a click that beat the session token, or lost the selection) skipped that
    // `finally` and left the ref stuck, turning every later valid click into a
    // silent no-op for the life of the mount.
    if (!session || !sessionToken || !hasSelection || !reason.trim()) return;
    if (refundPendingRef.current) return;
    refundPendingRef.current = true;
    setProcessing(true);
    setError(null);
    try {
      // Same derivation the displayed total uses, so the operator sees the
      // number that will actually be refunded.
      const selected = sale.lines
        .filter((l) => (selectedLines[l.id] ?? 0) > 0)
        .map((l) => {
          const qty = selectedLines[l.id]!;
          return { line: l, qty, grossShare: lineShare(l.total_minor ?? 0, l.qty ?? 1, qty) };
        });
      const refundClaims = prorateRefundClaims(
        selected.map((s) => s.grossShare),
        sale.total.minor_units,
        sale.subtotal?.minor_units ?? sale.total.minor_units,
      );
      const lines = selected.map((s, i) => {
        const lineTotalMinor = refundClaims[i]!;
        // The payload shape requires a unit price; derive it from the claim
        // so the two cannot drift apart again.
        const unitPriceMinor = s.qty > 0 ? Math.round(lineTotalMinor / s.qty) : lineTotalMinor;
        return {
          saleLineId: s.line.id,
          sku: s.line.sku,
          qty: s.qty,
          unitPriceMinor,
          currency: sale.total.currency,
          lineTotalMinor,
        };
      });
      const scopedArgs: ProcessRefundScopedArgs = {
        saleId: sale.id,
        reason: reason.trim(),
        note: note.trim() || null,
        lines,
      };
      const res = await processRefundScoped(sessionToken, scopedArgs);
      setResult(res);
    } catch (err) {
      setError(l10nErrorMessage(err, l10n, 'refund-error'));
    } finally {
      refundPendingRef.current = false;
      setProcessing(false);
    }
  }, [session, sessionToken, hasSelection, reason, note, selectedLines, sale, l10n]);

 

  // Mirror the entry animations with a 200ms layered exit fade so the
  // × / Cancel / Done buttons don't snap. Mirrors PosScreen's cousin-
  // modals pattern (commit 1408992): the overlay and modal container
  // each get their own `--exiting` class so two mirrored keyframes
  // play in parallel. Declared BEFORE handleDone so the callback can
  // reference it.
  const exit = useExitAnimation(open, onClose, 300);

  const handleDone = useCallback(() => {
    // Notify the parent FIRST (so any post-refund side effects —
    // toast, refresh ledger, etc — happen immediately, not after
    // the 200 ms fade). Then trigger the fade-out via the hook; the
    // hook will call `onClose()` (the prop) after the fade, which
    // flips the parent's `open` to false and unmounts.
    onRefunded();
    exit.requestClose();
  }, [onRefunded, exit]);

  // ── Focus trap (Escape + Tab cycling) ─────────────────────
  useFocusTrap(panelRef, open && !exit.exiting && !processing, () => exit.requestClose());

  if (!exit.shouldRender) return null;

  // Use direct aria-label rather than wrapping in <Localized attrs>.
  // Observed in jsdom tests (in this codebase) to render the dialog
  // body empty when <Localized attrs={{ 'aria-label': true }}> wraps
  // a complex overlay with deep nested children. Regardless, the
  // direct-aria-label pattern matches 124+ established usages in this
  // codebase for dialog overlays (PaymentModal, ShiftManagementScreen,
  // every *ManagementScreen modal) so it's the safer choice here.
  return (
    // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
    <div
      className={`refund-overlay${exit.exiting ? ' refund-overlay--exiting' : ''}`}
      role="dialog"
      aria-modal="true"
      aria-label={l10n.getString('refund-dialog-aria')}
      onClick={(e) => { if (e.target === e.currentTarget) exit.requestClose(); }}
      onKeyDown={(e) => { if (e.key === 'Escape') exit.requestClose(); }}
      tabIndex={-1}
    >
      <div
        className={`refund-modal${exit.exiting ? ' refund-modal--exiting' : ''}`}
        ref={panelRef}
      >
        {result ? (
          <div className="refund-done">
            <Localized id="refund-done-title">
              <h2 className="refund-done-title">Refund Processed</h2>
            </Localized>
            <Localized
              id="refund-done-amount"
              vars={{ amount: formatMoney({ minor_units: result.totalMinor, currency: sale.total.currency } as Money) }}
            >
              <p className="refund-done-amount">
                Refunded: {formatMoney({ minor_units: result.totalMinor, currency: sale.total.currency } as Money)}
              </p>
            </Localized>
            <Localized id="refund-done">
              <Button variant="primary" onClick={handleDone}>
                Done
              </Button>
            </Localized>
          </div>
        ) : (
          <>
            <header className="refund-header">
              <Localized id="refund-title">
                <h2 className="refund-title">Process Refund</h2>
              </Localized>
              <Localized id="refund-close-aria" attrs={{ 'aria-label': true }}>
                <button
                  type="button"
                  className="refund-close"
                  onClick={() => exit.requestClose()}
                  disabled={exit.exiting}
                  aria-label={l10n.getString('cancel-refund-aria')}
                >
                &times;
              </button>
              </Localized>
            </header>

            <div className="refund-sale-info">
              <Localized id="refund-sale-id" vars={{ id: sale.id.slice(0, 8) }}>
                <span>Sale: {sale.id.slice(0, 8)}&hellip;</span>
              </Localized>
              <Localized id="refund-sale-total" vars={{ amount: formatMoney(sale.total as Money) }}>
                <span>Total: {formatMoney(sale.total as Money)}</span>
              </Localized>
              <Localized
                id="refund-sale-date"
                vars={{ date: formatStoreTimestamp(sale.createdAt, storeTz, numLocale, { year: 'numeric', month: 'numeric', day: 'numeric' }) }}
              >
                <span>
                  {/* Numeric shape kept from the original row; only the ZONE changed. */}
                  Date:{' '}
                  {formatStoreTimestamp(sale.createdAt, storeTz, numLocale, { year: 'numeric', month: 'numeric', day: 'numeric' })}
                </span>
              </Localized>
            </div>

            <div className="refund-lines">
              <Localized id="refund-items-title">
                <h3 className="refund-section-title">Select Items to Refund</h3>
              </Localized>
              {sale.lines.map((line) => {
                const selectedQty = selectedLines[line.id] ?? 0;
                const refundable = refundableQty(line);
                return (
                  <div key={line.id} className={`refund-line ${selectedQty > 0 ? 'refund-line-selected' : ''}`}>
                      <label className="refund-line-label">
                        <Localized id="refund-item-aria" vars={{ sku: line.sku }} attrs={{ 'aria-label': true }}>
                          <input
                            type="checkbox"
                            checked={selectedQty > 0}
                            onChange={() => toggleLine(line.id, refundable)}
                            disabled={refundable <= 0}
                            // A native `title` here was caught by
                            // nativeTooltipCompliance: a disabled control's title
                            // shows on hover in every browser, but the project
                            // reserves tooltips for the Tooltip component and this
                            // modal's own row already explains the cap. The
                            // aria-label below stays: screen readers must hear why
                            // the row is disabled.
                            aria-label={
                              refundable <= 0
                                ? `Refund ${line.sku} (already fully refunded)`
                                : `Refund ${line.sku}`
                            }
                          />
                        </Localized>
                      <span className="refund-line-sku">{line.sku}</span>
                      <span className="refund-line-name">{line.name ?? line.sku}</span>
                      </label>
                    {selectedQty > 0 && (
                      <div className="refund-line-qty">
                        <Localized id="refund-qty-decrease-aria" attrs={{ 'aria-label': true }}>
                          <button
                            type="button"
                            className="refund-qty-btn"
                            onClick={() => changeQty(line.id, -1)}
                            disabled={selectedQty <= 1}
                            aria-label={l10n.getString('decrease-qty-aria')}
                          >−</button>
                        </Localized>
                        <span className="refund-qty-value">{selectedQty}</span>
                        <Localized id="refund-qty-increase-aria" attrs={{ 'aria-label': true }}>
                          <button
                            type="button"
                            className="refund-qty-btn"
                            onClick={() => changeQty(line.id, 1)}
                            disabled={selectedQty >= refundable}
                            aria-label={l10n.getString('increase-qty-aria')}
                          >+</button>
                        </Localized>
                        <span className="refund-line-total">
                          {formatMoney({
                            minor_units: Math.round((line.total_minor ?? 0) * selectedQty / (line.qty ?? 1)),
                            currency: sale.total.currency,
                          } as Money)}
                        </span>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>

            <div className="refund-details">
              <label className="refund-field">
                <Localized id="refund-reason-label">
                  <span>Reason *</span>
                </Localized>
                <Localized id="refund-reason-placeholder" attrs={{ placeholder: true }}>
                  <input
                    type="text"
                    className="refund-input"
                    value={reason}
                    onChange={(e) => setReason(e.target.value)}
                    aria-label={l10n.getString('refund-reason-aria')}
                  />
                </Localized>
              </label>
              <label className="refund-field">
                <Localized id="refund-note-label">
                  <span>Note (internal)</span>
                </Localized>
                <Localized id="refund-note-placeholder" attrs={{ placeholder: true }}>
                  <input
                    type="text"
                    className="refund-input"
                    value={note}
                    onChange={(e) => setNote(e.target.value)}
                    aria-label={l10n.getString('refund-note-aria')}
                  />
                </Localized>
              </label>
            </div>

            {error && <div className="refund-error">{error}</div>}

            <div className="refund-total-row">
              <Localized id="refund-total-label">
                <span className="refund-total-label">Refund Total</span>
              </Localized>
              <span className="refund-total-amount">
                {formatMoney({ minor_units: totalRefund, currency: sale.total.currency } as Money)}
              </span>
            </div>

            {chargesNotRefunded > 0 && (
              <p className="refund-charges-note" data-testid="refund-charges-not-included">
                <Localized
                  id="refund-charges-not-included"
                  vars={{ amount: formatMoney({ minor_units: chargesNotRefunded, currency: sale.total.currency } as Money) }}
                >
                  <span>{formatMoney({ minor_units: chargesNotRefunded, currency: sale.total.currency } as Money)} of tax and charges is not refunded here.</span>
                </Localized>
              </p>
            )}

            <footer className="refund-actions">
              <Localized id="refund-cancel">
                <Button
                  variant="ghost"
                  onClick={() => exit.requestClose()}
                  disabled={processing || exit.exiting}
                >
                  Cancel
                </Button>
              </Localized>
              <Localized id="refund-submit">
                <Button
                  variant="primary"
                  loading={processing}
                  disabled={!hasSelection || !reason.trim()}
                  onClick={handleRefund}
                >
                  Process Refund
                </Button>
              </Localized>
            </footer>
          </>
        )}
      </div>
    </div>
  );
}
