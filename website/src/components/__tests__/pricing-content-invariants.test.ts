// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pricingFor, featureRowsFor } from '../../content/pricing';
import { pricing as enPricing } from '../../content/pricing/en';
import { pricing as idPricing } from '../../content/pricing/id';
import type { TierKey, BillingPeriod } from '../../content/pricing/types';

/**
 * Pricing-content invariants. These pin the data contract the pricing page
 * and the account dashboard subscribe section both consume — if the content
 * drifts (a tier dropped, a price id missing, an IDR tier without its USD
 * sibling), the checkout flow breaks silently. Property-style: assert the
 * invariant over the whole set, not one example.
 */

const LOCALES = ['en', 'id'] as const;
const PERIODS: BillingPeriod[] = ['monthly', 'yearly'];
const PAID_TIERS: TierKey[] = ['plus', 'pro', 'premium'];

/**
 * Both dictionaries as data, plus a flattener for them.
 *
 * The vocabulary pins below have to see PROSE — a landing page's FAQ answer, for
 * instance — not just the structured pricing content, or a spelling can be fixed
 * on the cards while a dictionary string keeps the old one. Parsed once here for
 * the whole file; the yearly-copy block reads the same object.
 */
const DICTS = {
  en: JSON.parse(readFileSync(join(import.meta.dirname, '..', '..', 'i18n', 'en.json'), 'utf-8')),
  id: JSON.parse(readFileSync(join(import.meta.dirname, '..', '..', 'i18n', 'id.json'), 'utf-8')),
};

/** Every string leaf of a nested dictionary, so a scan reaches prose and arrays. */
function stringLeaves(value: unknown, out: string[] = []): string[] {
  if (typeof value === 'string') out.push(value);
  else if (Array.isArray(value)) value.forEach((entry) => stringLeaves(entry, out));
  else if (value !== null && typeof value === 'object') {
    Object.values(value).forEach((entry) => stringLeaves(entry, out));
  }
  return out;
}

describe('pricingFor selector', () => {
  it('maps en → USD content and id → IDR content', () => {
    expect(pricingFor('en')).toBe(enPricing);
    expect(pricingFor('id')).toBe(idPricing);
    expect(enPricing).not.toBe(idPricing);
  });

  it('returns the same tier lineup in both locales', () => {
    const enKeys = enPricing.map((t) => t.tierKey);
    const idKeys = idPricing.map((t) => t.tierKey);
    expect(idKeys).toEqual(enKeys);
    // The documented lineup: Free · Plus · Pro · Premium · Enterprise.
    expect(enKeys).toEqual(['free', 'plus', 'pro', 'premium', 'enterprise']);
  });
});

describe('tier shape invariants', () => {
  it('every tier has a currency matching its locale', () => {
    for (const t of enPricing) expect(t.currency).toBe('USD');
    for (const t of idPricing) expect(t.currency).toBe('IDR');
  });

  it('every tier has both billing periods with a display price', () => {
    for (const locale of LOCALES) {
      const pricing = locale === 'en' ? enPricing : idPricing;
      for (const tier of pricing) {
        for (const period of PERIODS) {
          expect(tier.prices[period], `${locale} ${tier.tierKey} ${period}`).toBeDefined();
          expect(tier.prices[period].price).toBeTruthy();
        }
      }
    }
  });

  it('the free tier has no price id (no checkout)', () => {
    for (const locale of LOCALES) {
      const free = (locale === 'en' ? enPricing : idPricing).find((t) => t.tierKey === 'free');
      expect(free?.prices.monthly.priceId).toBeUndefined();
      expect(free?.prices.yearly.priceId).toBeUndefined();
    }
  });

  it('every paid tier has a price id for the yearly period (checkout requires it)', () => {
    for (const locale of LOCALES) {
      const pricing = locale === 'en' ? enPricing : idPricing;
      for (const tier of pricing) {
        if (PAID_TIERS.includes(tier.tierKey)) {
          expect(tier.prices.yearly.priceId, `${locale} ${tier.tierKey} yearly`).toBeTruthy();
        }
      }
    }
  });

  it('Paddle is not enabled yet: price ids are placeholders, product ids are pro_…', () => {
    // Design phase: Paddle checkout must not open. The values catalogued
    // from the dashboard (2026-08-31) are PRODUCT ids (`pro_…`) — Paddle
    // price ids start `pri_` — so they live in productId and priceId stays
    // a placeholder. Enabling Paddle means copying each price's real
    // `pri_…` id in and flipping this test; a `pro_…` or legacy sandbox id
    // (pri_01m05…, the superseded $19/$49 prices) in priceId is a bug.
    const LEGACY_IDS = ['pri_01m05gdnqp30xze6db73qcracp', 'pri_01m05gdpk4hmnm0k8e6vxm8cec'];
    for (const tierKey of PAID_TIERS) {
      for (const period of PERIODS) {
        const en = enPricing.find((t) => t.tierKey === tierKey)!;
        const id = idPricing.find((t) => t.tierKey === tierKey)!;
        for (const tier of [en, id]) {
          const { priceId, productId } = tier.prices[period];
          expect(priceId, `${tierKey} ${period} price id present`).toBeTruthy();
          expect(priceId!.startsWith('pri_placeholder_'), `${tierKey} ${period} placeholder until Paddle live`).toBe(true);
          expect(LEGACY_IDS.includes(priceId!), `${tierKey} ${period} not a legacy sandbox id`).toBe(false);
          expect(productId, `${tierKey} ${period} product id catalogued`).toMatch(/^pro_[a-z0-9]{26}$/);
        }
        expect(id.prices[period].productId).toBe(en.prices[period].productId);
      }
    }
  });

  it('no checkout id anywhere is a product id or a made-up price id', () => {
    // Every id: placeholder or real-format `pri_…` — never `pro_…`/invented.
    for (const pricing of [enPricing, idPricing]) {
      for (const tier of pricing) {
        const slots = [tier.prices.monthly, tier.prices.yearly,
          ...(tier.bundle ? [tier.bundle.prices.monthly, tier.bundle.prices.yearly] : [])];
        for (const slot of slots) {
          for (const pid of [slot.priceId, slot.variantPriceId]) {
            if (pid === undefined) continue;
            const ok = pid.startsWith('pri_placeholder_') || /^pri_[a-z0-9]{26}$/.test(pid);
            expect(ok, `${tier.tierKey} id ${pid} placeholder or real price format`).toBe(true);
          }
        }
      }
    }
  });

  it('enterprise has no price id (contact-sales only)', () => {
    for (const locale of LOCALES) {
      const ent = (locale === 'en' ? enPricing : idPricing).find((t) => t.tierKey === 'enterprise');
      expect(ent?.prices.yearly.priceId).toBeUndefined();
      expect(ent?.prices.monthly.priceId).toBeUndefined();
    }
  });

  it('exactly one tier is highlighted (Most Popular)', () => {
    for (const locale of LOCALES) {
      const highlighted = (locale === 'en' ? enPricing : idPricing).filter((t) => t.highlight);
      expect(highlighted).toHaveLength(1);
      expect(highlighted[0].tierKey).toBe('pro');
    }
  });

  it('free plan advertises dynamic QRIS and keeps data local (card and table agree)', () => {
    // Home Free card and comparison table must agree: card carries the
    // dynamic-QRIS bullet, table carries the gates, cloud sync is the paid
    // differentiator on both (tier.features/featureRows drift contradicted
    // itself before). Static QRIS is ungated (asserted below); its absence
    // from the card is presentation, not an entitlement claim.
    for (const locale of LOCALES) {
      const pricing = locale === 'en' ? enPricing : idPricing;
      const rows = featureRowsFor(locale);
      const cloudLabel = locale === 'en' ? 'Cloud sync' : 'Sinkron cloud';
      const staticQris = locale === 'en' ? 'Static QRIS at the counter' : 'QRIS statis di kasir';
      const dynamicQris = locale === 'en' ? 'Dynamic QRIS' : 'QRIS dinamis';
      const free = pricing.find((t) => t.tierKey === 'free')!;
      expect(
        free.features.find((f) => f.label === dynamicQris)?.included,
        `${locale} free card dynamic QRIS`,
      ).toBe(true);
      expect(
        free.features.find((f) => f.label === cloudLabel)!.included,
        `${locale} free card cloud sync`,
      ).toBe(false);
      expect(rows.find((r) => r.label === cloudLabel)!.values.free, `${locale} free table cloud sync`).toBe(false);
      // Static QRIS is deliberately NOT a gated row: subscription-tiers.md §3
      // "Payments" grants it on every plan, so a ✗ column for it would be a lie.
      expect(rows.some((r) => r.label === staticQris), `${locale} no gated static-QRIS row`).toBe(false);
    }
  });

  it('payment rails open where the recorded product decision says', () => {
    // Authority: subscription-tiers.md §3 "Payments", then supports_qris/
    // supports_stripe in subscription_tier.rs. Stripe Pro+; Midtrans
    // gateway Plus+
    // (intended, unenforced — D1 2026-12-25). Dynamic QRIS is the exception:
    // owner ruled it Free 2026-09-29 (landing/docs already said so;
    // supports_qris() true on every tier, parity-pinned). Revert = product
    // change, not cleanup.
    const RAILS: Record<(typeof LOCALES)[number], { label: string; from: TierKey }[]> = {
      en: [
        { label: 'Dynamic amount QRIS*', from: 'free' },
        { label: 'Midtrans Gateway (WIP) (e-wallet, debit/credit cards)*', from: 'plus' },
        { label: 'Stripe Gateway (WIP)*', from: 'pro' },
      ],
      id: [
        { label: 'QRIS nominal dinamis*', from: 'free' },
        { label: 'Gateway Midtrans (WIP) (e-wallet, kartu debit/kredit)*', from: 'plus' },
        { label: 'Gateway Stripe (WIP)*', from: 'pro' },
      ],
    };
    const ORDER: TierKey[] = ['free', 'plus', 'pro', 'premium', 'enterprise'];
    for (const locale of LOCALES) {
      const rows = featureRowsFor(locale);
      for (const rail of RAILS[locale]) {
        const row = rows.find((r) => r.label === rail.label);
        expect(row, `${locale}: row "${rail.label}" exists`).toBeDefined();
        const opens = ORDER.indexOf(rail.from);
        for (const [i, tier] of ORDER.entries()) {
          expect(row!.values[tier], `${locale}: "${rail.label}" ${tier}`).toBe(i >= opens);
        }
      }
      // Every marked row has a legend: `*` is the only thing tying a row to its
      // note, and the rows' order is the only thing tying it to the right one.
      for (const rail of RAILS[locale]) {
        expect(rail.label.endsWith('*'), `${locale}: "${rail.label}" carries the marker`).toBe(true);
      }
      // Stripe is advertised at Pro+ but is not shippable yet; the label says so
      // rather than letting a ✓ read as "available today".
      expect(RAILS[locale][2].label, `${locale} Stripe row is flagged`).toContain('WIP');
    }
  });

  it('uses Location terminology for site-unit quota labels in both locales', () => {
    const enLabels = [
      ...enPricing.flatMap((tier) => tier.features.map((feature) => feature.label)),
      ...featureRowsFor('en').map((row) => row.label),
    ];
    const idLabels = [
      ...idPricing.flatMap((tier) => tier.features.map((feature) => feature.label)),
      ...featureRowsFor('id').map((row) => row.label),
    ];

    expect(enLabels.some((label) => /\bstore(s)?\b/i.test(label))).toBe(false);
    expect(idLabels.some((label) => /\btoko\b/i.test(label))).toBe(false);
    expect(enLabels).toContain('1 location');
    expect(enLabels).toContain('Locations');
    // Warehouse noun is row-only since the Premium move (2026-09-29).
    expect(enLabels).toContain('Warehouse workspaces');
    expect(idLabels).toContain('1 lokasi');
    expect(idLabels).toContain('Lokasi');
    expect(idLabels).toContain('Ruang kerja gudang');
  });

  it('names the Indonesian tiers in the app\u2019s own vocabulary, not the English loanwords', () => {
    // The id tier copy said "workspace" and "Display Dapur" while the app and
    // the docs say "ruang kerja" (shared.id.ftl nav-switch-workspace, docs/id/
    // workspaces.md) and "Layar Dapur (KDS)" (docs/id/stores.md). One product
    // noun, one spelling — these are the terms, pinned positively, with the
    // borrowings that deliberately stay for evidence: "register" (the docs'
    // own word for a cashier terminal) and "Memo" (shared.id.ftl memos-title,
    // the product's own name for it in both languages).
    const idLabels = [
      ...idPricing.flatMap((tier) => tier.features.map((feature) => feature.label)),
      ...featureRowsFor('id').map((row) => row.label),
    ];
    expect(idLabels).toContain('Ruang kerja gudang');
    expect(idLabels).toContain('Layar Dapur (KDS)');
    expect(idLabels).toContain('Gateway Stripe (WIP)');
    expect(idLabels).toContain('Memo');
    expect(idLabels).toContain('2 register');
    expect(idLabels.some((label) => /workspace/i.test(label))).toBe(false);
    expect(idLabels.some((label) => /display dapur/i.test(label))).toBe(false);
    expect(idLabels.some((label) => /^kartu stripe$/i.test(label))).toBe(false);
  });

  it('qualifies the Stripe card bullet as WIP in both locales, like the table row', () => {
    const enPro = pricingFor('en').find((tier) => tier.tierKey === 'pro');
    const idPro = pricingFor('id').find((tier) => tier.tierKey === 'pro');
    expect(enPro?.features.map((f) => f.label)).toContain('Stripe gateway (WIP)');
    expect(idPro?.features.map((f) => f.label)).toContain('Gateway Stripe (WIP)');
  });

  it('spells whitelabel the same way on every id surface', () => {
    // The Premium card said "Branding whitelabel" while the Enterprise card
    // said "Branding white-label" for the same feature, two rows apart.
    const idLabels = [
      ...idPricing.flatMap((tier) => tier.features.map((feature) => feature.label)),
      ...featureRowsFor('id').map((row) => row.label),
    ];
    const whitelabel = idLabels.filter((label) => /white-?label/i.test(label));
    expect(whitelabel.length).toBeGreaterThan(0);
    expect(whitelabel.every((label) => !label.includes('white-label'))).toBe(true);
  });

  it('spells e-wallet the hyphenated way on every surface, both locales', () => {
    // "e-wallet" not "eWallet" (label quoted in rails test/note — move
    // together). Surface = bullets + row labels + dictionary leaves.
    // Out of scope: search keywords, admin bundle.
    const surfaces = [
      ...[...enPricing, ...idPricing].flatMap((tier) => tier.features.map((feature) => feature.label)),
      ...[...featureRowsFor('en'), ...featureRowsFor('id')].map((row) => row.label),
      ...stringLeaves(DICTS.en),
      ...stringLeaves(DICTS.id),
    ];
    // Dead-pin guard: token gone site-wide ⇒ delete pin, don't leave green.
    const mentions = surfaces.filter((surface) => /e-?wallet/i.test(surface));
    expect(mentions.length).toBeGreaterThan(0);
    for (const mention of mentions) {
      expect(mention, `"${mention.slice(0, 60)}" is spelled with a hyphen everywhere else`).toMatch(/e-wallet/i);
    }
  });

  it('Memo is Pro+ (card and comparison table agree, both locales)', () => {
    // Memo authoring Pro+ (todo-global-saas.md §14): card/table agreement.
    for (const locale of LOCALES) {
      const pricing = locale === 'en' ? enPricing : idPricing;
      const rows = featureRowsFor(locale);
      const label = 'Memo'; // same word in both locales
      const row = rows.find((r) => r.label === label);
      expect(row, `${locale} table has a Memo row`).toBeDefined();
      expect(row!.values.free, `${locale} table Memo free`).toBe(false);
      expect(row!.values.plus, `${locale} table Memo plus`).toBe(false);
      expect(row!.values.pro, `${locale} table Memo pro`).toBe(true);
      expect(row!.values.premium, `${locale} table Memo premium`).toBe(true);
      expect(row!.values.enterprise, `${locale} table Memo enterprise`).toBe(true);
      const pro = pricing.find((t) => t.tierKey === 'pro')!;
      const proMemo = pro.features.find((f) => f.label === label);
      expect(proMemo, `${locale} pro card lists Memo`).toBeDefined();
      expect(proMemo!.included, `${locale} pro card Memo included`).toBe(true);
      for (const key of ['free', 'plus'] as const) {
        const tier = pricing.find((t) => t.tierKey === key)!;
        const memo = tier.features.find((f) => f.label === label);
        expect(
          memo === undefined || memo.included === false,
          `${locale} ${key} card must not include Memo`,
        ).toBe(true);
      }
    }
  });
});

describe('marketing claim invariants', () => {
  it('no absolute data-loss or instant-sync claims in either dictionary', () => {
    // Sync is eventual: no "never lose data"/"instant sync" overpromises.
    const BANNED = [
      'tidak pernah hilang',
      'never lose a sale',
      'never lost',
      'cloud backup',
      'cadangan cloud',
      'sinkronisasi instan',
      'instant sync',
    ];
    for (const locale of LOCALES) {
      for (const leaf of stringLeaves(DICTS[locale])) {
        for (const phrase of BANNED) {
          expect(leaf.toLowerCase(), `${locale} copy must not claim "${phrase}"`).not.toContain(phrase);
        }
      }
    }
  });

  it('whitelabel features-grid card is scope-accurate, no tier claim', () => {
    // The matrix keeps whitelabel Enterprise-only, but that gate is not
    // enforced in code, so the features card deliberately dropped the
    // unenforced Enterprise/full-branding claim. It now describes only
    // the shipped scope (colour, logo, store name on receipts/print)
    // and must not re-acquire a tier or full-control claim.
    for (const locale of LOCALES) {
      const item = DICTS[locale].features.items.find((entry: { title: string }) =>
        /whitelabel/i.test(entry.title),
      );
      expect(item, `${locale} features grid has a whitelabel item`).toBeDefined();
      expect(item.description, `${locale} whitelabel scope`).toMatch(/logo/i);
      expect(item.description, `${locale} whitelabel scope`).toMatch(/receipt|struk/i);
      expect(item.description, `${locale} whitelabel tier`).not.toContain('Enterprise');
      expect(item.description, `${locale} whitelabel tier`).not.toContain('Premium');
      expect(item.description, `${locale} whitelabel scope`).not.toMatch(/\bfull\b|penuh/i);
    }
  });

  it('Free is not claimed to cloud-sync', () => {
    // Cloud sync starts on paid plans (pricing matrix: free=false). FAQ and
    // landing copy must not promise it to the Free plan.
    const CLAIM_SHAPES = [
      /free[^.]*\bsyncs\b/i,
      /including free[^.]*\bsyncs\b/i,
      /gratis[^.]*\btersinkron\b/i,
      /termasuk yang gratis[^.]*\btersinkron\b/i,
      /every feature works offline and syncs/i,
      /semua fitur berjalan offline dan tersinkron/i,
    ];
    for (const locale of LOCALES) {
      for (const leaf of stringLeaves(DICTS[locale])) {
        for (const shape of CLAIM_SHAPES) {
          expect(leaf, `${locale} copy must not claim Free cloud-sync: "${leaf}"`).not.toMatch(shape);
        }
      }
    }
  });

  it('hero and meta do not claim Android is available today', () => {
    // macOS (Apple Silicon) is the available platform; Windows and
    // Android are coming soon (download and Android pages say so).
    // Hero/meta copy must agree.
    expect(DICTS.en.hero.subtitle).toContain('macOS (Apple Silicon) today');
    expect(DICTS.en.hero.subtitle).toContain('Android coming soon');
    expect(DICTS.id.hero.subtitle).toContain('macOS (Apple Silicon)');
    expect(DICTS.id.hero.subtitle).toContain('Android segera hadir');
  });
});

describe('locale parity invariants', () => {
  it('paid tiers carry the same Paddle price ids in both locales', () => {
    // Per types.ts: Paddle has no IDR billing currency, so when it is
    // enabled both locales share the USD price ids; Indonesian checkout
    // bills fixed Rp through Midtrans instead.
    for (const tierKey of PAID_TIERS) {
      const en = enPricing.find((t) => t.tierKey === tierKey)!;
      const id = idPricing.find((t) => t.tierKey === tierKey)!;
      expect(id.prices.yearly.priceId).toBe(en.prices.yearly.priceId);
      expect(id.prices.monthly.priceId).toBe(en.prices.monthly.priceId);
    }
  });

  it('the bundle option, when present, exists in both locales', () => {
    for (const tierKey of PAID_TIERS) {
      const en = enPricing.find((t) => t.tierKey === tierKey)!;
      const id = idPricing.find((t) => t.tierKey === tierKey)!;
      expect(Boolean(id.bundle)).toBe(Boolean(en.bundle));
    }
  });
});

describe('featureRowsFor', () => {
  it('returns a rows array for both locales', () => {
    for (const locale of LOCALES) {
      const rows = featureRowsFor(locale);
      expect(rows.length).toBeGreaterThan(0);
    }
  });
});

describe('yearly saving copy (subscription-tiers.md §2)', () => {
  // §2 markets the annual plan as "2 months free" (pay 10, get 12) and — in
  // as many words — "never as a percentage discount". The billing toggle used
  // to say "17% off" / "Hemat 17%" while the cards and the comparison table's
  // price row each said "2 months free": three surfaces, two different numbers
  // for one saving, and the percentage is also just wrong (10 of 12 is 16.7%,
  // not 17%). Pin the wording where the numbers live, and close the door on a
  // percentage creeping back into any pricing string.
  // The dictionaries are the module-level DICTS above — one parse for the file,
  // shared with the vocabulary pins.
  const FREE_MONTHS: Record<(typeof LOCALES)[number], string> = {
    en: '2 months free',
    id: '2 bulan gratis',
  };

  it('states the saving as free months wherever the yearly period is named', () => {
    for (const locale of LOCALES) {
      const page = DICTS[locale].pricingPage;
      expect(page.billing.yearlyNote, `${locale} billing chip`).toBe(FREE_MONTHS[locale]);
      expect(page.billing.billedYearly, `${locale} card sub-line`).toContain(FREE_MONTHS[locale]);
      expect(page.twoMonthsFree, `${locale} comparison-table price row`).toBe(FREE_MONTHS[locale]);
    }
  });

  it('prices yearly at exactly 10x monthly, so 2 months free is arithmetic', () => {
    const amount = (price: string) => Number(price.replace(/[^0-9.]/g, '').replace(/\.(?=\d{3}\b)/g, ''));
    for (const [locale, tiers] of [['en', enPricing], ['id', idPricing]] as const) {
      for (const tier of tiers) {
        const monthly = amount(tier.prices.monthly.price);
        const yearly = amount(tier.prices.yearly.price);
        if (!monthly || !yearly) continue; // Free / Custom
        expect(yearly, `${locale} ${tier.tierKey} yearly`).toBeCloseTo(monthly * 10, 2);
        if (tier.bundle) {
          const bMonthly = amount(tier.bundle.prices.monthly.price);
          const bYearly = amount(tier.bundle.prices.yearly.price);
          expect(bYearly, `${locale} ${tier.tierKey} bundle yearly`).toBeCloseTo(bMonthly * 10, 2);
          expect(tier.bundle.note, `${locale} ${tier.tierKey} bundle note quotes no percentage`).not.toContain('%');
        }
      }
    }
  });

  it('quotes no percentage anywhere in the pricing copy', () => {
    for (const locale of LOCALES) {
      // Scoped to pricingPage: "100% offline" elsewhere on the site is a
      // different claim and must keep working.
      const flat = JSON.stringify(DICTS[locale].pricingPage);
      expect(flat, `${locale} pricingPage quotes a percentage`).not.toContain('%');
    }
  });
});

describe('numeric quota matrix (Phase 1 §E verification anchor)', () => {
  // Canonical values (enforcement): locations tierQuotas() paddle_webhook.go
  // (1/1/2/5/0=unlimited) ↔ max_locations(); terminals max_pos_instances();
  // warehouses 0 below Premium (ruling 2026-09-29, parity re-derives row);
  // KDS max_kds_screens()+enforce_instance_quota (Pro 2, bundle same);
  // products/staff/history via max_*()+enforce_* in shells/REST;
  // grace todo-global-saas-1.md §B (7/14/14/30/60); audit retention
  // todo-global-saas-2.md (none/90d/180d/1y/3y).
  const TIERS: TierKey[] = ['free', 'plus', 'pro', 'premium', 'enterprise'];
  const MATRIX_EN: { label: string; values: Record<TierKey, string | number> }[] = [
    { label: 'Locations', values: { free: 1, plus: 1, pro: 2, premium: 5, enterprise: 'Unlimited' } },
    { label: 'Terminals (registers) per location', values: { free: 1, plus: 2, pro: 5, premium: 'Unlimited', enterprise: 'Unlimited' } },
    { label: 'Warehouse workspaces', values: { free: 0, plus: 0, pro: 0, premium: 'Unlimited', enterprise: 'Unlimited' } },
    { label: 'Kitchen Display screens', values: { free: 0, plus: 0, pro: 2, premium: 'Unlimited', enterprise: 'Unlimited' } },
    { label: 'Max products/menu', values: { free: 200, plus: 500, pro: 1000, premium: 10000, enterprise: 'Unlimited' } },
    { label: 'Staff users', values: { free: 1, plus: 5, pro: 20, premium: 50, enterprise: 'Unlimited' } },
    { label: 'Sales history', values: { free: '3 months', plus: '1 year', pro: '5 years', premium: 'Unlimited', enterprise: 'Unlimited' } },
    { label: 'Offline grace period', values: { free: '7 days', plus: '14 days', pro: '14 days', premium: '30 days', enterprise: '60 days' } },
    { label: 'Audit log retention', values: { free: 'None', plus: '90 days', pro: '180 days', premium: '1 year', enterprise: '3 years' } },
  ];
  const MATRIX_ID: { label: string; values: Record<TierKey, string | number> }[] = [
    { label: 'Lokasi', values: { free: 1, plus: 1, pro: 2, premium: 5, enterprise: 'Tanpa batas' } },
    { label: 'Terminal (register) per lokasi', values: { free: 1, plus: 2, pro: 5, premium: 'Tanpa batas', enterprise: 'Tanpa batas' } },
    { label: 'Ruang kerja gudang', values: { free: 0, plus: 0, pro: 0, premium: 'Tanpa batas', enterprise: 'Tanpa batas' } },
    { label: 'Layar Dapur (KDS)', values: { free: 0, plus: 0, pro: 2, premium: 'Tanpa batas', enterprise: 'Tanpa batas' } },
    { label: 'Max produk/menu', values: { free: 200, plus: 500, pro: 1000, premium: 10000, enterprise: 'Tanpa batas' } },
    { label: 'Staf pengguna', values: { free: 1, plus: 5, pro: 20, premium: 50, enterprise: 'Tanpa batas' } },
    { label: 'Riwayat penjualan', values: { free: '3 bulan', plus: '1 tahun', pro: '5 tahun', premium: 'Tanpa batas', enterprise: 'Tanpa batas' } },
    { label: 'Masa tenggang offline', values: { free: '7 hari', plus: '14 hari', pro: '14 hari', premium: '30 hari', enterprise: '60 hari' } },
    { label: 'Retensi log audit', values: { free: 'Tidak ada', plus: '90 hari', pro: '180 hari', premium: '1 tahun', enterprise: '3 tahun' } },
  ];

  it.each([['en', MATRIX_EN], ['id', MATRIX_ID]] as const)(
    '%s comparison table matches the canonical quota contract',
    (locale, matrix) => {
      const rows = featureRowsFor(locale);
      for (const expected of matrix) {
        const row = rows.find((r) => r.label === expected.label);
        expect(row, `${locale}: row "${expected.label}" exists`).toBeDefined();
        for (const tier of TIERS) {
          expect(row!.values[tier], `${locale}: "${expected.label}" ${tier}`).toBe(expected.values[tier]);
        }
      }
    },
  );

  it('the free card and the comparison table agree on the headline quotas', () => {
    // The card bullets are prose ("1 location", "2 registers") while the
    // table carries the structured values; drift between the two is the
    // QRIS-class bug the card/table invariant above exists for. Pin the
    // numeric bullets to the table too.
    // Warehouse workspaces used to sit here as a third pair. It cannot: the
    // feature moved to Premium on 2026-09-29, so Free has no such card bullet
    // and the row reads 0 — a bullet pinned against a zero would be the drift
    // this test exists to catch, not a regression in it.
    const cardQuota: { label: string; row: string; tier: TierKey }[] = [
      { label: '1 location', row: 'Locations', tier: 'free' },
      { label: '1 register', row: 'Terminals (registers) per location', tier: 'free' },
    ];
    const rows = featureRowsFor('en');
    const free = enPricing.find((t) => t.tierKey === 'free')!;
    for (const q of cardQuota) {
      expect(free.features.some((f) => f.label === q.label && f.included), `free card lists "${q.label}"`).toBe(true);
      const tableRow = rows.find((r) => r.label === q.row)!;
      expect(tableRow.values[q.tier], `table "${q.row}" free = 1`).toBe(1);
    }
  });
});
describe('support claim honesty', () => {
  // Priority support removed until staffed (owner ruling 2026-12-26):
  // no surface may promise it; FAQ states the one-queue truth.
  it('promises no priority support anywhere, and states the one-queue truth', () => {
    const surfaces = [
      ...[...enPricing, ...idPricing].flatMap((tier) => tier.features.map((f) => f.label)),
      ...[...featureRowsFor('en'), ...featureRowsFor('id')].map((row) => row.label),
      ...stringLeaves(DICTS.en),
      ...stringLeaves(DICTS.id),
    ];
    for (const surface of surfaces) {
      expect(surface, `"${surface.slice(0, 60)}" promises priority support`).not.toMatch(
        /priority support|dukungan prioritas/i,
      );
    }
    const faqEn = (DICTS.en.pricingPage.faq as { q: string; a: string }[]).find((entry) =>
      entry.q.toLowerCase().includes('support'),
    );
    expect(faqEn, 'en pricing FAQ states what support includes').toBeDefined();
    expect(faqEn!.a).toContain('same email support');
    expect(faqEn!.a).toContain('in the order they arrive');
    expect(faqEn!.a).toContain('support@kasir.mu');
    const faqId = (DICTS.id.pricingPage.faq as { q: string; a: string }[]).find((entry) =>
      entry.q.toLowerCase().includes('dukungan'),
    );
    expect(faqId, 'id pricing FAQ states what support includes').toBeDefined();
    expect(faqId!.a).toContain('dukungan email yang sama');
    expect(faqId!.a).toContain('berurutan sesuai kedatangan');
    expect(faqId!.a).toContain('support@kasir.mu');
  });
});
