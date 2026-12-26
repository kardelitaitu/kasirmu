import type { Region } from './region';

/**
 * Pricing A/B assignment + local outcome events (Hour-1, 2026-12-25).
 *
 * Assignment: the Pro price experiment is entered explicitly via
 * `?ab=pro_price` (variant) or `?ab=control` (control). The first explicit
 * value sticks in localStorage so a returning visitor keeps their bucket
 * across visits and across the sign-in round-trip; a later explicit param
 * overrides the stored one. No param + nothing stored = unassigned — this
 * module never buckets anyone on its own. Any other value (param or stored)
 * is ignored, never trusted through a cast. The variant price itself is
 * still only DISPLAYED/charged on the effective global region (PricingGrid
 * owns that rule; the id region charges via Midtrans, which has no variant
 * amount path).
 *
 * Outcome events: a tiny typed ring buffer in localStorage recording
 * pricing_view / bundle_toggle / checkout_click / download_click /
 * notify_click / pricing_cta_click so the funnel has an
 * outcome record before any analytics vendor exists.
 *
 * Privacy contract — what IS recorded: event type, timestamp, the A/B
 * assignment label (or null), region/locale codes, bundle id + on/off,
 * tier key, billing period, payment provider name. What is NOT recorded:
 * no name, email, phone, account/session id, IP, user agent, referrer,
 * full URL or query string, price amounts, or free-form text. Nothing
 * leaves the browser: there is no network call in this module. A future
 * vendor integration drains via readPricingEvents() + clearPricingEvents()
 * and must keep this field list — widening it is a privacy decision, not
 * a refactor.
 */

export type AbAssignment = 'pro_price' | 'control';

export const AB_ASSIGNMENT_KEY = 'oz_ab_pro_price';
export const PRICING_EVENTS_KEY = 'oz_pricing_events';
/** Ring-buffer cap: oldest events drop first. ~100 small objects. */
export const PRICING_EVENTS_MAX = 100;

function isAbAssignment(value: unknown): value is AbAssignment {
  return value === 'pro_price' || value === 'control';
}

/** Storage can throw (private mode, quota, disabled cookies): never break pricing. */
function storageGet(key: string): string | null {
  try {
    return typeof window === 'undefined' ? null : localStorage.getItem(key);
  } catch {
    return null;
  }
}
function storageSet(key: string, value: string): void {
  try {
    if (typeof window !== 'undefined') localStorage.setItem(key, value);
  } catch {
    /* assignment/events are best-effort; pricing must still render */
  }
}
function storageRemove(key: string): void {
  try {
    if (typeof window !== 'undefined') localStorage.removeItem(key);
  } catch {
    /* see storageSet */
  }
}

export function getStoredAbAssignment(): AbAssignment | null {
  const stored = storageGet(AB_ASSIGNMENT_KEY);
  return isAbAssignment(stored) ? stored : null;
}

/**
 * Resolve the visitor's assignment for this page load: an explicit valid
 * `?ab=` param wins and is persisted; otherwise the stored assignment;
 * otherwise null (unassigned).
 */
export function resolveAbAssignment(search: string): AbAssignment | null {
  const explicit = new URLSearchParams(search).get('ab');
  if (isAbAssignment(explicit)) {
    storageSet(AB_ASSIGNMENT_KEY, explicit);
    return explicit;
  }
  return getStoredAbAssignment();
}

export type FunnelPlatform = 'macos' | 'windows' | 'linux' | 'android';
export type PricingEvent =
  | { type: 'pricing_view'; variant: AbAssignment | null; region: Region; locale: string; ts: number }
  | { type: 'bundle_toggle'; bundle: string; selected: boolean; variant: AbAssignment | null; ts: number }
  | { type: 'download_click'; platform: FunnelPlatform; locale: string; variant: null; ts: number }
  | { type: 'notify_click'; platform: FunnelPlatform; locale: string; variant: null; ts: number }
  | { type: 'pricing_cta_click'; tier: string; destination: 'download' | 'contact'; variant: AbAssignment | null; ts: number }
  | {
      type: 'checkout_click';
      tier: string;
      provider: 'paddle' | 'midtrans';
      variant: AbAssignment | null;
      period: 'monthly' | 'yearly';
      bundle?: string;
      ts: number;
    };

/** Event as callers supply it; the timestamp is stamped here. */
export type PricingEventInput = PricingEvent extends infer E ? (E extends PricingEvent ? Omit<E, 'ts'> : never) : never;

function isVariantField(value: unknown): value is AbAssignment | null {
  return value === null || isAbAssignment(value);
}

/** Shape-check one stored entry; a hand-edited/corrupt blob yields no events. */
function isPricingEvent(value: unknown): value is PricingEvent {
  if (typeof value !== 'object' || value === null) return false;
  const e = value as Record<string, unknown>;
  if (typeof e.ts !== 'number' || !isVariantField(e.variant)) return false;
  switch (e.type) {
    case 'pricing_view':
      return (e.region === 'global' || e.region === 'id') && typeof e.locale === 'string';
    case 'bundle_toggle':
      return typeof e.bundle === 'string' && typeof e.selected === 'boolean';
    case 'download_click':
    case 'notify_click':
      return e.variant === null && typeof e.locale === 'string' &&
        (e.platform === 'macos' || e.platform === 'windows' || e.platform === 'linux' || e.platform === 'android');
    case 'pricing_cta_click':
      return typeof e.tier === 'string' && (e.destination === 'download' || e.destination === 'contact');
    case 'checkout_click':
      return (
        typeof e.tier === 'string' &&
        (e.provider === 'paddle' || e.provider === 'midtrans') &&
        (e.period === 'monthly' || e.period === 'yearly') &&
        (e.bundle === undefined || typeof e.bundle === 'string')
      );
    default:
      return false;
  }
}

export function readPricingEvents(): PricingEvent[] {
  const raw = storageGet(PRICING_EVENTS_KEY);
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter(isPricingEvent) : [];
  } catch {
    return [];
  }
}

export function recordPricingEvent(event: PricingEventInput, now: number = Date.now()): void {
  const events = [...readPricingEvents(), { ...event, ts: now } as PricingEvent].slice(-PRICING_EVENTS_MAX);
  storageSet(PRICING_EVENTS_KEY, JSON.stringify(events));
}

/** Drain point for a future analytics vendor: read, send, then clear. */
export function clearPricingEvents(): void {
  storageRemove(PRICING_EVENTS_KEY);
}

/**
 * Readout aggregation + export (pure, local-only).
 *
 * Honest-reading caveats — these numbers are a directional proxy, not an
 * experiment result:
 * - pricing_view is a page-view count, not unique visitors or impressions;
 *   one person reloading counts repeatedly, and there is no identity to
 *   dedupe by (by design — see the privacy contract above).
 * - checkout_click is purchase INTENT, not a purchase: no payment outcome
 *   is recorded, so clickThroughRate is clicks/views, never conversion to
 *   paid. Do not report it as a conversion rate.
 * - The variant label rides on yearly checkout clicks even though the
 *   variant price is monthly-only; segment by period before comparing
 *   buckets. Id-region events carry variant null (Midtrans has no variant
 *   amount path), so "unassigned" mixes never-assigned global visitors
 *   with the whole id region — viewsByRegion separates the view side, but
 *   clicks carry provider, not region.
 * - The ring buffer caps at PRICING_EVENTS_MAX and lives in one browser:
 *   totals truncate silently at the cap and never aggregate across people.
 *   This readout is for eyeballing a single browser / support session and
 *   for shaping the future vendor drain, not for deciding the experiment.
 */
export const PRICING_READOUT_CAVEATS: readonly string[] = [
  'pricing_view counts page views, not unique visitors or impressions; no dedupe identity exists.',
  'checkout_click is purchase intent, not a purchase; clickThroughRate is clicks per view, not paid conversion.',
  'Variant labels yearly clicks although the variant price is monthly-only; segment by period.',
  'Unassigned mixes never-assigned global visitors with id-region events (variant is null there).',
  `Local ring buffer only: capped at ${PRICING_EVENTS_MAX} events in one browser, totals truncate at the cap.`,
];

export type PricingVariantBucket = AbAssignment | 'unassigned';

export interface PricingVariantSummary {
  variant: PricingVariantBucket;
  views: number;
  viewsByRegion: Record<Region, number>;
  checkoutClicks: number;
  clicksByPeriod: Record<'monthly' | 'yearly', number>;
  clicksByProvider: Record<'paddle' | 'midtrans', number>;
  bundleSelected: number;
  bundleDeselected: number;
  /** clicks/views, or null when views is 0 (never NaN/Infinity). */
  clickThroughRate: number | null;
}

export interface PricingEventSummary {
  totalEvents: number;
  downloadClicks: number;
  notifyClicks: number;
  pricingCtaClicks: number;
  firstTs: number | null;
  lastTs: number | null;
  /** Always all three buckets, in pro_price/control/unassigned order. */
  byVariant: PricingVariantSummary[];
  caveats: readonly string[];
}

function emptyVariantSummary(variant: PricingVariantBucket): PricingVariantSummary {
  return {
    variant,
    views: 0,
    viewsByRegion: { global: 0, id: 0 },
    checkoutClicks: 0,
    clicksByPeriod: { monthly: 0, yearly: 0 },
    clicksByProvider: { paddle: 0, midtrans: 0 },
    bundleSelected: 0,
    bundleDeselected: 0,
    clickThroughRate: null,
  };
}

export function summarizePricingEvents(events: readonly PricingEvent[]): PricingEventSummary {
  const buckets: Record<PricingVariantBucket, PricingVariantSummary> = {
    pro_price: emptyVariantSummary('pro_price'),
    control: emptyVariantSummary('control'),
    unassigned: emptyVariantSummary('unassigned'),
  };
  let downloadClicks = 0, notifyClicks = 0, pricingCtaClicks = 0;
  let firstTs: number | null = null;
  let lastTs: number | null = null;
  for (const event of events) {
    firstTs = firstTs === null ? event.ts : Math.min(firstTs, event.ts);
    lastTs = lastTs === null ? event.ts : Math.max(lastTs, event.ts);
    const bucket = buckets[event.variant ?? 'unassigned'];
    switch (event.type) {
      case 'pricing_view':
        bucket.views += 1;
        bucket.viewsByRegion[event.region] += 1;
        break;
      case 'bundle_toggle':
        if (event.selected) bucket.bundleSelected += 1;
        else bucket.bundleDeselected += 1;
        break;
      case 'download_click': downloadClicks += 1; break;
      case 'notify_click': notifyClicks += 1; break;
      case 'pricing_cta_click': pricingCtaClicks += 1; break;
      case 'checkout_click':
        bucket.checkoutClicks += 1;
        bucket.clicksByPeriod[event.period] += 1;
        bucket.clicksByProvider[event.provider] += 1;
        break;
    }
  }
  const byVariant = [buckets.pro_price, buckets.control, buckets.unassigned];
  for (const bucket of byVariant) {
    bucket.clickThroughRate = bucket.views > 0 ? bucket.checkoutClicks / bucket.views : null;
  }
  return { totalEvents: events.length, downloadClicks, notifyClicks, pricingCtaClicks, firstTs, lastTs, byVariant, caveats: PRICING_READOUT_CAVEATS };
}

function csvCell(value: string | number | boolean | null | undefined): string {
  if (value === null || value === undefined) return '';
  const text = String(value);
  return /[",\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

function csvRow(cells: readonly (string | number | boolean | null | undefined)[]): string {
  return cells.map(csvCell).join(',');
}

/** Raw event export: exactly the recorded fields, nothing widened. */
export function pricingEventsToCsv(events: readonly PricingEvent[]): string {
  const rows = [csvRow(['type', 'ts', 'variant', 'region', 'locale', 'tier', 'provider', 'period', 'bundle', 'selected', 'platform', 'destination'])];
  for (const event of events) {
    rows.push(
      csvRow([
        event.type,
        event.ts,
        event.variant,
        event.type === 'pricing_view' ? event.region : null,
        event.type === 'pricing_view' || event.type === 'download_click' || event.type === 'notify_click' ? event.locale : null,
        event.type === 'checkout_click' || event.type === 'pricing_cta_click' ? event.tier : null,
        event.type === 'checkout_click' ? event.provider : null,
        event.type === 'checkout_click' ? event.period : null,
        event.type === 'bundle_toggle' ? event.bundle : event.type === 'checkout_click' ? (event.bundle ?? null) : null,
        event.type === 'bundle_toggle' ? event.selected : null,
        event.type === 'download_click' || event.type === 'notify_click' ? event.platform : null,
        event.type === 'pricing_cta_click' ? event.destination : null,
      ]),
    );
  }
  return `${rows.join('\n')}\n`;
}

export function pricingSummaryToCsv(summary: PricingEventSummary): string {
  const rows = [
    csvRow([
      'variant', 'views', 'views_global', 'views_id', 'checkout_clicks',
      'clicks_monthly', 'clicks_yearly', 'clicks_paddle', 'clicks_midtrans',
      'bundle_selected', 'bundle_deselected', 'click_through_rate',
    ]),
  ];
  for (const bucket of summary.byVariant) {
    rows.push(
      csvRow([
        bucket.variant, bucket.views, bucket.viewsByRegion.global, bucket.viewsByRegion.id,
        bucket.checkoutClicks, bucket.clicksByPeriod.monthly, bucket.clicksByPeriod.yearly,
        bucket.clicksByProvider.paddle, bucket.clicksByProvider.midtrans,
        bucket.bundleSelected, bucket.bundleDeselected, bucket.clickThroughRate,
      ]),
    );
  }
  return `${rows.join('\n')}\n`;
}

/**
 * JSON export bundling raw events + summary + caveats so the honesty notes
 * travel with the numbers. Deterministic for a given event list (no clock
 * read); callers wanting an export timestamp add it outside this module.
 */
export function pricingEventsToJson(events: readonly PricingEvent[]): string {
  return JSON.stringify(
    { events, summary: summarizePricingEvents(events), caveats: PRICING_READOUT_CAVEATS },
    null,
    2,
  );
}
