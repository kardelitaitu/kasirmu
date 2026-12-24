import { describe, expect, it } from 'vitest';
import { pointsTenderBlock } from '@/features/sales/payment/pointsTenderPolicy';

describe('pointsTenderBlock', () => {
  it('allows every tender when there is no redemption', () => {
    for (const m of ['cash', 'card', 'qris', 'gift_card', 'credit']) {
      expect(pointsTenderBlock(0n, false, m), m).toBeNull();
    }
    expect(pointsTenderBlock(0n, true, 'cash')).toBeNull();
  });

  it('names the split restriction before the method one', () => {
    expect(pointsTenderBlock(50n, true, 'cash')).toBe('split');
    expect(pointsTenderBlock(50n, true, 'card')).toBe('split');
  });

  it('refuses the two gateway routes that build a split from the discounted due', () => {
    expect(pointsTenderBlock(50n, false, 'card')).toBe('gateway');
    expect(pointsTenderBlock(50n, false, 'qris')).toBe('gateway');
  });

  it('leaves the tenders that record the full total alone', () => {
    for (const m of ['cash', 'gift_card', 'credit', 'pay_later', 'open_bill', 'other', 'bank_transfer']) {
      expect(pointsTenderBlock(50n, false, m), m).toBeNull();
    }
  });

  it('accepts a number as well as a bigint, and treats a negative as none', () => {
    expect(pointsTenderBlock(50, false, 'card')).toBe('gateway');
    expect(pointsTenderBlock(-5, false, 'card')).toBeNull();
    expect(pointsTenderBlock(0, true, 'cash')).toBeNull();
  });
});
