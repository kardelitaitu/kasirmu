import { useState, useEffect, useCallback, useRef } from 'react';
import { requiredLocalized } from '@/components';
import { useAuth } from '@/contexts/AuthContext';
import StatusBar from '@/components/StatusBar';
import { staffLogin } from '@/api/staff';
import { classifyRetry } from '@/utils/app-error';
import { getVersion } from '@/api/system';
import { Localized, useLocalization } from '@fluent/react';
import { PIN_MAX_LENGTH, PIN_MIN_LENGTH, pinDotCount, shouldAutoSubmit } from '@/utils/pin-length';
import { rememberPinLength, rememberedPinLength } from '@/utils/pin-length-memo';
import PinConfirmButton from '@/components/PinConfirmButton';
import './SessionLockScreen.css';

const MAX_PIN_ATTEMPTS = 5;
/** Fallback lockout when the server doesn't return a retry-after value. */
const FALLBACK_LOCKOUT_MS = 30_000;

function AlertIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="16" height="16" aria-hidden="true">
      <circle cx="12" cy="12" r="10" />
      <line x1="15" y1="9" x2="9" y2="15" />
      <line x1="9" y1="9" x2="15" y2="15" />
    </svg>
  );
}

/**
 * Session lock screen — shown after idle timeout.
 * The current time and date sit in a header above the card, the lock
 * state is a badge on the card corner, and the card itself is a clone of
 * the StaffLoginScreen PIN step so the keypad does not move between the
 * two. On successful PIN match, calls `onUnlock`. On failure, shows error.
 */
export default function SessionLockScreen({
  onUnlock,
}: {
  onUnlock: () => void;
}) {
  const { session } = useAuth();
  const { l10n } = useLocalization();
  const [pin, setPin] = useState<string[]>([]);
  const [error, setError] = useState('');
  /**
   * True when the lock screen mounted without the username it re-authenticates as.
   *
   * Nothing typed can unlock in that state, so the notice is not a retry
   * message and must not be cleared by the next keypress the way a wrong-PIN
   * message is.
   */
  const [sessionMissing, setSessionMissing] = useState(false);
  const [time, setTime] = useState(new Date());
  const [lockedUntil, setLockedUntil] = useState<number | null>(null);
  /**
   * The PIN length this device last saw succeed for the signed-in account.
   *
   * This screen never asks the server anything before a PIN is verified (it reads
   * the username straight out of sessionStorage), so the only honest source for
   * "when is the PIN finished" is a previous success on this device. Null means
   * unknown, and the Confirm button submits instead of guessing.
   */
  const [expectedPinLength, setExpectedPinLength] = useState<number | null>(null);
  const [pinAttempts, setPinAttempts] = useState(0);
  const [lockoutRemaining, setLockoutRemaining] = useState(0);
  // The footer used to render a literal `v0.0.34`, which was two releases stale
  // by the time anyone looked. Same approach as LicenseActivationScreen: start
  // empty and fill from the `version` command, which is `env!("CARGO_PKG_VERSION")`
  // at compile time, so `bump-version.mjs` moves this string with the app.
  const [appVersion, setAppVersion] = useState('');
  const pinWrapRef = useRef<HTMLDivElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const lastErrorRef = useRef<string | null>(null);

  useEffect(() => {
    let mounted = true;
    getVersion()
      .then((v) => {
        if (mounted) setAppVersion(v.version);
      })
      .catch((err) => {
        // Non-fatal: the footer is informational. Render nothing rather than a
        // number that could be wrong.
        console.warn('SessionLockScreen: getVersion failed, hiding version', err);
      });
    return () => {
      mounted = false;
    };
  }, []);

  // U1: Auto-unlock after lockout period with visible countdown.
  useEffect(() => {
    if (lockedUntil === null) {
      setLockoutRemaining(0);
      return;
    }
    // Tick every second to update the countdown display.
    const tick = () => {
      const remaining = Math.max(0, Math.ceil((lockedUntil - Date.now()) / 1000));
      setLockoutRemaining(remaining);
      if (remaining <= 0) {
        setLockedUntil(null);
        setPinAttempts(0);
      }
    };
    tick(); // initial tick
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  }, [lockedUntil]);

  const isLocked = lockedUntil !== null;

  // Shake card on error
  useEffect(() => {
    if (!error || error === lastErrorRef.current) return;
    lastErrorRef.current = error;

    const card = cardRef.current;
    if (card) {
      card.classList.add('session-lock-card--shake');
      setTimeout(() => card.classList.remove('session-lock-card--shake'), 350);
    }
  }, [error]);

  // Update clock every 30s
  useEffect(() => {
    const id = setInterval(() => setTime(new Date()), 30_000);
    return () => clearInterval(id);
  }, []);

  // Focus PIN area on mount
  useEffect(() => {
    pinWrapRef.current?.focus();
  }, []);

  // Look up the remembered length once, when the lock screen appears.
  useEffect(() => {
    let username: string | null = null;
    try { username = sessionStorage.getItem('current-username'); } catch { /* storage blocked */ }
    setExpectedPinLength(username ? rememberedPinLength(username) : null);
    // No username means no PIN can verify, so the pad may submit at the minimum
    // rather than wait for a length this device will never learn. The answer is
    // the same whatever was typed: the session record is gone, log in again.
    setSessionMissing(!username);
  }, []);

  const handleDigit = useCallback((digit: string) => {
    if (isLocked) return;
    setError('');
    setPin((prev) => (prev.length >= PIN_MAX_LENGTH ? prev : [...prev, digit]));
  }, [isLocked]);

  const handleBackspace = useCallback(() => {
    if (isLocked) return;
    setPin((prev) => prev.slice(0, -1));
  }, [isLocked]);

  // Verify the PIN through staffLogin. Called by the auto-submit effect (when this
  // device knows the length) and by the Confirm button (when it does not).
  const attemptLogin = useCallback(async () => {
    const username = sessionStorage.getItem('current-username');
    const entered = pin.join('');
    if (!session) return;
    if (!username) {
      setError(l10n.getString('session-lock-expired'));
      setPin([]);
      return;
    }
    try {
      await staffLogin({ username, pin: entered });
      // Success -- PIN verified. Record what a success for this account looked
      // like, so the next lock screen can submit itself at the right length.
      rememberPinLength(username, entered.length);
      setPin([]);
      setPinAttempts(0);
      onUnlock();
    } catch (err) {
      const errObj = err as Record<string, unknown> | null;
      // Raw is kept for parseRateLimitSeconds below (parsing is not displaying);
      // what reaches the screen goes through classifyRetry, so a transport
      // failure shows localized copy instead of its internal text.
      const msg = errObj?.['message'] as string ?? l10n.getString('session-lock-invalid-pin');
      setError(classifyRetry(err) === 'retryable' ? l10n.getString('staff-login-error-connection') : msg);
      setPin([]);
      // Drop the remembered length. A PIN that grew would otherwise stay locked
      // out forever: the pad would auto-submit at the old length before the new
      // digits could be typed. The retry is then typed whole and sent by Confirm.
      setExpectedPinLength(null);

      // Increment local attempt counter (defense-in-depth).
      const nextAttempts = pinAttempts + 1;
      setPinAttempts(nextAttempts);

      // S2: Respect backend rate-limit instructions first.
      // The server uses exponential backoff (up to 1h) which is more
      // accurate than our local hardcoded fallback.
      const lockoutSeconds = parseRateLimitSeconds(msg, errObj);
      if (lockoutSeconds !== null) {
        setLockedUntil(Date.now() + lockoutSeconds * 1000);
      } else if (nextAttempts >= MAX_PIN_ATTEMPTS) {
        // Fallback: local lockout when server doesn't provide retry-after.
        setLockedUntil(Date.now() + FALLBACK_LOCKOUT_MS);
      }
    }
  }, [pin, session, onUnlock, l10n, pinAttempts]);

  // Auto-submit at a KNOWN length, never at a guess.
  //
  // This fired at four digits, which is what made a 6-digit PIN unusable here:
  // the pad refused the fifth digit and every attempt verified a truncated PIN.
  // The length now comes from this device's own record of a previous success, so
  // nothing is inferred and nobody is told which accounts exist. Without a record
  // (a changed PIN, or a first unlock on this device) the Confirm button submits.
  //
  // The one exception is a screen with no session to unlock: no PIN can be
  // verified there, so waiting for a remembered length would leave the pad
  // unable to say so. At the minimum it submits and the answer is the notice.
  useEffect(() => {
    const ready = expectedPinLength !== null
      ? shouldAutoSubmit(pin.length, expectedPinLength)
      : sessionMissing && pin.length >= PIN_MIN_LENGTH;
    if (ready && !isLocked) {
      void attemptLogin();
    }
  }, [pin, expectedPinLength, isLocked, attemptLogin, sessionMissing]);

  /**
   * Parse the retry-after duration from a rate-limit error, supporting
   * both the legacy string pattern and a future structured field.
   */
  function parseRateLimitSeconds(
    msg: string,
    errObj: Record<string, unknown> | null,
  ): number | null {
    // 1. Structured field on the error object (future-proof).
    const retryAfter = errObj?.['retry_after_seconds'] ?? errObj?.['retry-after'];
    if (typeof retryAfter === 'number' && Number.isFinite(retryAfter) && retryAfter > 0) {
      return Math.ceil(retryAfter);
    }
    // 2. Legacy string pattern: "Try again in Ns" or "Try again in N seconds".
    const match = msg.match(/Try again in (\d+)\s*s(?:econds?)?/i);
    if (match && match[1]) {
      return parseInt(match[1], 10);
    }
    return null;
  }

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.key >= '0' && e.key <= '9') {
        e.preventDefault();
        handleDigit(e.key);
      } else if (e.key === 'Backspace') {
        e.preventDefault();
        handleBackspace();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        setPin([]);
      }
    },
    [handleDigit, handleBackspace],
  );

  // Clock follows the active Fluent locale (not the browser default).
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  const timeStr = time.toLocaleTimeString(numLocale, { hour: '2-digit', minute: '2-digit' });
  const dateStr = time.toLocaleDateString(numLocale, {
    weekday: 'long',
    month: 'long',
    day: 'numeric',
  });

  return (
    <div className="session-lock-overlay" data-testid="session-lock-screen">
      <div className="session-lock-backdrop" aria-hidden="true" />

      {/* ── Viewport header: clock + date ────────────────────────────
         Absolutely positioned so it never joins the flex flow that
         centres the card. The keypad must land on exactly the same
         box as the login PIN step, so nothing outside the card may
         push it around. */}
      <div className="session-lock-header">
        <div className="session-lock-time">{timeStr}</div>
        <div className="session-lock-date">{dateStr}</div>
      </div>

      {/* Shrink-wraps the card and anchors the notice slot below it. */}
      <div className="session-lock-stage">
        <div className="session-lock-card" ref={cardRef}>
          {/* The page's level-one heading. The screen had NO heading at all:
              a lock badge (aria-hidden), a time, a date, and a PIN pad, so a
              screen reader arriving here got no page name -- only the pad's
              label. Visually hidden because the card's shape already reads as
              a lock screen and the badge is decorative. */}
          <Localized id="session-lock-title">
            <h1 className="sr-only">Session locked</h1>
          </Localized>

          {/* Lock badge — card-corner counterpart of login's top-right
              close button. Decorative: the lock state is already exposed
              by the PIN pad's accessible label. */}
          <div className="session-lock-lock-badge" aria-hidden="true">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
              <rect x="3" y="11" width="18" height="11" rx="2" ry="2" />
              <path d="M7 11V7a5 5 0 0 1 10 0v4" />
            </svg>
          </div>

          {/* ── Top bar: PIN dots (same band, same role as the login PIN step) ── */}
          <div className="session-lock-top-bar">
            <div
              className="session-lock-pin-dots"
              aria-label={requiredLocalized(l10n, 'session-lock-pin-aria', { length: String(pin.length), max: String(pinDotCount(pin.length, expectedPinLength)) })}
              /* The error banner below is the announcement; this marks the FIELD
                 the user has to retry, so the failure stays attached to the
                 control instead of only to a transient notice. The shake is a
                 CSS class and a screen reader cannot perceive it. */
              aria-invalid={error ? true : undefined}
            >
              {Array.from({ length: pinDotCount(pin.length, expectedPinLength) }, (_, i) => (
                <span
                  key={i}
                  className={`session-lock-pin-dot ${i < pin.length ? 'session-lock-pin-dot--filled' : ''}`}
                  /* The row carries the count in its own label, so the four dots
                     are decorative. Without this a reader announces the row and
                     then four unlabelled elements inside it. */
                  aria-hidden="true"
                />
              ))}
            </div>
          </div>

          {/* ── Main area: keypad only ───────────────────────────────
             Kept as the sole child so the keypad is centred in an
             identically-sized band to login's — that is what makes the
             lock → login transition feel like nothing moved. */}
          <div className="session-lock-main-area">
            {/* eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions */}
            <div
              id="session-lock-pin-pad"
              className="session-lock-pad"
              ref={pinWrapRef}
              tabIndex={-1}
              onKeyDown={handleKeyDown}
              role="application"
              aria-label={requiredLocalized(l10n, 'session-lock-pad-aria')}
            >
              {[['7', '8', '9'], ['4', '5', '6'], ['1', '2', '3']].map((row) => (
                <div className="session-lock-pad-row" key={row[0]}>
                  {row.map((digit) => (
                    <button
                      key={digit}
                      type="button"
                      className="session-lock-pad-key"
                      onClick={() => handleDigit(digit)}
                      aria-label={digit}
                      disabled={isLocked}
                    >
                      {digit}
                    </button>
                  ))}
                </div>
              ))}
              <div className="session-lock-pad-row">
                <button
                  type="button"
                  className="session-lock-pad-key session-lock-pad-key--action"
                  onClick={() => setPin([])}
                  disabled={pin.length === 0 || isLocked}
                >
                  {requiredLocalized(l10n, 'staff-login-clear')}
                </button>
                <button
                  type="button"
                  className="session-lock-pad-key"
                  onClick={() => handleDigit('0')}
                  aria-label="0"
                  disabled={isLocked}
                >
                  0
                </button>
                <button
                  type="button"
                  className="session-lock-pad-key session-lock-pad-key--action"
                  onClick={handleBackspace}
                  // Icon-only: without this the button announces as a bare
                  // "button". StaffLoginScreen's identical backspace key already
                  // carries it (StaffLoginScreen.tsx:563); this pad was missed.
                  aria-label={l10n.getString('backspace-aria')}
                  disabled={pin.length === 0 || isLocked}
                >
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18">
                    <path d="M21 4H8l-7 8 7 8h13a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2z" />
                    <line x1="18" y1="9" x2="12" y2="15" />
                    <line x1="12" y1="9" x2="18" y2="15" />
                  </svg>
                </button>
              </div>
            </div>
            {/* Explicit submit, same contract as the login pad: used whenever this
             * device does not already know the PIN length, so a 6-digit PIN has an
             * action instead of waiting for an auto-submit that must not guess. */}
            <PinConfirmButton
              entered={pin.length}
              expected={expectedPinLength}
              onSubmit={() => void attemptLogin()}
              className="session-lock-confirm-btn"
              testId="session-lock-confirm"
              disabled={isLocked}
            />
          </div>

          {/* ── Bottom bar: spacer band (mirrors the login step-dots band) ── */}
          <div className="session-lock-bottom-bar" aria-hidden="true" />
        </div>

        {/* ── Notices: error + lockout countdown ─────────────────────
           Rendered outside the card so a growing error banner can never
           reflow the keypad out of its login-matching position. */}
        <div className="session-lock-notice">
          {error && (
            <div className="session-lock-error" role="alert" aria-live="polite">
              <AlertIcon />
              {error}
            </div>
          )}
          {isLocked && lockoutRemaining > 0 && (
            <div className="session-lock-countdown" role="status" aria-live="polite">
              {requiredLocalized(l10n, 'session-lock-lockout', { seconds: String(lockoutRemaining) })}
            </div>
          )}
        </div>
      </div>

      {/* ── Footer: version + copyright + connection status pills (login-style) ── */}
      <div className="session-lock-footer">
        <div className="session-lock-footer-left">
          {appVersion && (
            <Localized id="auth-version" vars={{ version: appVersion }}>
              <span className="session-lock-footer-version">Version {appVersion}</span>
            </Localized>
          )}
          {/* Same pair as StaffLoginScreen's footer (version + copyright). The
              login screen hardcodes both as raw JSX; these use the localized
              auth-version / auth-copyright keys already shared with
              LicenseActivationScreen, so the id build reads "Versi …" /
              "Hak Cipta Dilindungi". */}
          <Localized id="auth-copyright" vars={{ year: String(new Date().getFullYear()) }}>
            <span className="session-lock-footer-copyright">kasir.mu © {new Date().getFullYear()} All rights reserved.</span>
          </Localized>
        </div>
        <div className="session-lock-footer-right">
          <StatusBar />
        </div>
      </div>
    </div>
  );
}
