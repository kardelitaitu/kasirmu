/**
 * @vitest-environment jsdom
 *
 * PROMO-FIXED-AMOUNT-MINOR-UNIT-01, picker half. A fixed-amount promotion's
 * `value_minor` is MONEY and `min_order_minor` always is, but this picker printed both
 * as bare integers ('500 off', 'Requires a minimum order of 2000'). On a USD store that
 * reads as $500 off a cart whose discount is $5.00, and the minimum order means nothing
 * at all to the cashier who has to explain it. The cashier-facing strings must carry the
 * sale currency, formatted the way every other money figure on the screen is.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import PromotionsModal from '@/features/sales/PromotionsModal';
import type { Promotion } from '@/api/promotions';

const SHAPES: Record<string, string> = {
  'pos-promotions-title': 'Promotions',
  'pos-promotions-toggle-aria': 'Toggle promotion { $name }',
  'pos-promotions-unavailable-aria': 'Promotion { $name } is not applicable',
  'pos-promotions-value-percent': '{ $value }% off',
  'pos-promotions-value-fixed': '{ $value } off',
  'pos-promotions-value-bxgy': 'Buy X get Y',
  'pos-promotions-min-order': 'Requires a minimum order of { $min }',
  'pos-promotions-not-applicable': 'Not applicable',
};

// ONE stable l10n object (a fresh one per render restarts the load effect forever).
const hoisted = vi.hoisted(() => ({
  l10n: {
    getString: (id: string, args?: Record<string, unknown>) =>
      (SHAPES_MIRROR[id] ?? id).replace(/\{ \$(\w+) \}/g, (_m, key: string) => String(args?.[key] ?? '')),
    bundles: [] as unknown[],
  },
}));
// The shape table cannot be referenced from a hoisted factory (TDZ), so it is repeated
// here in the form the factory can read.
const SHAPES_MIRROR: Record<string, string> = { ...SHAPES };

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({ l10n: hoisted.l10n }),
  Localized: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

const listPromotionsScoped = vi.fn();
vi.mock('@/api/promotions', () => ({
  listPromotionsScoped: (...args: unknown[]) => listPromotionsScoped(...args),
}));

function promo(over: Partial<Promotion> = {}): Promotion {
  return {
    id: 'p1', name: 'Five off', description: '', promo_type: 'fixed_amount',
    value_minor: 500, min_qty: null, trigger_sku: null, reward_sku: null, reward_qty: null,
    starts_at: null, ends_at: null, min_order_minor: 0, category_id: null, active: true,
    created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z',
    ...over,
  };
}

function renderModal(props: Partial<React.ComponentProps<typeof PromotionsModal>> = {}) {
  return render(
    <PromotionsModal
      open
      sessionToken="tok"
      subtotalMinor={10_000}
      currency="USD"
      onApply={vi.fn()}
      onClose={vi.fn()}
      {...props}
    />,
  );
}

beforeEach(() => {
  listPromotionsScoped.mockReset();
  listPromotionsScoped.mockResolvedValue([]);
});

describe('PromotionsModal — fixed-amount money is money', () => {
  it('renders a fixed discount in the sale currency, not as a raw integer', async () => {
    listPromotionsScoped.mockResolvedValue([promo({ value_minor: 500 })]);
    renderModal();

    const row = await screen.findByRole('checkbox');
    expect(row.textContent).toContain('$ 5.00');
    // The pre-fix render was the bare count, which a cashier reads as $500.
    expect(row.textContent).not.toContain('500 off');
  });

  it('renders the minimum order in the sale currency', async () => {
    listPromotionsScoped.mockResolvedValue([
      promo({ value_minor: 500, min_order_minor: 2_000 }),
    ]);
    renderModal({ subtotalMinor: 100 });

    const row = await screen.findByRole('checkbox');
    expect(row.textContent).toContain('$ 20.00');
    expect(row.textContent).not.toContain('2000');
  });

  it('keeps the percentage hint a percentage', async () => {
    listPromotionsScoped.mockResolvedValue([
      promo({ promo_type: 'percentage', value_minor: 15 }),
    ]);
    renderModal();

    const row = await screen.findByRole('checkbox');
    expect(row.textContent).toContain('15% off');
  });
});
