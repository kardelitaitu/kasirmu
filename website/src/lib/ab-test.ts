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
 * pricing_view / bundle_toggle / checkout_click so the experiment has an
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

export type PricingEvent =
  | { type: 'pricing_view'; variant: AbAssignment | null; region: Region; locale: string; ts: number }
  | { type: 'bundle_toggle'; bundle: string; selected: boolean; variant: AbAssignment | null; ts: number }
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
export type PricingEventInput =
  | Omit<Extract<PricingEvent, { type: 'pricing_view' }>, 'ts'>
  | Omit<Extract<PricingEvent, { type: 'bundle_toggle' }>, 'ts'>
  | Omit<Extract<PricingEvent, { type: 'checkout_click' }>, 'ts'>;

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
