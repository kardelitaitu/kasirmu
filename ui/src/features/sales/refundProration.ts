// ── A refund claim is the PAID share of a line, not its gross total ────────
//
// `process_refund` takes no total: the bridge sums the line claims
// (crates/kasirmu-bridge/src/refunds.rs:143-158) and the core bounds that sum by
// `sales.total_minor` — the amount the customer actually PAID
// (crates/kasirmu-core/src/db/refunds.rs:119-142). A sale's line totals are NOT that
// amount. `Sale.subtotal` is documented 'Subtotal before discount (sum of line totals)'
// (foundation/src/sales.rs:121-123), while `compute_sale_tax_for_location` builds the
// paid total on top of the subtotal: the cart discount is subtracted at sale level and
// exclusive tax, tip and service charge are added
// (crates/kasirmu-core/src/db/sales_tax.rs:300-315). So the gross line sum and the paid
// total can sit on opposite sides of each other:
//
//  - DISCOUNTED sale  → Σ lines > paid  → a full-line refund is REFUSED by the core, and a
//    partial one over-refunds by the discount.
//  - TAXED/TIPPED sale → Σ lines < paid → the customer is short-changed by the charges.
//
// The second arm cannot be expressed through the command at all: each line claim is
// capped at its own gross share by the core's per-line ceiling (refunds.rs:391-420), so
// a claim above the line total is refused. This module therefore scales claims DOWN to
// the paid share and returns the gross shares untouched when the paid total is the
// larger figure; the caller discloses the difference instead of pretending it travelled.

/**
 * The share of the sale's PAID total that the selected units represent.
 *
 * Returns the gross figure when there is nothing to prorate against (no subtotal, or no
 * selection), so a caller can never turn a missing denominator into a zero refund.
 */
export function paidShareMinor(
  grossSelectedMinor: number,
  paidTotalMinor: number,
  subtotalMinor: number,
): number {
  if (grossSelectedMinor <= 0) return 0;
  if (subtotalMinor <= 0 || paidTotalMinor < 0) return grossSelectedMinor;
  return Math.round((paidTotalMinor * grossSelectedMinor) / subtotalMinor);
}

/**
 * Split one refund total across the selected lines, proportional to their gross shares.
 *
 * The claims always sum EXACTLY to the returned total (largest-remainder distribution),
 * each claim stays at or below its line's gross share — the core's per-line ceiling is
 * that share plus one, so nothing here can trip it — and when the paid total is the
 * larger figure the gross shares are returned unchanged (see the header).
 */
export function prorateRefundClaims(
  grossShares: readonly number[],
  paidTotalMinor: number,
  subtotalMinor: number,
): number[] {
  const shares = grossShares.map((v) => (Number.isFinite(v) && v > 0 ? Math.floor(v) : 0));
  const grossTotal = shares.reduce((sum, v) => sum + v, 0);
  if (grossTotal <= 0) return shares;
  const target = Math.min(grossTotal, paidShareMinor(grossTotal, paidTotalMinor, subtotalMinor));
  if (target >= grossTotal) return shares;

  const claims = shares.map((v) => Math.floor((target * v) / grossTotal));
  let remainder = target - claims.reduce((sum, v) => sum + v, 0);
  const byFraction = shares
    .map((v, i) => {
      const exact = (target * v) / grossTotal;
      return { i, frac: exact - Math.floor(exact) };
    })
    .sort((a, b) => b.frac - a.frac || a.i - b.i);
  // At most one full pass is needed: Σ(shares) > Σ(claims) by exactly `remainder`.
  for (let pass = 0; remainder > 0 && pass < 2; pass++) {
    for (const { i } of byFraction) {
      if (remainder === 0) break;
      if (claims[i]! < shares[i]!) {
        claims[i] = claims[i]! + 1;
        remainder -= 1;
      }
    }
  }
  return claims;
}
