import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { t, type Labels } from '../i18n/labels';
import PasswordField, { PASSWORD_FIELD_LABELS } from './PasswordField';
import PasswordStrength, { PASSWORD_STRENGTH_LABELS } from './PasswordStrength';
import OtpInput, { OTP_LABELS } from './OtpInput';
import { licenseApiUrl } from '../lib/runtime-config';
import { useRuntimeConfigArrival } from '../lib/use-runtime-config';
import { EMAIL_STORAGE_KEY, SESSION_STORAGE_KEY } from '../lib/session';
import { AUTH_FLOW_LABELS, authFetch, authQuerySuffix, authReturnTarget, googleStartHref, isServiceFaultStatus, localizedNetworkError, localizedServerError } from '../lib/auth-flow';
import { useResendCooldown } from '../lib/use-resend-cooldown';
import PasswordResetForm from './PasswordResetForm';

/**
 * Sign-in form (website-plan.md §5/§11). Payment is register-first: the
 * email-code tab (request-otp → verify-otp) self-signs a new ACTIVE tenant
 * on first use, so it covers both new accounts and returning tenants; the
 * password tab signs in accounts that set a password (signup page or the
 * dashboard). A "Forgot password?" link switches to the OTP-proved reset
 * flow (request-password-reset → reset-password), which honors the
 * server's 7-day post-reset cooldown and issues a session on completion.
 *
 * The session token stays in sessionStorage (the v1 choice from §11; the
 * hardening follow-up is an httpOnly cookie). After auth the user is sent
 * to ?next= (e.g. back to the pricing page to continue checkout) or the
 * account dashboard by default. Degrades to a "not configured" notice when
 * PUBLIC_LICENSE_API_URL is unset.
 */

/**
 * Strings this island reads — itself, `PasswordField` and `PasswordStrength`.
 * `login.astro` turns the list into the `labels` prop with `labelMap`, so the
 * browser gets these strings in the document instead of both locale dictionaries
 * in the JS bundle; `src/__tests__/island-label-coverage.test.ts` keeps the list
 * honest.
 *
 * (This used to credit `useAuth`, a hook this island never imported; it was
 * deleted when nothing was found to be importing it.)
 */
export const AUTH_FORM_LABELS = [
  'login.backToEmail',
  'login.backToLogin',
  'login.code',
  'login.codePlaceholder',
  'login.codeResent',
  'login.codeSent',
  'login.continueWithGoogle',
  'login.cooldown',
  'login.createAccount',
  'login.email',
  'login.emailPlaceholder',
  'login.errorCors',
  'login.errorInvalidEmail',
  'login.errorLogin',
  'login.errorRateLimit',
  'login.errorReset',
  'login.errorResetRequest',
  'login.errorSend',
  'login.errorSmtp',
  'login.errorVerify',
  'login.forgotPassword',
  'login.loading',
  'login.forgotPasswordLink',
  'login.newAccount',
  'login.newHere',
  'login.newPassword',
  'login.notConfigured',
  'login.otpNote',
  'login.password',
  'login.oauthFailed',
  'login.oauthRefused',
  'login.oauthStateExpired',
  'login.orUseEmail',
  'login.passwordPlaceholder',
  'login.resendCode',
  'login.resendCooldown',
  'login.resetCodeSent',
  'login.resetPassword',
  'login.resetTitle',
  'login.sendCode',
  'login.sendResetCode',
  'login.signIn',
  'login.tabEmailCode',
  'login.tabPassword',
  'login.title',
  'login.verify',
  ...OTP_LABELS,
  ...PASSWORD_FIELD_LABELS,
  ...PASSWORD_STRENGTH_LABELS,
  'signup.errorExists',
  'signup.errorRegister',
  ...AUTH_FLOW_LABELS,
] as const;

interface Props {
  locale: string;
  /** Strings this form reads; see `AUTH_FORM_LABELS`. */
  labels: Labels;
  /**
   * The reason token the licence server sent the browser back with (`?oauth=…`).
   *
   * A failure of the Google flow is a NAVIGATION, not a JSON response, so this is how the user
   * learns what happened; an unknown token still gets the generic sentence rather than a blank.
   */
  oauthReason?: string;
}

type Mode = 'password' | 'otp';
type Step = 'form' | 'code';
type View = 'login' | 'reset';

/** Maps a server reason token to the sentence the user needs. */
function oauthReasonKey(reason: string): string {
  if (reason === 'state') return 'login.oauthStateExpired';
  if (reason === 'reserved' || reason === 'unverified' || reason === 'conflict') return 'login.oauthRefused';
  return 'login.oauthFailed';
}

export default function AuthForm({ locale, labels, oauthReason }: Props) {
  // Read API at component level so window.__OZ_CONFIG__ is available after hydration
  const API = licenseApiUrl();
  // A config that lands after hydration must still reveal the form rather than
  // leave the notice standing (see use-runtime-config.ts).
  useRuntimeConfigArrival();
  const [view, setView] = useState<View>('login');
  const [mode, setMode] = useState<Mode>('otp');
  const [step, setStep] = useState<Step>('form');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  const [error, setError] = useState('');
  // Ours, not theirs: a service fault adds a contact link to the alert and
  // never clears/refocuses the code boxes as if the code were wrong.
  const [serviceFault, setServiceFault] = useState(false);
  const [loading, setLoading] = useState(false);
  const [resendSuccess, setResendSuccess] = useState(false);
  // Resend cooldown, shared with the other auth form (use-resend-cooldown).
  const { resendCooldown, startResendCooldown } = useResendCooldown();

  // The last reset email, remembered across back/reopen; the reset flow's
  // own state lives in PasswordResetForm.
  const [resetEmail, setResetEmail] = useState('');
  // The not-configured notice must never appear in SSR HTML: the
  // build-time PUBLIC_LICENSE_API_URL can be unset while the Worker's
  // runtime config (/__oz/runtime-config.js) provides the URL at
  // hydration. Rendering the notice server-side caused a visible
  // "auth API is not configured" flash before the real form swapped in.
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  // Login↔signup cross-links keep the funnel query (next/tier/bundle);
  // read after mount so SSR HTML and hydration agree.
  const [authSuffix, setAuthSuffix] = useState('');
  useEffect(() => setAuthSuffix(authQuerySuffix(window.location.search)), []);

  /**
   * Whether to put focus back into the sign-in OTP group once a failed
   * verification settles. Set by the failing handler, consumed after
   * `loading` returns to false — the boxes are disabled while a request is
   * in flight, and focusing a disabled input does nothing, so this cannot
   * be done from the handler itself. (The reset flow carries its own copy
   * of this recovery inside PasswordResetForm.)
   */
  const refocusOtpAfterFailure = useRef(false);
  useEffect(() => {
    if (!refocusOtpAfterFailure.current || loading) return;
    refocusOtpAfterFailure.current = false;
    // The rejected code is cleared so the box accepts a digit again; leaving it
    // in place made every keystroke a no-op on a filled, maxLength-limited box.
    setCode('');
    document.getElementById('login-otp-digit-0')?.focus();
  }, [loading]);

  if (!API && mounted) {
    return (
      <p className="rounded-md border border-ink/10 p-4 text-sm text-muted">
        {t(labels, 'login.notConfigured')}{' '}
        <a href={`/${locale}/contact`} className="text-link underline">
          {t(labels, 'login.contactSupport')}
        </a>
      </p>
    );
  }

  const redirectAfterAuth = async () => {
    // Honor ?next= (e.g. back to pricing after the sign-in gate) but
    // only for same-site paths — never a protocol-relative or external
    // URL (open-redirect guard).
    // Honor ?redirect= (from the dashboard auth gate, ADR #42) — a full
    // URL to a dashboard subdomain. Exchange the JWT for a short-lived
    // one-time code (hardening F1) so the real session token never appears
    // in a URL; the Worker consumes the code and sets the httpOnly cookie.
    const redirect = new URLSearchParams(window.location.search).get('redirect');
    // Deliberate exception to the one-session-owner rule (src/lib/session.ts).
    // This is not a "is the user signed in?" query — it is the token THIS login
    // just minted, read immediately after the auth handler wrote it to
    // sessionStorage (all three paths below do so right before calling this).
    // Cookie-first resolution would be wrong here: the cookie can still hold an
    // older identity (signing in as B while A's cookie is set), and the
    // dashboard must receive the account that just authenticated, so the
    // freshest token has to win. Pinned by auth-form.test.tsx — "uses the token
    // this login just minted, not a cookie token" — which fails if this is
    // rerouted through getSessionToken().
    const token = sessionStorage.getItem(SESSION_STORAGE_KEY);
    if (redirect && token) {
      try {
        const u = new URL(redirect);
        if (u.hostname === 'dashboard.kasir.mu' || u.hostname === 'admin.kasir.mu') {
          const res = await fetch(`${API}/api/v1/web/exchange-issue`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` },
          });
          if (res.ok) {
            const body = await res.json() as { code?: string };
            if (body.code) {
              u.searchParams.set('code', body.code);
              window.location.href = u.toString();
              return;
            }
          }
          // Exchange failed — land on the dashboard URL clean (no code,
          // no token). The Worker's no-cookie gate redirects to the
          // subdomain login page so the user is never stranded. The old
          // `?token=` fallback is removed (WEB-1): the Worker no longer
          // consumes `?token=`, so the fallback only leaked the JWT into
          // browser history and the Referer header.
          window.location.href = u.toString();
          return;
        }
      } catch {
        // Invalid URL or network error — fall through to the next handler.
      }
    }
    // Security: an origin check, not a prefix test. The previous guard returned
    // '/\evil.com' verbatim, and the URL parser resolves that to //evil.com — a
    // protocol-relative navigation to another origin. See lib/safe-next.ts.
    const target = authReturnTarget(locale, window.location.search);
    // R1: exchange the token so the Worker sets the httpOnly cookie on the
    // marketing host. The Worker catches ?code= on any path, consumes it,
    // sets the cookie, and redirects to a clean URL — the real session
    // token never appears in a URL. Falls back to a direct redirect
    // (sessionStorage) when the exchange fails or the Worker is absent.
    if (token) {
      try {
        const res = await fetch(`${API}/api/v1/web/exchange-issue`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` },
        });
        if (res.ok) {
          const body = await res.json() as { code?: string };
          if (body.code) {
            const u = new URL(target, window.location.origin);
            u.searchParams.set('code', body.code);
            window.location.href = u.toString();
            return;
          }
        }
      } catch {
        // Exchange failed — fall through to the direct redirect below.
        // sessionStorage still has the token; the account page uses it as
        // fallback (/__oz/session is a no-Worker dev path).
      }
    }
    window.location.href = target;
  };

  const switchMode = (next: Mode) => {
    setMode(next);
    setError(''); setServiceFault(false);
  };

  /**
   * Arrow keys move between the two tabs, per the WAI-ARIA tabs pattern: Tab
   * enters and leaves the list once (roving tabindex below) and the arrows move
   * within it. Selection follows focus, so a keyboard reader gets the same
   * switch a click would make, through the same `switchMode`.
   */
  const onTabKeys = (event: KeyboardEvent<HTMLDivElement>) => {
    const order: Mode[] = ['otp', 'password'];
    const index = order.indexOf(mode);
    const next =
      event.key === 'ArrowRight' || event.key === 'ArrowDown'
        ? (index + 1) % order.length
        : event.key === 'ArrowLeft' || event.key === 'ArrowUp'
          ? (index - 1 + order.length) % order.length
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? order.length - 1
              : -1;
    if (next === -1) return;
    event.preventDefault();
    const target = order[next];
    switchMode(target);
    document.getElementById(`login-tab-${target}`)?.focus();
  };

  const openReset = () => {
    setError(''); setServiceFault(false);
    setView('reset');
  };

  const loginPassword = async (e: { preventDefault(): void }) => {
    e.preventDefault();
    setError(''); setServiceFault(false);
    setLoading(true);
    try {
      const res = await authFetch(`${API}/api/v1/web/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email: email.trim().toLowerCase(), password }),
      });
      if (!res.ok) {
        const body = await res.json().catch(() => ({})) as { error?: string };
        setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'login.errorLogin'));
        return;
      }
      const data = (await res.json()) as { token?: string };
      if (!data.token) throw new Error('no token');
      sessionStorage.setItem(SESSION_STORAGE_KEY, data.token);
      // Cache the verified email so checkout can prefill it without a
      // round-trip to /me (see paddle.getSessionEmail).
      sessionStorage.setItem(EMAIL_STORAGE_KEY, email.trim().toLowerCase());
      redirectAfterAuth();
    } catch {
      setServiceFault(true);
      setError(localizedNetworkError(labels));
    } finally {
      setLoading(false);
    }
  };

  const requestOtp = async (e: { preventDefault(): void }) => {
    e.preventDefault();
    setError(''); setServiceFault(false);
    setLoading(true);
    try {
      const res = await authFetch(`${API}/api/v1/web/request-otp`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email: email.trim().toLowerCase() }),
      });
      if (!res.ok) {
        const body = await res.json().catch(() => ({})) as { error?: string };
        setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'login.errorSend'));
        return;
      }
      startResendCooldown();
      setStep('code');
    } catch {
      setServiceFault(true);
      setError(localizedNetworkError(labels));
    } finally {
      setLoading(false);
    }
  };

  const verifyOtp = async (e: { preventDefault(): void }) => {
    e.preventDefault();
    setError(''); setServiceFault(false);
    setLoading(true);
    try {
      const res = await authFetch(`${API}/api/v1/web/verify-otp`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email: email.trim().toLowerCase(), code }),
      });
      if (!res.ok) {
        const body = await res.json().catch(() => ({})) as { error?: string };
        setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'login.errorVerify'));
        if (!isServiceFaultStatus(res.status)) refocusOtpAfterFailure.current = true;
        return;
      }
      const data = (await res.json()) as { token?: string };
      if (!data.token) throw new Error('no token');
      sessionStorage.setItem(SESSION_STORAGE_KEY, data.token);
      sessionStorage.setItem(EMAIL_STORAGE_KEY, email.trim().toLowerCase());
      redirectAfterAuth();
    } catch {
      setServiceFault(true);
      setError(localizedNetworkError(labels));
      // No refocus/clear here: the code was never judged. (The rejected-code
      // recovery below applies to a judged code; see refocusOtpAfterFailure.)
      // The boxes carry `disabled={loading}`, so the box the user was typing in
      // became disabled mid-request and the browser moved focus to <body>; the
      // rejected code also stayed in the boxes, so typing did nothing there
      // (measured in a browser 2026-09-23 at 390px and 1440px, en and id:
      // activeElement BODY, and retyping left the code unchanged). Clearing the
      // code and returning to the first box is where the correction starts —
      // done after the request settles, because a disabled input cannot take
      // focus. See `refocusOtpAfterFailure`.
    } finally {
      setLoading(false);
    }
  };

  // Service faults carry a contact link; input faults do not need one.
  const errorAlert = error ? (
    <p className="text-sm text-danger" role="alert">
      {error}
      {serviceFault && (
        <>
          {' '}
          <a href={`/${locale}/contact`} className="text-link underline">
            {t(labels, 'login.contactSupport')}
          </a>
        </>
      )}
    </p>
  ) : null;

  const inputClass =
    'min-h-11 w-full rounded-md border border-ink/10 bg-surface px-3 py-2 text-base text-ink transition sm:text-sm';

  const tabClass = (active: boolean) =>
    `min-h-11 rounded-md px-3 py-1.5 text-sm font-medium transition ${
      active ? 'bg-primary text-on-primary shadow-sm' : 'text-muted hover:text-ink'
    }`;

  // ── Forgot-password view (PasswordResetForm owns the flow) ───────
  if (view === 'reset') {
    return (
      <PasswordResetForm
        locale={locale}
        labels={labels}
        api={API}
        initialEmail={email || resetEmail}
        onBack={() => setView('login')}
        onAuthenticated={() => void redirectAfterAuth()}
        onEmailChange={setResetEmail}
      />
    );
  }

  // ── OTP code step ────────────────────────────────────────────────
  if (step === 'code') {
    return (
      <div className={`mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm ${error ? 'animate-shake' : ''}`}>
        <p className="mb-4 text-sm text-muted">{t(labels, 'login.codeSent').replace('{email}', email.trim().toLowerCase())}</p>
        <form onSubmit={verifyOtp} className="space-y-4" aria-label={t(labels, 'login.title')}>
          <div>
            <span className="mb-2 block text-sm text-muted">{t(labels, 'login.code')}</span>
            <p className="mb-2 text-xs text-muted">{t(labels, 'login.codePlaceholder')}</p>
            <OtpInput
              value={code}
              onChange={(val) => {
                setCode(val);
                if (error) { setError(''); setServiceFault(false); }
              }}
              error={!!error}
              disabled={loading}
              idPrefix="login-otp-digit"
              labels={labels}
            />
          </div>
          {resendSuccess && (
            <p className="text-center text-xs font-medium text-green-500" role="status">
              ✓ {t(labels, 'login.codeResent')}
            </p>
          )}
          {errorAlert}
          <button
            type="submit"
            disabled={loading || code.length < 6}
            aria-busy={loading}
            className="w-full rounded-md bg-primary px-4 py-3 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
          >
            {loading ? t(labels, 'login.loading') : t(labels, 'login.verify')}
          </button>
          {resendCooldown > 0 ? (
            <p className="text-center text-xs text-muted" role="timer" aria-live="polite" aria-atomic="true">
              {t(labels, 'login.resendCooldown')} {resendCooldown}s
            </p>
          ) : (
            <button
              type="button"
              onClick={() => {
                void (async () => {
                  setError(''); setServiceFault(false);
                  setLoading(true);
                  try {
                    const res = await authFetch(`${API}/api/v1/web/request-otp`, {
                      method: 'POST',
                      headers: { 'Content-Type': 'application/json' },
                      body: JSON.stringify({ email: email.trim().toLowerCase() }),
                    });
                    if (!res.ok) {
                      const body = await res.json().catch(() => ({})) as { error?: string };
                      setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'login.errorSend'));
                      return;
                    }
                    startResendCooldown();
                    setResendSuccess(true);
                    setTimeout(() => setResendSuccess(false), 4000);
                  } catch {
                    setServiceFault(true);
      setError(localizedNetworkError(labels));
                  } finally {
                    setLoading(false);
                  }
                })();
              }}
              disabled={loading}
              className="flex min-h-11 w-full items-center justify-center text-center text-xs text-link transition hover:underline"
              aria-label={t(labels, 'login.resendCode')}
            >
              {t(labels, 'login.resendCode')}
            </button>
          )}
          <button
            type="button"
            onClick={() => setStep('form')}
            className="flex min-h-11 w-full items-center justify-center text-center text-xs text-muted transition hover:text-ink"
          >
            {t(labels, 'login.backToEmail')}
          </button>
        </form>
      </div>
    );
  }

  // ── Sign-in view (tabs) ──────────────────────────────────────────
  return (
    <div className={`mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm ${error ? 'animate-shake' : ''}`}>
      {oauthReason && (
        <p className="mb-4 rounded-lg border border-ink/10 bg-danger/10 p-3 text-sm text-ink" role="alert">
          {t(labels, oauthReasonKey(oauthReason))}
        </p>
      )}

      {/* mounted-gated: `API` is undefined during SSR (no build-time
          PUBLIC_LICENSE_API_URL) but present on the client from the Worker's
          runtime config. Rendering on `API` alone made the server omit this
          block while the client rendered it — a React hydration mismatch that
          discarded the server HTML (error #418) on every login page. */}
      {!mounted && (
        // CLS reserve: the Google button + divider below add 90px when
        // they mount; without this placeholder the whole form shifts
        // down on hydration (measured CLS 0.047 at 390px).
        <div aria-hidden="true" className="h-[90px]" />
      )}
      {mounted && API && (
        <>
          {/* An anchor, not a form: the Worker CSP sets form-action 'self', and this
              navigates to the licence host, which then redirects to Google. The
              server validates `next` itself (oauthNextPath), so passing the account
              path here is a convenience, not the guard. */}
          <a
            href={googleStartHref(API, locale, window.location.search)}
            className="mb-4 block w-full rounded-lg border border-ink/10 bg-surface/40 px-4 py-2.5 text-center text-sm font-medium hover:bg-ink/5"
          >
            {t(labels, 'login.continueWithGoogle')}
          </a>
          <div className="mb-4 flex items-center gap-3 text-xs text-muted">
            <span className="h-px flex-1 bg-ink/10" aria-hidden="true" />
            {t(labels, 'login.orUseEmail')}
            <span className="h-px flex-1 bg-ink/10" aria-hidden="true" />
          </div>
        </>
      )}
      <div
        role="tablist"
        aria-label={t(labels, 'login.title')}
        onKeyDown={onTabKeys}
        className="mb-5 grid grid-cols-2 gap-1 rounded-lg bg-ink/10 p-1"
      >
        <button
          type="button"
          role="tab"
          id="login-tab-otp"
          aria-selected={mode === 'otp'}
          // Only the selected tab claims the panel — the tab that is not
          // showing it must not announce that it controls it.
          aria-controls={mode === 'otp' ? 'login-tabpanel' : undefined}
          tabIndex={mode === 'otp' ? 0 : -1}
          onClick={() => switchMode('otp')}
          className={tabClass(mode === 'otp')}
        >
          {t(labels, 'login.tabEmailCode')}
        </button>
        <button
          type="button"
          role="tab"
          id="login-tab-password"
          aria-selected={mode === 'password'}
          aria-controls={mode === 'password' ? 'login-tabpanel' : undefined}
          tabIndex={mode === 'password' ? 0 : -1}
          onClick={() => switchMode('password')}
          className={tabClass(mode === 'password')}
        >
          {t(labels, 'login.tabPassword')}
        </button>
      </div>

      {/* One panel, renamed by aria-labelledby as the mode changes: the two tabs
          render different forms in the same slot, and duplicating the branch
          into two panels would hide the real state in two places. The claim on
          it moves with the selection (see the tabs above), so at every moment
          exactly one tab points at the panel that is on screen.
          Min-height prevents layout shift when switching tabs (password is taller) */}
      <div id="login-tabpanel" role="tabpanel" aria-labelledby={`login-tab-${mode}`} className="min-h-[320px]">
      {mode === 'password' ? (
        <form onSubmit={loginPassword} className="space-y-4" aria-label={t(labels, 'login.tabPassword')}>
          <label className="block">
            <span className="mb-1 block text-sm text-muted">{t(labels, 'login.email')}</span>
            <input
              type="email"
              required
              autoComplete="email"
              inputMode="email"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder={t(labels, 'login.emailPlaceholder')}
              className={inputClass}
            />
          </label>
          <PasswordField
            labels={labels}
            id="login-password"
            label={t(labels, 'login.password')}
            value={password}
            onChange={setPassword}
            autoComplete="current-password"
            placeholder={t(labels, 'login.passwordPlaceholder')}
          />
          <div className="flex items-center justify-between text-xs">
            <span className="text-muted">{t(labels, 'login.forgotPassword')}</span>
            <button
              type="button"
              onClick={openReset}
              className="inline-flex min-h-11 items-center text-link transition hover:underline"
            >
              {t(labels, 'login.forgotPasswordLink')}
            </button>
          </div>
          {errorAlert}
          <button
            type="submit"
            disabled={loading}
            aria-busy={loading}
            className="w-full rounded-md bg-primary px-4 py-3 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
          >
            {loading ? t(labels, 'login.loading') : t(labels, 'login.signIn')}
          </button>
          <p className="text-center text-xs text-muted">
            {t(labels, 'login.newHere')}{' '}
            <a href={`/${locale}/signup${authSuffix}`} className="text-link transition hover:underline">
              {t(labels, 'login.createAccount')}
            </a>
          </p>
        </form>
      ) : (
        <form onSubmit={requestOtp} className="space-y-4" aria-label={t(labels, 'login.tabEmailCode')}>
          <label className="block">
            <span className="mb-1 block text-sm text-muted">{t(labels, 'login.email')}</span>
            <input
              type="email"
              required
              autoComplete="email"
              inputMode="email"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder={t(labels, 'login.emailPlaceholder')}
              className={inputClass}
            />
          </label>
          {errorAlert}
          <button
            type="submit"
            disabled={loading}
            aria-busy={loading}
            className="w-full rounded-md bg-primary px-4 py-3 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
          >
            {loading ? t(labels, 'login.loading') : t(labels, 'login.sendCode')}
          </button>
          <p className="text-xs text-muted">{t(labels, 'login.otpNote')}</p>
          <p className="text-xs text-muted">{t(labels, 'login.newAccount')}</p>
          <p className="text-center text-xs text-muted">
            {t(labels, 'login.newHere')}{' '}
            <a href={`/${locale}/signup${authSuffix}`} className="text-link transition hover:underline">
              {t(labels, 'login.createAccount')}
            </a>
          </p>
        </form>
      )}
      </div>
    </div>
  );
}
