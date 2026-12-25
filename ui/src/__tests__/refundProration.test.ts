// The refund command takes no total: the bridge sums the line claims and the core bounds
// that sum by sales.total_minor, the amount the customer actually paid
// (crates/kasirmu-bridge/src/refunds.rs:143-158, crates/kasirmu-core/src/db/refunds.rs:119-142).
// These cases pin the module that makes a claim equal its paid share without ever
// exceeding the line's own gross share (the core's per-line ceiling is share + 1).
import { describe, expect, it } from 'vitest';
import { paidShareMinor, prorateRefundClaims } from '@/features/sales/refundProration';

const sum = (v: readonly number[]) => v.reduce((a, b) => a + b, 0);

describe('paidShareMinor', () => {
  it('scales a gross selection down to its share of the paid total', () => {
    expect(paidShareMinor(1000, 900, 1000)).toBe(900);
    expect(paidShareMinor(500, 900, 1000)).toBe(450);
  });

  it('returns the gross figure when there is nothing to prorate against', () => {
    expect(paidShareMinor(500, 900, 0)).toBe(500);
    expect(paidShareMinor(500, -1, 1000)).toBe(500);
    expect(paidShareMinor(0, 900, 1000)).toBe(0);
  });
});

describe('prorateRefundClaims', () => {
  it('leaves the claims alone when the paid total equals the line sum', () => {
    expect(prorateRefundClaims([500, 500], 1000, 1000)).toEqual([500, 500]);
  });

  it('spreads a discounted total so the claims sum exactly to it', () => {
    const claims = prorateRefundClaims([500, 500], 900, 1000);
    expect(sum(claims)).toBe(900);
    expect(claims).toEqual([450, 450]);
  });

  it('distributes an awkward remainder without losing or inventing a minor unit', () => {
    const shares = [333, 333, 334];
    for (const paid of [1, 7, 481, 999]) {
      const claims = prorateRefundClaims(shares, paid, 1000);
      expect(sum(claims), `claims must sum to ${paid}`).toBe(paid);
      claims.forEach((c, i) => expect(c, 'never above the line').toBeLessThanOrEqual(shares[i]!));
    }
  });

  it('returns the gross shares when the paid total is the LARGER figure', () => {
    // A taxed sale: the charges cannot travel through this command, because the core
    // accepts at most a line gross share per claim (refunds.rs:391-420).
    expect(prorateRefundClaims([500], 550, 500)).toEqual([500]);
  });

  it('keeps every claim at or below its gross share across a sweep', () => {
    const shares = [1200, 800, 300, 1];
    const subtotal = sum(shares);
    for (let paid = 1; paid < subtotal; paid += 7) {
      const claims = prorateRefundClaims(shares, paid, subtotal);
      expect(sum(claims)).toBe(paid);
      claims.forEach((c, i) => {
        expect(c).toBeGreaterThanOrEqual(0);
        expect(c).toBeLessThanOrEqual(shares[i]!);
      });
    }
  });

  it('never throws on a degenerate input', () => {
    expect(prorateRefundClaims([], 100, 100)).toEqual([]);
    expect(prorateRefundClaims([0, 0], 100, 100)).toEqual([0, 0]);
    expect(prorateRefundClaims([500, Number.NaN], 900, 1000)).toEqual([450, 0]);
  });
});