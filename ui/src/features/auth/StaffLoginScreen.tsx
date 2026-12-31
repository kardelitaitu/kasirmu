import { useState, useCallback, useRef, useEffect, useMemo } from 'react';
import { useKeyboardAvoidance } from '@/hooks/useKeyboardAvoidance';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { formatDisplayVersion } from '@/build-id';
import { checkUsername } from '@/api/staff';
import { PIN_MAX_LENGTH, PIN_MIN_LENGTH, pinDotCount, shouldAutoSubmit } from '@/utils/pin-length';
import { rememberPinLength, rememberedPinLength } from '@/utils/pin-length-memo';
import PinConfirmButton from '@/components/PinConfirmButton';
import { useAuth } from '@/contexts/AuthContext';
import { useBrand } from '@/contexts/BrandContext';
import StatusBar from '@/components/StatusBar';
import { useToast } from '@/components/Toast';
import { Localized } from '@/components/Localized';
import { requiredLocalized } from '@/components';
import { useLocalization } from '@fluent/react';
import { convertFileSrc } from '@/api/tauri';
import './StaffLoginScreen.css';

// ── SVG icons ───────────────────────────────────────────────────────

function UserIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2" />
      <circle cx="12" cy="7" r="4" />
    </svg>
  );
}

function BackspaceIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M21 4H8l-7 8 7 8h13a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2z" />
      <line x1="18" y1="9" x2="12" y2="15" />
      <line x1="12" y1="9" x2="18" y2="15" />
    </svg>
  );
}

// ── Constants ───────────────────────────────────────────────────────

const MAX_PIN_ATTEMPTS = 3;

// ── Resized Logo Helper (1:1 PNG at target size) ───────────────────

function useResizedLogo(src: string | null | undefined, targetSize = 256) {
  const [resizedUrl, setResizedUrl] = useState<string | null>(src || null);
  const [error, setError] = useState(false);

  useEffect(() => {
    if (!src) {
      setResizedUrl(null);
      setError(false);
      return;
    }
    setResizedUrl(src);
    setError(false);

    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      try {
        const canvas = document.createElement('canvas');
        canvas.width = targetSize;
        canvas.height = targetSize;
        const ctx = canvas.getContext('2d');
        if (ctx) {
          ctx.imageSmoothingEnabled = true;
          ctx.imageSmoothingQuality = 'high';
          ctx.drawImage(img, 0, 0, targetSize, targetSize);
          setResizedUrl(canvas.toDataURL('image/png'));
        }
      } catch {
        setResizedUrl(src);
      }
    };
    img.onerror = () => {
      setError(true);
    };
    img.src = src;
  }, [src, targetSize]);

  return { resizedUrl, error };
}

// ── Staff Login Logo Component ──────────────────────────────────────

interface StaffLoginLogoProps {
  small?: boolean;
}

function StaffLoginLogo({ small = false }: StaffLoginLogoProps) {
  const { settings: brandSettings, loading: brandLoading } = useBrand();
  // Convert local filesystem path to a Tauri-compatible asset URL.
  const logoUrl = useMemo(() => {
    if (brandLoading) return null;
    const path = brandSettings?.logo_path;
    if (!path) return null;
    try {
      return convertFileSrc(path);
    } catch {
      return path; // fallback — may show broken image but won't crash
    }
  }, [brandLoading, brandSettings?.logo_path]);

  const { resizedUrl, error: primaryLogoError } = useResizedLogo(logoUrl, 256);
  const [fallbackSvgError, setFallbackSvgError] = useState(false);

  const logoClass = `staff-login-logo${small ? ' staff-login-logo--small' : ''}`;
  const storeName = brandSettings?.store_name || '';

  // While brand settings are loading, show a skeleton placeholder
  // so the logo doesn't flash between different images.
  if (brandLoading) {
    return (
      <div className={logoClass}>
        <div className="staff-login-logo skeleton" />
      </div>
    );
  }

  return (
    <div className={logoClass}>
      {!primaryLogoError && resizedUrl ? (
        <img
          src={resizedUrl}
          alt={storeName || 'kasir.mu'}
          className="staff-login-logo-img"
        />
      ) : !fallbackSvgError ? (
        <img
          src="/branding/logo-mark.svg"
          alt={storeName || 'kasir.mu'}
          className="staff-login-logo-img"
          onError={() => setFallbackSvgError(true)}
        />
      ) : (
        <UserIcon />
      )}
    </div>
  );
}

interface RecentCashier {
  username: string;
  displayName: string;
}

function normalizeCashier(item: unknown): RecentCashier | null {
  if (typeof item === 'string' && item.trim()) {
    return { username: item.trim(), displayName: item.trim() };
  }
  if (
    item &&
    typeof item === 'object' &&
    'username' in item &&
    typeof (item as { username: unknown }).username === 'string' &&
    (item as { username: string }).username.trim()
  ) {
    const u = (item as { username: string }).username.trim();
    const d =
      'displayName' in item &&
      typeof (item as { displayName: unknown }).displayName === 'string' &&
      (item as { displayName: string }).displayName.trim()
        ? (item as { displayName: string }).displayName.trim()
        : u;
    return { username: u, displayName: d };
  }
  return null;
}

// ── Component ───────────────────────────────────────────────────────

type Step = 'username' | 'pin';

const LOCKOUT_DURATION_MS = 30_000;

// skipcq: JS-0067 -- ES module scope, not the global scope
function StaffLoginBottomBar({ step }: { step: Step }) {
  const { l10n } = useLocalization();
  return (
    <>
    {/* ── Bottom bar: step indicator (12%) ──────────────── */}
    <div className="staff-login-bottom-bar">
      <div
        className="staff-login-steps"
        role="status"
        aria-label={l10n.getString('staff-login-progress-aria')}
      >
        <span className={`staff-login-step-dot ${step === 'username' ? 'staff-login-step-dot--active' : 'staff-login-step-dot--done'}`} />
        <span className="staff-login-step-line" />
        <span className={`staff-login-step-dot ${step === 'pin' ? 'staff-login-step-dot--active' : ''}`} />
      </div>
    </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function StaffLoginFooter({
  currentVersion,
  buildId,
  lastLogin,
}: {
  currentVersion: string;
  buildId: string;
  lastLogin: string | null;
}) {
  const { l10n } = useLocalization();
  return (
    <>
  {/* ── Footer: version + copyright + sync status ────── */}
  <div className="staff-login-footer">
    <div className="staff-login-footer-left">
      {/* Version and build id, from the shared formatter rather than a
          literal. The build id is rendered as text, not a `title=`: native
          titles are the banned square tooltip (nativeTooltipCompliance). */}
      <span className="staff-login-footer-version">
        {formatDisplayVersion(currentVersion, null, buildId)}
      </span>
      <Localized id="staff-login-copyright">
        <span className="staff-login-footer-copyright">&copy; 2026 kasir.mu. All rights reserved.</span>
      </Localized>
      {lastLogin && (
        <span
          className="staff-login-last-login"
          title={requiredLocalized(l10n, 'staff-login-last-login-title')}
        >
          {requiredLocalized(l10n, 'staff-login-last-login', { time: lastLogin })}
        </span>
      )}
    </div>
    <div className="staff-login-footer-right">
      <StatusBar />
    </div>
  </div>
    </>
  );
}

/** Staff login screen — two-step authentication flow with username entry followed by PIN pad input and shake animation on error. */
export default function StaffLoginScreen() {
  const { l10n } = useLocalization();
  const { login, loading: authLoading, error, clearError, session } = useAuth();
  // The footer reports the REAL version and the stamped commit, not literals.
  // `currentVersion` reached the screen as a hardcoded 'v0.0.44' until
  // 2026-10-04, so a build from any point in the release's life looked
  // identical; `buildId` is what actually distinguishes one build from another.
  const { currentVersion, buildId } = useVersionStatus();
  const { addToast } = useToast();
  const [step, setStep] = useState<Step>('username');
  const [username, setUsername] = useState('');
  const [usernameChecking, setUsernameChecking] = useState(false);
  const [usernameAccepted, setUsernameAccepted] = useState(false);
  const [pin, setPin] = useState<string[]>([]);
  // U5: Last login timestamp for shared-terminal security awareness.
  const [lastLogin, setLastLogin] = useState<string | null>(null);
  useEffect(() => {
    try {
      const ts = localStorage.getItem('oz-last-login');
      if (ts) {
        const d = new Date(ts);
        if (!Number.isNaN(d.getTime())) {
          const numLocale = navigator.language || 'en-US';
          setLastLogin(d.toLocaleString(numLocale, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }));
        }
      }
    } catch { /* ignore */ }
  }, []);

  const [recentCashiers, setRecentCashiers] = useState<RecentCashier[]>([]);
  useEffect(() => {
    try {
      const raw = localStorage.getItem('kasirmu-recent-cashiers');
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          const list = parsed.map(normalizeCashier).filter((c): c is RecentCashier => c !== null);
          if (list.length > 0) {
            setRecentCashiers(list);
            return;
          }
        }
      }
      // On provisioned terminals where localStorage was empty or cleared,
      // fallback to the default 'owner' account so users are never stranded with an empty prompt.
      setRecentCashiers([{ username: 'owner', displayName: 'Owner' }]);
    } catch { /* ignore */ }
  }, []);

  /**
   * The username whose PIN step is open.
   *
   * Deliberately NOT the username input state: that input keeps accepting edits
   * behind the PIN step, and a remembered PIN length keyed to a half-edited name
   * would describe a different account. Written once, when the pre-check passes.
   */
  const [pinUser, setPinUser] = useState('');
  /**
   * The PIN length this device last saw succeed for pinUser, or null when it has
   * never seen one. Read after the pre-check rather than on every render:
   * localStorage in a render body is a synchronous disk read.
   */
  const [expectedPinLength, setExpectedPinLength] = useState<number | null>(null);

  const usernameInputRef = useRef<HTMLInputElement>(null);
  const pinWrapRef = useRef<HTMLDivElement>(null);
  const pinSubmitted = useRef(false);
  const pinAttemptsRef = useRef(0);
  const [lockedUntil, setLockedUntil] = useState<number | null>(null);
  const toastShownForError = useRef<string | null>(null);
  // P7-4: Keyboard avoidance — scroll inputs into view on mobile
  const { containerRef: keyboardAvoidRef } = useKeyboardAvoidance();

  const cardRef = useRef<HTMLDivElement>(null);

  // U5: Store last login timestamp and recent cashiers when session becomes active.
  useEffect(() => {
    if (session) {
      try {
        localStorage.setItem('oz-last-login', new Date().toISOString());
        const u = username.trim();
        // Teach this device what a successful PIN for this account looked like, so
        // the pad can submit itself next time. Only reached once a session exists,
        // i.e. after the credentials verified -- never on a failed attempt, which
        // would record the length of a typo instead of the PIN.
        if (u && pin.length >= PIN_MIN_LENGTH && pin.length <= PIN_MAX_LENGTH) {
          rememberPinLength(u, pin.length);
        }
        if (u) {
          const raw = localStorage.getItem('kasirmu-recent-cashiers');
          const parsed = raw ? JSON.parse(raw) : [];
          const list: RecentCashier[] = Array.isArray(parsed)
            ? parsed.map(normalizeCashier).filter((c): c is RecentCashier => c !== null)
            : [];
          const entry: RecentCashier = {
            username: u,
            displayName: session.display_name || u,
          };
          const next = [entry, ...list.filter((x) => x.username.toLowerCase() !== u.toLowerCase())].slice(0, 4);
          localStorage.setItem('kasirmu-recent-cashiers', JSON.stringify(next));
          setRecentCashiers(next);
        }
      } catch { /* ignore */ }
    }
  }, [session, username, pin.length]);

  // ── Shake card + toast + rate-limit on PIN error ──────────────

  useEffect(() => {
    if (!error || step !== 'pin' || error === toastShownForError.current) return;
    toastShownForError.current = error;

    const card = cardRef.current;
    if (card) {
      card.classList.add('staff-login-card--shake');
      setTimeout(() => card.classList.remove('staff-login-card--shake'), 350);
    }

    addToast({ type: 'error', message: error, duration: 5000 });
    setPin([]);
    // A rejection is the only evidence that the remembered length is out of date:
    // a PIN that grew can never be finished, because the pad would auto-submit at
    // the old length before the new digits are in. Drop the hint so the retry is
    // typed whole and submitted by the Confirm button. Without this the stale hint
    // is a permanent trap — the exact lockout this change exists to remove.
    setExpectedPinLength(null);

    // Parse backend rate limit error to sync lockout timer.
    const lockoutMatch = error.match(/Try again in (\d+)s/);
    if (lockoutMatch && lockoutMatch[1]) {
      const seconds = parseInt(lockoutMatch[1], 10);
      setLockedUntil(Date.now() + seconds * 1000);
      pinAttemptsRef.current = MAX_PIN_ATTEMPTS;
    } else if (pinAttemptsRef.current >= MAX_PIN_ATTEMPTS) {
      // Local client-side lockout (defense-in-depth)
      setLockedUntil(Date.now() + LOCKOUT_DURATION_MS);
    }
  }, [error, step, addToast]);

  // ── Auto-unlock after lockout period ──────────────────────────

  useEffect(() => {
    if (lockedUntil === null) return;
    const remaining = lockedUntil - Date.now();
    if (remaining <= 0) {
      setLockedUntil(null);
      pinAttemptsRef.current = 0;
      return;
    }
    const timer = setTimeout(() => {
      setLockedUntil(null);
      pinAttemptsRef.current = 0;
    }, remaining);
    return () => clearTimeout(timer);
  }, [lockedUntil]);

  // ── Rate-limit display helpers ─────────────────────────────────

  const isLocked = lockedUntil !== null;

  // ── Focus appropriate element when step changes ──────────────

  useEffect(() => {
    if (step === 'username') {
      usernameInputRef.current?.focus();
    } else if (step === 'pin') {
      pinWrapRef.current?.focus();
    }
  }, [step]);

  // ── Reset errors when step changes ──────────────────────────

  useEffect(() => {
    clearError();
  }, [step, clearError]);

  // ── PIN pad handlers ─────────────────────────────────────────

  const handlePinDigit = useCallback((digit: string) => {
    if (isLocked) return;
    setPin((prev) => {
      if (prev.length >= PIN_MAX_LENGTH) return prev;
      return [...prev, digit];
    });
  }, [isLocked]);

  const handlePinBackspace = useCallback(() => {
    if (isLocked) return;
    setPin((prev) => prev.slice(0, -1));
  }, [isLocked]);

  const handlePinClear = useCallback(() => {
    if (isLocked) return;
    setPin([]);
    pinSubmitted.current = false;
  }, [isLocked]);

  // ── Attempt login ────────────────────────────────────────────

  const attemptLogin = useCallback(() => {
    // The pad grows to PIN_MAX_LENGTH, so the ONLY client-side length rule is the
    // server's own minimum (defense in depth: the bridge refuses anything shorter).
    // It used to require exactly MAX_PIN_LENGTH digits, which is why a 6-digit PIN
    // could never be submitted: the pad stopped at four and this guard agreed.
    if (pin.length < PIN_MIN_LENGTH) return;
    // Count every submitted PIN as an attempt for internal lockout defense-in-depth.
    pinAttemptsRef.current += 1;
    login(pinUser || username.trim(), pin.join(''));
  }, [pin, pinUser, username, login]);

  // ── Back button ──────────────────────────────────────────────

  const goBack = useCallback(() => {
    setStep('username');
    setPin([]);
    setUsernameAccepted(false);
    pinSubmitted.current = false;
  }, []);

  // ── Hardware keyboard handler for PIN step ──────────────────

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (step !== 'pin') return;
      if (authLoading) return;

      if (e.key >= '0' && e.key <= '9') {
        e.preventDefault();
        handlePinDigit(e.key);
      } else if (e.key === 'Backspace') {
        e.preventDefault();
        handlePinBackspace();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        handlePinClear();
        goBack();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        if (pin.length >= PIN_MIN_LENGTH && !pinSubmitted.current) attemptLogin();
      }
    },
    [step, authLoading, handlePinDigit, handlePinBackspace, handlePinClear, goBack, attemptLogin, pin.length],
  );

  // ── Username handlers ────────────────────────────────────────

  const handleUsernameSubmit = useCallback(async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = username.trim();
    if (!trimmed) return;

    // Explicitly blur input to dismiss Android software keyboard before PIN step
    usernameInputRef.current?.blur();

    setUsernameChecking(true);
    clearError();

    try {
      // STAFF-06: the pre-check returns a uniform { proceed: true } and never
      // reveals whether the account exists or is active, so we always advance
      // to the PIN step. Any credential/state problem is reported only by the
      // login endpoint as a single uniform error — this screen must not branch
      // on account existence or activation status.
      await checkUsername({ username: trimmed });
      setUsernameAccepted(true);
      // Bind the PIN step to THIS account, and look up what a success looked like
      // last time. Read here, after the round trip, rather than in a render body.
      setPinUser(trimmed);
      setExpectedPinLength(rememberedPinLength(trimmed));
      setStep('pin');
    } catch {
      addToast({ type: 'error', message: l10n.getString('staff-login-error-connection') });
    } finally {
      setUsernameChecking(false);
    }
  }, [username, clearError, addToast, l10n]);

  const handleUsernameChange = useCallback((e: React.ChangeEvent<HTMLInputElement>) => {
    setUsername(e.target.value);
    setUsernameAccepted(false);
  }, []);

  const handleUsernameKeyDown = useCallback((e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      setUsername('');
    }
  }, []);

  const handleSelectRecentCashier = useCallback(
    async (selectedUser: string) => {
      // Dismiss any active virtual keyboard
      if (document.activeElement instanceof HTMLElement) {
        document.activeElement.blur();
      }
      setUsername(selectedUser);
      setUsernameChecking(true);
      clearError();
      try {
        await checkUsername({ username: selectedUser });
        setUsernameAccepted(true);
        // Same binding as the typed path: a quick-login chip must open the PIN step
        // for the account it names, including that account's remembered length.
        setPinUser(selectedUser);
        setExpectedPinLength(rememberedPinLength(selectedUser));
        setStep('pin');
      } catch {
        addToast({ type: 'error', message: l10n.getString('staff-login-error-connection') });
      } finally {
        setUsernameChecking(false);
      }
    },
    [clearError, addToast, l10n],
  );

  const handleRemoveRecentCashier = useCallback((e: React.MouseEvent, targetUser: string) => {
    e.stopPropagation();
    setRecentCashiers((prev) => {
      const next = prev.filter((c) => c.username !== targetUser);
      try {
        localStorage.setItem('kasirmu-recent-cashiers', JSON.stringify(next));
      } catch { /* ignore */ }
      return next;
    });
  }, []);

  // ── Auto-submit at a KNOWN length, never at a guess ──────────

  useEffect(() => {
    // Reset error gate when user starts re-entering a PIN after error
    if (pin.length === 1) {
      toastShownForError.current = null;
    }
    // Submitting at MAX_PIN_LENGTH was the defect: the pad stops at four, so a
    // six-digit PIN was cut short and every attempt was a rejection. Submit only
    // when this device KNOWS the PIN is finished -- the length that last verified
    // for this account. With no memo (first sign-in here, or a changed PIN) the
    // Confirm button is the path, which is a tap instead of a wasted attempt.
    if (shouldAutoSubmit(pin.length, expectedPinLength) && !authLoading && !pinSubmitted.current) {
      pinSubmitted.current = true;
      attemptLogin();
    }
    // Re-arm whenever the typed PIN can no longer be a submitted one. Compared
    // against the same threshold that triggers the submit, so a pad whose cap and
    // whose submit rule disagree can never leave the gate stuck closed.
    if (!shouldAutoSubmit(pin.length, expectedPinLength)) {
      pinSubmitted.current = false;
    }
  }, [pin, authLoading, attemptLogin, expectedPinLength]);

  // ── Focus on screen tap ──────────────────────────────────────

  const handleScreenClick = useCallback(() => {
    if (step === 'username') {
      usernameInputRef.current?.focus();
    } else if (step === 'pin') {
      pinWrapRef.current?.focus();
    }
  }, [step]);


  // ── PIN dots ─────────────────────────────────────────────────

  // A failed attempt marks the PIN region invalid until the user starts retrying,
  // which is the same moment the toast gate above resets. Deriving it from `pin`
  // rather than a second piece of state keeps the two in step: a flag of its own
  // would have to be cleared in the same place and could drift.
  const pinErrorForA11y = error !== null && step === 'pin' && pin.length === 0;

  // How many dots to draw. A remembered length is what the user is being asked
  // for; without one, show the capacity rather than a number that would hide
  // where the pad actually stops.
  const dotCount = pinDotCount(pin.length, expectedPinLength);


  const renderPinDots = () => (
    <div
      className="staff-login-pin-dots"
      /* The pad renders as many slots as the PIN is believed to need: the
       * remembered length when there is one, otherwise the maximum. A fixed four
       * was a promise the entry rule could not keep. */
      aria-label={l10n.getString('staff-login-pin-aria', { length: pin.length, max: dotCount })}
      /* A failed attempt is announced by the toast (role=alert), but the FIELD
       * itself never became invalid: the shake is a CSS class, which a screen
       * reader cannot perceive, and `setPin([])` clears the dots without saying
       * why. Marking the region keeps the failure attached to the control the
       * user has to retry, not only to a transient notification. */
      aria-invalid={pinErrorForA11y || undefined}
    >
      {Array.from({ length: dotCount }, (_, i) => (
        <span
          key={i}
          className={`staff-login-pin-dot ${i < pin.length ? 'staff-login-pin-dot--filled' : ''}`}
          aria-hidden="true"
        />
      ))}
    </div>
  );

  // ── PIN pad ──────────────────────────────────────────────────

  const renderPinPad = () => {
    const keys = [
      ['7', '8', '9'],
      ['4', '5', '6'],
      ['1', '2', '3'],
    ];

    return (
      <div className="staff-login-pad" role="group" aria-label={l10n.getString('staff-login-keypad-aria')} aria-disabled={isLocked || undefined}>
        {keys.map((row) => (
          <div className="staff-login-pad-row" key={row[0]}>
            {row.map((digit) => (
              <Localized id="staff-login-digit-aria" attrs={{ 'aria-label': true }} vars={{ digit }} key={digit}>
                <button
                  type="button"
                  className="staff-login-pad-key"
                  onClick={() => handlePinDigit(digit)}
                  aria-label={digit}
                  disabled={authLoading || isLocked}
                >
                  {digit}
                </button>
              </Localized>
            ))}
          </div>
        ))}
        <div className="staff-login-pad-row">
          <Localized id="staff-login-clear-aria" attrs={{ 'aria-label': true }}>
            <button
              type="button"
              className="staff-login-pad-key staff-login-pad-key--action"
              onClick={handlePinClear}
              aria-label={l10n.getString('clear-aria')}
              disabled={authLoading || pin.length === 0 || isLocked}
            >
              <Localized id="staff-login-clear">Clear</Localized>
            </button>
          </Localized>
          <Localized id="staff-login-digit-aria" attrs={{ 'aria-label': true }} vars={{ digit: '0' }}>
            <button
              type="button"
              className="staff-login-pad-key"
              onClick={() => handlePinDigit('0')}
              aria-label="0"
              disabled={authLoading || isLocked}
            >
              0
            </button>
          </Localized>
          <Localized id="staff-login-backspace-aria" attrs={{ 'aria-label': true }}>
            <button
              type="button"
              className="staff-login-pad-key staff-login-pad-key--action"
              onClick={handlePinBackspace}
              aria-label={l10n.getString('backspace-aria')}
              disabled={authLoading || pin.length === 0 || isLocked}
            >
              <BackspaceIcon />
            </button>
          </Localized>
        </div>
      </div>
    );
  };

  // ── Render ───────────────────────────────────────────────────

  // Focus & keyboard management: when card itself has focus, Space/Enter refocuses
  // the active element, and hardware PIN keys forward to the PIN handler.
  const handleCardKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.target === e.currentTarget) {
        if (e.key === ' ' || e.key === 'Enter') {
          e.preventDefault();
          handleScreenClick();
          return;
        }
        if (step === 'pin') {
          handleKeyDown(e);
        }
      }
    },
    [handleScreenClick, step, handleKeyDown],
  );

  return (
    <div
      className="staff-login-screen"
      data-testid="staff-login-screen"
    >
      {/* eslint-disable-next-line jsx-a11y/no-static-element-interactions -- focus convenience scoped to card only; keyboard covered below */}
      <div
        className={`staff-login-card ${step === 'pin' ? 'staff-login-card--pin' : ''}`}
        onClick={handleScreenClick}
        onKeyDown={handleCardKeyDown}
        tabIndex={-1}
        ref={(el) => {
          (cardRef as React.MutableRefObject<HTMLDivElement | null>).current = el;
          (keyboardAvoidRef as React.MutableRefObject<HTMLDivElement | null>).current = (el?.parentElement ?? null) as HTMLDivElement | null;
        }}
      >
        {/* The page's level-one heading. The login screen had NONE: the store
            name renders as an <img alt> on the username step and as a badge on
            the PIN step, so a screen reader arriving at the app's front door got
            no page name. Visually hidden because the logo and the store badge
            already carry the identity visually; the heading is for the outline.
            `staff-login-title` is the id the suites' fixtures have always used
            for the store name -- it exists in no bundle, so it is declared here
            with the app name as its value. */}
        <Localized id="staff-login-title">
          <h1 className="sr-only">kasir.mu</h1>
        </Localized>

        {step === 'pin' && (
          <button
            type="button"
            className="staff-login-close-btn"
            onClick={goBack}
            aria-label={l10n.getString('staff-login-close-aria')}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="20" height="20" aria-hidden="true">
              <line x1="18" y1="6" x2="6" y2="18" />
              <line x1="6" y1="6" x2="18" y2="18" />
            </svg>
          </button>
        )}

        {/* ── Top bar: logo (username) / store + dots (PIN) ── */}
        <div className="staff-login-top-bar">
          {step === 'username' && <StaffLoginLogo />}
          {step === 'pin' && (
            <div className="staff-login-pin-top">
              <div className="staff-login-pin-user-badge">
                <span className="staff-login-pin-user-label">{username}</span>
              </div>
              {renderPinDots()}
            </div>
          )}
        </div>

        {/* ── Main area: form ────────────────────────────────── */}
        <div className="staff-login-main-area">
          {step === 'username' && (
            <div className="staff-login-username-step">
              <form onSubmit={handleUsernameSubmit} className="staff-login-form">
                <div className="staff-login-input-wrap">
                  <Localized id="staff-login-username-placeholder" attrs={{ placeholder: true }}>
                    <Localized id="staff-login-username-aria" attrs={{ 'aria-label': true }}>
                      <input
                        ref={usernameInputRef}
                        type="text"
                        id="staff-login-username"
                        name="username-off"
                        className="staff-login-input"
                        placeholder="Username"
                        value={username}
                        onChange={handleUsernameChange}
                        onKeyDown={handleUsernameKeyDown}
                        autoComplete="off"
                        autoCorrect="off"
                        autoCapitalize="none"
                        spellCheck={false}
                        data-1p-ignore="true"
                        aria-label={l10n.getString('username-aria')}
                        disabled={authLoading}
                      />
                    </Localized>
                  </Localized>
                  <button
                    type="submit"
                    className={`staff-login-submit-btn ${usernameAccepted ? 'staff-login-submit-btn--accepted' : ''}`}
                    disabled={!username.trim() || usernameChecking}
                    aria-label={l10n.getString('staff-login-next-aria')}
                  >
                    {usernameChecking ? (
                      <span className="staff-login-btn-spinner" />
                    ) : usernameAccepted ? (
                      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" width="20" height="20" aria-hidden="true">
                        <polyline points="20 6 9 17 4 12" />
                      </svg>
                    ) : (
                      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" width="20" height="20" aria-hidden="true">
                        <line x1="5" y1="12" x2="19" y2="12" />
                        <polyline points="12 5 19 12 12 19" />
                      </svg>
                    )}
                  </button>
                </div>
              </form>

              {recentCashiers.length > 0 && (
                <div
                  className="staff-login-recent"
                  role="region"
                  aria-label={requiredLocalized(l10n, 'staff-login-recent-aria')}
                >
                  <span className="staff-login-recent-label">
                    <Localized id="staff-login-recent-label">Quick Login</Localized>
                  </span>
                  <div className="staff-login-recent-chips">
                    {recentCashiers.map((c) => (
                      <div key={c.username} className="staff-login-chip">
                        <button
                          type="button"
                          className="staff-login-chip-btn"
                          onClick={() => handleSelectRecentCashier(c.username)}
                          disabled={usernameChecking || authLoading}
                        >
                          <span className="staff-login-chip-avatar" aria-hidden="true">
                            {(c.displayName || c.username).charAt(0).toUpperCase()}
                          </span>
                          <span className="staff-login-chip-text">
                            {c.displayName || c.username}
                          </span>
                        </button>
                        <button
                          type="button"
                          className="staff-login-chip-remove"
                          onClick={(e) => handleRemoveRecentCashier(e, c.username)}
                          aria-label={requiredLocalized(l10n, 'staff-login-recent-remove-aria', { user: c.username })}
                        >
                          &times;
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )}

          {step === 'pin' && (
            // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
            <div
              id="staff-login-pin-pad"
              className="staff-login-pin-wrap"
              ref={pinWrapRef}
              tabIndex={-1}
              onKeyDown={handleKeyDown}
              role="application"
              aria-label={l10n.getString('staff-login-pin-section-aria')}
            >
              {renderPinPad()}
              {/* The explicit path. Rendered here rather than only in the pad so it
               * sits where a form submit would, and so a 6-digit entry has an action
               * instead of relying on the auto-submit knowing when to fire. */}
              <PinConfirmButton
                entered={pin.length}
                expected={expectedPinLength}
                onSubmit={attemptLogin}
                className="staff-login-confirm-btn"
                testId="staff-login-confirm"
                disabled={authLoading || isLocked}
              />
            </div>
          )}

        </div>

        <StaffLoginBottomBar step={step} />
      </div>

      <StaffLoginFooter currentVersion={currentVersion} buildId={buildId} lastLogin={lastLogin} />
    </div>
  );
}