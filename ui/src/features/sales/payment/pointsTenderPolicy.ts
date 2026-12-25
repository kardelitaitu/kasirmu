/**
 * When a loyalty redemption cannot ride on the tender the cashier picked.
 *
 * LOYALTY-TENDER-NOT-IN-SALE-01 (register: OPEN, found round 117). A points
 * discount only ever shrinks the amount the modal ASKS FOR: it is subtracted in
 * `useTenderMath`'s effectiveTotal (useTenderMath.ts:109-117) and never leaves
 * the client, because `CompleteSaleScopedArgs` has no field for it
 * (ui/src/api/sales.ts:216-250). The bridge therefore stamps ONE tender row for
 * the FULL sale total (crates/kasirmu-bridge/src/pos/checkout.rs:683-700),
 * while every gateway path builds its split from the DISCOUNTED payable
 * (`buildGatewaySale`, PaymentModal.tsx:1035-1058). The split then sums to
 * `sale.total - points`, and the core refuses it outright
 * (`validate_payment_splits_cover_total`, crates/kasirmu-core/src/db/sales.rs:365-370).
 *
 * The refusal is not merely annoying on the card path: the terminal is charged
 * the discounted amount BEFORE the checkout is sent (useEdcTenderPhase.ts:219-233),
 * and nothing voids it when the checkout is refused - measured and recorded on
 * the register entry. So this predicate is the fail-fast half of the repair: it
 * refuses the combination that provably cannot be recorded, BEFORE any money
 * moves. The root repair (teach the sale contract about points, so the sum
 * reconciles) stays OPEN for the owner.
 */

/** Which tender cannot carry a points discount today. */
export type PointsTenderBlock = 'split' | 'gateway';

/**
 * Methods whose settle payload is a gateway SPLIT built from the discounted
 * payable. `card` is the EDC terminal (useEdcTenderPhase), `qris` the manual and
 * auto QR flows (useGatewayQr / useAutoQr) - all three call buildGatewaySale.
 */
const GATEWAY_METHODS: ReadonlySet<string> = new Set(['card', 'qris']);

/**
 * Why points cannot be tended this way, or null when the combination is allowed.
 *
 * `loyaltyMinor` is the redemption's money value in the sale currency, exactly as
 * the modal holds it (a bigint). Zero or negative means no redemption, which is
 * the overwhelming majority of sales and must behave exactly as before.
 */
export function pointsTenderBlock(
  loyaltyMinor: bigint | number,
  splitMode: boolean,
  method: string,
): PointsTenderBlock | null {
  const discount = typeof loyaltyMinor === 'bigint' ? loyaltyMinor : BigInt(Math.trunc(loyaltyMinor));
  if (discount <= 0n) return null;
  if (splitMode) return 'split';
  if (GATEWAY_METHODS.has(method)) return 'gateway';
  return null;
}
