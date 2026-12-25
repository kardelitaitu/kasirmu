import { useEffect, useRef, useState } from 'react';
import { t, type Labels } from '../i18n/labels';
import type { CheckoutTier } from '../content/pricing/types';
import { isPaddleConfigured, isPlaceholderPriceId } from '../lib/checkout-config';
import { hasSession, getSessionEmail } from '../lib/session';
import type { SnapOutcome } from './midtrans';
import { getExplicitRegion, REGION_CHANGE_EVENT } from '../lib/region';
import { getStoredAbAssignment, recordPricingEvent } from '../lib/ab-test';

/**
 * Pricing-page checkout button (website-plan.md §7). Payment is
 * register-first: without a session the button redirects to the login
 * page (which self-signs a new account on first OTP verify) instead of
 * opening checkout, so the webhook always finds a tenant. With a session
 * it opens the checkout overlay for the buyer's market (ADR #39 D1):
 * id-locale pages open the Midtrans Snap overlay (fixed Rp, QRIS/VA/
 * e-wallet); every other locale opens Paddle (USD cards).
 *
 * When the Paddle route is unconfigured (PADDLE_CLIENT_TOKEN unset /
 * placeholder price id) the unavailable state renders UPFRONT — disabled
 * CTA, note, contact link — before any sign-in (owner decision
 * 2026-12-25): a buyer must not register first only to discover checkout
 * cannot open. The Midtrans route bills by tier+period and is unaffected
 * by Paddle placeholders.
 *
 * ## Register-first custom_data contract (ADR #23 Deviation 2)
 *
 * The Paddle checkout embeds `custom_data` so the webhook
 * (`paddle_webhook.go`) can attach the subscription to the correct tenant
 * without a Paddle API key:
 *
 * - `custom_data.email` — the buyer's account email (lowercased/trimmed by
 *   the webhook's `resolvePaddleEmail`). **Required.** The webhook upserts
 *   the tenant by this value; without it, the webhook falls back to the
 *   Paddle API fetch (requires `PADDLE_API_KEY`).
 * - `custom_data.bundle` — optional C3.2 vertical bundle id
 *   (e.g. `"restaurant_starter"`). Cross-checked against the price map's
 *   bundle segment; never trusted alone — a bundle claim on a plain price
 *   is rejected.
 * - `custom_data.phone` — may be present when the Paddle checkout collects
 *   it; backfilled onto the tenant when non-empty.
 *
 * The signup vertical is **not** carried on Paddle purchases — trial
 * segmentation is a desktop-activation concern (`trial_vertical` in
 * `activate.go`), the same decision ADR #39 made for Midtrans.
 *
 * For Midtrans (id-locale), the equivalent contract is carried on
 * `custom_field1`–`custom_field4` in the Snap request (see `midtrans.ts`).
 */
interface Props {
  /** Billing-resolved tier (price id for the selected period — see PricingGrid). */
  tier: CheckoutTier;
  locale: string;
  /** Visual weight: the highlighted plan is solid, other plans outline. */
  variant?: 'primary' | 'outline';
  /** Contact link shown with the upfront Paddle-unavailable state. */
  contactHref?: string;
  /** Strings this button reads; see `CHECKOUT_LABELS`. */
  labels: Labels;
}

/** Keys this button reads — its owner shares them with the pricing island. */
export const CHECKOUT_LABELS = [
  'checkout.error',
  'checkout.paymentPending',
  'checkout.paymentError',
  'account.subscriptionPending',
  'account.checkingSubscription',
  'nav.account',
  'login.loading',
  'checkout.signInToSubscribe',
  'checkout.unavailable',
  'support.emailLabel',
] as const;

export default function CheckoutButton({ tier, locale, labels, variant = 'primary', contactHref }: Props) {
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(false);
  // Midtrans Snap landing: success/pending must not end in silence (the
  // buyer paid or holds a VA number); error alerts; a plain close claims
  // nothing — closing the overlay does not cancel a charge.
  const [snapOutcome, setSnapOutcome] = useState<SnapOutcome | null>(null);
  // SSR-safe session state: hasSession() is async (cookie-first through
  // session.ts / the Worker's /__oz/session), so it cannot run during the
  // Astro server render. `signedIn` starts false — matching the SSR "Sign in"
  // label, so hydration has no mismatch — then resolves in an effect. A
  // synchronous sessionStorage read here would misreport a cookie-only
  // session (new tab, sessionStorage cleared) as signed out.
  const [signedIn, setSignedIn] = useState(false);
  useEffect(() => {
    let alive = true;
    void hasSession().then((v) => {
      if (alive) setSignedIn(v);
    });
    return () => {
      alive = false;
    };
  }, []);
  const priceId = tier.priceId;
  // Region-based payment routing: Indonesia region uses Midtrans Snap
  // (fixed IDR, QRIS/VA/e-wallet — ADR #39 D1). Paddle stays for global.
  // When region is unset, fall back to locale (id → Midtrans).
  const [useMidtrans, setUseMidtrans] = useState(() => {
    const r = getExplicitRegion();
    return r === 'id' || (!r && locale === 'id');
  });
  useEffect(() => {
    const check = () => {
      const r = getExplicitRegion();
      setUseMidtrans(r === 'id' || (!r && locale === 'id'));
    };
    window.addEventListener('storage', check);
    window.addEventListener(REGION_CHANGE_EVENT, check);
    return () => {
      window.removeEventListener('storage', check);
      window.removeEventListener(REGION_CHANGE_EVENT, check);
    };
  }, [locale]);

  // Round-trip back to this page after login; tier hints the next step.
  const loginHref = `/${locale}/login?next=/${locale}/pricing&tier=${encodeURIComponent(tier.tierKey)}`;

  // Set synchronously on first click: the session re-check below is async,
  // so without this a double-tap on a slow phone opened checkout twice.
  const busyRef = useRef(false);
  const handleClick = async () => {
    if (busyRef.current) return;
    busyRef.current = true;
    // Local-only outcome log (lib/ab-test privacy contract): the click is
    // the outcome, recorded before the sign-in redirect / provider open.
    // Variant is labelled only on the global (Paddle) route — Midtrans
    // has no variant amount path, so claiming one would corrupt the read.
    recordPricingEvent({
      type: 'checkout_click',
      tier: tier.tierKey,
      provider: useMidtrans ? 'midtrans' : 'paddle',
      variant: useMidtrans ? null : tier.abVariant === 'pro_price' ? 'pro_price' : getStoredAbAssignment(),
      period: tier.period,
      bundle: tier.bundle,
    });
    setLoading(true);
    setError(false);
    setSnapOutcome(null);
    // Re-check at click time (cookie-first, async) instead of trusting the
    // rendered state, which another tab may have invalidated since mount.
    if (!(await hasSession())) {
      // register-first: payment requires an account (website-plan.md §5)
      window.location.href = loginHref;
      return;
    }
    try {
      if (useMidtrans) {
        // The snap token request is session-authed; the license server
        // reads the buyer email from the tenant record itself. The bundle
        // (C3.2) rides custom_field4 so the webhook mints the widened block.
        // C4.1: A/B variant is not carried to Midtrans (id-locale only bills
        // through IDR fixed prices, no Paddle variant). Analytics tracking
        // happens client-side via window.__ab_variant.
        if (tier.abVariant) window.__ab_variant = tier.abVariant;
        const { openMidtransCheckout } = await import('./midtrans');
        await openMidtransCheckout(
          tier.tierKey,
          tier.period,
          (_completed, outcome) => {
            setSnapOutcome(outcome);
            if (outcome === 'error') setError(true);
          },
          tier.bundle,
        );
        busyRef.current = false;
        setLoading(false);
        return;
      }
      // Paddle path: the checkout can only open with a real price id and a
      // configured token. The unavailable state already rendered upfront
      // (paddleUnavailable below), so this is a defensive guard only.
      if (!priceId || isPlaceholderPriceId(priceId) || !isPaddleConfigured()) {
        busyRef.current = false;
        setLoading(false);
        return;
      }
      const email = await getSessionEmail();
      if (!email) {
        // Session token present but no email resolvable — back to login.
        window.location.href = loginHref;
        return;
      }
      // C4.1: Track A/B variant for analytics attribution.
      if (tier.abVariant) window.__ab_variant = tier.abVariant;
      const { openPaddleCheckout } = await import('./paddle');
      await openPaddleCheckout(priceId!, email, undefined, tier.bundle);
      busyRef.current = false;
      setLoading(false);
    } catch {
      setError(true);
      busyRef.current = false;
      setLoading(false);
    }
  };

  // Upfront unavailable (2026-12-25): Paddle route + missing/placeholder
  // price id or unconfigured token renders disabled with a note and contact
  // link immediately — no sign-in CTA hiding a dead checkout. Midtrans
  // route never lands here; it bills fixed Rp by tier+period.
  const paddleUnavailable =
    !useMidtrans && (!priceId || isPlaceholderPriceId(priceId) || !isPaddleConfigured());

  if (paddleUnavailable) {
    return (
      <div
        className="space-y-2"
        data-checkout-tier={tier.tierKey}
        data-price-id={priceId}
        data-bundle={tier.bundle}
      >
        <button
          type="button"
          disabled
          aria-label={`${tier.cta} — ${tier.name}`}
          className="flex h-11 w-full cursor-not-allowed items-center justify-center rounded-md border border-ink/15 px-4 text-center text-sm font-semibold text-muted whitespace-nowrap opacity-60"
        >
          {tier.cta}
        </button>
        <p className="text-xs text-muted">{t(labels, 'checkout.unavailable')}</p>
        {contactHref && (
          <a href={contactHref} className="inline-flex min-h-11 items-center text-sm font-semibold text-link hover:underline">
            {t(labels, 'support.emailLabel')}
          </a>
        )}
      </div>
    );
  }

  // WCAG 2.5.3 (label in name): the accessible name must contain the
  // visible text, which changes with session/loading state — deriving
  // both from one value keeps voice control able to target the button
  // by what it says in every state.
  const visibleLabel = loading
    ? t(labels, 'login.loading')
    : signedIn
      ? tier.cta
      : t(labels, 'checkout.signInToSubscribe');
  return (
    <div
      className="space-y-2"
      data-checkout-tier={tier.tierKey}
      data-price-id={priceId}
      data-bundle={tier.bundle}
    >
      <button
        type="button"
        aria-label={`${visibleLabel} — ${tier.name}`}
        onClick={() => void handleClick()}
        disabled={loading}
        aria-busy={loading}
        className={
          variant === 'primary'
            ? 'flex h-11 w-full items-center justify-center rounded-md bg-accent px-4 text-center text-sm font-semibold text-on-primary whitespace-nowrap transition hover:opacity-90 disabled:opacity-60'
            : 'flex h-11 w-full items-center justify-center rounded-md border border-ink/15 px-4 text-center text-sm font-semibold text-ink whitespace-nowrap transition hover:border-ink/30 disabled:opacity-60'
        }
      >
        {visibleLabel}
      </button>
      {error && (
        <p className="text-xs text-link" role="alert">
          {t(labels, 'checkout.paymentError')}
        </p>
      )}
      {(snapOutcome === 'success' || snapOutcome === 'pending') && (
        <p className="text-xs text-muted" role="status">
          {t(labels, snapOutcome === 'success' ? 'account.subscriptionPending' : 'checkout.paymentPending')}{' '}
          <a href={`/${locale}/account`} className="inline-flex min-h-11 items-center font-semibold text-link hover:underline">
            {t(labels, 'nav.account')}
          </a>
        </p>
      )}
    </div>
  );
}
