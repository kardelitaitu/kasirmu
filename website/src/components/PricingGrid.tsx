import { useEffect, useRef, useState } from 'react';
import type { BillingPeriod, CheckoutTier, PricingTier, TierPrice } from '../content/pricing/types';
import { t, type Labels } from '../i18n/labels';
import { getExplicitRegion, setRegion, REGION_CHANGE_EVENT, type Region } from '../lib/region';
import { recordPricingEvent, resolveAbAssignment, type AbAssignment } from '../lib/ab-test';
import CheckoutButton, { CHECKOUT_LABELS } from './CheckoutButton';

/**
 * Strings this island reads. `pricing.astro` turns the list into the `labels`
 * prop with `labelMap`, so the browser gets these strings in the document
 * instead of both locale dictionaries in the JS bundle;
 * `src/__tests__/island-label-coverage.test.ts` keeps the list honest.
 */
export const PRICING_LABELS = [
  'pricingPage.billing.billedYearly',
  'pricingPage.billing.label',
  'pricingPage.billing.monthly',
  'pricingPage.billing.yearly',
  'pricingPage.billing.yearlyNote',
  'pricingPage.mostPopular',
  'pricingPage.included',
  'signup.region',
  'signup.regionIndonesia',
  'signup.regionGlobal',
  'signup.regionExplainerIndonesia',
  'signup.regionExplainerGlobal',
  'pricingPage.notIncluded',
  ...CHECKOUT_LABELS,
] as const;

/**
 * Pricing grid (pricing.astro). Renders the five tiers from
 * subscription-tiers.md (Free · Plus · Pro ⭐ · Premium · Enterprise) with a
 * monthly/yearly toggle.
 *
 * Annual is the DEFAULT selection (§2): yearly = 2 months free (pay 10
 * months, get 12), marketed as "2 months free" / "2 bulan gratis" — never as
 * a percentage discount — and users actively switch to monthly.
 *
 * Checkout is register-first (website-plan.md §5): paid cards go through
 * CheckoutButton (redirects to /login until a session exists); the Free
 * (free-forever) card links to the download page; Enterprise links to
 * contact. Exception (owner decision 2026-12-25): when the Paddle route
 * cannot open (placeholder price id / unconfigured token), CheckoutButton
 * renders the unavailable state upfront instead of the sign-in CTA.
 *
 * Display follows the region that will be CHARGED (owner decision
 * 2026-12-25): the effective region is the explicit stored region, else
 * the locale default (id → id/Midtrans IDR, en → global/Paddle USD).
 * When it differs from the page locale, money (prices, bundle prices,
 * currency, price ids) merges in from `tiersAlt` by tierKey while card
 * copy, features, CTA and period suffix stay in the page locale — an EN
 * page for an id-region buyer shows Rp, never USD it will not charge.
 *
 * First paint already shows the charged money: each price dual-renders
 * locale + alt-region text (<=5 extra spans) and CSS keyed on
 * `html[data-region]` — set pre-paint by SiteHead's inline script from
 * validated `oz_region`, else the locale default — selects which span is
 * visible. SSR/no-JS therefore shows locale money, a stored-region
 * visitor never sees the other currency flash before hydration, and
 * hydration renders the identical dual DOM (no mismatch). The hidden
 * span is `display:none`, so it stays out of the accessibility tree and
 * find-in-page. This island keeps `data-region` synced with the
 * effective region so cross-tab storage changes re-select too.
 *
 * Tiers carrying bundle data (Plus / Restaurant Starter) render an
 * accessible toggle swapping price + checkout to the bundle;
 * `?bundle=restaurant_starter` preselects it.
 */
/** Money fields from the alt-region price; period suffix stays locale copy. */
function mergePrice(localePrice: TierPrice, altPrice: TierPrice): TierPrice {
  return {
    ...localePrice,
    // 'Custom'/'Kustom' carries no digit and stays in the page locale.
    price: /\d/.test(altPrice.price) ? altPrice.price : localePrice.price,
    priceId: altPrice.priceId,
    productId: altPrice.productId,
    variantPrice: altPrice.variantPrice,
    variantPriceId: altPrice.variantPriceId,
  };
}

/** Locale tier with alt-region money merged in (copy/features untouched). */
function mergeTierMoney(tier: PricingTier, alt: PricingTier): PricingTier {
  return {
    ...tier,
    currency: alt.currency,
    prices: {
      monthly: mergePrice(tier.prices.monthly, alt.prices.monthly),
      yearly: mergePrice(tier.prices.yearly, alt.prices.yearly),
    },
    bundle:
      tier.bundle && alt.bundle
        ? {
            ...tier.bundle,
            prices: {
              monthly: mergePrice(tier.bundle.prices.monthly, alt.bundle.prices.monthly),
              yearly: mergePrice(tier.bundle.prices.yearly, alt.bundle.prices.yearly),
            },
          }
        : tier.bundle,
  };
}

interface Props {
  tiers: PricingTier[];
  /** Other locale's tiers; money source when region != locale currency. */
  tiersAlt?: PricingTier[];
  locale: string;
  downloadHref: string;
  contactHref: string;
  /** Strings this island reads; see `PRICING_LABELS`. */
  labels: Labels;
}

export default function PricingGrid({ tiers, tiersAlt, locale, labels, downloadHref, contactHref }: Props) {
  const [billing, setBilling] = useState<BillingPeriod>('yearly');
  // Effective charged region: explicit stored region wins, else the locale
  // default — the same routing CheckoutButton applies to the provider.
  const localeRegion: Region = locale === 'id' ? 'id' : 'global';
  const [effectiveRegion, setEffectiveRegion] = useState<Region>(
    () => getExplicitRegion() ?? localeRegion,
  );
  useEffect(() => {
    const check = () => setEffectiveRegion(getExplicitRegion() ?? localeRegion);
    check();
    window.addEventListener('storage', check);
    window.addEventListener(REGION_CHANGE_EVENT, check);
    return () => {
      window.removeEventListener('storage', check);
      window.removeEventListener(REGION_CHANGE_EVENT, check);
    };
  }, [localeRegion]);
  // Keep the pre-paint CSS selector in step with the charged region
  // (SiteHead sets it before first paint; this covers storage changes).
  useEffect(() => {
    document.documentElement.dataset.region = effectiveRegion;
  }, [effectiveRegion]);
  const altRegion: Region = localeRegion === 'id' ? 'global' : 'id';
  // Locale tier paired with its alt-money merge; the loop picks the
  // effective one for checkout and dual-renders both monies for display.
  const tierPairs = tiers.map((tier) => {
    const alt = tiersAlt?.find((a) => a.tierKey === tier.tierKey);
    return { localeTier: tier, mergedTier: alt ? mergeTierMoney(tier, alt) : tier };
  });
  // Bundle toggle selection by bundle id (Plus → restaurant_starter).
  const [selectedBundles, setSelectedBundles] = useState<Record<string, boolean>>({});
  // SR announcement for price swaps (billing/bundle): prices change far
  // from the toggle, silently without a live region. Empty on mount.
  const [priceAnnouncement, setPriceAnnouncement] = useState('');
  // Back-button restore: a signed-out click sets CheckoutButton busy and
  // navigates to /login; bfcache then restores the frozen page with the
  // button still disabled/loading. Remount checkout buttons on a
  // persisted pageshow so the restored page is usable (grid state —
  // billing period, bundle — is kept; only button busy state resets).
  const [restoreEpoch, setRestoreEpoch] = useState(0);
  useEffect(() => {
    const onPageShow = (e: PageTransitionEvent) => {
      if (e.persisted) setRestoreEpoch((n) => n + 1);
    };
    window.addEventListener('pageshow', onPageShow);
    return () => window.removeEventListener('pageshow', onPageShow);
  }, []);
  const trackRef = useRef<HTMLDivElement>(null);
  const monthlyBtnRef = useRef<HTMLButtonElement>(null);
  const yearlyBtnRef = useRef<HTMLButtonElement>(null);
  // C4.1: A/B test — ?ab=pro_price activates the $7.99 variant for Pro
  // monthly; ?ab=control is the explicit control. The first explicit
  // value persists (lib/ab-test) so a returning visitor keeps their
  // bucket; a later explicit param overrides. Display/charge still only
  // on the effective global region (see abActive below).
  // ?bundle=<id> preselects a tier's bundle toggle (deep link).
  const [abVariant, setAbVariant] = useState<AbAssignment | null>(null);
  const viewRecordedRef = useRef(false);
  useEffect(() => {
    const assignment = resolveAbAssignment(window.location.search);
    setAbVariant(assignment);
    const params = new URLSearchParams(window.location.search);
    const bundle = params.get('bundle');
    if (bundle) setSelectedBundles((prev) => ({ ...prev, [bundle]: true }));
    // Local-only outcome log (lib/ab-test privacy contract): one
    // pricing_view per mount, variant labelled only where it can show.
    if (!viewRecordedRef.current) {
      viewRecordedRef.current = true;
      recordPricingEvent({
        type: 'pricing_view',
        variant: effectiveRegion === 'global' ? assignment : null,
        region: effectiveRegion,
        locale,
      });
    }
    // Mount-only: effectiveRegion/locale are the initial charged region.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Measure pill position based on active button
  const [pillStyle, setPillStyle] = useState<{ left: string; width: string }>({ left: 'calc(50% - 3px)', width: 'calc(50% + 3px)' }) // = measured yearly-default geometry; SSR guess differed by 9px and shifted on hydration (CLS 0.0097 at 390px);

  useEffect(() => {
    const track = trackRef.current;
    const btn = billing === 'monthly' ? monthlyBtnRef.current : yearlyBtnRef.current;
    if (!track || !btn) return;

    const trackRect = track.getBoundingClientRect();
    const btnRect = btn.getBoundingClientRect();
    setPillStyle({
      left: `${btnRect.left - trackRect.left - 3}px`,
      width: `${btnRect.width + 6}px`,
    });
  }, [billing]);

  const buttonDefs = [
    { key: 'monthly' as BillingPeriod, label: t(labels, 'pricingPage.billing.monthly'), ref: monthlyBtnRef },
    { key: 'yearly' as BillingPeriod, label: t(labels, 'pricingPage.billing.yearly'), note: t(labels, 'pricingPage.billing.yearlyNote'), ref: yearlyBtnRef },
  ];

  const regionBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const regionDefs: Array<{ key: Region; label: string }> = [
    { key: 'id', label: t(labels, 'signup.regionIndonesia') },
    { key: 'global', label: t(labels, 'signup.regionGlobal') },
  ];
  const chooseRegion = (region: Region, focusIndex?: number) => {
    setRegion(region);
    setEffectiveRegion(region);
    // Explainer below is aria-live; no separate status announcement.
    if (focusIndex !== undefined) regionBtnRefs.current[focusIndex]?.focus();
  };

  return (
    <>
      <div className="mt-12 flex flex-col items-center gap-2">
        <div
          role="group"
          aria-label={t(labels, 'signup.region')}
          className="flex w-full max-w-md items-center rounded-lg bg-ghost-bg p-[3px] text-sm"
        >
          {regionDefs.map((def, i) => (
            <button
              key={def.key}
              type="button"
              ref={(el) => { regionBtnRefs.current[i] = el; }}
              onClick={() => chooseRegion(def.key)}
              // Roving tabindex: the group is one tab stop (the selected
              // region); arrows/Home/End move selection and focus together.
              tabIndex={effectiveRegion === def.key ? 0 : -1}
              onKeyDown={(e) => {
                if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(e.key)) return;
                e.preventDefault();
                const next = e.key === 'Home' ? 0
                  : e.key === 'End' ? regionDefs.length - 1
                  : (i + (e.key === 'ArrowRight' ? 1 : regionDefs.length - 1)) % regionDefs.length;
                chooseRegion(regionDefs[next].key, next);
              }}
              aria-pressed={effectiveRegion === def.key}
              className={[
                'flex min-h-11 flex-1 items-center justify-center rounded-lg px-4 py-2 font-semibold transition-colors duration-200',
                effectiveRegion === def.key ? 'bg-primary text-on-primary' : 'text-muted hover:text-ink',
              ].join(' ')}
            >
              {def.label}
            </button>
          ))}
        </div>
        <p aria-live="polite" className="min-h-5 text-center text-sm text-muted">
          {t(labels, effectiveRegion === 'id' ? 'signup.regionExplainerIndonesia' : 'signup.regionExplainerGlobal')}
        </p>
      </div>
      <div className="mt-6 flex justify-center">
        <div
          role="group"
          aria-label={t(labels, 'pricingPage.billing.label')}
          ref={trackRef}
          className="billing-toggle relative flex w-full max-w-md items-center rounded-lg bg-ghost-bg p-[3px] text-sm"
        >
          {/* Sliding pill indicator — design-language.md: ms-indicator */}
          <div
            className="absolute top-[3px] bottom-[3px] rounded-lg bg-primary transition-all duration-[280ms] ease-[cubic-bezier(0.33,1,0.68,1)]"
            style={pillStyle}
            aria-hidden="true"
          />
          {buttonDefs.map((btn) => (
            <button
              key={btn.key}
              type="button"
              ref={btn.ref}
              onClick={() => {
                setBilling(btn.key);
                setPriceAnnouncement(`${t(labels, 'pricingPage.billing.label')}: ${btn.label}`);
              }}
              aria-pressed={billing === btn.key}
              className={[
                'relative z-10 flex min-h-11 flex-1 items-center justify-center rounded-lg px-4 py-2 font-semibold transition-colors duration-200 text-center whitespace-nowrap',
                billing === btn.key ? 'text-on-primary' : 'text-muted hover:text-ink',
              ].join(' ')}
            >
              {btn.label}
              {'note' in btn && btn.note && (
                <span
                  className={[
                    'ml-1.5 rounded-full px-1.5 py-0.5 text-xs font-semibold whitespace-nowrap',
                    billing === 'yearly' ? 'bg-black/20 text-on-primary' : 'bg-accent/15 text-link',
                  ].join(' ')}
                >
                  {btn.note}
                </span>
              )}
            </button>
          ))}
        </div>
      </div>

      <p role="status" className="sr-only">{priceAnnouncement}</p>
      <div className="mt-12 grid grid-cols-1 gap-5 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-5 items-stretch">
        {tierPairs.map(({ localeTier, mergedTier }) => {
          const tier = effectiveRegion !== localeRegion ? mergedTier : localeTier;
          const isFree = tier.tierKey === 'free';
          const isEnterprise = tier.tierKey === 'enterprise';
          const bundleSelected = Boolean(tier.bundle && selectedBundles[tier.bundle.id]);
          let price =
            bundleSelected && tier.bundle ? tier.bundle.prices[billing] : tier.prices[billing];
          // C4.1: A/B test override — when ?ab=pro_price is set and this tier
          // has a variantPriceId, swap the price + priceId for the variant.
          // Suppressed unless the effective region is global: the id region
          // charges via Midtrans, which has no variant amount path, so
          // displaying the variant would misprice (shown $7.99/Rp 79.000,
          // charged Rp 99.000) — including EN pages with region id.
          let abActive = false;
          if (effectiveRegion === 'global' && abVariant === 'pro_price' && price.variantPriceId && billing === 'monthly') {
            price = { ...price, priceId: price.variantPriceId, price: price.variantPrice ?? price.price };
            abActive = true;
          }
          // Dual-rendered display money (see header comment): same
          // bundle/billing selection on both tiers; the A/B variant
          // belongs to whichever span carries global money.
          const selectMoney = (t: PricingTier) =>
            bundleSelected && t.bundle ? t.bundle.prices[billing].price : t.prices[billing].price;
          let localeMoney = selectMoney(localeTier);
          let altMoney = selectMoney(mergedTier);
          if (abActive) {
            if (localeRegion === 'global') localeMoney = price.price;
            else altMoney = price.price;
          }
          const checkoutTier: CheckoutTier = {
            tierKey: tier.tierKey,
            name: tier.name,
            cta: tier.cta,
            period: billing,
            priceId: price.priceId,
            bundle: bundleSelected && tier.bundle ? tier.bundle.id : undefined,
            abVariant: abActive && abVariant ? abVariant : undefined,
          };
          return (
            <article
              key={tier.id}
              id={tier.id}
              aria-labelledby={`${tier.id}-name`}
              className={[
                'relative flex scroll-mt-24 flex-col rounded-2xl p-6 h-full transition-all duration-200 ease-[cubic-bezier(0.2,0,0,1)] hover:shadow-lg',
                tier.highlight
                  ? 'border-2 border-primary bg-surface shadow-md scale-[1.02] z-10'
                  : 'border border-ink/10 bg-surface/50 hover:border-ink/20',
              ].join(' ')}
            >
              {tier.highlight && (
                <span className="absolute -top-3 left-1/2 -translate-x-1/2 z-10 inline-flex items-center rounded-full bg-primary px-3 py-0.5 text-[11px] font-bold text-on-primary shadow-sm uppercase tracking-wider">
                  {t(labels, 'pricingPage.mostPopular')}
                </span>
              )}
              {/* Row 1: Title.
                  h2, not h3: the page's only other heading levels are the h1
                  ("Pricing") and the plan names, so h3 skipped a level after
                  the h1 (WCAG 1.3.1 / HIG heading order, and the outline a
                  crawler reconstructs). Each plan IS a top-level section of a
                  pricing page, which is exactly what h2 means. */}
              <h2 id={`${tier.id}-name`} className="text-lg font-semibold">{tier.name}</h2>
              {/* Row 2: Price */}
              <div className="mt-4 min-h-[58px] xl:min-h-[76px] flex flex-col justify-start">
                {/* The price string comes from the tier data, which is already
                    locale-specific ('Custom' / 'Kustom') — the old
                    `isEnterprise ? 'Custom' : price.price` override hard-coded
                    English onto the Indonesian page and contradicted the
                    comparison table below it, which reads the same data.
                    Enterprise declares an empty period, so the period span
                    renders for every other tier without a special case. */}
                <p className="flex flex-wrap items-baseline gap-x-1.5 text-2xl font-bold tabular-nums tracking-tight">
                  {altMoney !== localeMoney ? (
                    <>
                      <span
                        data-money={localeRegion}
                        className={
                          localeRegion === 'id'
                            ? 'whitespace-nowrap [[data-region=global]_&]:hidden'
                            : 'whitespace-nowrap [[data-region=id]_&]:hidden'
                        }
                      >
                        {localeMoney}
                      </span>
                      <span
                        data-money={altRegion}
                        className={
                          localeRegion === 'id'
                            ? 'hidden whitespace-nowrap [[data-region=global]_&]:inline'
                            : 'hidden whitespace-nowrap [[data-region=id]_&]:inline'
                        }
                      >
                        {altMoney}
                      </span>
                    </>
                  ) : (
                    <span className="whitespace-nowrap">{localeMoney}</span>
                  )}
                  {price.period && <span className="whitespace-nowrap text-xs font-normal text-muted">{price.period}</span>}
                </p>
                {billing === 'yearly' && !isFree && !isEnterprise ? (
                  <p className="mt-1 text-xs text-muted leading-tight">{t(labels, 'pricingPage.billing.billedYearly')}</p>
                ) : (
                  <span className="mt-1 block h-4" aria-hidden="true" />
                )}
              </div>
              {/* Row 3: Description */}
              <div className="mt-4 min-h-[64px] flex items-start">
                <p className="text-sm text-muted leading-relaxed">{tier.description}</p>
              </div>
              {/* Row 3.5: Vertical-bundle toggle (Plus → Restaurant Starter).
                  Swaps price + checkout to the bundle for both periods and
                  both providers; ?bundle=<id> preselects it. */}
              {tier.bundle && (
                <button
                  type="button"
                  aria-pressed={bundleSelected}
                  onClick={() => {
                    recordPricingEvent({
                      type: 'bundle_toggle',
                      bundle: tier.bundle!.id,
                      selected: !selectedBundles[tier.bundle!.id],
                      variant: effectiveRegion === 'global' ? abVariant : null,
                    });
                    const nextSelected = !selectedBundles[tier.bundle!.id];
                    setSelectedBundles((prev) => ({
                      ...prev,
                      [tier.bundle!.id]: nextSelected,
                    }));
                    const nextPrice = nextSelected ? tier.bundle!.prices[billing] : tier.prices[billing];
                    setPriceAnnouncement(
                      `${nextSelected ? tier.bundle!.label : tier.name}: ${nextPrice.price} ${nextPrice.period}`.trim(),
                    );
                  }}
                  className={[
                    'mt-4 flex min-h-11 w-full flex-col items-start justify-center rounded-md border px-3 py-2 text-left transition-colors duration-200',
                    bundleSelected
                      ? 'border-primary bg-primary/10'
                      : 'border-ink/15 hover:border-ink/30',
                  ].join(' ')}
                >
                  <span className="text-sm font-semibold">{tier.bundle.label}</span>
                  <span className="text-xs text-muted">{tier.bundle.note}</span>
                </button>
              )}
              {/* Row 4: Features — fills remaining space */}
              <ul className="mt-6 flex-1 space-y-2 text-sm">
                {tier.features.map((f) => (
                  <li key={f.label} className={['flex items-center gap-2', f.included ? '' : 'text-muted'].join(' ')}>
                    <span aria-hidden="true" className={f.included ? 'text-primary' : 'text-muted/70'}>
                      {f.included ? '✓' : '✗'}
                    </span>
                    <span className="sr-only">
                      {t(labels, f.included ? 'pricingPage.included' : 'pricingPage.notIncluded')}:
                    </span>
                    {f.label}
                  </li>
                ))}
              </ul>
              {/* Row 5: Button — pinned to bottom */}
              <div className="mt-6">
                {isFree ? (
                  <a
                    href={downloadHref}
                    onClick={() => recordPricingEvent({ type: 'pricing_cta_click', tier: tier.tierKey, destination: 'download', variant: effectiveRegion === 'global' ? abVariant : null })}
                    className="flex h-11 w-full items-center justify-center rounded-md border border-ink/15 px-4 text-center text-sm font-semibold text-ink whitespace-nowrap transition hover:border-ink/30"
                  >
                    {tier.cta}
                  </a>
                ) : isEnterprise ? (
                  <a
                    href={contactHref}
                    onClick={() => recordPricingEvent({ type: 'pricing_cta_click', tier: tier.tierKey, destination: 'contact', variant: effectiveRegion === 'global' ? abVariant : null })}
                    className="flex h-11 w-full items-center justify-center rounded-md border border-ink/15 px-4 text-center text-sm font-semibold text-ink whitespace-nowrap transition hover:border-ink/30"
                  >
                    {tier.cta}
                  </a>
                ) : (
                  <CheckoutButton key={restoreEpoch} tier={checkoutTier} locale={locale} labels={labels} contactHref={contactHref} variant={tier.highlight ? 'primary' : 'outline'} />
                )}
              </div>
            </article>
          );
        })}
      </div>
    </>
  );
}
