/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// Unit tests for the POS promotions picker eligibility filter (PROMO-5,
// flipped by PROMO-3: every engine kind is selectable at checkout).
import { describe, expect, it } from 'vitest';
import { evaluatePromotionEligibility } from '../features/sales/promotionEligibility';
import type { Promotion } from '../api/promotions';

function promo(overrides: Partial<Promotion>): Promotion {
  return {
    id: 'p1',
    name: 'Test Promo',
    description: '',
    promo_type: 'percentage',
    value_minor: 10,
    min_qty: null,
    trigger_sku: null,
    reward_sku: null,
    reward_qty: null,
    starts_at: null,
    ends_at: null,
    min_order_minor: 0,
    category_id: null,
    active: true,
    created_at: '2026-01-01T00:00:00.000Z',
    updated_at: '2026-01-01T00:00:00.000Z',
    ...overrides,
  };
}

describe('evaluatePromotionEligibility', () => {
  it('marks an in-scope percentage promotion eligible', () => {
    const result = evaluatePromotionEligibility([promo({})], 50_000);
    expect(result).toHaveLength(1);
    expect(result[0]).toMatchObject({ kind: 'eligible' });
  });

  it('marks fixed_amount and buy_x_get_y eligible (PROMO-3 checkout integration)', () => {
    const result = evaluatePromotionEligibility(
      [promo({ promo_type: 'fixed_amount' }), promo({ promo_type: 'buy_x_get_y' })],
      50_000,
    );
    expect(result.map((r) => r.kind)).toEqual(['eligible', 'eligible']);
  });

  it('rejects percentage promotions whose minimum order exceeds the subtotal', () => {
    const result = evaluatePromotionEligibility([promo({ min_order_minor: 100_000 })], 50_000);
    expect(result[0]).toMatchObject({ kind: 'below-min-order' });
  });

  it('rejects fixed_amount promotions whose minimum order exceeds the subtotal', () => {
    const result = evaluatePromotionEligibility(
      [promo({ promo_type: 'fixed_amount', min_order_minor: 100_000 })],
      50_000,
    );
    expect(result[0]).toMatchObject({ kind: 'below-min-order' });
  });

  it('allows a percentage promotion exactly at its minimum order', () => {
    const result = evaluatePromotionEligibility([promo({ min_order_minor: 50_000 })], 50_000);
    expect(result[0]).toMatchObject({ kind: 'eligible' });
  });

  it('guards against out-of-range percentage values (PROMO-1 backstop)', () => {
    const result = evaluatePromotionEligibility(
      [promo({ value_minor: 0 }), promo({ value_minor: 150 })],
      50_000,
    );
    expect(result.map((r) => r.kind)).toEqual(['invalid-value', 'invalid-value']);
  });

  it('does not offer a fixed or buy-x-get-y promotion with a negative value', () => {
    // The engine refuses a negative value_minor for EVERY promo type with a
    // Validation error (promotion_engine.rs), but the value backstop above
    // only ran for percentage. A negative fixed/BXGY row was therefore
    // offered, selected, and only refused at checkout mid-sale.
    const result = evaluatePromotionEligibility(
      [
        promo({ promo_type: 'fixed_amount', value_minor: -500 }),
        promo({ promo_type: 'buy_x_get_y', value_minor: -5 }),
      ],
      50_000,
    );
    expect(result.map((r) => r.kind)).toEqual(['invalid-value', 'invalid-value']);
  });
});

// PROMO-PICKER-OFFERS-DEAD-PROMOTIONS-01. The picker reads the unfiltered
// `list_promotions` result, and the engine (`compute_discount`) refuses an
// inactive, not-yet-started or expired promotion with a Validation error — so
// before this fix the cashier could select one that the checkout then refused
// mid-sale. `nowMs` is injected so the boundaries are deterministic.
describe('evaluatePromotionEligibility — schedule and active gate', () => {
  const noon = Date.parse('2026-06-15T12:00:00.000Z');

  it('does not offer an inactive promotion', () => {
    const result = evaluatePromotionEligibility([promo({ active: false })], 50_000, noon);
    expect(result[0]).toMatchObject({ kind: 'inactive' });
  });

  it('does not offer a promotion that has not started yet', () => {
    const result = evaluatePromotionEligibility(
      [promo({ starts_at: '2026-07-01T00:00:00.000Z' })],
      50_000,
      noon,
    );
    expect(result[0]).toMatchObject({ kind: 'not-started' });
  });

  it('does not offer a promotion whose window has ended', () => {
    const result = evaluatePromotionEligibility(
      [promo({ ends_at: '2026-06-14T23:59:59.000Z' })],
      50_000,
      noon,
    );
    expect(result[0]).toMatchObject({ kind: 'expired' });
  });

  it('offers a promotion inside its window', () => {
    const result = evaluatePromotionEligibility(
      [promo({ starts_at: '2026-06-01T00:00:00.000Z', ends_at: '2026-06-30T23:59:59.000Z' })],
      50_000,
      noon,
    );
    expect(result[0]).toMatchObject({ kind: 'eligible' });
  });

  it('does not offer an unparseable window (fail closed, the engine would refuse)', () => {
    const result = evaluatePromotionEligibility(
      [promo({ starts_at: 'not-a-date' })],
      50_000,
      noon,
    );
    expect(result[0]).toMatchObject({ kind: 'not-started' });
  });
});

