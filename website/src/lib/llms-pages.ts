/**
 * Public marketing pages advertised in `/llms.txt`, in reading order.
 *
 * Data rather than a filesystem walk, deliberately. A Vite glob import would
 * enumerate these automatically — and an earlier revision of this file did
 * exactly that — but `scripts/verify/verify-website-assets.py` treats ANY dynamic
 * resolver under `website/src` as grounds to disable its asset-orphan rule for
 * the entire tree (see its "KNOWN LIMIT" docstring: the rule is only safe to
 * enforce "while the reference style is provably static"). A glob here would
 * therefore silently switch off a gate that is currently active.
 *
 * The detector's regex is line-based and does NOT strip comments, so the glob
 * call must not appear literally in this file — not even in prose like this.
 * Describing it in words is enough.
 *
 * The rot guard lives in `src/__tests__/llms-txt-coverage.test.ts` instead: it
 * fails if this list and the pages on disk disagree, in either direction. That
 * is a louder guard than the glob was, and it costs no gate.
 *
 * Docs pages are NOT listed here — `llms.txt.ts` derives those from the `docs`
 * content collection, which cannot rot.
 */

/** Primary locale (listed first); llms.txt advertises both locales. */
export const LLMS_LOCALE = 'id';

/** Every locale llms.txt lists pages, docs, guides, pricing and FAQ for. */
export const LLMS_LOCALES = ['id', 'en'] as const;
export type LlmsLocale = (typeof LLMS_LOCALES)[number];

/**
 * Platform truth, stated verbatim at the top of llms.txt in both locales so
 * an LLM summarising the site cannot resurrect a stale platform claim.
 * macOS Apple Silicon pilot is live; Windows/Android/Linux are coming soon;
 * there is no iOS/iPad version (ADR-79 G7.1). Move this only with the copy.
 */
export const PLATFORM_TRUTH: Record<LlmsLocale, string> = {
  id: 'Platform: pilot macOS (Apple Silicon) tersedia sekarang (belum ditandatangani; Mac Intel belum didukung). Windows, Android, dan Linux segera hadir. Tidak ada versi iOS/iPad.',
  en: 'Platform: the macOS (Apple Silicon) pilot is available now (unsigned; Intel Macs not supported yet). Windows, Android, and Linux are coming soon. There is no iOS/iPad version.',
};

/**
 * Pages that exist on disk but must not be advertised — re-exported from
 * `src/lib/site.ts`, the single owner of that list (the sitemap filter and
 * the pages' own `noindex` derive from it too). Kept as a re-export rather
 * than a renamed import so existing imports of this module keep working.
 */
export { NON_PUBLIC_PAGES } from './site';

/** Ordered slugs. `''` is the locale home (`src/pages/[locale]/index.astro`). */
export const LLMS_PAGE_SLUGS = [
  '',
  'features',
  'pricing',
  'download',
  'support',
  'cara',
  'perbandingan',
  'warung',
  'cafe',
  'restaurant',
  'minimarket',
  'warehouse',
  'kasir-gratis',
  'kasir-murah',
  'kasir-qris',
  'aplikasi-kasir-android',
  'about',
  'media-kit',
  'contact',
  'legal/privacy',
  'legal/terms',
];

/**
 * Short labels for the pages that are not verticals or landings. A slug with no
 * entry falls back to a humanized leaf, so a newly added page still reads
 * sensibly instead of rendering an empty link.
 */
export const PAGE_LABELS: Record<string, string> = {
  '': 'Beranda',
  features: 'Fitur',
  pricing: 'Harga',
  download: 'Unduh',
  support: 'Dukungan',
  cara: 'Cara Pakai',
  perbandingan: 'Perbandingan',
  about: 'Tentang kami',
  'media-kit': 'Media Kit',
  contact: 'Kontak',
  'legal/privacy': 'Kebijakan Privasi',
  'legal/terms': 'Syarat & Ketentuan',
};

/** Vertical page slug → key in `id.json.vertical`. The two do not always match. */
export const VERTICAL_BY_SLUG: Record<string, string> = {
  cafe: 'kafe',
  restaurant: 'restoran',
  warung: 'warung',
  minimarket: 'minimarket',
  warehouse: 'warehouse',
};

/** Landing page slug → key in `id.json.landing`. */
export const LANDING_BY_SLUG: Record<string, 'gratis' | 'murah' | 'qris' | 'android'> = {
  'kasir-gratis': 'gratis',
  'kasir-murah': 'murah',
  'kasir-qris': 'qris',
  'aplikasi-kasir-android': 'android',
};

/** English labels for the same slugs (verticals/landings come from en.json). */
export const PAGE_LABELS_EN: Record<string, string> = {
  '': 'Home',
  features: 'Features',
  pricing: 'Pricing',
  download: 'Download',
  support: 'Support',
  cara: 'How-To Guides',
  perbandingan: 'Compare',
  about: 'About us',
  'media-kit': 'Media Kit',
  contact: 'Contact',
  'legal/privacy': 'Privacy Policy',
  'legal/terms': 'Terms & Conditions',
};

export const PAGE_LABELS_BY_LOCALE: Record<LlmsLocale, Record<string, string>> = {
  id: PAGE_LABELS,
  en: PAGE_LABELS_EN,
};
