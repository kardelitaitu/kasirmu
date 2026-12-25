import { useEffect, useRef, useState } from 'react';
import { t, type Labels } from '../i18n/labels';
import { isStrongPassword, passwordsMatch } from '../lib/passwordPolicy';
import PasswordField from './PasswordField';
import PasswordStrength from './PasswordStrength';
import OtpInput from './OtpInput';
import { EMAIL_STORAGE_KEY, SESSION_STORAGE_KEY } from '../lib/session';
import { authFetch, isServiceFaultStatus, localizedNetworkError, localizedServerError } from '../lib/auth-flow';

/**
 * Forgot-password flow (request-password-reset → reset-password), extracted
 * from AuthForm, which keeps orchestration: it decides when this view shows,
 * remembers the last reset email across back/reopen, and owns the post-auth
 * redirect. This component owns the flow's own state — step, code, new
 * password, the server's 7-day post-reset cooldown notice, and its error /
 * loading — so the sign-in tabs and the reset steps no longer share one
 * state bag. Copy, endpoints, and timing are unchanged from the inline flow.
 */

interface Props {
  locale: string;
  labels: Labels;
  /** Licence API base URL, resolved by AuthForm's runtime-config read. */
  api: string | undefined;
  /** Prefill: the sign-in email, or the last reset email when reopening. */
  initialEmail: string;
  onBack: () => void;
  /** Called after the reset issues a session; AuthForm redirects. */
  onAuthenticated: () => Promise<void> | void;
  /** Keeps AuthForm's remembered reset email current for a reopen. */
  onEmailChange: (email: string) => void;
}

type ResetStep = 'email' | 'code';

const INPUT_CLASS =
  'w-full rounded-md border border-ink/10 bg-surface px-3 py-2 text-sm text-ink transition';

export default function PasswordResetForm({
  locale,
  labels,
  api,
  initialEmail,
  onBack,
  onAuthenticated,
  onEmailChange,
}: Props) {
  const [step, setStep] = useState<ResetStep>('email');
  const [email, setEmail] = useState(initialEmail);
  const [code, setCode] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [cooldownUntil, setCooldownUntil] = useState('');
  const [error, setError] = useState('');
  // Ours, not theirs: a service fault adds a contact link to the alert and
  // never clears/refocuses the code boxes as if the code were wrong.
  const [serviceFault, setServiceFault] = useState(false);
  const [loading, setLoading] = useState(false);

  // Same strand as AuthForm's sign-in code step: the boxes are
  // `disabled={loading}`, so a failed verification disables the box being
  // typed in and focus falls to <body> with the rejected code still in
  // place. Clear it and refocus the first box once loading settles.
  const refocusAfterFailure = useRef(false);
  useEffect(() => {
    if (!refocusAfterFailure.current || loading) return;
    refocusAfterFailure.current = false;
    setCode('');
    document.getElementById('reset-otp-digit-0')?.focus();
  }, [loading]);

  const requestResetCode = async (e: { preventDefault(): void }) => {
    e.preventDefault();
    setError(''); setServiceFault(false);
    setCooldownUntil('');
    setLoading(true);
    try {
      const res = await authFetch(`${api}/api/v1/web/request-password-reset`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email }),
      });
      const data: unknown = await res.json().catch(() => ({}));
      if (!res.ok) {
        // Localized like every other auth surface — never a raw status code.
        const body = data as { error?: string };
        setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'login.errorResetRequest'));
        return;
      }
      // Email was sent — advance to code step. The cooldown date is only
      // shown when the server sent a string we can format.
      if (data !== null && typeof data === 'object') {
        const until = (data as { cooldown_until?: unknown }).cooldown_until;
        if (typeof until === 'string' && until) setCooldownUntil(until);
      }
      setStep('code');
    } catch {
      setServiceFault(true);
      setError(localizedNetworkError(labels));
    } finally {
      setLoading(false);
    }
  };

  const submitResetPassword = async (e: { preventDefault(): void }) => {
    e.preventDefault();
    setError(''); setServiceFault(false);
    setLoading(true);
    try {
      const res = await authFetch(`${api}/api/v1/web/reset-password`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email, code, password, password_confirm: confirm }),
      });
      if (!res.ok) {
        const body = await res.json().catch(() => ({})) as { error?: string };
        setServiceFault(isServiceFaultStatus(res.status));
        setError(localizedServerError(labels, res.status, body.error, 'login.errorReset'));
        if (!isServiceFaultStatus(res.status)) refocusAfterFailure.current = true;
        return;
      }
      const data: unknown = await res.json();
      const token =
        data !== null && typeof data === 'object'
          ? (data as { token?: unknown }).token
          : undefined;
      if (typeof token !== 'string' || !token) throw new Error('no token');
      sessionStorage.setItem(SESSION_STORAGE_KEY, token);
      sessionStorage.setItem(EMAIL_STORAGE_KEY, email);
      await onAuthenticated();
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

  if (step === 'email') {
    return (
      <div className="mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm">
        <form onSubmit={requestResetCode} className="space-y-4" aria-label={t(labels, 'login.resetTitle')}>
          <label className="block">
            <span className="mb-1 block text-sm text-muted">{t(labels, 'login.email')}</span>
            <input
              type="email"
              required
              autoComplete="email"
              value={email}
              onChange={(e) => {
                setEmail(e.target.value);
                onEmailChange(e.target.value);
              }}
              placeholder={t(labels, 'login.emailPlaceholder')}
              className={INPUT_CLASS}
            />
          </label>
          {cooldownUntil && (
            <p className="text-sm text-muted" role="status">
              {t(labels, 'login.cooldown')}{' '}
              {new Date(cooldownUntil).toLocaleDateString(locale === 'id' ? 'id-ID' : 'en-US', {
                year: 'numeric',
                month: 'short',
                day: 'numeric',
              })}
              .
            </p>
          )}
          {errorAlert}
          <button
            type="submit"
            disabled={loading}
            className="w-full rounded-md bg-primary px-4 py-3 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
          >
            {loading ? '…' : t(labels, 'login.sendResetCode')}
          </button>
          <button
            type="button"
            onClick={onBack}
            className="w-full text-center text-xs text-muted transition hover:text-ink"
          >
            {t(labels, 'login.backToLogin')}
          </button>
        </form>
      </div>
    );
  }

  return (
    <div className={`mx-auto w-full max-w-sm rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm ${error ? 'animate-shake' : ''}`}>
      <p className="mb-4 text-sm text-muted">{t(labels, 'login.resetCodeSent')}</p>
      <form onSubmit={submitResetPassword} className="space-y-4" aria-label={t(labels, 'login.resetTitle')}>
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
            idPrefix="reset-otp-digit"
            labels={labels}
          />
        </div>
        <PasswordField
          labels={labels}
          id="reset-password"
          label={t(labels, 'login.newPassword')}
          value={password}
          onChange={setPassword}
          autoComplete="new-password"
          placeholder={t(labels, 'login.passwordPlaceholder')}
          showConfirm
          confirmValue={confirm}
          onConfirmChange={setConfirm}
        />
        <PasswordStrength labels={labels} password={password} />
        {errorAlert}
        <button
          type="submit"
          disabled={loading || code.length < 6 || !isStrongPassword(password) || !passwordsMatch(password, confirm)}
          className="w-full rounded-md bg-primary px-4 py-3 text-sm font-semibold text-on-primary transition hover:bg-primary-hover disabled:opacity-60"
        >
          {loading ? '…' : t(labels, 'login.resetPassword')}
        </button>
        <button
          type="button"
          onClick={onBack}
          className="w-full text-center text-xs text-muted transition hover:text-ink"
        >
          {t(labels, 'login.backToLogin')}
        </button>
      </form>
    </div>
  );
}
