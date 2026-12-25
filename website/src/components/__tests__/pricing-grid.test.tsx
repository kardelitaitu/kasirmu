// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import PricingGrid, { PRICING_LABELS } from '../PricingGrid';
import type { PricingTier } from '../../content/pricing/types';
import { labelMap } from '../../i18n';
import { readPricingEvents } from '../../lib/ab-test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const mockTiersUSD: PricingTier[] = [
  {
    id: 'free',
    tierKey: 'free',
    name: 'Free',
    currency: 'USD',
    description: 'Basic POS for small shops.',
    highlight: false,
    cta: 'Download free',
    prices: {
      monthly: { price: '$0', period: '/month' },
      yearly: { price: '$0', period: '/year' },
    },
    features: [{ label: '1 Terminal', included: true }],
  },
  {
    id: 'plus',
    tierKey: 'plus',
    name: 'Plus',
    currency: 'USD',
    description: 'For single-location shops.',
    highlight: false,
    cta: 'Get Plus',
    prices: {
      monthly: { price: '$4.99', period: '/month', priceId: 'pri_plus_monthly' },
      yearly: { price: '$49.90', period: '/year', priceId: 'pri_plus_yearly' },
    },
    bundle: {
      id: 'restaurant_starter',
      label: 'Restaurant Starter bundle',
      note: 'POS + Kitchen Display bundle',
      prices: {
        monthly: { price: '$7.99', period: '/month', priceId: 'pri_plus_bundle_monthly' },
        yearly: { price: '$79.90', period: '/year', priceId: 'pri_plus_bundle_yearly' },
      },
    },
    features: [{ label: '2 Terminals', included: true }],
  },
  {
    id: 'pro',
    tierKey: 'pro',
    name: 'Pro',
    currency: 'USD',
    description: 'For growing businesses.',
    highlight: true,
    cta: 'Get Pro',
    prices: {
      monthly: { price: '$9.99', period: '/month', priceId: 'pri_pro_monthly', variantPrice: '$7.99', variantPriceId: 'pri_pro_ab' },
      yearly: { price: '$99', period: '/year', priceId: 'pri_pro_yearly' },
    },
    features: [
      { label: 'Unlimited Terminals', included: true },
      { label: 'Lua scripting', included: false },
    ],
  },
];

const mockTiersIDR: PricingTier[] = [
  {
    id: 'free',
    tierKey: 'free',
    name: 'Gratis',
    currency: 'IDR',
    description: 'POS dasar untuk toko kecil.',
    highlight: false,
    cta: 'Unduh gratis',
    prices: {
      monthly: { price: 'Rp 0', period: '/bulan' },
      yearly: { price: 'Rp 0', period: '/tahun' },
    },
    features: [{ label: '1 Terminal', included: true }],
  },
  {
    id: 'plus',
    tierKey: 'plus',
    name: 'Plus',
    currency: 'IDR',
    description: 'Untuk toko satu lokasi.',
    highlight: false,
    cta: 'Pilih Plus',
    prices: {
      monthly: { price: 'Rp 49.000', period: '/bulan', priceId: 'pri_plus_monthly' },
      yearly: { price: 'Rp 490.000', period: '/tahun', priceId: 'pri_plus_yearly' },
    },
    bundle: {
      id: 'restaurant_starter',
      label: 'Paket Restaurant Starter',
      note: 'Paket POS + Layar Dapur',
      prices: {
        monthly: { price: 'Rp 75.000', period: '/bulan', priceId: 'pri_plus_bundle_monthly' },
        yearly: { price: 'Rp 750.000', period: '/tahun', priceId: 'pri_plus_bundle_yearly' },
      },
    },
    features: [{ label: '2 Terminal', included: true }],
  },
  {
    id: 'pro',
    tierKey: 'pro',
    name: 'Pro',
    currency: 'IDR',
    description: 'Untuk bisnis berkembang.',
    highlight: true,
    cta: 'Pilih Pro',
    prices: {
      monthly: { price: 'Rp 99.000', period: '/bulan', priceId: 'pri_pro_monthly', variantPrice: 'Rp 79.000', variantPriceId: 'pri_pro_ab' },
      yearly: { price: 'Rp 990.000', period: '/tahun' },
    },
    features: [{ label: 'Terminal Tanpa Batas', included: true }],
  },
];

function setSearch(search: string) {
  Object.defineProperty(window, 'location', {
    value: { search },
    writable: true,
    configurable: true,
  });
}

async function renderGrid(
  locale = 'en',
  tiers = locale === 'id' ? mockTiersIDR : mockTiersUSD,
  tiersAlt = locale === 'id' ? mockTiersUSD : mockTiersIDR,
) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);

  await act(async () => {
    root.render(
      <PricingGrid
        locale={locale}
        labels={labelMap(locale, PRICING_LABELS)}
        tiers={tiers}
        tiersAlt={tiersAlt}
        downloadHref={`/${locale}/download`}
        contactHref={`/${locale}/support`}
      />,
    );
  });

  return {
    container,
    unmount: async () => {
      await act(async () => {
        root.unmount();
      });
      container.remove();
    },
  };
}

describe('PricingGrid Component', () => {
  beforeEach(() => {
    sessionStorage.clear();
    localStorage.clear();
    setSearch('');
  });

  it('renders annual pricing by default ($99 for Pro)', async () => {
    const { container, unmount } = await renderGrid('en');
    expect(container.textContent).toContain('Pro');
    expect(container.textContent).toContain('$99');
    expect(container.textContent).toContain('Download free');
    await unmount();
  });

  it('switches to monthly pricing when monthly toggle is clicked', async () => {
    const { container, unmount } = await renderGrid('en');
    const monthlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Monthly'));
    expect(monthlyBtn).toBeDefined();

    await act(async () => {
      monthlyBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });

    expect(container.textContent).toContain('$9.99');
    await unmount();
  });

  it('renders IDR pricing when locale is id', async () => {
    const { container, unmount } = await renderGrid('id', mockTiersIDR);
    expect(container.textContent).toContain('Rp 990.000');
    expect(container.textContent).toContain('Unduh gratis');
    await unmount();
  });

  it('renders free tier download link correctly', async () => {
    const { container, unmount } = await renderGrid('en');
    const downloadLink = container.querySelector('a[href="/en/download"]');
    expect(downloadLink).not.toBeNull();
    expect(downloadLink?.textContent).toContain('Download free');
    await unmount();
  });

  it('marks the highlighted (popular) tier with the badge', async () => {
    const { container, unmount } = await renderGrid('en');
    expect(container.textContent).toContain('Popular');
    // The highlighted tier's card carries the primary-border class.
    const article = container.querySelector('article[id="pro"]');
    expect(article?.className).toContain('border-primary');
    await unmount();
  });

  it('applies the monthly A/B price variant when ?ab=pro_price is set', async () => {
    // C4.1: the ?ab=pro_price URL param swaps Pro monthly to the $7.99
    // variant (variantPriceId) so the split is visible to the user.
    Object.defineProperty(window, 'location', {
      value: { search: '?ab=pro_price' },
      writable: true,
      configurable: true,
    });
    const { container, unmount } = await renderGrid('en');
    try {
      const monthlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Monthly'));
      await act(async () => {
        monthlyBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      expect(container.textContent).toContain('$7.99');
    } finally {
      await unmount();
    }
  });

  it('suppresses the A/B variant on the id (Midtrans) route', async () => {
    // D3: the variant is not plumbed to Midtrans — displaying Rp 79.000
    // while Snap charges the map amount (Rp 99.000) would misprice.
    Object.defineProperty(window, 'location', {
      value: { search: '?ab=pro_price' },
      writable: true,
      configurable: true,
    });
    const { container, unmount } = await renderGrid('id', mockTiersIDR);
    try {
      const monthlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Bulanan'));
      await act(async () => {
        monthlyBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      expect(container.textContent).toContain('Rp 99.000');
      expect(container.textContent).not.toContain('Rp 79.000');
    } finally {
      await unmount();
    }
  });

  it('shows the billed-yearly note only on the yearly selection', async () => {
    const { container, unmount } = await renderGrid('en');
    try {
      // Yearly (default) shows the note for paid, non-enterprise tiers.
      expect(container.textContent).toContain('Billed yearly');
      // Switching to monthly hides it.
      const monthlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Monthly'));
      await act(async () => {
        monthlyBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      expect(container.textContent).not.toContain('Billed yearly');
    } finally {
      await unmount();
    }
  });

  it('toggles aria-pressed on the billing buttons', async () => {
    const { container, unmount } = await renderGrid('en');
    try {
      const monthlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Monthly'));
      const yearlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Yearly'));
      expect(yearlyBtn?.getAttribute('aria-pressed')).toBe('true');
      expect(monthlyBtn?.getAttribute('aria-pressed')).toBe('false');
      await act(async () => {
        monthlyBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      });
      expect(monthlyBtn?.getAttribute('aria-pressed')).toBe('true');
      expect(yearlyBtn?.getAttribute('aria-pressed')).toBe('false');
    } finally {
      await unmount();
    }
  });
});

describe('PricingGrid visual parity + a11y (Batch 4 lane C)', () => {
  beforeEach(() => {
    sessionStorage.clear();
    localStorage.clear();
    setSearch('');
  });

  it('names inclusion in words for screen readers, not only glyphs', async () => {
    const { container, unmount } = await renderGrid('en');
    const srWords = Array.from(container.querySelectorAll('.sr-only')).map((el) => el.textContent);
    expect(srWords).toContain('Included:');
    expect(srWords).toContain('Not included:');
    await unmount();
  });

  it('gives the billing toggle a 44px target without dimming the inactive label', async () => {
    const { container, unmount } = await renderGrid('en');
    const monthlyBtn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Monthly'));
    expect(monthlyBtn?.className).toContain('min-h-11');
    expect(monthlyBtn?.className).not.toContain('opacity-50');
    await unmount();
  });

  it('renders tabular prices that can wrap the period instead of overflowing the xl column', async () => {
    const { container, unmount } = await renderGrid('id', mockTiersIDR);
    const price = Array.from(container.querySelectorAll('p')).find((el) => el.textContent?.includes('Rp 990.000'));
    expect(price?.className).toContain('tabular-nums');
    expect(price?.className).toContain('flex-wrap');
    expect(price?.className).not.toContain('whitespace-nowrap');
    await unmount();
  });

  it('aligns free/enterprise CTAs to the preview card h-11 height', async () => {
    const { container, unmount } = await renderGrid('en');
    const downloadLink = container.querySelector('a[href="/en/download"]');
    expect(downloadLink?.className).toContain('h-11');
    await unmount();
  });
});

describe('pricing/download source parity (astro surfaces)', () => {
  const read = (rel: string) => readFileSync(join(import.meta.dirname, rel), 'utf-8');

  it('preview card shares the grid card dialect', () => {
    const src = read('../PricingPreviewCard.astro');
    expect(src).toContain('rounded-2xl');
    expect(src).toContain('border-2 border-primary');
    expect(src).toContain('text-2xl font-bold tabular-nums');
    expect(src).toContain("pricingPage.included");
    expect(src).toContain("pricingPage.notIncluded");
    expect(src).toContain('sr-only');
  });

  it('pricing and download h1s use the polished treatment', () => {
    for (const rel of ['../../pages/[locale]/pricing.astro', '../../pages/[locale]/download.astro']) {
      expect(read(rel)).toContain('<h1 class="text-4xl font-bold tracking-tight sm:text-5xl">');
    }
  });

  it('pricing page passes the alt-region tiers to the grid', () => {
    const src = read('../../pages/[locale]/pricing.astro');
    expect(src).toContain('tiersAlt={');
  });

  it('only the ready download platform card lifts on hover', () => {
    const src = read('../../pages/[locale]/download.astro');
    expect(src).toContain("p.ready ? 'hover:border-ink/20 hover:shadow-md hover:-translate-y-0.5'");
  });
});

describe('PricingGrid region-following display + bundle (Batch 2 lane A)', () => {
  beforeEach(() => {
    sessionStorage.clear();
    localStorage.clear();
    setSearch('');
  });

  const clickMonthly = async (container: HTMLElement, label: string) => {
    const btn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes(label));
    await act(async () => {
      btn?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
  };

  it('EN page with region id displays Rp prices (the currency Midtrans charges)', async () => {
    localStorage.setItem('oz_region', 'id');
    const { container, unmount } = await renderGrid('en');
    // Money follows the charged region; card copy stays English.
    expect(container.textContent).toContain('Rp 990.000');
    expect(container.textContent).toContain('Rp 490.000');
    // Dual-rendered money: the USD span exists but CSS hides it under
    // html[data-region=id] (first-paint selection, probed in browser).
    expect(document.documentElement.dataset.region).toBe('id');
    expect(container.querySelector('article[id="pro"] [data-money="id"]')?.textContent).toBe('Rp 990.000');
    expect(container.textContent).toContain('For growing businesses.');
    expect(container.textContent).toContain('/year');
    await unmount();
  });

  it('ID page with region global displays USD prices (the currency Paddle charges)', async () => {
    localStorage.setItem('oz_region', 'global');
    const { container, unmount } = await renderGrid('id');
    expect(container.textContent).toContain('$99');
    expect(container.textContent).toContain('$49.90');
    expect(document.documentElement.dataset.region).toBe('global');
    expect(container.querySelector('article[id="pro"] [data-money="global"]')?.textContent).toBe('$99');
    expect(container.textContent).toContain('Untuk bisnis berkembang.');
    expect(container.textContent).toContain('/tahun');
    await unmount();
  });

  it('suppresses the A/B variant on EN page when region is id', async () => {
    localStorage.setItem('oz_region', 'id');
    setSearch('?ab=pro_price');
    const { container, unmount } = await renderGrid('en');
    await clickMonthly(container, 'Monthly');
    expect(container.textContent).toContain('Rp 99.000');
    expect(container.textContent).not.toContain('$7.99');
    expect(container.textContent).not.toContain('Rp 79.000');
    await unmount();
  });

  it('keeps the A/B variant active on EN page when region is global', async () => {
    localStorage.setItem('oz_region', 'global');
    setSearch('?ab=pro_price');
    const { container, unmount } = await renderGrid('en');
    await clickMonthly(container, 'Monthly');
    expect(container.textContent).toContain('$7.99');
    await unmount();
  });

  it('ignores an unrecognized ?ab= value', async () => {
    setSearch('?ab=pro_price_evil');
    const { container, unmount } = await renderGrid('en');
    await clickMonthly(container, 'Monthly');
    expect(container.textContent).toContain('$9.99');
    expect(container.textContent).not.toContain('$7.99');
    await unmount();
  });

  it('bundle toggle swaps price, checkout bundle and price id on the Plus card', async () => {
    const { container, unmount } = await renderGrid('en');
    const plus = container.querySelector('article[id="plus"]');
    expect(plus?.textContent).toContain('$49.90');
    const toggle = Array.from(plus?.querySelectorAll('button') ?? []).find((b) =>
      b.textContent?.includes('Restaurant Starter bundle'),
    );
    expect(toggle).toBeDefined();
    expect(toggle?.getAttribute('aria-pressed')).toBe('false');

    await act(async () => {
      toggle?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(toggle?.getAttribute('aria-pressed')).toBe('true');
    expect(plus?.textContent).toContain('$79.90');
    expect(plus?.querySelector('[data-bundle="restaurant_starter"]')).not.toBeNull();
    expect(plus?.querySelector('[data-price-id="pri_plus_bundle_yearly"]')).not.toBeNull();

    await clickMonthly(container, 'Monthly');
    expect(plus?.textContent).toContain('$7.99');
    expect(plus?.querySelector('[data-price-id="pri_plus_bundle_monthly"]')).not.toBeNull();

    await act(async () => {
      toggle?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(toggle?.getAttribute('aria-pressed')).toBe('false');
    expect(plus?.textContent).toContain('$4.99');
    expect(plus?.querySelector('[data-bundle]')).toBeNull();
    await unmount();
  });

  it('bundle prices follow the charged region too (EN page, region id)', async () => {
    localStorage.setItem('oz_region', 'id');
    const { container, unmount } = await renderGrid('en');
    const plus = container.querySelector('article[id="plus"]');
    const toggle = Array.from(plus?.querySelectorAll('button') ?? []).find((b) =>
      b.textContent?.includes('Restaurant Starter bundle'),
    );
    await act(async () => {
      toggle?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(plus?.textContent).toContain('Rp 750.000');
    expect(plus?.querySelector('[data-bundle="restaurant_starter"]')).not.toBeNull();
    await unmount();
  });

  it('?bundle=restaurant_starter preselects the bundle toggle', async () => {
    setSearch('?bundle=restaurant_starter');
    const { container, unmount } = await renderGrid('en');
    const plus = container.querySelector('article[id="plus"]');
    const toggle = Array.from(plus?.querySelectorAll('button') ?? []).find((b) =>
      b.textContent?.includes('Restaurant Starter bundle'),
    );
    expect(toggle?.getAttribute('aria-pressed')).toBe('true');
    expect(plus?.textContent).toContain('$79.90');
    await unmount();
  });
});

describe('PricingGrid first-paint region money (hydration flash fix)', () => {
  beforeEach(() => {
    sessionStorage.clear();
    localStorage.clear();
    setSearch('');
    delete document.documentElement.dataset.region;
  });

  it('dual-renders locale + alt money, CSS-selected by html[data-region]', async () => {
    const { container, unmount } = await renderGrid('en');
    const pro = container.querySelector('article[id="pro"]');
    const localeMoney = pro?.querySelector('[data-money="global"]');
    const altMoney = pro?.querySelector('[data-money="id"]');
    // No-JS / no stored region: locale money visible, alt money hidden.
    expect(localeMoney?.textContent).toBe('$99');
    expect(localeMoney?.className).toContain('[[data-region=id]_&]:hidden');
    expect(altMoney?.textContent).toBe('Rp 990.000');
    expect(altMoney?.className).toContain('hidden');
    expect(altMoney?.className).toContain('[[data-region=id]_&]:inline');
    await unmount();
  });

  it('mirrors the selection classes on the id locale', async () => {
    const { container, unmount } = await renderGrid('id');
    const pro = container.querySelector('article[id="pro"]');
    expect(pro?.querySelector('[data-money="id"]')?.className).toContain(
      '[[data-region=global]_&]:hidden',
    );
    const altMoney = pro?.querySelector('[data-money="global"]');
    expect(altMoney?.textContent).toBe('$99');
    expect(altMoney?.className).toContain('[[data-region=global]_&]:inline');
    await unmount();
  });

  it('syncs html[data-region] with the effective charged region', async () => {
    localStorage.setItem('oz_region', 'id');
    const { unmount } = await renderGrid('en');
    expect(document.documentElement.dataset.region).toBe('id');
    await unmount();
  });

  it('SiteHead sets data-region before paint from validated oz_region', () => {
    const src = readFileSync(join(import.meta.dirname, '../SiteHead.astro'), 'utf-8');
    expect(src).toContain('localStorage.getItem(regionKey)');
    expect(src).toContain('REGION_STORAGE_KEY');
    expect(src).toContain('document.documentElement.dataset.region');
    expect(src).toContain('astro:after-swap');
  });
});

describe('PricingGrid A/B persistence + outcome events (Hour-1 lane A)', () => {
  beforeEach(() => {
    sessionStorage.clear();
    localStorage.clear();
    setSearch('');
  });

  const clickMonthly = async (container: HTMLElement) => {
    const btn = Array.from(container.querySelectorAll('button')).find((b) => b.textContent?.includes('Monthly'));
    await act(async () => { btn?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
  };

  it('returning visitor keeps the variant without the param', async () => {
    setSearch('?ab=pro_price');
    const first = await renderGrid('en');
    await first.unmount();
    setSearch('');
    const second = await renderGrid('en');
    await clickMonthly(second.container);
    expect(second.container.textContent).toContain('$7.99');
    await second.unmount();
  });

  it('explicit ?ab=control overrides the stored variant', async () => {
    localStorage.setItem('oz_ab_pro_price', 'pro_price');
    setSearch('?ab=control');
    const { container, unmount } = await renderGrid('en');
    await clickMonthly(container);
    expect(container.textContent).toContain('$9.99');
    expect(container.textContent).not.toContain('$7.99');
    expect(localStorage.getItem('oz_ab_pro_price')).toBe('control');
    await unmount();
  });

  it('stored variant stays suppressed on the id region', async () => {
    localStorage.setItem('oz_ab_pro_price', 'pro_price');
    localStorage.setItem('oz_region', 'id');
    const { container, unmount } = await renderGrid('en');
    await clickMonthly(container);
    expect(container.textContent).toContain('Rp 99.000');
    expect(container.textContent).not.toContain('$7.99');
    await unmount();
  });

  it('records one pricing_view and bundle_toggle events locally', async () => {
    setSearch('?ab=pro_price');
    const { container, unmount } = await renderGrid('en');
    const plus = container.querySelector('article[id="plus"]');
    const toggle = Array.from(plus?.querySelectorAll('button') ?? []).find((b) =>
      b.textContent?.includes('Restaurant Starter bundle'),
    );
    await act(async () => { toggle?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    const events = readPricingEvents();
    expect(events.filter((e) => e.type === 'pricing_view')).toEqual([
      expect.objectContaining({ variant: 'pro_price', region: 'global', locale: 'en' }),
    ]);
    expect(events.filter((e) => e.type === 'bundle_toggle')).toEqual([
      expect.objectContaining({ bundle: 'restaurant_starter', selected: true, variant: 'pro_price' }),
    ]);
    await unmount();
  });

  it('region switcher flips currency, persists oz_region, and syncs data-region', async () => {
    const { container, unmount } = await renderGrid('en');
    const group = container.querySelector('[role="group"][aria-label="Region"]');
    expect(group).not.toBeNull();
    const idBtn = Array.from(group!.querySelectorAll('button')).find((b) => b.textContent?.includes('Indonesia'));
    const globalBtn = Array.from(group!.querySelectorAll('button')).find((b) => b.textContent?.includes('Global'));
    expect(globalBtn?.getAttribute('aria-pressed')).toBe('true');
    expect(idBtn?.className).toContain('min-h-11');
    await act(async () => { idBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    expect(localStorage.getItem('oz_region')).toBe('id');
    expect(document.documentElement.dataset.region).toBe('id');
    expect(idBtn?.getAttribute('aria-pressed')).toBe('true');
    expect(container.textContent).toContain('Prices in rupiah (Rp), paid via Midtrans.');
    // Checkout CTA leaves the Paddle-unavailable state for the Midtrans route.
    expect(container.textContent).not.toContain("isn't available to purchase online yet");
    await act(async () => { globalBtn?.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
    expect(localStorage.getItem('oz_region')).toBe('global');
    expect(document.documentElement.dataset.region).toBe('global');
    expect(container.textContent).toContain("Prices in US dollars (USD). Online checkout via Paddle isn't available yet.");
    await unmount();
  });

  it('region switcher is keyboard operable (native buttons, arrow moves selection)', async () => {
    const { container, unmount } = await renderGrid('id', mockTiersIDR);
    const group = container.querySelector('[role="group"]');
    const buttons = Array.from(group!.querySelectorAll('button'));
    expect(buttons).toHaveLength(2);
    // Roving tabindex: only the selected region is a tab stop.
    expect(buttons.map((b) => b.tabIndex)).toEqual([0, -1]);
    buttons[0].focus();
    await act(async () => {
      buttons[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    });
    expect(localStorage.getItem('oz_region')).toBe('global');
    expect(document.activeElement).toBe(buttons[1]);
    expect(buttons.map((b) => b.tabIndex)).toEqual([-1, 0]);
    await act(async () => {
      buttons[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
    });
    expect(localStorage.getItem('oz_region')).toBe('id');
    expect(document.activeElement).toBe(buttons[0]);
    await act(async () => {
      buttons[0].dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    });
    expect(localStorage.getItem('oz_region')).toBe('global');
    expect(document.activeElement).toBe(buttons[1]);
    await unmount();
  });
});
