// @vitest-environment jsdom
import { describe, expect, it, vi, beforeEach } from 'vitest';

const voidSaleScoped = vi.fn();
vi.mock('@/api/sales', () => ({
  voidSaleScoped: (...args: unknown[]) => voidSaleScoped(...args),
}));

import { voidSaleAfterGiftCardFailure } from '@/features/sales/payment/giftCardFailure';

describe('voidSaleAfterGiftCardFailure', () => {
  beforeEach(() => {
    voidSaleScoped.mockReset();
  });

  it('voids the sale and reports the void wording', async () => {
    voidSaleScoped.mockResolvedValue({});
    const toast = await voidSaleAfterGiftCardFailure('tok', 'sale-1', 'gift card could not be debited');
    expect(voidSaleScoped).toHaveBeenCalledWith('tok', 'sale-1', 'gift card could not be debited');
    expect(toast).toBe('payment-toast-gift-card-sale-voided');
  });

  it('falls back to the manual-deduct warning when the void also fails', async () => {
    voidSaleScoped.mockRejectedValue(new Error('forbidden'));
    const toast = await voidSaleAfterGiftCardFailure('tok', 'sale-1', 'reason');
    expect(toast).toBe('payment-toast-gift-card-redeem-failed');
  });
});
