// Pure eligibility filter for the POS promotions picker (PROMO-5/PROMO-3).
// Kept out of PromotionsModal.tsx so the component file stays a
// fast-refresh-clean component module.
import type { Promotion } from '@/api/promotions';

/**
 * Why a promotion is (or is not) applicable to the current cart.
 * With the checkout promotion integration (PROMO-3) every engine kind is
 * selectable: the picker accumulates promotion ids and the backend engine
 * applies them against the post-tax sale at checkout (percentage, fixed
 * amount, and buy-x-get-y alike), so there is no longer a
 * `not-applicable-type` bucket — only the min-order gate (and the
 * value backstop) remain.
 */
export type PromotionEligibility =
  | { promo: Promotion; kind: 'eligible' }
  | { promo: Promotion; kind: 'below-min-order' }
  | { promo: Promotion; kind: 'invalid-value' }
  | { promo: Promotion; kind: 'inactive' }
  | { promo: Promotion; kind: 'not-started' }
  | { promo: Promotion; kind: 'expired' };

/**
 * Pure eligibility filter (exported for tests): promotions whose minimum
 * order is met are eligible; everything else is shown with the reason it
 * is not applicable. The 1..=100 value bound stays as a client-side
 * backstop for percentage promotions, duplicating the backend validation.
 *
 * PROMO-PICKER-OFFERS-DEAD-PROMOTIONS-01: the list this runs on is the
 * unfiltered `list_promotions` result, and `compute_discount` (the backend
 * engine) refuses an inactive, not-yet-started or expired promotion with a
 * Validation error. Without these gates the picker offered a promotion the
 * checkout then refused mid-sale, after the cashier had told the customer
 * about the discount. `nowMs` is injected (default: the current clock) so the
 * window boundaries are deterministic in tests.
 *
 * An unparseable `starts_at`/`ends_at` fails CLOSED (`not-started`): the
 * engine rejects a malformed timestamp with a Validation error too, so
 * treating it as eligible would repeat the same mid-sale refusal.
 */
export function evaluatePromotionEligibility(
  promos: Promotion[],
  subtotalMinor: number,
  nowMs: number = Date.now(),
): PromotionEligibility[] {
  return promos.map((promo) => {
    if (!promo.active) {
      return { promo, kind: 'inactive' as const };
    }
    // The engine refuses a negative value_minor for every type, so the
    // backstop cannot be percentage-only: a negative fixed/BXGY row would
    // be offered here and refused at checkout. The 1..=100 bound stays
    // percentage-only (fixed values are minor units, BXGY over 100 is
    // capped by the engine rather than refused).
    if (
      promo.value_minor < 0
      || (promo.promo_type === 'percentage' && (promo.value_minor < 1 || promo.value_minor > 100))
    ) {
      return { promo, kind: 'invalid-value' as const };
    }
    const startsAt = promo.starts_at === null ? null : Date.parse(promo.starts_at);
    if (promo.starts_at !== null && (Number.isNaN(startsAt as number) || nowMs < (startsAt as number))) {
      return { promo, kind: 'not-started' as const };
    }
    const endsAt = promo.ends_at === null ? null : Date.parse(promo.ends_at);
    if (promo.ends_at !== null && (Number.isNaN(endsAt as number) || nowMs > (endsAt as number))) {
      return { promo, kind: 'expired' as const };
    }
    if (subtotalMinor < promo.min_order_minor) {
      return { promo, kind: 'below-min-order' as const };
    }
    return { promo, kind: 'eligible' as const };
  });
}
