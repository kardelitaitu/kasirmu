import { describe, expect, it } from 'vitest';
import { allocateProportionally } from './receiptTaxAllocation';

describe('allocateProportionally', () => {
  it('gives each line its own proportional share, not an even one', () => {
    expect(allocateProportionally(110000, [10000, 990000])).toEqual([1100, 108900]);
  });

  it('sums to the total even when the shares do not divide', () => {
    const shares = allocateProportionally(1000, [33333, 33333, 33334]);
    expect(shares.reduce((a, b) => a + b, 0)).toBe(1000);
  });

  it('reproduces the last-row rule for equal weights', () => {
    expect(allocateProportionally(1000, [1, 1, 1])).toEqual([333, 333, 334]);
  });

  it('splits evenly when every weight is zero', () => {
    expect(allocateProportionally(10, [0, 0, 0])).toEqual([3, 3, 4]);
  });

  it('is exact past the float-safe multiplication range', () => {
    expect(allocateProportionally(4450001, [1, 1])).toEqual([2225000, 2225001]);
  });

  it('treats a non-monetary weight as zero instead of throwing', () => {
    expect(allocateProportionally(100, [-5, Number.NaN, 100])).toEqual([0, 0, 100]);
  });

  it('returns no shares for an empty or non-positive total', () => {
    expect(allocateProportionally(100, [])).toEqual([]);
    expect(allocateProportionally(0, [1, 1])).toEqual([0, 0]);
    expect(allocateProportionally(-10, [1, 1])).toEqual([0, 0]);
  });
});
