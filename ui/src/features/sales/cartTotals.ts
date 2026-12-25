//! The cart's money arithmetic, in one place.
//!
//! The POS footer, the "Save Tab" record and the retail hold all have to agree on
//! ONE figure: what the customer will be asked for. They did not. The footer
//! derives the payable total (discount, service charge, tip, plus an exclusive
//! tax), while the three [`holdCartScoped`] writers stamped the PRE-discount line
//! sum into the tab's `total_minor` — so a 10% discount made the tab badge, the
//! Open Bills list and the floor-plan bill quote more than the cart would charge
//! (OPEN-BILL-TOTAL-PRE-DISCOUNT-01). The reverse happens when a service charge or
//! an exclusive tax applies: the parked figure is too small.
//!
//! These functions are the single definition. `usePosState` consumes the first two
//! (its `discounted` / `total` memos) and the writers consume `payableTotalMinor`,
//! so a change to the rounding rule cannot reach one surface and miss another.
//!
//! Rounding is `Math.floor` on integer minor units everywhere, matching
//! `foundation`'s `Cart` (foundation/src/cart.rs:412-443): the discount is the
//! subtraction the footer prints, never a second independent rounding.

import type { Money } from '@/types/domain';

/** The cart's service-charge and tip configuration, as percentages of the discounted total. */
export interface CartChargeConfig {
  serviceChargeEnabled?: boolean | undefined;
  serviceChargePercent?: number | undefined;
  tipPercent?: number | undefined;
}

/** Subtotal after the percentage discount — the base for service charge and tip. */
export function discountedTotal(subtotal: Money, discountPercent: number): Money {
  if (discountPercent <= 0) return subtotal;
  const multiplier = 100 - discountPercent;
  return {
    minor_units: Math.floor((subtotal.minor_units * multiplier) / 100),
    currency: subtotal.currency,
  };
}

/** The two percentage charges, in minor units, against the discounted base. */
export interface CartChargeAmounts {
  serviceChargeMinor: number;
  tipMinor: number;
}

/**
 * The service charge and tip amounts, separately — the same two addends
 * `cartTotal` sums.
 *
 * A surface that has to PRINT the rows between subtotal and total cannot use the
 * folded figure: it needs each addend on its own line, and it must agree with the
 * total to the minor unit. Both therefore come from this one function.
 */
export function cartChargeAmounts(discounted: Money, config: CartChargeConfig = {}): CartChargeAmounts {
  const { serviceChargeEnabled = false, serviceChargePercent = 0, tipPercent = 0 } = config;
  return {
    serviceChargeMinor:
      serviceChargeEnabled && serviceChargePercent > 0
        ? Math.floor((discounted.minor_units * serviceChargePercent) / 100)
        : 0,
    tipMinor: tipPercent > 0 ? Math.floor((discounted.minor_units * tipPercent) / 100) : 0,
  };
}

/** Grand total after discount + service charge + tip. Tax is NOT included here. */
export function cartTotal(discounted: Money, config: CartChargeConfig = {}): Money {
  const { serviceChargeMinor, tipMinor } = cartChargeAmounts(discounted, config);
  return {
    minor_units: discounted.minor_units + serviceChargeMinor + tipMinor,
    currency: discounted.currency,
  };
}

/**
 * The figure the customer will be asked for: the cart total, plus `exclusiveTaxMinor`
 * when the location's tax is added on top of prices.
 *
 * A caller must pass 0 for the tax when its estimate is not fresh — a stale tax is not
 * a figure to park a tab at (the POS quotes the same rule: `cartTaxFresh`).
 */
export function payableTotalMinor(
  subtotal: Money,
  discountPercent: number,
  config: CartChargeConfig = {},
  exclusiveTaxMinor = 0,
): Money {
  const total = cartTotal(discountedTotal(subtotal, discountPercent), config);
  if (!Number.isFinite(exclusiveTaxMinor) || exclusiveTaxMinor <= 0) return total;
  return { minor_units: total.minor_units + exclusiveTaxMinor, currency: total.currency };
}
