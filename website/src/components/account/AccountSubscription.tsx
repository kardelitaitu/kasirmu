import { useEffect, useRef, useState } from 'react';
import { t, type Labels } from '../../i18n/labels';
import { licenseApiUrl } from '../../lib/runtime-config';
import { isPaddleConfigured } from '../paddle';
import { fmtDate, statusLabel, statusPillClass, daysUntil, renewsLabel, displaySubscriptionStatus } from './accountShared';

/**
 * Subscription section (active) or subscribe section (none) + bundle
 * upgrade card + checkout feedback. Combines three states the original
 * AccountView rendered together because they share the same `subscribe`
 * handler and `subscribing`/`refreshState` state.
 */

interface Subscription {
  tierKey: string;
  status: string;
  startsAt?: string;
  expiresAt?: string;
  graceUntil?: string;
  pausedAt?: string;
  pausedUntil?: string;
  bundleId?: string;
}

/** A subscribable plan derived from pricing content. */
interface SubscribablePlan {
  tierKey: string;
  name: string;
  price: string;
  period: string;
  priceId: string;
}

interface BundleInfo {
  label: string;
  note: string;
  id: string;
  prices: { yearly: { price: string; period: string; priceId?: string } };
}

interface Props {
  locale: string;
  /** Strings this section reads; AccountView passes its own map. */
  labels: Labels;
  subscription: Subscription | null;
  subscribable: SubscribablePlan[];
  /** The Plus bundle data (C3.2), undefined when unavailable. */
  plusBundle?: BundleInfo;
  bundleYearly?: { price: string; period: string; priceId?: string };
  bundleCheckoutAvailable: boolean;
  useMidtrans: boolean;
  subscribing: string | null;
  subscribeError: boolean;
  refreshState: 'idle' | 'checking' | 'pending';
  onSubscribe: (priceId: string, tierKey: string, bundle?: string) => void;
  resuming: boolean;
  resumeError: string | null;
  /** True after a successful resume; drives the status announcement. */
  resumeDone: boolean;
  onResume: () => void;
  pausing: boolean;
  pauseError: string | null;
  /** True after a successful pause; drives the status announcement. */
  pauseDone: boolean;
  onPause: (months: number) => void;
}

export default function AccountSubscription({
  locale, labels, subscription, subscribable, plusBundle, bundleYearly,
  bundleCheckoutAvailable, useMidtrans, subscribing, subscribeError,
  refreshState, onSubscribe, resuming, resumeError, resumeDone, onResume,
  pausing, pauseError, pauseDone, onPause,
}: Props) {
  const [confirmingResume, setConfirmingResume] = useState(false);
  // Focus management for the inline confirm: opening it replaces the focused
  // trigger, so without this focus drops to <body> (WCAG 2.4.3, audit
  // 2026-12-25). Confirm takes focus on open, Cancel returns it to the
  // trigger, and success lands on the section heading beside the status line.
  const resumeTriggerRef = useRef<HTMLButtonElement | null>(null);
  const resumeConfirmRef = useRef<HTMLButtonElement | null>(null);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const returnFocusRef = useRef(false);
  useEffect(() => {
    if (confirmingResume) resumeConfirmRef.current?.focus();
    else if (returnFocusRef.current) { returnFocusRef.current = false; resumeTriggerRef.current?.focus(); }
  }, [confirmingResume]);
  useEffect(() => {
    if (resumeDone) { setConfirmingResume(false); headingRef.current?.focus(); }
  }, [resumeDone]);
  // Pause confirm mirrors resume: segmented 1/2/3-month picker (roving
  // tabindex, arrows/Home/End as the pricing region switcher), confirm
  // takes focus on open, Esc/Cancel return it, success announces and
  // lands on the heading. Auto-resume date previewed from the selection.
  const [confirmingPause, setConfirmingPause] = useState(false);
  const [pauseMonths, setPauseMonths] = useState(1);
  const pauseTriggerRef = useRef<HTMLButtonElement | null>(null);
  const pauseConfirmRef = useRef<HTMLButtonElement | null>(null);
  const pauseReturnFocusRef = useRef(false);
  const pauseOptionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  useEffect(() => {
    if (confirmingPause) pauseConfirmRef.current?.focus();
    else if (pauseReturnFocusRef.current) { pauseReturnFocusRef.current = false; pauseTriggerRef.current?.focus(); }
  }, [confirmingPause]);
  useEffect(() => {
    if (pauseDone) { setConfirmingPause(false); headingRef.current?.focus(); }
  }, [pauseDone]);
  const pauseUntilPreview = (() => {
    const d = new Date();
    d.setMonth(d.getMonth() + pauseMonths);
    return fmtDate(d.toISOString(), locale);
  })();
  const displayStatus = subscription ? displaySubscriptionStatus(subscription) : null;
  return (
    <>
      {subscription ? (
        <section
          className="rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm"
          aria-label={t(labels, 'account.subscription')}
        >
          <h2 ref={headingRef} tabIndex={-1} className="text-lg font-semibold">{t(labels, 'account.subscription')}</h2>
          {resumeDone && (
            <p className="mt-2 text-sm text-success" role="status">{t(labels, 'account.resumeDone')}</p>
          )}
          {pauseDone && (
            <p className="mt-2 text-sm text-success" role="status">{t(labels, 'account.pauseDone')}</p>
          )}
          <dl className="mt-4 grid gap-3 text-sm sm:grid-cols-2">
            <div>
              <dt className="text-muted">{t(labels, 'account.tier')}</dt>
              <dd className="capitalize">{subscription.tierKey}</dd>
            </div>
            <div>
              <dt className="text-muted">{t(labels, 'account.status')}</dt>
              <dd className="capitalize">
                <span className={`inline-flex items-center rounded-full px-2.5 py-0.5 text-xs font-medium ${statusPillClass(displayStatus ?? undefined)}`}>
                  {statusLabel(labels, displayStatus ?? undefined)}
                </span>
              </dd>
            </div>
            <div>
              <dt className="text-muted">{t(labels, 'account.starts')}</dt>
              <dd>{fmtDate(subscription.startsAt, locale)}</dd>
            </div>
            <div>
              <dt className="text-muted">{t(labels, 'account.expires')}</dt>
              <dd className="flex items-center gap-2">
                <span>{fmtDate(subscription.expiresAt, locale)}</span>
                {renderRenewBadge(labels, displayStatus ?? undefined, subscription.expiresAt)}
              </dd>
            </div>
            {(displayStatus === 'grace_period' || displayStatus === 'canceled' || displayStatus === 'cancelled') && (
              <div>
                <dt className="text-muted">{t(labels, 'account.grace')}</dt>
                <dd>{fmtDate(subscription.graceUntil ?? subscription.expiresAt, locale)}</dd>
              </div>
            )}
          </dl>
          {renderStateHint(locale, labels, subscription, displayStatus)}
          {displayStatus === 'active' && (
            <div className="mt-4">
              {confirmingPause ? (
                <div
                  onKeyDown={(e) => {
                    if (e.key === 'Escape' && !pausing) {
                      e.preventDefault();
                      pauseReturnFocusRef.current = true;
                      setConfirmingPause(false);
                    }
                  }}
                >
                  <p className="text-sm text-muted">
                    {t(labels, 'account.pauseConfirm').replace('{date}', pauseUntilPreview)}
                  </p>
                  <div
                    role="group"
                    aria-label={t(labels, 'account.pauseDuration')}
                    className="mt-3 inline-flex rounded-md border border-ink/15 bg-surface p-1"
                  >
                    {[1, 2, 3].map((months, i) => (
                      <button
                        key={months}
                        type="button"
                        ref={(el) => { pauseOptionRefs.current[i] = el; }}
                        aria-pressed={pauseMonths === months}
                        tabIndex={pauseMonths === months ? 0 : -1}
                        onClick={() => { if (!pausing) setPauseMonths(months); }}
                        onKeyDown={(e) => {
                          if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(e.key)) return;
                          e.preventDefault();
                          const next = e.key === 'Home' ? 0
                            : e.key === 'End' ? 2
                            : (i + (e.key === 'ArrowRight' ? 1 : 2)) % 3;
                          setPauseMonths(next + 1);
                          pauseOptionRefs.current[next]?.focus();
                        }}
                        className={`inline-flex min-h-11 items-center rounded px-4 py-2.5 text-sm font-medium transition ${pauseMonths === months ? 'bg-accent text-on-primary' : 'text-ink hover:bg-ink/5'}`}
                      >
                        {t(labels, `account.pauseDuration${months}`)}
                      </button>
                    ))}
                  </div>
                  <div className="mt-3 flex flex-wrap gap-2">
                    <button
                      type="button"
                      ref={pauseConfirmRef}
                      onClick={() => { if (!pausing) onPause(pauseMonths); }}
                      aria-disabled={pausing}
                      className={`inline-flex min-h-11 items-center rounded-md bg-accent px-4 py-2.5 text-sm font-semibold text-on-primary transition hover:opacity-90 ${pausing ? 'opacity-60' : ''}`}
                    >
                      {pausing ? t(labels, 'account.pausing') : t(labels, 'account.pauseConfirmYes')}
                    </button>
                    <button
                      type="button"
                      onClick={() => { if (!pausing) { pauseReturnFocusRef.current = true; setConfirmingPause(false); } }}
                      aria-disabled={pausing}
                      className="inline-flex min-h-11 items-center rounded-md border border-ink/15 bg-surface px-4 py-2.5 text-sm font-medium text-ink disabled:opacity-50"
                    >
                      {t(labels, 'account.cancelAction')}
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  ref={pauseTriggerRef}
                  onClick={() => setConfirmingPause(true)}
                  disabled={pausing}
                  className="inline-flex min-h-11 items-center rounded-md border border-ink/15 bg-surface px-4 py-2.5 text-sm font-medium text-ink transition hover:bg-ink/5 disabled:opacity-60"
                >
                  {pausing ? t(labels, 'account.pausing') : t(labels, 'account.pauseNow')}
                </button>
              )}
              {pauseError && (
                <p className="mt-2 text-sm text-danger" role="alert">
                  {pauseError}{' '}
                  <a href={`/${locale}/contact`} className="text-link underline">
                    {t(labels, 'account.contactSupport')}
                  </a>
                </p>
              )}
            </div>
          )}
          {displayStatus === 'paused' && (
            <div className="mt-4">
              {subscription.pausedUntil && fmtDate(subscription.pausedUntil, locale) !== '—' && (
                <p className="text-sm text-muted">
                  {t(labels, 'account.pausedUntilHint').replace('{date}', fmtDate(subscription.pausedUntil, locale))}
                </p>
              )}
              {confirmingResume ? (
                <div
                  className="mt-3"
                  onKeyDown={(e) => {
                    if (e.key === 'Escape' && !resuming) {
                      e.preventDefault();
                      returnFocusRef.current = true;
                      setConfirmingResume(false);
                    }
                  }}
                >
                  <p className="text-sm text-muted">{t(labels, 'account.resumeConfirm')}</p>
                  <div className="mt-2 flex flex-wrap gap-2">
                    <button
                      type="button"
                      ref={resumeConfirmRef}
                      onClick={() => { if (!resuming) onResume(); }}
                      aria-disabled={resuming}
                      className={`inline-flex min-h-11 items-center rounded-md bg-accent px-4 py-2.5 text-sm font-semibold text-on-primary transition hover:opacity-90 ${resuming ? 'opacity-60' : ''}`}
                    >
                      {resuming ? t(labels, 'account.resuming') : t(labels, 'account.resumeConfirmYes')}
                    </button>
                    <button
                      type="button"
                      onClick={() => { if (!resuming) { returnFocusRef.current = true; setConfirmingResume(false); } }}
                      aria-disabled={resuming}
                      className="inline-flex min-h-11 items-center rounded-md border border-ink/15 bg-surface px-4 py-2.5 text-sm font-medium text-ink disabled:opacity-50"
                    >
                      {t(labels, 'account.cancelAction')}
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  ref={resumeTriggerRef}
                  onClick={() => setConfirmingResume(true)}
                  disabled={resuming}
                  className="mt-3 inline-flex min-h-11 items-center rounded-md bg-accent px-4 py-2.5 text-sm font-semibold text-on-primary transition hover:opacity-90 disabled:opacity-60"
                >
                  {resuming ? t(labels, 'account.resuming') : t(labels, 'account.resumeNow')}
                </button>
              )}
              {resumeError && (
                <p className="mt-2 text-sm text-danger" role="alert">
                  {resumeError}{' '}
                  <a href={`/${locale}/contact`} className="text-link underline">
                    {t(labels, 'account.contactSupport')}
                  </a>
                </p>
              )}
            </div>
          )}
          {/* In-app bundle upgrade (C3.2): existing Plus subscribers without
              the bundle get the Restaurant Starter add-on right here. The
              checkout carries bundle=restaurant_starter so the webhook
              mints the kds-widened quota block (Midtrans custom_field4 /
              Paddle custom_data.bundle). Hidden once bundleId is set. */}
          {displayStatus === 'active' && subscription.tierKey === 'plus' && !subscription.bundleId && plusBundle && bundleCheckoutAvailable && (
            <div className="mt-5 rounded-lg border border-accent/40 p-4" data-testid="account-bundle-upgrade">
              <div className="flex items-baseline justify-between gap-2">
                <p className="font-semibold">{plusBundle.label}</p>
                <p className="text-sm text-muted">
                  {bundleYearly?.price}
                  {bundleYearly?.period && <span> {bundleYearly.period}</span>}
                </p>
              </div>
              <p className="mt-1 text-sm text-muted">{plusBundle.note}</p>
              <p className="mt-2 text-sm text-muted">{t(labels, 'account.bundleUpgradeHint')}</p>
              <button
                type="button"
                onClick={() => void onSubscribe(bundleYearly?.priceId ?? '', 'plus', plusBundle.id)}
                disabled={subscribing !== null}
                className="mt-3 block w-full rounded-md bg-accent px-4 py-2.5 text-center text-sm font-semibold text-on-primary transition hover:opacity-90 disabled:opacity-60"
              >
                {subscribing === 'plus' ? '…' : t(labels, 'account.bundleUpgrade')}
              </button>
            </div>
          )}
        </section>
      ) : (
        <section className="rounded-xl border border-accent/40 bg-surface/40 p-6 shadow-sm" aria-label={t(labels, 'account.subscribe')}>
          <h2 className="text-lg font-semibold">{t(labels, 'account.subscribe')}</h2>
          <p className="mt-1 text-sm text-muted">{t(labels, 'account.noSubscription')}</p>
          {(useMidtrans ? Boolean(licenseApiUrl()) : isPaddleConfigured()) && subscribable.length > 0 ? (
            <div className="mt-4 grid gap-3 sm:grid-cols-2">
              {subscribable.map((plan) => (
                <div key={plan.tierKey} className="rounded-lg border border-ink/10 p-4">
                  <div className="flex items-baseline justify-between">
                    <span className="font-semibold">{plan.name}</span>
                    <span className="text-sm text-muted">
                      {plan.price}
                      {plan.period && <span> {plan.period}</span>}
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => void onSubscribe(plan.priceId, plan.tierKey)}
                    disabled={subscribing !== null}
                    className="mt-3 block w-full rounded-md bg-accent px-4 py-2.5 text-center text-sm font-semibold text-on-primary transition hover:opacity-90 disabled:opacity-60"
                  >
                    {subscribing === plan.tierKey ? '…' : t(labels, 'account.subscribe')}
                  </button>
                </div>
              ))}
            </div>
          ) : (
            <p className="mt-4 text-sm text-muted" role="status">
              {t(labels, 'account.checkoutUnavailable')}
            </p>
          )}
        </section>
      )}

      {/* Checkout feedback shared by the subscribe section AND the bundle
          upgrade card (a Plus subscriber's bundle purchase also polls /me). */}
      {subscribeError && (
        <p className="text-sm text-danger" role="alert">
          {t(labels, 'checkout.error')}
        </p>
      )}
      {refreshState === 'checking' && (
        <p className="text-sm text-muted" role="status">
          {t(labels, 'account.checkingSubscription')}
        </p>
      )}
      {refreshState === 'pending' && (
        <p className="text-sm text-muted" role="status">
          {t(labels, 'account.subscriptionPending')}
        </p>
      )}
    </>
  );
}


/**
 * State-specific guidance + CTA. Grace/cancelled-but-not-ended still has
 * access, so it says until when and offers renewal; expired offers
 * renewal; paused/revoked/past-due/unknown route to support rather than
 * a pricing checkout that cannot fix them; pending asks for a reload.
 * Active needs no hint (the renew badge carries the countdown).
 */
function renderStateHint(locale: string, labels: Labels, subscription: Subscription, displayStatus: string | null) {
  const pricing = (
    <a href={`/${locale}/pricing`} className="text-link underline">
      {t(labels, 'account.renewLink')}
    </a>
  );
  const support = (
    <a href={`/${locale}/contact`} className="text-link underline">
      {t(labels, 'account.contactSupport')}
    </a>
  );
  const wrap = (text: string, cta?: React.ReactNode) => (
    <p className="mt-4 text-sm text-muted">
      {text}
      {cta ? <> {cta}</> : null}
    </p>
  );
  switch (displayStatus) {
    case 'active':
      return null;
    case 'grace_period':
    case 'canceled':
    case 'cancelled': {
      const until = subscription.graceUntil ?? subscription.expiresAt;
      const formatted = fmtDate(until, locale);
      return wrap(
        formatted === '—'
          ? t(labels, 'account.graceHintNoDate')
          : t(labels, 'account.graceHint').replace('{date}', formatted),
        pricing,
      );
    }
    case 'expired':
      return wrap(t(labels, 'account.renewHint'), pricing);
    case 'paused':
      return wrap(t(labels, 'account.pausedHint'), support);
    case 'revoked':
    case 'suspended':
      return wrap(t(labels, 'account.revokedHint'), support);
    case 'past_due':
      return wrap(t(labels, 'account.pastDueHint'), support);
    case 'pending':
      return wrap(t(labels, 'account.subscriptionPending'));
    default:
      return wrap(t(labels, 'account.unknownStatusHint'), support);
  }
}

/** Renewal countdown pill for an active subscription, color-coded by urgency. */
function renderRenewBadge(labels: Labels, status: string | undefined, expiresAt: string | undefined) {
  if (status !== 'active' || !expiresAt) return null;
  const d = daysUntil(expiresAt);
  // A negative/past countdown is meaningless ("Renews in -3 days") — the
  // server can report status=active while the expiry has already lapsed
  // (clock skew, grace-period data). Hide the badge rather than show a
  // nonsensical countdown.
  if (d === null || d < 0) return null;
  const cls = d < 7 ? 'bg-danger/15 text-danger' : d < 30 ? 'bg-warning/15 text-warning' : 'bg-ink/10 text-muted';
  return <span className={`inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium ${cls}`}>{renewsLabel(labels, d)}</span>;
}