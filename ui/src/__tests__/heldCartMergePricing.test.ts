//! A merge keeps ONE tab's money settings, so two tabs that differ cannot merge.
//!
//! `TableManagementScreen.handleConfirmMergeTable` concatenates the source tab's
//! lines into the destination's cart record and keeps the destination's
//! `discountPercent` / `tipPercent` / `serviceChargeEnabled` / `serviceChargePercent`.
//! One record cannot hold two configurations, so the decision was silent before this
//! module existed: the source's discount disappeared and its lines took on the
//! destination's service charge. These cases pin the refusal and what it reports.

import { describe, expect, it } from 'vitest';
import {
  MERGE_PRICE_CONFLICT_IDS,
  mergePriceConflict,
  readHeldCartPriceSettings,
} from '@/features/tables/heldCartMergePricing';

const cart = (extra: Record<string, unknown> = {}): string =>
  JSON.stringify({ lines: [], ...extra });

describe('mergePriceConflict', () => {
  it('allows a merge when both tabs price identically', () => {
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 10, serviceChargeEnabled: true, serviceChargePercent: 5 }) },
        { currency: 'IDR', cartData: cart({ discountPercent: 10, serviceChargeEnabled: true, serviceChargePercent: 5 }) },
      ),
    ).toBeNull();
  });

  it('allows a merge between two tabs that carry no charges at all', () => {
    // The common case: a plain held cart writes no money keys. If this refused,
    // the floor plan would lose its primary action.
    expect(
      mergePriceConflict({ currency: 'IDR', cartData: cart() }, { currency: 'IDR', cartData: cart() }),
    ).toBeNull();
  });

  it('refuses on a discount difference and says discount', () => {
    // Measured shape: a 10 % staff discount on the source, none on the destination.
    // Merged, the destination's 0 % applies to the source's lines.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 0 }) },
        { currency: 'IDR', cartData: cart({ discountPercent: 10, discountLabel: 'Staff' }) },
      ),
    ).toBe('discount');
  });

  it('refuses when the destination carries the discount and the source does not', () => {
    // The other direction is a discount the source never earned, which undercharges.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 15 }) },
        { currency: 'IDR', cartData: cart() },
      ),
    ).toBe('discount');
  });

  it('refuses on a service charge enabled on one side only', () => {
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart() },
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: 10 }) },
      ),
    ).toBe('service');
  });

  it('refuses when the service RATE differs even though both are enabled', () => {
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: 5 }) },
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: 10 }) },
      ),
    ).toBe('service');
  });

  it('allows a merge when neither tab charges service, whatever percent is stored', () => {
    // A POS-held tab always stores the percent alongside the flag
    // (`usePosHeldCarts` writes serviceChargePercent whenever it is > 0, and the
    // cart default is 10), so a tab with service OFF still carries 10. A
    // reservation or legacy tab carries neither key and reads as 0. Neither tab
    // charges service, so refusing here blocks a merge that changes no bill.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: false, serviceChargePercent: 10 }) },
        { currency: 'IDR', cartData: cart() },
      ),
    ).toBeNull();
    // The mirror: enabled at 0% also charges nothing.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: 0 }) },
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: false, serviceChargePercent: 10 }) },
      ),
    ).toBeNull();
  });

  it('allows a merge when a stored rate is negative, because it charges nothing', () => {
    // The cart arithmetic floors every rate at zero: `discountedTotal`
    // returns the subtotal for a discount at or below 0, and
    // `cartChargeAmounts` charges service and tip only when the percent is
    // above 0. A legacy or other-writer record carrying a negative rate
    // therefore prices exactly like a tab with no rate at all, so refusing
    // the merge blocks a floor-plan action that changes no bill -- the same
    // false refusal the service-off case above removed, one sign over.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart() },
        { currency: 'IDR', cartData: cart({ discountPercent: -10 }) },
      ),
    ).toBeNull();
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart() },
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: -5 }) },
      ),
    ).toBeNull();
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ tipPercent: 0 }) },
        { currency: 'IDR', cartData: cart({ tipPercent: -5 }) },
      ),
    ).toBeNull();
    // A negative rate still refuses against a rate that does charge: the
    // floor is at zero, not a blanket ignore of the stored value.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 10 }) },
        { currency: 'IDR', cartData: cart({ discountPercent: -10 }) },
      ),
    ).toBe('discount');
  });

  it('allows a merge when stored rates clamp and round to the same charged rate', () => {
    // The resume path re-arms every rate through the cart setters
    // (`usePosState.setDiscount` / `setTipPercent` / `setServiceCharge`), and
    // each setter applies Math.max(0, Math.min(100, Math.round(percent))).
    // A legacy or other-writer record above 100 therefore charges exactly
    // like 100, and fractional rates that round to the same integer charge
    // identically -- refusing either merge blocks a floor-plan action that
    // changes no bill, the upper-bound twin of the negative-rate case above.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 100 }) },
        { currency: 'IDR', cartData: cart({ discountPercent: 150 }) },
      ),
    ).toBeNull();
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: 100 }) },
        { currency: 'IDR', cartData: cart({ serviceChargeEnabled: true, serviceChargePercent: 250 }) },
      ),
    ).toBeNull();
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ tipPercent: 10.4 }) },
        { currency: 'IDR', cartData: cart({ tipPercent: 10.49 }) },
      ),
    ).toBeNull();
    // Clamping is not a blanket ignore: a rate that charges differently
    // after the setters still refuses, on both sides of the boundary.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 99 }) },
        { currency: 'IDR', cartData: cart({ discountPercent: 150 }) },
      ),
    ).toBe('discount');
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ tipPercent: 10.4 }) },
        { currency: 'IDR', cartData: cart({ tipPercent: 10.5 }) },
      ),
    ).toBe('tip');
  });

  it('refuses on a tip difference', () => {
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ tipPercent: 0 }) },
        { currency: 'IDR', cartData: cart({ tipPercent: 5 }) },
      ),
    ).toBe('tip');
  });

  it('refuses across currencies and reports that before any charge', () => {
    // Summing minor units across two currencies produces a total that is true in
    // neither, so the currency is the first thing checked and the first reported.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: cart({ discountPercent: 10 }) },
        { currency: 'USD', cartData: cart() },
      ),
    ).toBe('currency');
  });

  it('reads a blank tab currency as the store currency, like every other reader', () => {
    // A legacy/other-writer tab can carry a blank currency. The bill print,
    // move, seat and combined-currency paths in TableManagementScreen all
    // read that as the store currency (`full.currency || storeCurrency`),
    // so the merge decision must too: blank vs the store code priced
    // identically and refusing it blocks a merge that changes no bill,
    // while blank vs a foreign code is still a real currency conflict.
    expect(
      mergePriceConflict({ currency: '', cartData: cart() }, { currency: 'IDR', cartData: cart() }, 'IDR'),
    ).toBeNull();
    expect(
      mergePriceConflict({ currency: 'USD', cartData: cart() }, { currency: '  ', cartData: cart() }, 'USD'),
    ).toBeNull();
    expect(
      mergePriceConflict({ currency: '', cartData: cart() }, { currency: 'USD', cartData: cart() }, 'IDR'),
    ).toBe('currency');
    // Case/whitespace spellings of the same code are the same currency.
    expect(
      mergePriceConflict({ currency: ' idr ', cartData: cart() }, { currency: 'IDR', cartData: cart() }, 'IDR'),
    ).toBeNull();
  });

  it('treats an unparsable record as carrying no charges', () => {
    // `cart_data` is written by more than one screen across releases. A record the
    // resume path cannot read must not throw inside a merge — and two such records
    // are mergeable, because neither claims a charge.
    expect(
      mergePriceConflict(
        { currency: 'IDR', cartData: 'not json' },
        { currency: 'IDR', cartData: '' },
      ),
    ).toBeNull();
  });

  it('has a message id for every refusal it can report', () => {
    expect(Object.values(MERGE_PRICE_CONFLICT_IDS)).toEqual([
      'tables-toast-merge-refused-currency',
      'tables-toast-merge-refused-discount',
      'tables-toast-merge-refused-service',
      'tables-toast-merge-refused-tip',
    ]);
  });
});

describe('readHeldCartPriceSettings', () => {
  it('defaults every setting a record does not carry', () => {
    expect(readHeldCartPriceSettings(cart())).toEqual({
      discountPercent: 0,
      tipPercent: 0,
      includedTaxMinor: 0,
      serviceChargeEnabled: false,
      serviceChargePercent: 0,
    });
  });

  it('reports the exclusive tax a tab was parked with', () => {
    expect(readHeldCartPriceSettings(cart({ includedTaxMinor: 18000 })).includedTaxMinor).toBe(18000);
  });

  it('reads a tax stamp that is not a whole minor-unit amount as no stamp', () => {
    // Writers stamp only a positive integer (`includedTaxMinor > 0` at every
    // park site), so a negative or fractional stamp is a malformed or
    // other-writer record, not a tax that was charged. Passing it through
    // breaks both readers: the merge sums it into the combined tab's stamp
    // (a fractional minor unit no total can reconcile to), and the printed
    // bill adds it to the derived total while omitting the tax row for a
    // non-positive stamp, so the printed rows no longer sum to the total.
    // Reading it as absent matches the wrong-type rule below: never invent
    // or rescale money from a record shape no writer produces.
    expect(readHeldCartPriceSettings(cart({ includedTaxMinor: -18000 })).includedTaxMinor).toBe(0);
    expect(readHeldCartPriceSettings(cart({ includedTaxMinor: 18000.5 })).includedTaxMinor).toBe(0);
  });

  it('ignores a value of the wrong type instead of coercing it', () => {
    // A string '10' is not a percent this code can use; coercing it would make a
    // malformed record look like a 10 % discount and silently change a bill.
    expect(
      readHeldCartPriceSettings(cart({ discountPercent: '10', tipPercent: null, serviceChargePercent: 'x', serviceChargeEnabled: 'true' })),
    ).toEqual({
      discountPercent: 0,
      tipPercent: 0,
      serviceChargeEnabled: false,
      serviceChargePercent: 0,
      includedTaxMinor: 0,
    });
  });
});