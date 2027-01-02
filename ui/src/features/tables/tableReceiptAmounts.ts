import type { CartLine, Money } from '@/types/domain';
import { cartChargeAmounts, discountedTotal } from '@/features/sales/cartTotals';
import type { HeldCartPriceSettings } from './heldCartMergePricing';

/** Sums held-cart line prices in integer minor units for receipt reconciliation. */
export function cartLinesMinorUnits(lines: CartLine[]): number {
  return lines.reduce((sum, line) => sum + (line.unit_price?.minor_units ?? 0) * (line.qty ?? 0), 0);
}

export function deductionLocationField(locationId: string | null | undefined): { deduction_location_id: string } | Record<string, never> {
  return locationId ? { deduction_location_id: locationId } : {};
}

export function heldCartCurrency(currency: string | null | undefined, storeCurrency: string): string {
  return currency || storeCurrency;
}

export function combinedIncludedTaxMinor(...taxes: number[]): number {
  return taxes.reduce((sum, tax) => sum + Math.max(0, tax), 0);
}

export interface HeldCartReceiptAmounts {
  lines: Money;
  discountMinor: number;
  serviceChargeMinor: number;
  tipMinor: number;
  taxMinor: number;
  reconciles: boolean;
}

/** Derives receipt breakdown amounts and confirms they match the stored total. */
export function heldCartReceiptAmounts(
  linesMinor: number,
  currency: string,
  settings: HeldCartPriceSettings,
  storedTotalMinor: number,
): HeldCartReceiptAmounts {
  const lines = { minor_units: linesMinor, currency };
  const discounted = discountedTotal(lines, settings.discountPercent);
  const charges = cartChargeAmounts(discounted, settings);
  const derivedMinor = discounted.minor_units + charges.serviceChargeMinor + charges.tipMinor + settings.includedTaxMinor;
  return {
    lines,
    discountMinor: linesMinor - discounted.minor_units,
    serviceChargeMinor: charges.serviceChargeMinor,
    tipMinor: charges.tipMinor,
    taxMinor: settings.includedTaxMinor,
    reconciles: linesMinor > 0 && derivedMinor === storedTotalMinor,
  };
}
