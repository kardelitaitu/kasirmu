import { useState, useCallback, useEffect, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components';
import { animDuration } from '@/utils/animation';
import { staffLogin } from '@/api/staff';
import { formatMoney, formatMoneyInput, parseMoneyInput, type Money } from '@/types/domain';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { l10nErrorMessage } from '@/utils/app-error';
import { PIN_MAX_LENGTH, PIN_MIN_LENGTH, pinDotCount, shouldAutoSubmit } from '@/utils/pin-length';
import { rememberPinLength, rememberedPinLength } from '@/utils/pin-length-memo';
import PinConfirmButton from '@/components/PinConfirmButton';
import './PriceOverrideModal.css';

/** Props for the PriceOverrideModal — requires staff PIN verification before applying a manual price change. */
export interface PriceOverrideModalProps {
  open: boolean;
  lineDescription: string;
  currentPrice: Money;
  onConfirm: (newPriceMinor: number, userId: string) => Promise<void>;
  onClose: () => void;
}

/** Price override modal — two-step flow: enter new price, then authenticate with staff username + PIN before applying. */
export default function PriceOverrideModal({
  open,
  lineDescription,
  currentPrice,
  onConfirm,
  onClose,
}: PriceOverrideModalProps) {
  const { l10n } = useLocalization();
  const ANIM_MS = animDuration(300);
  const [exiting, setExiting] = useState(false);
  const exitTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    return () => {
      if (exitTimerRef.current !== null) {
        clearTimeout(exitTimerRef.current);
        exitTimerRef.current = null;
      }
    };
  }, []);

  const handleClose = useCallback(() => {
    setExiting(true);
    exitTimerRef.current = setTimeout(() => {
      setExiting(false);
      exitTimerRef.current = null;
      onClose();
    }, ANIM_MS);
  }, [onClose, ANIM_MS]);

  const [step, setStep] = useState<'price' | 'username' | 'pin'>('price');
  // TWO representations, because this step speaks two units to the operator and
  // must not confuse them. The CURRENT price is shown through `formatMoney` --
  // major units, "$ 15,00" for USD -- so the NEW price field has to be in the
  // same units: it is prefilled with `formatMoneyInput` and parsed back with
  // `parseMoneyInput`, both exponent-aware. It used to bind the input straight
  // to minor units (prefilled "1500" beside a "$ 15,00" label, integer-only),
  // which made a typed "12.50" unreachable and a typed "12" mean one cent.
  // Every existing test in this folder is IDR (exponent 0), where the two units
  // coincide, so nothing caught it.
  const [priceInput, setPriceInput] = useState<string>(
    () => formatMoneyInput(currentPrice.minor_units, currentPrice.currency),
  );
  const [newPriceMinor, setNewPriceMinor] = useState<number>(currentPrice.minor_units);
  const [username, setUsername] = useState('');
  const [pin, setPin] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [priceError, setPriceError] = useState<string | null>(
    currentPrice.minor_units <= 0 ? requiredLocalized(l10n, 'price-override-error-zero') : null,
  );
  const usernameInputRef = useRef<HTMLInputElement>(null);
  const pinWrapRef = useRef<HTMLDivElement>(null);
  const pinSubmitted = useRef(false);
  /**
   * Remembered PIN length for the manager typing here, or null.
   *
   * Resolved when the username step is submitted, so the PIN step opens already
   * knowing whether it may auto-submit. A manager whose PIN length this terminal
   * has never seen uses the Confirm button -- a tap, never a truncated attempt.
   */
  const [expectedPinLength, setExpectedPinLength] = useState<number | null>(null);
  /** Synchronous re-entrancy guard for the verify attempt — see attemptVerify. */
  const verifyingRef = useRef(false);

  useEffect(() => {
    if (step === 'username') {
      usernameInputRef.current?.focus();
    } else if (step === 'pin') {
      pinWrapRef.current?.focus();
    }
  }, [step]);

  const attemptVerify = useCallback(async () => {
    if (pin.length < PIN_MIN_LENGTH) return;
    // Re-entrancy guard at ENTRY, via a ref rather than `loading`. React batches state
    // updates, so a second call in the same tick still reads `loading === false` —
    // measured: two Enter keydowns dispatched in one act() started TWO staffLogin calls
    // and would have applied the price override twice. A ref is written synchronously,
    // so it closes that window; `loading` alone only covers the next render onward.
    if (verifyingRef.current) return;
    verifyingRef.current = true;
    setLoading(true);
    setError(null);
    try {
      const result = await staffLogin({ username: username.trim(), pin: pin.join('') });
      // Only after verification: what a success for this manager looked like.
      rememberPinLength(username.trim(), pin.length);
      await onConfirm(newPriceMinor, result.session.user_id);
    } catch (err) {
      const message = l10nErrorMessage(err, l10n, 'price-override-pin-failed');
      setError(message);
      setPin([]);
      pinSubmitted.current = false;
      // Drop the remembered length: a PIN that grew would otherwise be unreachable,
      // because the pad auto-submits at the old length before the new one is typed.
      // The retry is typed whole and sent by Confirm.
      setExpectedPinLength(null);
    } finally {
      verifyingRef.current = false;
      setLoading(false);
    }
  }, [pin, username, newPriceMinor, onConfirm, l10n]);

  // Auto-submit only at a length this device has already seen succeed for this
  // manager. It used to fire at four, which truncated a 6-digit PIN on the way to
  // the server -- the same defect the login pad had. Unknown length -> the
  // Confirm button submits, so nothing is guessed and no attempt is wasted.
  useEffect(() => {
    if (shouldAutoSubmit(pin.length, expectedPinLength) && !loading && !pinSubmitted.current) {
      pinSubmitted.current = true;
      attemptVerify();
    }
    if (!shouldAutoSubmit(pin.length, expectedPinLength)) {
      pinSubmitted.current = false;
    }
  }, [pin, loading, attemptVerify, expectedPinLength]);


  const handlePriceChange = useCallback((raw: string) => {
    setPriceInput(raw);
    // Unparsable text yields 0, which disables Next: a field the operator can see
    // as "1.2.3" must never fall back to the value it held before the edit.
    setNewPriceMinor(parseMoneyInput(raw, currentPrice.currency) ?? 0);
    setPriceError(null);
  }, [currentPrice.currency]);

  const handlePriceConfirm = useCallback(() => {
    if (newPriceMinor <= 0) {
      setPriceError(requiredLocalized(l10n, 'price-override-error-zero'));
      return;
    }
    // PRICE-OVERRIDE-ZERO-CEILING-01: a zero-priced line has no reference price to
    // bound against — 10 x 0 IS 0, so every positive amount "exceeded" the ceiling
    // while zero itself is refused, and no amount could satisfy both messages. The
    // ceiling is a typo guard relative to the current price; with no current price
    // the manager PIN is the control. Negative current prices cannot reach here
    // (Next disabled, and the core refuses a negative price), but they are treated
    // the same rather than multiplied.
    const maxPrice = currentPrice.minor_units > 0 ? currentPrice.minor_units * 10 : null;
    if (maxPrice !== null && newPriceMinor > maxPrice) {
      // The ceiling is a MONEY amount, so it is shown as money: this message
      // interpolated raw minor units ("Maximum allowed is 15000") beside a
      // "$ 15,00" current price.
      setPriceError(requiredLocalized(l10n, 'price-override-error-max', {
        max: formatMoney({ minor_units: maxPrice, currency: currentPrice.currency }),
      }));
      return;
    }
    setStep('username');
    setError(null);
    setPriceError(null);
  }, [newPriceMinor, currentPrice.minor_units, currentPrice.currency, l10n]);

  const handleUsernameSubmit = useCallback((e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = username.trim();
    if (trimmed) {
      setExpectedPinLength(rememberedPinLength(trimmed));
      setStep('pin');
      setError(null);
    }
  }, [username]);

  const handlePinDigit = useCallback((digit: string) => {
    setPin((prev) => {
      if (prev.length >= PIN_MAX_LENGTH) return prev;
      return [...prev, digit];
    });
  }, []);

  const handlePinBackspace = useCallback(() => {
    setPin((prev) => prev.slice(0, -1));
  }, []);

  const handlePinClear = useCallback(() => {
    setPin([]);
    pinSubmitted.current = false;
  }, []);


  // ── Hardware keyboard handler for PIN step ──────────────────

  const handlePinKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (loading) return;

      if (e.key >= '0' && e.key <= '9') {
        e.preventDefault();
        handlePinDigit(e.key);
      } else if (e.key === 'Backspace') {
        e.preventDefault();
        handlePinBackspace();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        // Submitting a PIN shorter than the minimum can only ever be rejected, and
        // each rejection spends a rate-limit attempt. The pad's known-length
        // auto-submit is what covers the happy path; Enter here is the explicit one.
        if (pin.length >= PIN_MIN_LENGTH && !pinSubmitted.current) attemptVerify();
      }
    },
    [loading, handlePinDigit, handlePinBackspace, attemptVerify, pin.length],
  );

  const handleGoBack = useCallback(() => {
    setError(null);
    if (step === 'username') {
      setStep('price');
    } else if (step === 'pin') {
      setStep('username');
      setPin([]);
      pinSubmitted.current = false;
    }
  }, [step]);

  // ── Focus trap (Escape + Tab cycling) ─────────────────────
  useFocusTrap(panelRef, open && !exiting && !loading, handleClose);

  if (!open && !exiting) return null;

  const renderPinDots = (length: number) => {
    const dotTotal = pinDotCount(length, expectedPinLength);
    return (
      <div
        className="price-override-pin-dots"
        /* A plain div may not carry an aria-label (axe aria-prohibited-attr).
         * The dots report PIN progress: role=progressbar owns the name and the
         * entered/max count so the row is no longer an unnamed generic box. */
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={dotTotal}
        aria-valuenow={Math.min(length, dotTotal)}
        aria-label={requiredLocalized(l10n, 'price-override-pin-dots-aria', {
          count: String(length),
          max: String(dotTotal),
        })}
      >
        {Array.from({ length: dotTotal }, (_, i) => (
          <span
            key={i}
            className={`price-override-pin-dot ${i < length ? 'price-override-pin-dot--filled' : ''}`}
            aria-hidden="true"
          />
        ))}
      </div>
    );
  };

  const renderPinPad = () => (
    <div className="price-override-pin-pad" role="group" aria-label={requiredLocalized(l10n, 'price-override-keypad-aria')}>
      {[7, 8, 9].map((d) => (
        <button key={d} type="button" className="price-override-pin-key" onClick={() => handlePinDigit(String(d))} disabled={loading}>{d}</button>
      ))}
      {[4, 5, 6].map((d) => (
        <button key={d} type="button" className="price-override-pin-key" onClick={() => handlePinDigit(String(d))} disabled={loading}>{d}</button>
      ))}
      {[1, 2, 3].map((d) => (
        <button key={d} type="button" className="price-override-pin-key" onClick={() => handlePinDigit(String(d))} disabled={loading}>{d}</button>
      ))}
      <button type="button" className="price-override-pin-key price-override-pin-key--clear" onClick={handlePinClear} disabled={loading || pin.length === 0}>
        {requiredLocalized(l10n, 'price-override-clear')}
      </button>
      <button type="button" className="price-override-pin-key" onClick={() => handlePinDigit('0')} disabled={loading}>0</button>
      <button type="button" className="price-override-pin-key price-override-pin-key--backspace" onClick={handlePinBackspace} disabled={loading || pin.length === 0} aria-label={requiredLocalized(l10n, 'price-override-backspace-aria')}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
          <path d="M21 4H8l-7 8 7 8h13a2 2 0 002-2V6a2 2 0 00-2-2z" />
          <line x1="18" y1="9" x2="12" y2="15" />
          <line x1="12" y1="9" x2="18" y2="15" />
        </svg>
      </button>
    </div>
  );

  return (
    <div className={`price-override-overlay${exiting ? ' price-override-overlay--exiting' : ''}`} role="dialog" aria-modal="true" aria-label={requiredLocalized(l10n, 'price-override-dialog-aria')}>
      <div className={`price-override-modal${exiting ? ' price-override-modal--exiting' : ''}`} ref={panelRef}>
        <button
          type="button"
          className="price-override-close"
          onClick={handleClose}
          aria-label={requiredLocalized(l10n, 'price-override-close-aria')}
        >
          &times;
        </button>

        <Localized id="price-override-title">
          <h2 className="price-override-title">Price Override</h2>
        </Localized>
        <p className="price-override-item">{lineDescription}</p>

        {step === 'price' && (
          <div className="price-override-price-step">
            <div className="price-override-current">
              <span className="price-override-current-label">{requiredLocalized(l10n, 'price-override-current-label')}</span>
              <span className="price-override-current-value">{formatMoney(currentPrice)}</span>
            </div>
            <label className="price-override-new-label" htmlFor="price-override-input">
              {requiredLocalized(l10n, 'price-override-new-label')}
            </label>
            <input
              id="price-override-input"
              className="price-override-input"
              /* TEXT, not number. A price field in the currency's units has to hold
               * a decimal separator ("12.50") and, on an exponent-0 currency, a
               * thousands grouping ("50.000"); `type="number"` rejects both, which
               * is why the previous integer handler only ever saw whole numbers. */
              type="text"
              inputMode="decimal"
              autoComplete="off"
              value={priceInput}
              onChange={(e) => handlePriceChange(e.target.value)}
              aria-label={requiredLocalized(l10n, 'price-override-new-aria')}
            />
            {priceError && <div className="price-override-error" role="alert">{priceError}</div>}
            <div className="price-override-actions">
              <button type="button" className="price-override-cancel-btn" onClick={handleClose}>
                {requiredLocalized(l10n, 'price-override-cancel')}
              </button>
              <button
                type="button"
                className="price-override-next-btn"
                onClick={handlePriceConfirm}
                disabled={newPriceMinor <= 0}
              >
                {requiredLocalized(l10n, 'price-override-next')}
              </button>
            </div>
          </div>
        )}

        {step === 'username' && (
          <form onSubmit={handleUsernameSubmit} className="price-override-username-step">
            <p className="price-override-step-label">{requiredLocalized(l10n, 'price-override-username-label')}</p>
            <input
              ref={usernameInputRef}
              className="price-override-username-input"
              type="text"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder={requiredLocalized(l10n, 'price-override-username-placeholder')}
              autoComplete="off"
              aria-label={requiredLocalized(l10n, 'price-override-username-aria')}
              disabled={loading}
            />
            {error && <div className="price-override-error" role="alert">{error}</div>}
            <div className="price-override-actions">
              <button type="button" className="price-override-cancel-btn" onClick={handleGoBack} disabled={loading}>
                {requiredLocalized(l10n, 'price-override-back')}
              </button>
              <button
                type="submit"
                className="price-override-next-btn"
                disabled={!username.trim() || loading}
              >
                {requiredLocalized(l10n, 'price-override-next')}
              </button>
            </div>
          </form>
        )}

        {step === 'pin' && (
          // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
          <div
            className="price-override-pin-step"
            ref={pinWrapRef}
            tabIndex={-1}
            onKeyDown={handlePinKeyDown}
            role="application"
            aria-label={requiredLocalized(l10n, 'price-override-pin-aria')}
          >
            <p className="price-override-step-label">{requiredLocalized(l10n, 'price-override-pin-label')}</p>
            {renderPinDots(pin.length)}
            {renderPinPad()}
            {error && <div className="price-override-error" role="alert">{error}</div>}
            {loading && <div className="price-override-loading" role="status">{requiredLocalized(l10n, 'price-override-verifying')}</div>}
            <div className="price-override-actions">
              <button type="button" className="price-override-cancel-btn" onClick={handleGoBack} disabled={loading}>
                {requiredLocalized(l10n, 'price-override-back')}
              </button>
              <PinConfirmButton
                entered={pin.length}
                expected={expectedPinLength}
                onSubmit={() => void attemptVerify()}
                className="price-override-next-btn"
                testId="price-override-confirm"
                disabled={loading}
              />
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
