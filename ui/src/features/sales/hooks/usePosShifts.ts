import { useCallback, useEffect, useRef, useState } from 'react';
import type { useLocalization } from '@fluent/react';
import { l10nErrorMessage } from '@/utils/app-error';
import { useExitAnimation } from '@/hooks/useExitAnimation';
import {
  getActiveShiftScoped,
  openShiftScoped,
  closeShiftScoped,
  type ShiftDto,
} from '@/api/shifts';
import { type CartLine, parseBalanceInput } from '@/types/domain';

/** Structural twin of the caller's useRef(l10n) result — non-null current, same bundle type. */
type L10nRef = { current: ReturnType<typeof useLocalization>['l10n'] };

export interface UsePosShiftsParams {
  sessionToken: string;
  userId: string;
  /** Live cart lines — read only to enforce "cart must be empty to close". */
  lines: CartLine[];
  /**
   * Whether an open tab is being worked on. Read only by the close-shift guard.
   *
   * `lines` alone is NOT sufficient on restaurant POS: the local cart can be
   * completely empty while a table still has an open tab, because a resumed tab's
   * lines load into the cart on demand. A shift closed in that state leaves the
   * tab outstanding and unreconciled — a cash-control failure, on the surface
   * where the shift exists to count cash.
   */
  hasOpenTab?: boolean;
  /**
   * Late-binding variant of `hasOpenTab`.
   *
   * WHY BOTH EXIST: `activeOpenBillId` lives in `usePosHeldCarts`, which PosScreen
   * instantiates AFTER this hook, so the value cannot be passed as a plain argument
   * here — the declaration order forbids it. The caller declares the ref before this
   * hook and assigns it after the other one, and reads here at click time. Same shape
   * as `l10nRef`, which exists for the same reason and is already threaded through.
   *
   * A ref is also correct rather than merely convenient: the guard must read the
   * CURRENT tab state at the moment Close is pressed, not the value captured when the
   * hook was configured.
   */
  hasOpenTabRef?: { current: boolean };
  /** Bundle ref, threaded in so the callbacks keep their stable dep chain. */
  l10nRef: L10nRef;
  /** Active store currency code (e.g. 'IDR', 'USD'). Defaults to 'IDR'. */
  currency?: string;
}

type CloseShiftBlockKey = 'pos-close-shift-cart-error' | 'pos-close-shift-open-tab-error';

/**
 * Why a shift close must be refused right now, or null when it may proceed.
 *
 * Enforce: cart must be empty before closing shift. AND no open tab may be
 * outstanding. `lines.length > 0` covers the local cart but says nothing
 * about a table's tab: on restaurant POS a resumed tab leaves lines in the
 * cart only while it is being worked on, so the cart reading empty is the
 * normal state for "a customer has a tab on this terminal". Closing then
 * orphans the tab with nothing on screen to say so.
 *
 * The open-tab message is its own string rather than the cart one: "empty
 * the cart" is actionable, "you have an open tab" is what the operator
 * actually needs to hear, and reusing the cart text would send them to
 * clear a cart that is already clear.
 *
 * The ref variant is read at call time, so both the click guard and the
 * confirm-time re-check see the CURRENT tab state, not a captured value.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function closeShiftBlockKey(
  lines: CartLine[],
  hasOpenTab: boolean,
  hasOpenTabRef: { current: boolean } | undefined,
): CloseShiftBlockKey | null {
  if (lines.length > 0) return 'pos-close-shift-cart-error';
  const openTab = hasOpenTabRef ? hasOpenTabRef.current : hasOpenTab;
  return openTab ? 'pos-close-shift-open-tab-error' : null;
}

/**
 * MONEY-02 + MONEY-05: exact decimal parse scaled to currency exponent,
 * refusing anything unparseable or negative. `emptyBalance` is what a
 * blank field means, and it differs by direction: closing requires a
 * counted amount, so blank is refused (null); opening with a blank field
 * means a zero float, which parseBalanceInput itself also returns for ''.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function shiftBalance(input: string, currency: string, emptyBalance: number | null): number | null {
  const balance = input.trim() === '' ? emptyBalance : parseBalanceInput(input, currency);
  return balance === null || balance < 0 ? null : balance;
}

/**
 * How a confirm write ended, from the screen's point of view. A superseded
 * write DID happen server-side under the old session; only its adoption by
 * the new session's screen is refused (see sessionRef in the hook), so it
 * is neither applied nor surfaced as an error.
 */
type ShiftWriteOutcome<T> =
  | { kind: 'applied'; value: T }
  | { kind: 'superseded' }
  | { kind: 'failed'; error: unknown };

// skipcq: JS-0067 -- ES module scope, not the global scope
async function settleShiftWrite<T>(
  write: () => Promise<T>,
  superseded: () => boolean,
): Promise<ShiftWriteOutcome<T>> {
  try {
    const value = await write();
    return superseded() ? { kind: 'superseded' } : { kind: 'applied', value };
  } catch (error) {
    return superseded() ? { kind: 'superseded' } : { kind: 'failed', error };
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyCloseShiftOutcome(
  outcome: ShiftWriteOutcome<ShiftDto>,
  deps: {
    setClosedShiftSummary: (summary: ShiftDto) => void;
    setActiveShift: (shift: ShiftDto | null) => void;
    setCloseShiftError: (message: string) => void;
    l10nRef: L10nRef;
  },
): void {
  if (outcome.kind === 'applied') {
    deps.setClosedShiftSummary(outcome.value);
    deps.setActiveShift(null); // no longer active
  } else if (outcome.kind === 'failed') {
    deps.setCloseShiftError(
      l10nErrorMessage(outcome.error, deps.l10nRef.current, 'pos-close-shift-failed'),
    );
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyOpenShiftOutcome(
  outcome: ShiftWriteOutcome<ShiftDto>,
  deps: {
    setActiveShift: (shift: ShiftDto) => void;
    requestClose: () => void;
    setCloseShiftError: (message: string) => void;
    l10nRef: L10nRef;
  },
): void {
  if (outcome.kind === 'applied') {
    deps.setActiveShift(outcome.value);
    deps.requestClose();
  } else if (outcome.kind === 'failed') {
    // A refused open is NOT rare and was silently swallowed: the backend
    // rejects a second open shift for the signed-in user
    // (crates/kasirmu-core/src/db/shifts.rs:64-75), so before this line the click
    // simply did nothing visible — no toast, no error, modal left standing.
    // Same surfacing idiom the close path uses (setCloseShiftError +
    // l10nErrorMessage), whose inline banner is role="alert" in CartPanel and
    // renders while no close modal is open — so it shows on top of the
    // open-shift modal, which deliberately STAYS open so the cashier can
    // correct the balance and retry.
    deps.setCloseShiftError(
      l10nErrorMessage(outcome.error, deps.l10nRef.current, 'retail-toast-failed-open-shift'),
    );
  }
}

/**
 * Shift lifecycle for the POS screen: the active shift, its load-on-mount /
 * on-session-change fetch, the live elapsed-shift clock, and everything the
 * open-shift and close-shift flows own (modal visibility, exit animations,
 * form fields, in-flight flags, the inline error banner and the four
 * handlers that drive them).
 *
 * Moved verbatim out of PosScreen.tsx — same names, same logic, same memo
 * dependencies, same 60s tick interval, same error text.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function usePosShifts({ sessionToken, userId, lines, l10nRef, currency = 'IDR', hasOpenTab = false, hasOpenTabRef }: UsePosShiftsParams) {
  const [activeShift, setActiveShift] = useState<ShiftDto | null>(null);
  const activeShiftRef = useRef(activeShift);
  activeShiftRef.current = activeShift;
  // Identity of the session currently on screen, for the confirm writes
  // below. The active-shift READ is sequence-guarded against a session
  // switch (see shiftSeq), but a confirm write started under session A
  // that resolves after a hot-swap to session B used to apply A's
  // outcome to B's till: a late open installed A's shift as the gate
  // for B's sales, a late close nulled B's genuinely open shift and
  // showed A's summary, a late refusal bannered B with A's error. The
  // write itself already happened server-side under A; only its
  // adoption by B's screen is refused. The in-flight flags still clear
  // in `finally` either way, so B's buttons re-arm.
  const sessionRef = useRef({ sessionToken, userId });
  sessionRef.current = { sessionToken, userId };
  const writeSuperseded = useCallback(
    (token: string, user: string) =>
      sessionRef.current.sessionToken !== token || sessionRef.current.userId !== user,
    [],
  );
  const [shiftLoading, setShiftLoading] = useState(true);
  // -- Shift-service availability ------------------------------------
  // Whether the shift feature is reachable AT ALL on this shell. Shifts are
  // INFORMATIONAL (cash reconciliation + the weekly reporting chart), and
  // open_shift_scoped / get_active_shift_scoped / close_shift_scoped are
  // registered on the desktop client only: the tablet's generate_handler!
  // carries none of them. The load below used to collapse every failure into
  // `activeShift = null`, which made "the command does not exist here"
  // indistinguishable from "no shift is open". That mattered because the POS
  // guards (add-to-cart, pay, barcode) read `activeShiftRef.current` and REFUSE
  // when it is null, so on a shell without the commands `activeShift` could
  // never become non-null and an informational feature silently blocked every
  // sale behind the misleading toast "Open a shift first". Tracking the
  // failure and making the guards feature-aware is what stops an unreachable
  // reporting feature from gating the till.
  const [shiftUnavailable, setShiftUnavailable] = useState(false);
  const shiftUnavailableRef = useRef(shiftUnavailable);
  shiftUnavailableRef.current = shiftUnavailable;
  // Live elapsed-shift clock: while a shift is open, tick every minute so
  // the header can show a running "2h 15m" instead of the bare opening
  // time (which read like a wall clock). The interval stops when the
  // shift closes — activeShift → null runs the effect's cleanup.
  const [shiftNow, setShiftNow] = useState(() => Date.now());
  useEffect(() => {
    if (!activeShift) return;
    // Rebase the elapsed anchor the instant a shift becomes active so the
    // first render is accurate even if the screen was mounted long before.
    setShiftNow(Date.now());
    const id = window.setInterval(() => setShiftNow(Date.now()), 60_000);
    return () => window.clearInterval(id);
  }, [activeShift]);

  const [showCloseShift, setShowCloseShift] = useState(false);
  const [showOpenShift, setShowOpenShift] = useState(false);
  // Fade the open-shift modal out before the parent setter flips
  // showOpenShift to false. Used by Cancel + Escape + Open-success.
  const openShiftExit = useExitAnimation(
    showOpenShift,
    () => setShowOpenShift(false),
  );
  const [closingBalance, setClosingBalance] = useState('');
  const [openingBalance, setOpeningBalance] = useState('');
  const [shiftNotes, setShiftNotes] = useState('');
  const [closingShift, setClosingShift] = useState(false);
  const [openingShift, setOpeningShift] = useState(false);
  // Synchronous re-entry latch for the open write. `openingShift` is state:
  // it commits on the next render, so a double tap (or Enter + click) in one
  // task dispatched handleConfirmOpenShift twice before the button's
  // `disabled` or the modal's Enter guard could see the first. The backend
  // refuses the replay (one open shift per user), and that refusal bannered
  // 'failed to open shift' over a shift that DID open. The retail screen's
  // twin handler already latches this way (openingShiftRef there).
  const openingShiftRef = useRef(false);
  // Same latch for the close write, for the same reason: `closingShift`
  // state cannot refuse a same-tick replay, and the backend's refusal of
  // the second close (already closed) bannered 'pos-close-shift-failed'
  // over a close that DID land. The retail and EOD close handlers already
  // latch this way (closingShiftRef there).
  const closingShiftRef = useRef(false);
  const [closeShiftError, setCloseShiftError] = useState<string | null>(null);
  const [closedShiftSummary, setClosedShiftSummary] = useState<ShiftDto | null>(null);
  // Fade the inline shift-error banner out. The error is set when
  // the cashier tries to close the shift while the cart is not empty.
  // Dismiss via × fades with a 200ms height-opacity mirror before
  // clearing the error string.
  const shiftErrorExit = useExitAnimation(
    !!closeShiftError && !showCloseShift,
    () => setCloseShiftError(null),
  );

  // Fade the close-shift confirmation modal out before the parent
  // state flips. Used by Cancel + Escape. The confirm-success path
  // that swaps to the summary view intentionally SNAPS (no fade on
  // the confirmation) because the new summary has its own entry
  // animation — adding an exit fade on the old one would visually
  // double up with the new entry.
  const closeShiftExit = useExitAnimation(
    showCloseShift && !closedShiftSummary,
    () => {
      setShowCloseShift(false);
      setCloseShiftError(null);
    },
  );
  // Fade the close-shift success summary out before clearing all
  // three related states. Used by the Done button.
  const shiftSummaryExit = useExitAnimation(
    !!closedShiftSummary,
    () => {
      setClosedShiftSummary(null);
      setShowCloseShift(false);
      setCloseShiftError(null);
    },
  );

  // Load active shift on mount and when session changes.
  //
  // A rejection here is NOT the same as "no shift is open", and the two used
  // to be collapsed by a bare .catch(() => setActiveShift(null)). The
  // distinction is load-bearing: on a shell whose generate_handler! does not
  // carry the shift commands, every load rejects, and the swallowed rejection
  // left activeShift permanently null — indistinguishable from a store where
  // nobody had opened a shift. The guards then refused every sale. Setting
  // shiftUnavailable makes the failure observable, lets the guards stand down,
  // and keeps a genuine no-shift-open store on the original path.
  // Guarded. The deps name sessionToken, so a store switch starts a second read
  // while the first is in flight, and a slower earlier one would land last.
  // Same class as CurrencyContext (51c86e9e8), SettingsContext (09ac4df43),
  // BrandContext (184fcc75e), ShiftBar (88415f10f), PosScreen (760e0c8da) and
  // StockTransfersScreen (1b0f0fb3a); the write-up is at SettingsContext:207.
  //
  // Unlike the PaymentModal one measured in round 88, this one is MONEY:
  // activeShift GATES EVERY SALE. PosScreen refuses to add a product or open a
  // payment when there is no shift (`!activeShiftRef.current &&
  // !shiftUnavailableRef.current`, :406 and :470), so a stale read goes wrong in
  // both directions --
  //
  //   - a stale null tells the cashier to open a shift when one IS open;
  //   - a stale shift from the PREVIOUS store leaves the POS believing a shift is
  //     open at a location that does not belong to this store.
  //
  // Both arms are guarded, including the spinner: a superseded read must not clear
  //   the current one or stand the shift gate down for the load in flight.
  const shiftSeq = useRef(0);

  useEffect(() => {
    if (!userId) {
      setActiveShift(null);
      setShiftUnavailable(false);
      setShiftLoading(false);
      return;
    }
    const seq = ++shiftSeq.current;
    const stale = () => shiftSeq.current !== seq;
    setShiftLoading(true);
    getActiveShiftScoped(sessionToken)
      .then((shift) => {
        if (stale()) return;
        setActiveShift(shift);
        setShiftUnavailable(false);
      })
      .catch(() => {
        if (stale()) return;
        // The shift service could not be reached. We cannot tell a missing
        // command from a transport failure here, and refusing to sell on
        // either would gate the till on an informational feature — so the
        // shift UI stands down and the POS keeps working.
        setActiveShift(null);
        setShiftUnavailable(true);
      })
      .finally(() => {
        if (!stale()) setShiftLoading(false);
      });
    return () => { shiftSeq.current += 1; };
  }, [userId, sessionToken]);

  const handleCloseShiftClick = useCallback(() => {
    setCloseShiftError(null);
    setClosedShiftSummary(null);
    // Cart-empty + no-open-tab guard; see closeShiftBlockKey for why both.
    const block = closeShiftBlockKey(lines, hasOpenTab, hasOpenTabRef);
    if (block) {
      setCloseShiftError(l10nRef.current.getString(block));
      return;
    }
    setClosingBalance('');
    setShiftNotes('');
    setShowCloseShift(true);
    // NOTE for the dep array below: `hasOpenTabRef` is deliberately NOT listed. A
    // ref's identity is stable across renders and mutating it never triggers one, so
    // listing it would be both unnecessary and misleading. The value is read at CLICK
    // time, which is the behaviour this guard wants anyway — the current tab state,
    // not the value captured when the callback was created.
  },
    // `hasOpenTabRef` is listed because the linter reads it, and it is harmless to
  // list: a ref object's identity is stable across renders, so it never invalidates
  // the memo on its own. The VALUE is what is read at click time, so the guard always
  // sees the current tab state regardless.
    [lines, hasOpenTab, hasOpenTabRef, l10nRef], // l10n via ref - the ref itself is now a listed, stable dep
  );

  const handleConfirmCloseShift = useCallback(async () => {
    if (!activeShift) return;
    // Re-run the click-time guard at CONFIRM time. The modal can sit open
    // while the world changes behind it: the barcode scanner stays enabled
    // with no modal condition, so a scan during counted-cash entry puts a
    // line in the cart, and a tab can become outstanding (hasOpenTabRef
    // flips) while the dialog is up. Without this re-check, timing alone
    // reached the close the click guard exists to refuse — a shift closed
    // over an unsold cart or an unreconciled tab. Same messages as the
    // click path; the modal stays open so the operator can clear the
    // cart/tab and confirm again.
    const block = closeShiftBlockKey(lines, hasOpenTab, hasOpenTabRef);
    if (block) {
      setCloseShiftError(l10nRef.current.getString(block));
      return;
    }
    // Closing requires a counted amount: a blank field is refused.
    const balance = shiftBalance(closingBalance, currency, null);
    if (balance === null) return;
    if (closingShiftRef.current) return;
    closingShiftRef.current = true;
    setClosingShift(true);
    setCloseShiftError(null);
    try {
      const outcome = await settleShiftWrite(
        () => closeShiftScoped(sessionToken, activeShift.id, balance, shiftNotes.trim() || null),
        () => writeSuperseded(sessionToken, userId),
      );
      applyCloseShiftOutcome(outcome, {
        setClosedShiftSummary,
        setActiveShift,
        setCloseShiftError,
        l10nRef,
      });
    } finally {
      closingShiftRef.current = false;
      setClosingShift(false);
    }
  }, [activeShift, lines, hasOpenTab, hasOpenTabRef, closingBalance, shiftNotes, sessionToken, userId, writeSuperseded, l10nRef, currency]); // l10n via ref - stable dep, see above

  const handleOpenShiftClick = useCallback(() => {
    setOpeningBalance('');
    setShowOpenShift(true);
  }, []);

  const handleConfirmOpenShift = useCallback(async () => {
    // Opening with a blank field means a zero float.
    const balance = shiftBalance(openingBalance, currency, 0);
    if (balance === null) return;
    if (openingShiftRef.current) return;
    openingShiftRef.current = true;
    setOpeningShift(true);
    try {
      const outcome = await settleShiftWrite(
        () => openShiftScoped(sessionToken, balance),
        () => writeSuperseded(sessionToken, userId),
      );
      applyOpenShiftOutcome(outcome, {
        setActiveShift,
        requestClose: () => openShiftExit.requestClose(),
        setCloseShiftError,
        l10nRef,
      });
    } finally {
      openingShiftRef.current = false;
      setOpeningShift(false);
    }
  }, [openingBalance, openShiftExit, sessionToken, userId, writeSuperseded, l10nRef, setCloseShiftError, currency]);

  return {
    activeShift,
    activeShiftRef,
    shiftUnavailable,
    shiftUnavailableRef,
    shiftLoading,
    shiftNow,
    setShowCloseShift,
    openShiftExit,
    closingBalance,
    setClosingBalance,
    openingBalance,
    setOpeningBalance,
    shiftNotes,
    setShiftNotes,
    closingShift,
    openingShift,
    closeShiftError,
    setCloseShiftError,
    closedShiftSummary,
    shiftErrorExit,
    closeShiftExit,
    shiftSummaryExit,
    handleCloseShiftClick,
    handleConfirmCloseShift,
    handleOpenShiftClick,
    handleConfirmOpenShift,
  };
}
