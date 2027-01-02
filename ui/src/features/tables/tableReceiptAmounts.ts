import type { CartLine } from '@/types/domain';

/** Sums held-cart line prices in integer minor units for receipt reconciliation. */
export function cartLinesMinorUnits(lines: CartLine[]): number {
  return lines.reduce(
    (sum, line) => sum + (line.unit_price?.minor_units ?? 0) * (line.qty ?? 0),
    0,
  );
}
