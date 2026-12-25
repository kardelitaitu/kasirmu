/**
 * Shared types for the sales payment surface (features/sales/payment).
 *
 * CONTRACT - FROZEN SHAPE. PaymentModalProps is the 18-prop boundary both callers
 * compile against (features/sales/PosScreen.tsx and
 * features/retail/RetailPosScreen.tsx). It moved here verbatim in slice S1 of the
 * PaymentModal extraction campaign: same names, same optionality, same member
 * types, same order. Do not edit it in passing.
 *
 * The rule the remaining slices build on: subcomponents receive NARROWED props
 * downward - each extracted subcomponent gets its own smaller interface added HERE,
 * describing only what it actually reads. The top-level 18-prop shape does NOT
 * widen; a new prop belongs on the narrowed type, and reaches PaymentModalProps
 * only when an external caller genuinely must pass it.
 */
import type { CustomerDto } from '@/api/customers';
import type { CartLine, Money } from '@/types/domain';

export interface PaymentModalProps {
  open: boolean;
  lineItems: CartLine[];
  total: Money;
  discountPercent?: number;
  discountLabel?: string;
  userId: string;
  /** ADR #7 session token for scoped commands (deduction-aware cart lifecycle). */
  sessionToken?: string;
  tableNumber?: string;
  orderType?: 'dine_in' | 'takeaway' | 'delivery';
  /**
   * Whether completing a sale prints a kitchen chit per KDS order (F20).
   *
   * From `restaurant.auto_print_kitchen`, read by `PosScreen` and passed down — the
   * modal reads no `restaurant.*` key itself, matching how `save_tab` and
   * `customer_name` reach it.
   *
   * Omitted means "not loaded, or never written", which resolves to the model's own
   * default (print). The KDS ORDER is created either way: it feeds the Kitchen
   * Display and the course-firing publish, neither of which is paper-dependent.
   * Only the PRINT is optional, which is what the setting says.
   */
  autoPrintKitchen?: boolean;
  selectedCustomer?: CustomerDto | null;
  onCustomerChange?: (customer: CustomerDto | null) => void;
  onComplete: () => void;
  onClose: () => void;
  /** Serial numbers captured per SKU for track_serial products. */
  serialNumbers?: Record<string, string>;
  /** Custom quick tender preset amounts (in minor units). Defaults to standard Rp denominations. */
  tenderPresets?: number[];
  /**
   * Whether the cart's tax is added ON TOP of the line totals (exclusive) or sits
   * inside them (inclusive). `PosScreen`/`RetailPosScreen` already derive it as
   * `taxState.hasExclusive ?? false`; it reaches the modal because the receipt's
   * subtotal fallback cannot be correct without it (RECEIPT-FALLBACK-SUBTOTAL-
   * ARITHMETIC-01). Omitted means inclusive, which is the model in which the
   * printed subtotal equals the printed total.
   */
  cartTaxExclusive?: boolean;
  /**
   * The exclusive-tax AMOUNT already included in `total` (0 or omitted when the
   * estimate was not fresh or the store's tax is inclusive).
   *
   * It exists for the Open Bill tender: a parked tab stores one total, and without
   * this figure the floor-plan bill cannot print the tax inside it — it would have to
   * either omit the row or invent one from the difference.
   */
  cartTaxMinor?: number;
  /** Tip amount in minor units collected at checkout (default 0). Persisted on the sale. */
  tipMinor?: number;
  /** Service-charge amount in minor units collected at checkout (default 0). Persisted on the sale. */
  serviceChargeMinor?: number;
  /**
   * The cart's charge CONFIGURATION, not its amounts.
   *
   * `tipMinor`/`serviceChargeMinor` above are what the SALE records. An open bill
   * records the CART, and its resume path (usePosHeldCarts.ts:512-517) re-arms the
   * charges from these three keys — an amount cannot be replayed, because resume
   * recomputes it from the percent. Omitting them (as this boundary did) reopened a
   * parked tab with no tip and no service charge while the tab's stored
   * `total_minor`, built from `total`, still included both.
   *
   * Optional: retail passes no percent at all and runs no service charge, and an
   * omitted key is not the same record as a deliberate 0.
   */
  tipPercent?: number;
  serviceChargeEnabled?: boolean;
  serviceChargePercent?: number;
  /**
   * PROMO-3: promotion ids selected in the picker. The backend engine
   * applies them against the post-tax sale at checkout; this modal previews
   * the reduced total so the displayed amount and the payment splits cover
   * exactly what the checkout call will validate against.
   */
  promotionIds?: string[];
  /**
   * F2-6: the caller's claim that the displayed tax was an ESTIMATE —
   * the cart-tax cache was stale/unknown at checkout (D64 b). Threaded
   * into the complete_sale_scoped payload; core verifies by computing
   * the tax itself and stamps the claim + computed tax onto the sale.
   * Absent/false is the zero-change default: no stamp requested.
   */
  taxEstimated?: boolean;
  /** ADR-19 §5.1 / §6.3 locked inventory station UUID. */
  deductionLocationId?: string | null;
}
