import type { APIRoute } from 'astro';
import { getCollection } from 'astro:content';
import { pricingFor } from '../content/pricing';
import { guidePath } from '../lib/guides';

/**
 * /llms-full.txt — the full markdown corpus behind /llms.txt (the index).
 * Build-generated from the same content collections the site renders, so it
 * cannot drift from the published guides/docs; pricing comes from the same
 * catalogue the pricing page renders, both locales/currencies.
 *
 * Linked from the /llms.txt header; the coverage test pins that link.
 * Headers: noindex via public/_headers, same rationale as /llms.txt — a
 * robots.txt Disallow would hide that header and defeat the de-index.
 */
export const prerender = true;

const SITE = 'https://kasir.mu';
const LOCALES = ['id', 'en'] as const;
const CATEGORY_ORDER = ['gettingStarted', 'guides', 'reference'] as const;

function pricingBlock(locale: string): string {
  const heading = locale === 'id' ? '## Harga (IDR)' : '## Pricing (USD)';
  const tiers = pricingFor(locale).map((p) => {
    const features = p.features
      .filter((f) => f.included)
      .map((f) => `  - ${f.label}`)
      .join('\n');
    return [
      `### ${p.name}`,
      `${p.prices.monthly.price} ${p.prices.monthly.period} · ${p.prices.yearly.price} ${p.prices.yearly.period} — ${p.description}`,
      features,
    ]
      .filter(Boolean)
      .join('\n');
  });
  return `${heading}\n\n${tiers.join('\n\n')}`;
}

export const GET: APIRoute = async () => {
  const [docs, guides] = await Promise.all([getCollection('docs'), getCollection('guides')]);
  const parts: string[] = [
    '# kasir.mu — full text',
    '> Complete guides, documentation, and pricing for kasir.mu (also written kasirmu / kasir mu), in Indonesian and English. Index: https://kasir.mu/llms.txt',
  ];

  for (const locale of LOCALES) {
    parts.push(pricingBlock(locale));

    const localeGuides = guides
      .filter((g) => g.id.startsWith(`${locale}/`))
      .sort((a, b) => (a.data.order ?? 0) - (b.data.order ?? 0));
    parts.push(locale === 'id' ? '## Panduan' : '## Guides');
    for (const g of localeGuides) {
      const slug = g.id.slice(locale.length + 1);
      parts.push(
        `### ${g.data.title}\nSource: ${SITE}${guidePath(locale, slug)}\n\n${(g.body ?? '').trim()}`,
      );
    }

    const localeDocs = docs.filter((d) => d.id.startsWith(`${locale}/`));
    parts.push(locale === 'id' ? '## Dokumentasi' : '## Documentation');
    for (const category of CATEGORY_ORDER) {
      const inCategory = localeDocs
        .filter((d) => d.data.category === category)
        .sort((a, b) => a.data.order - b.data.order);
      for (const d of inCategory) {
        const slug = d.id.slice(locale.length + 1);
        parts.push(
          `### ${d.data.title}\nSource: ${SITE}/${locale}/docs/${slug}/\n\n${(d.body ?? '').trim()}`,
        );
      }
    }
  }

  return new Response(`${parts.join('\n\n')}\n`, {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
};
