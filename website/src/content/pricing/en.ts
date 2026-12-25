import type { FeatureRow, PricingTier } from './types';

// Prices are per locale; this file is the global/USD pricing (en locale).
//
// Tier lineup follows subscription-tiers.md (FINAL 2026-08-17): Free · Plus ·
// Pro ⭐ · Premium · Enterprise, with USD and IDR as independent market
// prices. Yearly = 2 months free (10 months paid, 12 granted) and is the
// DEFAULT selection on the pricing page — marketed as "2 months free", never
// as a percentage discount.
//
// Paddle is NOT enabled yet — the site is still in the design phase. The
// `pro_…` values catalogued from the dashboard are PRODUCT ids, not price
// ids (Paddle price ids start `pri_`), so they live in `productId` and every
// `priceId` stays a `pri_placeholder_…`: Paddle checkout degrades to the
// unavailable/mailto path instead of opening with a product id. When Paddle
// goes live, copy each price's real `pri_…` id from Catalog → Products →
// Prices into `priceId` (both locales share them; Paddle has no IDR billing
// currency). The bundle and Pro A/B variant placeholders follow the same
// rule.
export const pricing: PricingTier[] = [
  {
    id: 'free',
    tierKey: 'free',
    name: 'Free',
    currency: 'USD',
    description: 'Free forever — run one location, offline within its grace window.',
    cta: 'Download',
    prices: {
      monthly: { price: '$0', period: 'free forever' },
      yearly: { price: '$0', period: 'free forever' },
    },
    features: [
      { label: '1 location', included: true },
      { label: '1 register', included: true },
      { label: '3-month sales history', included: true },
      { label: 'Dynamic QRIS', included: true },
      { label: 'Cloud sync', included: false },
    ],
  },
  {
    id: 'plus',
    tierKey: 'plus',
    name: 'Plus',
    currency: 'USD',
    description: 'The entry plan for single-location shops ready to grow.',
    cta: 'Subscribe',
    prices: {
      monthly: { price: '$4.99', period: '/month', priceId: 'pri_placeholder_plus_monthly', productId: 'pro_01m1amcb41qkbr7zzd1kxa3qnd' },
      yearly: { price: '$49.90', period: '/year', priceId: 'pri_placeholder_plus_yearly', productId: 'pro_01m1amdj2swb3q21r2mwcy3krh' },
    },
    bundle: {
      id: 'restaurant_starter',
      label: 'Restaurant Starter bundle',
      note: 'POS + Kitchen Display bundle',
      prices: {
        monthly: { price: '$7.99', period: '/month', priceId: 'pri_placeholder_plus_bundle_monthly' },
        yearly: { price: '$79.90', period: '/year', priceId: 'pri_placeholder_plus_bundle_yearly' },
      },
    },
    features: [
      { label: '1 location', included: true },
      { label: '2 registers', included: true },
      { label: 'e-wallet, cards by Midtrans (WIP)', included: true },
      { label: 'Daily Sales Dashboard', included: true },
      { label: 'Cloud sync', included: true },
    ],
  },
  {
    id: 'pro',
    tierKey: 'pro',
    name: 'Pro',
    currency: 'USD',
    description: 'For growing businesses — analytics, Kitchen Display, and multi-terminal.',
    cta: 'Subscribe',
    highlight: true,
    prices: {
      monthly: {
        price: '$9.99', period: '/month',
        priceId: 'pri_placeholder_pro_monthly', productId: 'pro_01m1amdwp700jp6183k9zjsgaz',
        // C4.1: A/B variant — $7.99 vs $9.99 (controlled by ?ab=pro_price + env).
        // The variant price is NOT created on Paddle yet — placeholder keeps
        // the variant checkout on the mailto fallback.
        variantPriceId: 'pri_placeholder_pro_monthly_usd_variant_799',
        variantPrice: '$7.99',
      },
      yearly: { price: '$99.90', period: '/year', priceId: 'pri_placeholder_pro_yearly', productId: 'pro_01m1ame8ckw8vzjnf8y4q15mww' },
    },
    features: [
      { label: '2 locations', included: true },
      { label: '5 registers per location', included: true },
      { label: '2 Kitchen Display', included: true },
      { label: 'Reports & analytics', included: true },
      { label: 'Memo', included: true },
      { label: 'Stripe gateway (WIP)', included: true },
      { label: 'Cloud sync', included: true },
    ],
  },
  {
    id: 'premium',
    tierKey: 'premium',
    name: 'Premium',
    currency: 'USD',
    description: 'For multi-location chains — loyalty, warehouses, and automation.',
    cta: 'Subscribe',
    prices: {
      monthly: { price: '$39.99', period: '/month', priceId: 'pri_placeholder_premium_monthly', productId: 'pro_01m1amema8yj6w5mfm8wx8jwhm' },
      yearly: { price: '$399.90', period: '/year', priceId: 'pri_placeholder_premium_yearly', productId: 'pro_01m1amf0vpbyfndg5rkvxvyqj4' },
    },
    features: [
      { label: '5 locations', included: true },
      { label: 'Unlimited registers', included: true },
      { label: 'Loyalty program', included: true },
      { label: 'Lua scripting', included: true },
      { label: 'Priority support', included: true },
    ],
  },
  {
    id: 'enterprise',
    tierKey: 'enterprise',
    name: 'Enterprise',
    currency: 'USD',
    description: 'Custom hardware, custom SLA, and a dedicated account manager.',
    cta: 'Contact us',
    prices: {
      monthly: { price: 'Custom', period: '' },
      yearly: { price: 'Custom', period: '' },
    },
    features: [
      { label: 'Unlimited locations', included: true },
      { label: 'Unlimited registers', included: true },
      { label: 'White-label branding', included: true },
      { label: 'Custom HAL drivers', included: true },
      { label: 'Dedicated account manager', included: true },
      { label: 'Custom support SLA', included: true },
    ],
  },
];

// Mirrors the quota & feature matrix in subscription-tiers.md §3.
export const featureRows: FeatureRow[] = [
  { label: 'Locations', values: { free: 1, plus: 1, pro: 2, premium: 5, enterprise: 'Unlimited' } },
  { label: 'Terminals (registers) per location', values: { free: 1, plus: 2, pro: 5, premium: 'Unlimited', enterprise: 'Unlimited' } },
  // Warehouse workspaces became a PREMIUM-ONLY feature by the owner's ruling of
  // 2026-09-29 — zeros rather than a shrinking quota, using the same convention
  // as the Kitchen Display row below (0 = this tier cannot open one). The
  // enforcement layer moved with it: `max_warehouses()` returns 0 below Premium
  // and `allows_workspace_type("warehouse")` is false there, the Go `tierQuotas`
  // `allowed_types` list and the doc matrices carry the same zeros, and
  // pricing-tier-parity.test.ts parses those Rust accessors and fails if this
  // row drifts from them.
  { label: 'Warehouse workspaces', values: { free: 0, plus: 0, pro: 0, premium: 'Unlimited', enterprise: 'Unlimited' } },
  { label: 'Kitchen Display screens', values: { free: 0, plus: 0, pro: 2, premium: 'Unlimited', enterprise: 'Unlimited' } },
  { label: 'Max products/menu', values: { free: 200, plus: 500, pro: 1000, premium: 10000, enterprise: 'Unlimited' } },
  { label: 'Staff users', values: { free: 1, plus: 5, pro: 20, premium: 50, enterprise: 'Unlimited' } },
  { label: 'Sales history', values: { free: '3 months', plus: '1 year', pro: '5 years', premium: 'Unlimited', enterprise: 'Unlimited' } },
  // Payment rails. Authority: subscription-tiers.md §3 "Payments" and
  // SubscriptionTier::supports_qris / supports_stripe in
  // crates/kasirmu-core/src/subscription/tier.rs — Stripe opens at Pro, and the
  // Midtrans wallet/card gateway at Plus. Dynamic amount QRIS is the deliberate
  // exception: the owner's ruling of 2026-09-29 makes it available on Free,
  // which is what the QRIS landing page ("Both ship on every plan, including
  // Free") and the docs' licensing matrix ("QRIS: ✓ (static + dynamic)" on the
  // Free column) already said. The pricing table was the outlier, not this row.
  //
  // The enforcement layer now agrees: `supports_qris()` is true on every
  // tier, and pricing-tier-parity.test.ts parses that accessor and fails if
  // this row drifts from it. Lifecycle/fail-closed states still withhold the
  // rail in the app, which is a subscription-state answer, not a tier gate.
  // Static (printed) QRIS needs no entitlement and rides every plan, so it is
  // deliberately NOT a gated row — and no longer a card bullet either: the card
  // carries the dynamic-QRIS line, the table carries the gates, and a row spent
  // on something every plan includes told the reader nothing. Every row here
  // carries a `*` that
  // resolves to one of the three legend lines the table renders under itself
  // (pricingPage.qrisNote, .midtransNote, .stripeNote, in this order) — a marker
  // with no legend is worse than no marker, so the three are added and removed
  // together.
  //
  // Stripe additionally carries WIP: the gateway is advertised on Pro+ but the
  // integration is not shippable yet, and `stripeNote` says so rather than
  // letting a ✓ read as "available today".
  { label: 'Dynamic amount QRIS*', values: { free: true, plus: true, pro: true, premium: true, enterprise: true } },
  { label: 'Midtrans Gateway (WIP) (e-wallet, debit/credit cards)*', values: { free: false, plus: true, pro: true, premium: true, enterprise: true } },
  { label: 'Stripe Gateway (WIP)*', values: { free: false, plus: false, pro: true, premium: true, enterprise: true } },
  { label: 'Cloud sync', values: { free: false, plus: true, pro: true, premium: true, enterprise: true } },
  { label: 'Daily Sales Dashboard', values: { free: false, plus: true, pro: true, premium: true, enterprise: true } },
  { label: 'Reports & analytics', values: { free: false, plus: false, pro: true, premium: true, enterprise: true } },
  // Hand-pinned rows (parity test HAND_ROWS): Memo, whitelabel, scheduled
  // emails and priority support are packaging intent with no tier.rs
  // accessor; Full audit logging is enforced by the bridge audit
  // predicate (Premium+), also outside tier.rs. Enforcement brief:
  // tier-differentiators.
  { label: 'Memo', values: { free: false, plus: false, pro: true, premium: true, enterprise: true } },
  { label: 'Full audit logging', values: { free: false, plus: false, pro: false, premium: true, enterprise: true } },
  { label: 'Audit log retention', values: { free: 'None', plus: '90 days', pro: '180 days', premium: '1 year', enterprise: '3 years' } },
  { label: 'Whitelabel branding', values: { free: false, plus: false, pro: false, premium: false, enterprise: true } },
  { label: 'Scheduled report emails', values: { free: false, plus: false, pro: false, premium: true, enterprise: true } },
  { label: 'Loyalty program', values: { free: false, plus: false, pro: false, premium: true, enterprise: true } },
  { label: 'Lua scripting', values: { free: false, plus: false, pro: false, premium: true, enterprise: true } },
  { label: 'Priority support', values: { free: false, plus: false, pro: false, premium: true, enterprise: true } },
  { label: 'Offline grace period', values: { free: '7 days', plus: '14 days', pro: '14 days', premium: '30 days', enterprise: '60 days' } },
];
