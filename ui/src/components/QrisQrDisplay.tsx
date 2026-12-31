import { useState, useEffect, useRef } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { Localized, useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components';
import { useExitAnimation } from '@/hooks/useExitAnimation';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { minorUnitExponent } from '@/types/domain';
import { triggerInteraction } from '@/utils/interaction';
import { listen } from '@/api/tauri';
import './QrisQrDisplay.css';

interface QrisQrDisplayProps {
  amount: number;
  currency: string;
  reference: string;
  isOpen: boolean;
  onClose: () => void;
  onPaymentConfirmed: () => void;
  // ── QRIS Auto (dynamic Midtrans charge) mode ──────────────────────
  // Every prop below is optional; with none set the component is the
  // historical manual demo display byte-for-byte (its characterization
  // suite pins that). Auto mode replaces the pseudo-QR + fake-timer
  // confirmation with the REAL payload, a REAL settlement poll, and the
  // gateway expiry countdown.
  /** The EMVCo QRIS payload string from the cloud charge. When present,
   *  a real scannable QR is rendered instead of the placeholder grid. */
  qrString?: string;
  /** Auto mode: one settlement probe. Resolves true when the cloud ledger
   *  shows settled. Transient rejections are swallowed (the countdown
   *  bounds the loop) — the webhook may simply not have landed yet. */
  pollSettled?: () => Promise<boolean>;
  /** Auto mode: seconds from open until the gateway expires the QR
   *  (from the charge response's `expiresInSecs` — 300, NOT 15 minutes). */
  expiresInSeconds?: number;
  /** Auto mode: the countdown reached zero while still unpaid. */
  onExpired?: () => void;
  /** Auto mode: cashier chose to mint a fresh charge for the same sale. */
  onReissue?: () => void;
}

/** Poll-backoff progression, seconds: 2, 3, 5, 8, then capped at 10. */
const AUTO_POLL_SCHEDULE = [2, 3, 5, 8];
const AUTO_POLL_CAP_SECS = 10;

/**
 * Auto-confirm window for bank push notifications. Amount match alone
 * must never confirm: a stale or replayed notification for the same
 * amount (previous sale, re-delivered push) would otherwise settle a
 * sale nobody paid. A notification may auto-confirm only when its
 * device timestamp is at/after this dialog opened (same-device clock:
 * Android `postTime` vs `Date.now()`), no older than the max age at
 * receipt, and not beyond the future-skew allowance.
 * - Max age 300s aligns with the gateway QR validity (`expiresInSecs`
 *   is 300, see props above): a notification older than a QR could
 *   live cannot belong to the sale on screen.
 * - Future skew 120s mirrors the Rust QrisMatchEngine guard.
 * Notifications failing the window leave the manual cashier-assert
 * path untouched.
 */
const NOTIFICATION_MAX_AGE_MS = 300_000;
const NOTIFICATION_FUTURE_SKEW_MS = 120_000;

/**
 * Fingerprints of notifications that already auto-confirmed a sale
 * this session. Module-level so a replayed/re-delivered notification
 * cannot confirm a second same-amount sale across remounts. Capped
 * FIFO; the window checks above bound how long a replay stays
 * plausible anyway.
 */
const confirmedNotificationFingerprints = new Set<string>();
const MAX_CONFIRMED_FINGERPRINTS = 100;

interface QrisPaymentNotification {
  provider?: string;
  amountMinor?: number;
  amount?: number;
  rawText?: string;
  packageName?: string;
  senderName?: string | null;
  /** Android producer field name (epoch ms, `StatusBarNotification.postTime`). */
  timestamp?: number;
  /** Rust/dev-mock producer field name (epoch ms). */
  timestampMs?: number;
}

function notificationFingerprint(
  data: QrisPaymentNotification,
  amount: number,
  timestampMs: number,
): string {
  return JSON.stringify([
    data.provider ?? '',
    data.packageName ?? '',
    amount,
    timestampMs,
    data.rawText ?? '',
    data.senderName ?? '',
  ]);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function validNotificationFingerprint(
  data: QrisPaymentNotification,
  amount: number,
  openedAt: number | null,
): string | null {
  const receivedAmount = data.amountMinor ?? data.amount;
  if (receivedAmount !== amount) return null;
  const timestampMs = data.timestampMs ?? data.timestamp;
  if (
    openedAt === null ||
    timestampMs === undefined ||
    !Number.isFinite(timestampMs) ||
    timestampMs < openedAt
  ) {
    return null;
  }
  const now = Date.now();
  if (
    timestampMs > now + NOTIFICATION_FUTURE_SKEW_MS ||
    now - timestampMs > NOTIFICATION_MAX_AGE_MS
  ) {
    return null;
  }
  return notificationFingerprint(data, amount, timestampMs);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function QrisExpiredActions({
  onReissue,
  requestClose,
  exiting,
}: {
  onReissue: (() => void) | undefined;
  requestClose: () => void;
  exiting: boolean;
}) {
  const { l10n } = useLocalization();
  return (
    <div className="qris-expired" role="alert">
      <Localized id="payment-qris-expired-title">
        <span className="qris-expired-title">The QR code expired</span>
      </Localized>
      <div className="qris-expired-actions">
        {onReissue && (
          <button
            type="button"
            className="qris-expired-btn"
            onClick={onReissue}
            aria-label={requiredLocalized(l10n, 'payment-qris-reissue')}
          >
            <Localized id="payment-qris-reissue">
              <span>Generate a new QR</span>
            </Localized>
          </button>
        )}
        <button
          type="button"
          className="qris-expired-btn qris-expired-btn--cancel"
          onClick={() => requestClose()}
          disabled={exiting}
          aria-label={requiredLocalized(l10n, 'payment-qris-cancel')}
        >
          <Localized id="payment-qris-cancel">
            <span>Cancel</span>
          </Localized>
        </button>
      </div>
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function QrisStatusSection({
  status,
  remainingSecs,
  onReissue,
  requestClose,
  exiting,
  listenerEnabled,
  autoMode,
  setStatus,
  verifiedProvider,
}: {
  status: 'waiting' | 'confirmed' | 'expired';
  remainingSecs: number | null;
  onReissue: (() => void) | undefined;
  requestClose: () => void;
  exiting: boolean;
  listenerEnabled: boolean | null;
  autoMode: boolean;
  setStatus: (status: 'waiting' | 'confirmed' | 'expired') => void;
  verifiedProvider: string | null;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    {remainingSecs !== null && status === 'waiting' && (
      <p className="qris-countdown" role="timer">
        <Localized id="payment-qris-countdown" vars={{ seconds: remainingSecs }}>
          <span>Expires in {remainingSecs}s</span>
        </Localized>
      </p>
    )}

    {status === 'expired' && (
      <QrisExpiredActions onReissue={onReissue} requestClose={requestClose} exiting={exiting} />
    )}

    {status === 'waiting' && (
      <div className="qris-status" role="status" aria-label={requiredLocalized(l10n, 'payment-qris-waiting-aria')}>
        <div className="qris-spinner" aria-hidden="true" />
        <Localized id="payment-qris-waiting">
          <span>Waiting for payment...</span>
        </Localized>
      </div>
    )}

    {status === 'waiting' && listenerEnabled === true && (
      <div className="qris-listener-status" role="status">
        <span className="qris-listener-pulse-dot" aria-hidden="true" />
        <Localized id="payment-qris-listener-listening">
          <span>Auto-verifying via bank push notifications...</span>
        </Localized>
      </div>
    )}

    {status === 'waiting' && listenerEnabled === false && (
      <button
        type="button"
        className="qris-listener-enable-btn"
        onClick={() => window.__kasirmuNative?.openNotificationListenerSettings?.()}
      >
        <Localized id="payment-qris-listener-enable-hint">
          <span>Enable instant auto-verification</span>
        </Localized>
      </button>
    )}

    {/* Manual mode only: with no settlement feed, the cashier is the
        oracle. Auto mode has no button — its poll is the truth. */}
    {status === 'waiting' && !autoMode && (
      <button
        type="button"
        className="qris-manual-confirm-btn"
        onClick={() => setStatus('confirmed')}
        aria-label={requiredLocalized(l10n, 'payment-qris-manual-confirm')}
      >
        <Localized id="payment-qris-manual-confirm">
          <span>I received the payment</span>
        </Localized>
      </button>
    )}

    {status === 'confirmed' && (
      <div className="qris-status qris-status--success" role="status" aria-label={requiredLocalized(l10n, 'payment-qris-confirmed-aria')}>
        <Localized
          id={verifiedProvider ? 'payment-qris-listener-verified' : 'payment-qris-confirmed'}
          vars={{ provider: verifiedProvider ?? '' }}
        >
          <span>{verifiedProvider ? `Payment verified via ${verifiedProvider}!` : 'Payment confirmed!'}</span>
        </Localized>
      </div>
    )}
    </>
  );
}

/**
 * Full-screen QRIS QR code payment modal.
 * Manual mode: deterministic pseudo-QR + demo polling, confirmed by the
 * cashier's out-of-band check. Auto mode (props above): real QR payload,
 * real settlement poll with backoff, and the gateway expiry countdown.
 */
export default function QrisQrDisplay({
  amount,
  currency,
  reference,
  isOpen,
  onClose,
  onPaymentConfirmed,
  qrString,
  pollSettled,
  expiresInSeconds,
  onExpired,
  onReissue,
}: QrisQrDisplayProps) {
  const { l10n } = useLocalization();
  const [status, setStatus] = useState<'waiting' | 'confirmed' | 'expired'>('waiting');
  const [remainingSecs, setRemainingSecs] = useState<number | null>(null);
  const [verifiedProvider, setVerifiedProvider] = useState<string | null>(null);
  const [listenerEnabled, setListenerEnabled] = useState<boolean | null>(null);
  const autoMode = pollSettled !== undefined;
  // onPaymentConfirmed / onExpired identity churns with parent renders; keep the latest in a
  // ref so the effects fire with the latest callback without restarting their timers.
  const onPaymentConfirmedRef = useRef(onPaymentConfirmed);
  onPaymentConfirmedRef.current = onPaymentConfirmed;
  const onExpiredRef = useRef(onExpired);
  onExpiredRef.current = onExpired;

  // Check if native Android QRIS push notification listener is enabled
  useEffect(() => {
    if (!isOpen) {
      setVerifiedProvider(null);
      return;
    }
    if (typeof window !== 'undefined' && window.__kasirmuNative?.isQrisNotificationListenerEnabled) {
      try {
        setListenerEnabled(window.__kasirmuNative.isQrisNotificationListenerEnabled());
      } catch {
        setListenerEnabled(null);
      }
    }
  }, [isOpen]);

  // When this dialog (re)opened for the current reference — the
  // auto-confirm window's lower bound. A re-issued reference restarts
  // the window, mirroring the settlement-poll restart below.
  const openedAtRef = useRef<number | null>(null);
  useEffect(() => {
    openedAtRef.current = isOpen ? Date.now() : null;
  }, [isOpen, reference]);

  // ── Zero-MDR QRIS Notification Listener ────────────────────────
  // When an incoming push notification from an Indonesian bank/e-wallet
  // arrives on the tablet/desktop, auto-confirm only if the parsed
  // amount matches this invoice AND the notification is fresh,
  // in-window, and not one that already confirmed a sale (see
  // NOTIFICATION_MAX_AGE_MS). Anything else leaves the dialog waiting
  // for the manual cashier assert.
  useEffect(() => {
    if (!isOpen || status !== 'waiting') return;
    let unlistenTauri: (() => void) | undefined;
    let cancelled = false;
    let confirmed = false;

    const onPaymentReceived = (data?: QrisPaymentNotification) => {
      if (!data || confirmed) return;
      const fingerprint = validNotificationFingerprint(data, amount, openedAtRef.current);
      if (!fingerprint) return;
      if (confirmedNotificationFingerprints.has(fingerprint)) return;
      confirmedNotificationFingerprints.add(fingerprint);
      if (confirmedNotificationFingerprints.size > MAX_CONFIRMED_FINGERPRINTS) {
        const oldest = confirmedNotificationFingerprints.values().next().value;
        if (oldest !== undefined) confirmedNotificationFingerprints.delete(oldest);
      }
      confirmed = true;
      setVerifiedProvider(data.provider ?? 'QRIS');
      setStatus('confirmed');
    };

    const handleQrisPayment = (e: Event) => {
      const customEvent = e as CustomEvent<QrisPaymentNotification>;
      onPaymentReceived(customEvent.detail);
    };

    window.addEventListener('kasirmu:qrisPaymentNotification', handleQrisPayment);

    listen<QrisPaymentNotification>('kasirmu:qrisPaymentNotification', (event) => {
      onPaymentReceived(event.payload);
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenTauri = fn;
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      unlistenTauri?.();
      window.removeEventListener('kasirmu:qrisPaymentNotification', handleQrisPayment);
    };
  }, [isOpen, status, amount]);

  // ── Manual mode: the cashier asserts, nothing confirms on a timer ──
  // The pre-3.2 demo flipped this dialog to "Payment confirmed!" after
  // 8 s of fake polling and the modal built a REAL completed sale behind
  // it — money that never arrived. The assert is now explicit: manual
  // QRIS has no settlement feed (that is the whole difference from Auto),
  // so the only honest surface is the cashier saying they saw it, and
  // `handleQrConfirmed` records that assertion under their session.
  // Closing while open (or before asserting) resets to waiting, so a
  // re-opened dialog can never inherit a stale confirmed state.
  useEffect(() => {
    if (!isOpen) setStatus('waiting');
  }, [isOpen]);

  // ── Real settlement polling (auto mode) ──────────────────────────
  // Changing `reference` (a re-issued order id) restarts the loop fresh.
  useEffect(() => {
    if (!isOpen || !autoMode || status !== 'waiting') return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    let stepIdx = 0;
    const tick = async () => {
      let settled = false;
      try {
        settled = await pollSettled!();
      } catch {
        // Transient (network, token refresh, webhook lag) — keep polling;
        // the countdown is the honest stop condition, not error counts.
      }
      if (cancelled) return;
      if (settled) {
        setStatus('confirmed');
        return;
      }
      const secs = AUTO_POLL_SCHEDULE[stepIdx] ?? AUTO_POLL_CAP_SECS;
      stepIdx += 1;
      timer = setTimeout(tick, secs * 1000);
    };
    timer = setTimeout(tick, (AUTO_POLL_SCHEDULE[0] ?? AUTO_POLL_CAP_SECS) * 1000);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, autoMode, reference, status]);

  // ── Expiry countdown (auto mode) ─────────────────────────────────
  useEffect(() => {
    if (!isOpen || !pollSettled || !expiresInSeconds) {
      setRemainingSecs(null);
      return;
    }
    const deadline = Date.now() + expiresInSeconds * 1000;
    setRemainingSecs(expiresInSeconds);
    const interval = setInterval(() => {
      const left = Math.max(0, Math.round((deadline - Date.now()) / 1000));
      setRemainingSecs(left);
      if (left <= 0) {
        clearInterval(interval);
        setStatus((s) => (s === 'waiting' ? 'expired' : s));
        onExpiredRef.current?.();
      }
    }, 1000);
    return () => clearInterval(interval);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, reference, expiresInSeconds]);

  useEffect(() => {
    if (status !== 'confirmed') return;
    triggerInteraction('pay');
    const timer = setTimeout(() => {
      onPaymentConfirmedRef.current();
    }, 1200);
    return () => clearTimeout(timer);
  }, [status]);

  // Layered exit to mirror the entry (added in this PR). Mirrors
  // the PosScreen cousin-modals pattern (commit 1408992): the
  // overlay and container each get their own `--exiting` class so
  // two mirrored keyframes play in parallel.
  //
  // Explicit 300: qris-overlay-out / qris-container-out run at
  // var(--duration-300) (QrisQrDisplay.css:138,142), so the timer that unmounts
  // the surface has to be 300 too. Left on the hook default it would have
  // silently followed the default back to 200 and unmounted 100 ms into a 300 ms
  // fade.
  const exit = useExitAnimation(isOpen, onClose, 300);

  // A11Y-02: complete dialog semantics — initial focus, Tab containment,
  // Escape, scroll lock, and focus restoration all via the shared trap.
  const overlayRef = useRef<HTMLDivElement | null>(null);
  useFocusTrap(overlayRef, exit.shouldRender && !exit.exiting, () => exit.requestClose());

  if (!exit.shouldRender) return null;

  return (
    <div
      ref={overlayRef}
      className={`qris-overlay${exit.exiting ? ' qris-overlay--exiting' : ''}`}
      role="dialog"
      aria-modal="true"
      aria-label={requiredLocalized(l10n, 'payment-qris-dialog-aria')}
    >
      <div
        className={`qris-container${exit.exiting ? ' qris-container--exiting' : ''}`}
      >
        <button
          type="button"
          className="qris-close"
          onClick={() => exit.requestClose()}
          disabled={exit.exiting}
          aria-label={requiredLocalized(l10n, 'payment-qris-close-aria')}
        >
          &times;
        </button>

        <div className="qris-header">
          <Localized id="payment-qris-scan">
            <h2 className="qris-title">Scan with your payment app</h2>
          </Localized>
          <p className="qris-subtitle">QRIS</p>
        </div>

        <div className={`qris-qr-wrapper ${status === 'waiting' ? 'qris-pulse' : ''}`}>
          {qrString ? (
            <div
              className="qris-qr-real"
              role="img"
              aria-label={requiredLocalized(l10n, 'payment-qris-qr-aria')}
            >
              <QRCodeSVG value={qrString} size={224} level="M" marginSize={2} />
            </div>
          ) : (
            // The pre-3.2 demo drew a 21×21 hash-seeded pseudo-QR here —
            // 441 cells of pure theater that scanned to nothing. A
            // customer-facing money surface never gets to pretend; with
            // no merchant static payload configured (agents-5 R2) the
            // dialog says so and names where the fix lives. The
            // cashier-assert path below still works for the physical
            // counter-poster scenario.
            <div className="qris-qr-not-configured" role="note">
              <Localized id="payment-qris-not-configured">
                <span>Merchant static QR not configured — set it under Settings › Local payment methods.</span>
              </Localized>
            </div>
          )}
        </div>

        <div className="qris-details">
          <div className="qris-detail-row">
            <span className="qris-detail-label">{requiredLocalized(l10n, 'payment-qris-amount')}</span>
            <span className="qris-detail-value">
              {(amount / 10 ** minorUnitExponent(currency)).toFixed(minorUnitExponent(currency))} {currency}
            </span>
          </div>
          <div className="qris-detail-row">
            <span className="qris-detail-label">{requiredLocalized(l10n, 'payment-qris-reference')}</span>
            <span className="qris-detail-value qris-detail-value--mono">{reference}</span>
          </div>
          <div className="qris-detail-row">
            <span className="qris-detail-label">{requiredLocalized(l10n, 'payment-qris-merchant')}</span>
            <span className="qris-detail-value">{requiredLocalized(l10n, 'payment-qris-merchant-name')}</span>
          </div>
        </div>

        <QrisStatusSection
          status={status}
          remainingSecs={remainingSecs}
          onReissue={onReissue}
          requestClose={() => exit.requestClose()}
          exiting={exit.exiting}
          listenerEnabled={listenerEnabled}
          autoMode={autoMode}
          setStatus={setStatus}
          verifiedProvider={verifiedProvider}
        />
      </div>
    </div>
  );
}
