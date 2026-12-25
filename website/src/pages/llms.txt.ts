import type { APIRoute } from 'astro';
import { getCollection } from 'astro:content';
import en from '../i18n/en.json';
import id from '../i18n/id.json';
import { pricingFor } from '../content/pricing';
import type { PricingTier } from '../content/pricing/types';
import {
  LANDING_BY_SLUG,
  LLMS_LOCALES,
  LLMS_PAGE_SLUGS,
  PAGE_LABELS_BY_LOCALE,
  PLATFORM_TRUTH,
  VERTICAL_BY_SLUG,
  type LlmsLocale,
} from '../lib/llms-pages';
import { guidePath, guideHubPath } from '../lib/guides';

export const prerender = true;

type Faq = { q: string; a: string };

type LocaleJson = {
  meta: { description: string };
  support: { faq: Faq[] };
  pageDesc: Record<string, string>;
  landing: Record<'gratis' | 'murah' | 'qris' | 'android', { title: string; description: string }>;
  vertical: Record<string, { label: string; tagline: string } | string>;
};

const SITE = 'https://kasir.mu';
const COPY: Record<LlmsLocale, LocaleJson> = {
  id: id as unknown as LocaleJson,
  en: en as unknown as LocaleJson,
};

/** Section headings per locale; the page/doc/guide lists are collection-driven. */
const SECTIONS: Record<
  LlmsLocale,
  { pages: string; pricing: string; faq: string; docs: string; docsHub: string; guides: string; guidesHub: string }
> = {
  id: {
    pages: 'Halaman',
    pricing: 'Harga (IDR)',
    faq: 'Pertanyaan umum',
    docs: 'Dokumentasi',
    docsHub: 'Dokumentasi Pengguna',
    guides: 'Panduan',
    guidesHub: 'Pusat Panduan',
  },
  en: {
    pages: 'Pages (English)',
    pricing: 'Pricing (USD)',
    faq: 'Frequently asked questions',
    docs: 'Documentation',
    docsHub: 'User Documentation',
    guides: 'Guides',
    guidesHub: 'Guides Hub',
  },
};

function faqBlock(faq: Faq[]): string {
  return faq.map((f) => `- ${f.q}\n  ${f.a}`).join('\n');
}

/** `kasir-gratis` → `Kasir Gratis`. Fallback so an unlabelled page still reads. */
function humanize(slug: string): string {
  return slug
    .split('-')
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ');
}

/** Canonical URL, always with the trailing slash (the 307 target). */
function urlFor(locale: LlmsLocale, slug: string): string {
  return slug === '' ? `${SITE}/${locale}/` : `${SITE}/${locale}/${slug}/`;
}

async function localeBlock(locale: LlmsLocale): Promise<string> {
  const t = COPY[locale];
  const labels = PAGE_LABELS_BY_LOCALE[locale];
  const s = SECTIONS[locale];

  const vertical = (slug: string) => {
    const key = VERTICAL_BY_SLUG[slug];
    const entry = key ? t.vertical[key] : undefined;
    return typeof entry === 'object' ? entry : undefined;
  };

  const labelFor = (slug: string): string => {
    const landingKey = LANDING_BY_SLUG[slug];
    if (landingKey) return t.landing[landingKey].title;
    const v = vertical(slug);
    if (v) return v.label;
    // Nested pages are keyed by leaf in i18n (`legal/privacy` → `privacy`).
    const leaf = slug.split('/').pop() ?? slug;
    return labels[slug] ?? labels[leaf] ?? humanize(leaf);
  };

  const noteFor = (slug: string): string => {
    const landingKey = LANDING_BY_SLUG[slug];
    if (landingKey) return t.landing[landingKey].description;
    const v = vertical(slug);
    if (v) return v.tagline;
    const leaf = slug.split('/').pop() ?? slug;
    return t.pageDesc[slug] ?? t.pageDesc[leaf] ?? '';
  };

  const pages = LLMS_PAGE_SLUGS.map((slug) => {
    const note = noteFor(slug);
    return `- [${labelFor(slug)}](${urlFor(locale, slug)})${note ? `: ${note}` : ''}`;
  }).join('\n');

  // Docs come from the content collection, so the list cannot drift from the
  // pages that actually exist. Order mirrors the on-site sidebar
  // ([locale]/docs/[...slug].astro): category, then frontmatter `order`.
  const docs = (await getCollection('docs')).filter((d) => d.id.startsWith(`${locale}/`));
  const categoryOrder = ['gettingStarted', 'guides', 'reference'] as const;
  const docsList = categoryOrder
    .flatMap((category) =>
      docs.filter((d) => d.data.category === category).sort((a, b) => a.data.order - b.data.order),
    )
    .map((d) => {
      const slug = d.id.slice(locale.length + 1);
      const desc = d.data.description ? `: ${d.data.description}` : '';
      return `- [${d.data.title}](${SITE}/${locale}/docs/${slug}/)${desc}`;
    })
    .join('\n');

  // Guides come from the guides content collection — every pair, both locales.
  const guides = (await getCollection('guides')).filter((g) => g.id.startsWith(`${locale}/`));
  const guidesList = guides
    .sort((a, b) => (a.data.order ?? 0) - (b.data.order ?? 0))
    .map((g) => {
      const slug = g.id.slice(locale.length + 1);
      const desc = g.data.description ? `: ${g.data.description}` : '';
      return `- [${g.data.title}](${SITE}${guidePath(locale, slug)})${desc}`;
    })
    .join('\n');

  const tiers = pricingFor(locale)
    .map((p: PricingTier) => `- ${p.name}: ${p.prices.monthly.price} ${p.prices.monthly.period} — ${p.description}`)
    .join('\n');

  return `## ${s.pages}
${pages}

## ${s.pricing}
${tiers}

## ${s.faq}
${faqBlock(t.support.faq)}

## ${s.docs}
- [${s.docsHub}](${SITE}/${locale}/docs/)
${docsList}

## ${s.guides}
- [${s.guidesHub}](${SITE}${guideHubPath(locale)})
${guidesList}`;
}

export const GET: APIRoute = async () => {
  const blocks = await Promise.all(LLMS_LOCALES.map(localeBlock));
  const body = `# kasir.mu
> ${COPY.id.meta.description}
> ${PLATFORM_TRUTH.id}
> ${COPY.en.meta.description}
> ${PLATFORM_TRUTH.en}
> Juga ditulis kasirmu atau kasir mu. Also written kasirmu or kasir mu.
> Full text (all guides, docs, and pricing, Indonesian + English): ${SITE}/llms-full.txt

${blocks.join('\n\n')}
`;

  return new Response(body, {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
};
