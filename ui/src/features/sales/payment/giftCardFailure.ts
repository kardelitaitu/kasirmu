import { voidSaleScoped } from '@/api/sales';

/**
 * What the POS does when a gift card cannot be debited after the sale committed.
 *
 * `GIFT-CARD-TENDER-AFTER-COMMIT-01`: redemption runs as a SECOND IPC after
 * `completeSale` returned, so a frozen or drained card leaves a sale whose
 * tender was never taken off the card — paper says paid, the card never moved.
 * The sale cannot be un-completed, so the compensating action is a VOID: the
 * sale is reversed (stock returned, drawer untouched) and the operator is told
 * which one happened, instead of being left to reconcile by hand.
 *
 * Returns the Fluent id of the toast to show: the void wording when the
 * compensation succeeded, the manual-deduct warning when it did not (a failure
 * here leaves exactly the state the old toast described, so the old message is
 * still the honest one).
 */
export async function voidSaleAfterGiftCardFailure(
  sessionToken: string,
  saleId: string,
  reason: string,
): Promise<'payment-toast-gift-card-sale-voided' | 'payment-toast-gift-card-redeem-failed'> {
  try {
    await voidSaleScoped(sessionToken, saleId, reason);
    return 'payment-toast-gift-card-sale-voided';
  } catch {
    return 'payment-toast-gift-card-redeem-failed';
  }
}
