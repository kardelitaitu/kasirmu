import { useEffect, useRef, useState } from 'react';
import { t, type Labels } from '../i18n/labels';
import { isStrongPassword, passwordsMatch } from '../lib/passwordPolicy';
import { type Region, getExplicitRegion, setRegion } from '../lib/region';
import PasswordField, { PASSWORD_FIELD_LABELS } from './PasswordField';
import PasswordStrength, { PASSWORD_STRENGTH_LABELS } from './PasswordStrength';
import OtpInput, { OTP_LABELS } from './OtpInput';
import { licenseApiUrl } from '../lib/runtime-config';
import { useRuntimeConfigArrival } from '../lib/use-runtime-config';
import { EMAIL_STORAGE_KEY, SESSION_STORAGE_KEY } from '../lib/session';
import { AUTH_FLOW_LABELS, authFetch, authQuerySuffix, authReturnTarget, freshSessionTarget, googleStartHref, isServiceFaultStatus, localizedNetworkError, localizedServerError } from '../lib/auth-flow';
import { useResendCooldown } from '../lib/use-resend-cooldown';

/**
 * Signup form (website-plan.md §5): password-first registration on /signup,
 * distinct from login's OTP self-signup — register → emailed 6-digit code →
 * verify-otp → session token (+ cached email) → set-password. First inbox
 * proof clears any pre-verification password hash (pre-hijack defence), so
 * the chosen password only becomes a credential when set again from the
 * verified session — automatically here (same session proved both), with an
 * explicit retry/skip step only on failure. Existing accounts are rejected
 * (409), unlike request-otp's
 * register-or-login. The strength meter mirrors the server policy (≥8 chars,
 * ≥3 of 4 classes) and gates submit. After verify: ?next= or the dashboard.
 * Degrades to "not configured" when PUBLIC_LICENSE_API_URL is unset.
 */

/**
 * Strings this island reads (itself, `PasswordField`, `PasswordStrength`);
 * `signup.astro` maps them to the `labels` prop via `labelMap`, keeping both
 * locale dictionaries out of the bundle. island-label-coverage.test.ts pins it.
 */
export const SIGNUP_FORM_LABELS = [
  'legal.privacyTitle',
  'legal.termsTitle',
  'login.backToEmail',
  'login.code',
  'login.codeResent',
  'login.continueWithGoogle',
  'login.errorCors',
  'login.errorInvalidEmail',
  'login.loading',
  'login.errorLogin',
  'login.errorRateLimit',
  'login.errorReset',
  'login.errorResetRequest',
  'login.errorSend',
  'login.errorSmtp',
  'login.errorVerify',
  'login.notConfigured',
  'login.orUseEmail',
  'login.resendCode',
  'login.resendCooldown',
  ...OTP_LABELS,
  ...PASSWORD_FIELD_LABELS,
  ...PASSWORD_STRENGTH_LABELS,
  'signup.agreeBefore',
  'signup.agreeSeparator',
  'signup.codeSent',
  'signup.createAccount',
  'signup.email',
  'signup.emailPlaceholder',
  'signup.validEmailLabel',
  'signup.errorExists',
  'signup.errorPasswordPolicy',
  'signup.errorRegister',
  ...AUTH_FLOW_LABELS,
  'signup.haveAccount',
  'signup.password',
  'signup.passwordPlaceholder',
  'signup.region',
  'signup.regionGlobal',
  'signup.progressLabel',
  'signup.regionExplainerGlobal',
  'signup.regionExplainerIndonesia',
  'signup.stepDetails',
  'signup.stepVerify',
  'signup.passwordStepFailed',
  'signup.passwordStepHint',
  'signup.passwordRetry',
  'signup.passwordSkip',
  'signup.regionIndonesia',
  'signup.signInLink',
  'signup.title',
  'signup.verify',
] as const;

interface Props {
  locale: string;
  /** Strings this form reads; see `SIGNUP_FORM_LABELS`. */
  labels: Labels;
}

type Step = 'form' | 'code' | 'password';

const INPUT_CLASS =
  'min-h-11 w-full rounded-md border border-ink/10 bg-surface px-3 py-2 text-base text-ink transition sm:text-sm';

const regionOptions: { value: Region; labelKey: string }[] = [
  { value: 'global', labelKey: 'signup.regionGlobal' },
  { value: 'id', labelKey: 'signup.regionIndonesia' },
];


/**
 * Two-step progress mirroring the real flow: details -> verify code, then
 * redirect (there is no done screen to promise). Rendered identically at
 * the top of both steps so the card does not shift between them.
 */
function SignupProgress({ labels, step }: { labels: Labels; step: Step }) {
  const steps: { id: Step; labelKey: string }[] = [
    { id: 'form', labelKey: 'signup.stepDetails' },
    { id: 'code', labelKey: 'signup.stepVerify' },
  ];
  // The password-retry step sits after both progress steps: both complete.
  const current = step === 'password' ? steps.length : steps.findIndex((s) => s.id === step);
  return (
    <ol aria-label={t(labels, 'signup.progressLabel')} className="mb-5 flex items-center gap-2">
      {steps.map((s, i) => (
        <li
          key={s.id}
          aria-current={i === current ? 'step' : undefined}
          className={`flex min-h-6 flex-1 items-center gap-2 text-xs ${i === current ? 'font-semibold text-ink' : 'text-muted'}`}
        >
          <span
            aria-hidden="true"
            className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-xs font-semibold ${
              i < current
                ? 'bg-primary/15 text-link'
                : i === current
                  ? 'bg-primary text-on-primary'
                  : 'border border-ink/15 text-muted'
            }`}
          >
            {i < current ? '✓' : i + 1}
          </span>
          <span>{t(labels, s.labelKey)}</span>
          {i < steps.length - 1 && <span aria-hidden="true" className="h-px flex-1 bg-ink/10" />}
        </li>
      ))}
    </ol>
  );
}

export default function SignupForm({ locale, labels }: Props) {
  // Read API at component level so window.__OZ_CONFIG__ is available after hydration
  const API = licenseApiUrl();
  // Same late-arrival contract as the login form (see use-runtime-config.ts).
  useRuntimeConfigArrival();
  const [step, setStep] = useState<Step>('form');
  const [email, setEmail] = useState('');
  const [emailTouched, setEmailTouched] = useState(false);
  // Default follows the page locale like pricing display (id -> Indonesia);
  // a stored region still wins via the effect below.
  const [region, setRegionState] = useState<Region>(locale === 'id' ? 'id' : 'global');
  // Persisted choice, read after hydration (SSR/client mismatch) via the
  // region owner: `oz_region` is spelled only in lib/region.ts, so this read
  // cannot name a different key than setRegion writes.
  useEffect(() => {
    const saved = getExplicitRegion();
    if (saved && saved !== region) setRegionState(saved);
  }, []);
  const [regionOpen, setRegionOpen] = useState(false);
  const regionTriggerRef = useRef<HTMLButtonElement>(null);
  const regionOptionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const handleRegionChange = (r: Region) => {
    setRegionState(r);
    setRegion(r);
    setRegionOpen(false);
    regionTriggerRef.current?.focus();
  };
  // Listbox keyboard pattern: arrows/Home/End move between options,
  // Escape closes and returns focus to the trigger. Without this a
  // keyboard visitor could open the list but never change the region
  // (Tab blurred the trigger, the blur-close unmounted the options,
  // and focus fell to <body>).
  const focusRegionOption = (index: number) => {
    const count = regionOptions.length;
    regionOptionRefs.current[((index % count) + count) % count]?.focus();
  };
  const onRegionTriggerKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') { setRegionOpen(false); return; }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      setRegionOpen(true);
      const selected = Math.max(0, regionOptions.findIndex((o) => o.value === region));
      requestAnimationFrame(() => focusRegionOption(e.key === 'ArrowDown' ? selected : selected - 1));
    }
  };
  const onRegionOptionKeyDown = (e: React.KeyboardEvent, index: number) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); focusRegionOption(index + 1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); focusRegionOption(index - 1); }
    else if (e.key === 'Home') { e.preventDefault(); focusRegionOption(0); }
    else if (e.key === 'End') { e.preventDefault(); focusRegionOption(regionOptions.length - 1); }
    else if (e.key === 'Escape') { setRegionOpen(false); regionTriggerRef.current?.focus(); }
    else if (e.key === 'Tab') setRegionOpen(false);
  };
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [code, setCode] = useState('');
  const [error, setError] = useState('');
  // Ours, not theirs: a service fault adds a contact link to the alert and
  // never clears/refocuses the code boxes as if the code were wrong.
  const [serviceFault, setServiceFault] = useState(false);
  const [loading, setLoading] = useState(false);
  const [resendSuccess, setResendSuccess] = useState(false);
  // Resend cooldown, shared with the other auth form (use-resend-cooldown).
  const { resendCooldown, startResendCooldown } = useResendCooldown();
  // SSR-safe: never render the not-configured notice in server HTML (the
  // Worker's runtime config can supply the URL at hydration even when the
  // build-time PUBLIC_LICENSE_API_URL is unset) — that caused a visible
  // flash on /en/signup before the real form swapped in.
  // Mirror AuthForm: a rejected code clears and focus returns to the first
  // box once loading settles (disabled boxes cannot take focus mid-request);
  // leaving the filled code stranded typing as a no-op.
  const refocusOtpAfterFailure = useRef(false);
  useEffect(() => {
    if (!refocusOtpAfterFailure.current || loading) return;
    refocusOtpAfterFailure.current = false;
    setCode('');
    document.getElementById('signup-otp-digit-0')?.focus();
  }, [loading]);
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  const [authSuffix, setAuthSuffix] = useState('');
  useEffect(() => setAuthSuffix(authQuerySuffix(window.location.search)), []);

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
    // Same-site ?next= only (open-redirect guard). Exchange fresh token
    // into cookie, or expire stale prior cookie, lest it resurrect A over B.
    const target = authReturnTarget(locale, window.location.search);
    window.location.href = await freshSessionTarget(API, sessionStorage.getItem(SESSION_STORAGE_KEY), target);
  };

  const register = async (e: { preventDefault(): void }) => {
    e.preventDefault();
    setError(''); setServiceFault(false);
    setLoading(true);
    try {
      const res = await authFetch(`${API}/api/v1/web/register`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email: email.trim().toLowerCase(), password, password_confirm: confirm }),
      });
      if (res.status === 409) {
        setError(t(labels, 'signup.errorExists'));
        return;
      }
      if (!res.ok) {
        const body = await res.json().catch(() => ({})) as { error?: string };
        setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'signup.errorRegister'));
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

  // False on any failure: caller surfaces retry/skip (see header).
  const setPasswordFromVerifiedSession = async (token: string): Promise<boolean> => {
    try {
      const res = await authFetch(`${API}/api/v1/web/set-password`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token}` },
        body: JSON.stringify({ password, password_confirm: confirm }),
      });
      return res.ok;
    } catch {
      return false;
    }
  };

  const retrySetPassword = async () => {
    setError(''); setServiceFault(false);
    setLoading(true);
    try {
      const token = sessionStorage.getItem(SESSION_STORAGE_KEY);
      if (token && (await setPasswordFromVerifiedSession(token))) {
        await redirectAfterAuth();
        return;
      }
      setServiceFault(true);
      setError(localizedNetworkError(labels));
    } finally {
      setLoading(false);
    }
  };

  const verify = async (e: { preventDefault(): void }) => {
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
      if (typeof data.token !== 'string' || !data.token) throw new Error('no token');
      sessionStorage.setItem(SESSION_STORAGE_KEY, data.token);
      // Cache the verified email so checkout can prefill it without a
      // round-trip to /me (see paddle.getSessionEmail).
      sessionStorage.setItem(EMAIL_STORAGE_KEY, email.trim().toLowerCase());
      // Persist region for pricing and checkout routing.
      setRegion(region);
      // Proof cleared the registered password; set it before leaving.
      if (await setPasswordFromVerifiedSession(data.token)) {
        await redirectAfterAuth();
      } else {
        setStep('password');
      }
    } catch {
      setServiceFault(true);
      setError(localizedNetworkError(labels));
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

  const inputClass = INPUT_CLASS;

  if (step === 'password') {
    return (
      <div className="mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6">
        <SignupProgress labels={labels} step={step} />
        <p className="mb-2 text-sm text-ink" role="alert">{t(labels, 'signup.passwordStepFailed')}</p>
        <p className="mb-4 text-sm text-muted">{t(labels, 'signup.passwordStepHint')}</p>
        {errorAlert}
        <button
          type="button"
          disabled={loading}
          aria-busy={loading}
          onClick={() => void retrySetPassword()}
          className="w-full rounded-md bg-primary px-4 py-2.5 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
        >
          {loading ? t(labels, 'login.loading') : t(labels, 'signup.passwordRetry')}
        </button>
        <button
          type="button"
          disabled={loading}
          onClick={() => void redirectAfterAuth()}
          className="mt-2 flex min-h-11 w-full items-center justify-center text-center text-xs text-link transition hover:underline disabled:opacity-60"
        >
          {t(labels, 'signup.passwordSkip')}
        </button>
      </div>
    );
  }

  if (step === 'code') {
    return (
      <div className={`mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6 ${error ? 'animate-shake' : ''}`}>
        <SignupProgress labels={labels} step={step} />
        <p className="mb-4 text-sm text-muted">{t(labels, 'signup.codeSent').replace('{email}', email.trim().toLowerCase())}</p>
        <form onSubmit={verify} className="space-y-4" aria-label={t(labels, 'signup.title')}>
          <div>
            <span className="mb-2 block text-sm text-muted">{t(labels, 'login.code')}</span>
            <OtpInput
              value={code}
              onChange={(val) => {
                setCode(val);
                if (error) { setError(''); setServiceFault(false); }
              }}
              error={!!error}
              disabled={loading}
              idPrefix="signup-otp-digit"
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
            className="w-full rounded-md bg-primary px-4 py-2.5 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
          >
            {loading ? t(labels, 'login.loading') : t(labels, 'signup.verify')}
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

  return (
    <div className={`mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6 ${error ? 'animate-shake' : ''}`}>
      <SignupProgress labels={labels} step={step} />
      {/* ADR #54 §2.4 P2: the same entry as the login page. Sign-UP is the case the ADR
          names, and this page is a separate component from AuthForm — so the control has to
          exist here too, not only where sign-in lives. An anchor, not a form: the Worker CSP
          sets form-action 'self'. */}
      {/* mounted-gated for the same reason as AuthForm: `API` differs between
          the SSR pass (undefined) and the hydrated client (runtime config),
          which caused a React hydration mismatch (#418) on this page. */}
      {!mounted && (
        // CLS reserve: the Google button + divider below add 90px when
        // they mount; without this placeholder the whole form shifts
        // down on hydration (measured CLS 0.047 at 390px).
        <div aria-hidden="true" className="h-[90px]" />
      )}
      {mounted && API && (
        <>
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
      <form onSubmit={register} className="space-y-4" aria-label={t(labels, 'signup.title')}>
        <div
          className="relative"
          onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setRegionOpen(false); }}
        >
          <span className="mb-1 block text-sm text-muted">{t(labels, 'signup.region')}</span>
          <button
            ref={regionTriggerRef}
            type="button"
            onClick={() => setRegionOpen(!regionOpen)}
            onKeyDown={onRegionTriggerKeyDown}
            aria-haspopup="listbox"
            aria-expanded={regionOpen}
            aria-describedby="signup-region-explainer"
            className="w-full rounded-md border border-ink/10 bg-surface px-3 py-2 text-sm text-left transition flex items-center justify-between"
          >
            <span>{t(labels, regionOptions.find((o) => o.value === region)?.labelKey ?? 'signup.regionGlobal')}</span>
            <svg
              className={`w-4 h-4 text-muted transition-transform duration-200 ${regionOpen ? 'rotate-180' : ''}`}
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <polyline points="4 6 8 10 12 6" />
            </svg>
          </button>
          {regionOpen && (
            <div role="listbox" aria-label={t(labels, 'signup.region')} className="absolute z-50 mt-1 w-full rounded-md border border-ink/10 bg-surface shadow-lg overflow-hidden">
              {regionOptions.map((opt, index) => (
                <button
                  key={opt.value}
                  ref={(el) => { regionOptionRefs.current[index] = el; }}
                  type="button"
                  role="option"
                  aria-selected={region === opt.value}
                  onClick={() => handleRegionChange(opt.value)}
                  onKeyDown={(e) => onRegionOptionKeyDown(e, index)}
                  className={`w-full px-3 py-2 text-sm text-left flex items-center gap-2 transition-colors duration-150 ${
                    region === opt.value ? 'text-link font-medium' : 'text-ink hover:bg-ink/5'
                  }`}
                >
                  <span>{t(labels, opt.labelKey)}</span>
                </button>
              ))}
            </div>
          )}
          <span id="signup-region-explainer" aria-live="polite" className="mt-1 block min-h-8 text-xs text-muted">
            {t(labels, region === 'id' ? 'signup.regionExplainerIndonesia' : 'signup.regionExplainerGlobal')}
          </span>
        </div>
        <label className="block">
          <span className="mb-1 block text-sm text-muted">{t(labels, 'signup.email')}</span>
          <span className="relative block">
            <input
              type="email"
              required
              autoComplete="email"
              inputMode="email"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={email}
              onChange={(e) => {
                setEmail(e.target.value);
                setEmailTouched(true);
              }}
              onBlur={() => setEmailTouched(true)}
              placeholder={t(labels, 'signup.emailPlaceholder')}
              aria-invalid={emailTouched && email.trim() !== '' && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())}
              aria-describedby={emailTouched && email.trim() !== '' && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim()) ? 'signup-email-hint' : undefined}
              className={`${inputClass} pr-10`}
            />
            {emailTouched && email && /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim()) && (
              <span role="img" className="absolute right-3 top-1/2 -translate-y-1/2 text-green-500" aria-label={t(labels, 'signup.validEmailLabel')}>
                <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <polyline points="3.5 8 6.5 11 12.5 5" />
                </svg>
              </span>
            )}
          </span>
          {emailTouched && email.trim() !== '' && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim()) && (
            <span id="signup-email-hint" className="mt-1 block text-xs text-danger">
              {t(labels, 'login.errorInvalidEmail')}
            </span>
          )}
        </label>
        <PasswordField
          labels={labels}
          id="signup-password"
          label={t(labels, 'signup.password')}
          value={password}
          onChange={setPassword}
          autoComplete="new-password"
          placeholder={t(labels, 'signup.passwordPlaceholder')}
          showConfirm
          confirmValue={confirm}
          onConfirmChange={setConfirm}
        />
        <PasswordStrength labels={labels} password={password} />
        {errorAlert}
        <button
          type="submit"
          aria-busy={loading}
          disabled={loading || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim()) || !isStrongPassword(password) || !passwordsMatch(password, confirm)}
          className="w-full rounded-md bg-primary px-4 py-2.5 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
        >
          {loading ? t(labels, 'login.loading') : t(labels, 'signup.createAccount')}
        </button>
        <p className="text-center text-xs text-muted">
          {t(labels, 'signup.agreeBefore')}{' '}
          <a href={`/${locale}/legal/terms`} className="text-link transition hover:underline">
            {t(labels, 'legal.termsTitle')}
          </a>{' '}
          {t(labels, 'signup.agreeSeparator')}{' '}
          <a href={`/${locale}/legal/privacy`} className="text-link transition hover:underline">
            {t(labels, 'legal.privacyTitle')}
          </a>.
        </p>
        <p className="text-center text-xs text-muted">
          {t(labels, 'signup.haveAccount')}{' '}
          <a href={`/${locale}/login${authSuffix}`} className="text-link transition hover:underline">
            {t(labels, 'signup.signInLink')}
          </a>
        </p>
      </form>
    </div>
  );
}
