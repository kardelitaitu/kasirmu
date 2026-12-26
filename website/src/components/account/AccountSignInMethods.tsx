import { useEffect, useRef, useState } from 'react';
import { fmtDate } from './accountShared';
import { t, type Labels } from '../../i18n/labels';

/** A linked sign-in method from GET /api/v1/web/identities. */
export interface SignInMethod {
  id: string;
  provider: string;
  email?: string;
  lastLogin?: string;
}

export type IdentitiesState = 'loading' | 'error' | 'retrying' | 'ready';

interface Props {
  locale?: string;
  /** Strings this section reads; AccountView passes its own map. */
  labels: Labels;
  identities: SignInMethod[] | null;
  identitiesState: IdentitiesState;
  onRetryIdentities: () => void;
  unlinkingId: string | null;
  unlinkError: string | null;
  /** The method the last successful unlink removed; drives the status line. */
  unlinkedMethod: { id: string; provider: string } | null;
  onUnlink: (identity: SignInMethod) => void;
}

/**
 * Linked sign-in methods for the account (ADR #54).
 *
 * Presentational: the fetch and the unlink call live in AccountView, so the
 * session lifecycle stays in one place. The closing note is not decoration — it
 * states the property that makes the Unlink button safe to press: the account's
 * email code always works, so removing a linked method cannot lock anyone out.
 */
export default function AccountSignInMethods({ locale = 'en', labels, identities, identitiesState, onRetryIdentities, unlinkingId, unlinkError, unlinkedMethod, onUnlink }: Props) {
  // Focus recovery, same reason as AccountDevices: a successful unlink removes
  // the whole row, including the button that was pressed, and focus would
  // otherwise land on <body>. Here the row goes away entirely, so this waits for
  // the method to leave `identities` before moving focus.
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const unlinkButtonRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const focusedFor = useRef<string | null>(null);
  const [confirmingId, setConfirmingId] = useState<string | null>(null);
  // Inline-confirm focus (audit 2026-12-25): same <body> drop as devices.
  // Confirm takes focus on open; Cancel returns it to the trigger.
  const confirmButtonRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const returnFocusTo = useRef<string | null>(null);
  useEffect(() => {
    if (confirmingId) confirmButtonRefs.current[confirmingId]?.focus();
    else if (returnFocusTo.current) {
      const target = unlinkButtonRefs.current[returnFocusTo.current];
      returnFocusTo.current = null;
      target?.focus();
    }
  }, [confirmingId]);

  useEffect(() => {
    if (!unlinkedMethod || focusedFor.current === unlinkedMethod.id) return;
    if ((identities ?? []).some((m) => m.id === unlinkedMethod.id)) return;
    focusedFor.current = unlinkedMethod.id;
    setConfirmingId((cur) => (cur === unlinkedMethod.id ? null : cur));
    // The next method still offering Unlink, else the section heading — never the
    // status line, which is a live region and would be read twice under focus.
    const next = (identities ?? [])
      .map((m) => unlinkButtonRefs.current[m.id])
      .find(Boolean);
    (next ?? headingRef.current)?.focus();
  }, [identities, unlinkedMethod]);

  return (
    <section className="rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm" aria-label={t(labels, 'account.signInMethods')}>
      {/* tabIndex={-1}: focus target for the unlink recovery above. The focus
          ring stays with the global :focus-visible rule — the single owner
          keyboard-a11y.test.ts enforces. */}
      <h2 ref={headingRef} tabIndex={-1} className="text-lg font-semibold">
        {t(labels, 'account.signInMethods')}
      </h2>
      <p className="mt-1 text-sm text-muted">{t(labels, 'account.signInMethodsHint')}</p>

      {identities === null && identitiesState === 'loading' && (
        <p className="mt-4 text-sm text-muted" role="status">{t(labels, 'account.signInMethodsLoading')}</p>
      )}

      {identities === null && identitiesState !== 'loading' && (
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-danger/30 bg-danger/5 p-3">
          <p className="text-sm text-danger" role="alert">{t(labels, 'account.signInMethodsLoadError')}</p>
          <button type="button" onClick={() => { if (identitiesState !== 'retrying') onRetryIdentities(); }} aria-disabled={identitiesState === 'retrying'} aria-busy={identitiesState === 'retrying'} className={`inline-flex min-h-11 items-center rounded-md border border-ink/15 bg-surface px-3 py-1 text-xs font-semibold text-ink transition hover:bg-ink/5 ${identitiesState === 'retrying' ? 'opacity-50' : ''}`}>{t(labels, 'account.retry')}</button>
        </div>
      )}

      {identities !== null && identities.length > 0 && (
        <div className="mt-4 space-y-2">
          {identities.map((method) => (
            <div key={method.id} className="rounded-lg border border-ink/10 bg-surface p-3 flex items-center justify-between">
              <div className="min-w-0">
                <p className="text-sm font-medium text-ink truncate">{providerName(labels, method.provider)}</p>
                {method.email && <p className="text-xs text-muted truncate">{method.email}</p>}
                {method.lastLogin && <p className="text-xs text-muted">{t(labels, 'account.lastLogin').replace('{date}', fmtDate(method.lastLogin, locale))}</p>}
              </div>
              {confirmingId === method.id ? (
                <span
                  className="ml-2 inline-flex flex-shrink-0 items-center gap-1"
                  onKeyDown={(e) => {
                    if (e.key === 'Escape' && unlinkingId !== method.id) {
                      e.preventDefault();
                      returnFocusTo.current = method.id;
                      setConfirmingId(null);
                    }
                  }}
                >
                  <button type="button" ref={(el) => { confirmButtonRefs.current[method.id] = el; }} onClick={() => { if (unlinkingId !== method.id) onUnlink(method); }} aria-disabled={unlinkingId === method.id} className={`inline-flex min-h-11 items-center rounded border border-danger/40 bg-danger/10 px-2 py-1 text-xs font-semibold text-danger ${unlinkingId === method.id ? 'opacity-50' : ''}`}>{unlinkingId === method.id ? t(labels, 'account.unlinking') : t(labels, 'account.unlinkConfirm')}</button>
                  <button type="button" onClick={() => { if (unlinkingId !== method.id) { returnFocusTo.current = method.id; setConfirmingId(null); } }} aria-disabled={unlinkingId === method.id} className="inline-flex min-h-11 items-center rounded border border-ink/15 bg-surface px-2 py-1 text-xs font-medium text-ink">{t(labels, 'account.cancelAction')}</button>
                </span>
              ) : (
              <button
                type="button"
                ref={(el) => {
                  unlinkButtonRefs.current[method.id] = el;
                }}
                onClick={() => setConfirmingId(method.id)}
                disabled={unlinkingId === method.id}
                className="ml-2 inline-flex min-h-11 flex-shrink-0 items-center gap-1 rounded border border-ink/15 bg-surface px-2 py-1 text-xs font-medium text-muted hover:bg-ink/5 disabled:opacity-50"
              >
                {unlinkingId === method.id ? t(labels, 'account.unlinking') : t(labels, 'account.unlink')}
              </button>
              )}
            </div>
          ))}
        </div>
      )}

      {identities !== null && identities.length === 0 && (
        <p className="mt-4 text-sm text-muted">{t(labels, 'account.signInMethodsEmpty')}</p>
      )}

      {unlinkError && (
        <p className="mt-3 text-sm text-danger" role="alert">{unlinkError}</p>
      )}

      {/* Announced, not just drawn: the row is gone by now, so this is the only
          signal that the unlink worked — and it repeats the property that makes
          it safe (the email code still works). */}
      {unlinkedMethod && (
        <p className="mt-3 text-sm text-success" role="status">
          {t(labels, 'account.methodUnlinked').replace('{provider}', providerName(labels, unlinkedMethod.provider))}
        </p>
      )}

      <p className="mt-3 text-xs text-muted">{t(labels, 'account.signInMethodsAlwaysEmail')}</p>
    </section>
  );
}

/** Provider display name; an unknown provider passes through rather than rendering blank. */
function providerName(labels: Labels, provider: string): string {
  if (provider === 'google') return t(labels, 'account.providerGoogle');
  return provider;
}
