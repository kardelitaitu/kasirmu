// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import PricingGrid, { PRICING_LABELS } from '../PricingGrid';
import type { PricingTier } from '../../content/pricing/types';
import { labelMap } from '../../i18n';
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

async function renderGrid(
  locale = 'en',
  tiers = locale === 'id' ? mockTiersIDR : mockTiersUSD,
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

  it('only the ready download platform card lifts on hover', () => {
    const src = read('../../pages/[locale]/download.astro');
    expect(src).toContain("p.ready ? 'hover:border-ink/20 hover:shadow-md hover:-translate-y-0.5'");
  });
});
