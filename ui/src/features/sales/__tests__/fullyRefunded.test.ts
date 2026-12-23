import { describe, expect, it } from 'vitest';

import { isFullyRefunded } from '../fullyRefunded';

const lines = [
  { id: 'l1', qty: 2 },
  { id: 'l2', qty: 1 },
];

describe('isFullyRefunded', () => {
  it('is false before any refund', () => {
    expect(isFullyRefunded(lines, [])).toBe(false);
  });

  it('is false when one line is only partly back', () => {
    expect(
      isFullyRefunded(lines, [{ lines: [{ saleLineId: 'l1', qty: 2 }] }]),
    ).toBe(false);
  });

  it('counts units across several refunds', () => {
    expect(
      isFullyRefunded(lines, [
        { lines: [{ saleLineId: 'l1', qty: 1 }] },
        { lines: [{ saleLineId: 'l1', qty: 1 }, { saleLineId: 'l2', qty: 1 }] },
      ]),
    ).toBe(true);
  });

  it('does not call a line-less legacy sale fully refunded', () => {
    expect(isFullyRefunded([], [])).toBe(false);
  });
});
