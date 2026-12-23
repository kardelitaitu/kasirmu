/**
 * Proportional minor-unit allocation - the arithmetic behind a receipt's
 * per-line tax column.
 *
 * WHY THIS MODULE EXISTS (BILL-LINE-TAX-EVEN-SPLIT-01, round 97): the
 * pre-checkout bill stamped EVERY line with `Math.round(taxMinor / lineCount)`.
 * Two defects came out of that one expression, and both were measured before
 * this module was written:
 *
 *  - the column was arithmetically wrong. Two lines of 10_000 and 990_000 with
 *    110_000 tax printed 55_000 each, i.e. the coffee carried the laptop's tax
 *    (its true share is 1_100, a 50x error), because the divisor was the line
 *    COUNT rather than the line's own gross.
 *  - the column did not sum to the printed total. 1_000 tax over three equal
 *    lines is 333 + 333 + 333 = 999; the receipt printed `tax: 1_000` three
 *    lines above. One minor unit vanished per bill, and a customer who adds the
 *    column up finds the discrepancy.
 *
 * THE LAW, in two halves, both pinned in receiptTaxAllocation.test.ts and from
 * the rendered bill in ui/src/__tests__/completedSale.test.ts: a line's share is
 * proportional to its own weight (its gross), and the shares sum EXACTLY to the
 * total - never over, never under. The residue is not spread and never dropped;
 * it goes to the lines with the largest fractional remainder, one unit each,
 * ties broken toward the LATER line so that equal weights reproduce the
 * last-row rule ./splitDistribution already documents (1_000 over 3 equal rows
 * is 333 + 333 + 334, the same answer as `distributeEvenly`).
 *
 * WHY LARGEST-REMAINDER AND NOT A RUNNING ACCUMULATOR: an accumulator (give each
 * line floor, hand the drift to the last) is exact too, but it distorts the LAST
 * line by up to (count - 1) units, which on a 2-line bill with a 3-unit residue
 * is the difference between "the laptop's tax" and "the laptop's tax plus the
 * coffee's". Largest-remainder keeps every line within one unit of its exact
 * share, which is the strongest statement a receipt can make.
 *
 * WHY BIGINT: `total * weight` overflows Number's exact range long before the
 * minor-unit totals do (a 9e15 IDR bill times a 1e7 weight is 9e22), and a
 * float there rounds silently. The multiplication and the division both happen
 * in BigInt; only the quotient comes back as a Number, and every quotient is
 * bounded by the total, which is a safe integer by construction.
 *
 * THE DOMAIN IS NON-NEGATIVE, stated rather than enforced. A negative or
 * non-finite weight is treated as 0 rather than throwing: this runs inside the
 * bill-print path, where a throw means no bill at all, and a zero weight is
 * already the truthful answer for a line with no gross. A non-positive or
 * non-safe total returns an empty array, and the caller omits the column - the
 * caller already omits it when the tax is 0.
 *
 * MONEY: integer minor units in, integer minor units out. No float division, no
 * `toFixed`, no currency code - the caller attaches the currency.
 */

/**
 * Split `totalMinor` across `weights` in proportion to their size, exactly.
 *
 * Every returned share is a non-negative integer, the shares sum to
 * `totalMinor` whenever the input is a non-negative safe integer, and each
 * share is within one minor unit of `totalMinor * weight / sumWeights`.
 * All-zero weights fall back to an even split with the residue on the last slot,
 * matching `distributeEvenly`. Returns [] for an empty or non-positive total.
 */
export function allocateProportionally(
  totalMinor: number,
  weights: readonly number[],
): number[] {
  const count = weights.length;
  if (count === 0) return [];
  if (!Number.isSafeInteger(totalMinor) || totalMinor <= 0) {
    return weights.map(() => 0);
  }

  // A weight that is not a non-negative safe integer is not a monetary gross;
  // treat it as zero rather than failing the print (see the module doc).
  const safeWeights = weights.map((w) =>
    Number.isSafeInteger(w) && w > 0 ? w : 0,
  );

  const total = BigInt(totalMinor);
  const weightSum = safeWeights.reduce((acc, w) => acc + BigInt(w), 0n);

  if (weightSum === 0n) {
    const base = Math.floor(totalMinor / count);
    const residue = totalMinor % count;
    return safeWeights.map((_, i) => (i === count - 1 ? base + residue : base));
  }

  const floors: bigint[] = [];
  const remainders: bigint[] = [];
  for (const w of safeWeights) {
    const scaled = total * BigInt(w);
    floors.push(scaled / weightSum);
    remainders.push(scaled % weightSum);
  }

  // Residue is at most count - 1 units, because each floor loses < 1 unit.
  const assigned = floors.reduce((acc, f) => acc + f, 0n);
  const residue = Number(total - assigned);
  const out = floors.map((f) => Number(f));

  // Largest remainder first; equal remainders favour the LATER line, so equal
  // weights reproduce distributeEvenly's last-row rule.
  const order = remainders
    .map((r, i) => ({ r, i }))
    .sort((a, b) => {
      if (a.r !== b.r) return a.r < b.r ? 1 : -1;
      return b.i - a.i;
    });

  for (let k = 0; k < residue; k += 1) {
    const target = order[k]!.i;
    out[target] = (out[target] ?? 0) + 1;
  }
  return out;
}
