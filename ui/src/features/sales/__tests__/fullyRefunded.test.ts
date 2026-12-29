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
      isFullyRefunded(lines, [{ lines: [{ sale_line_id: 'l1', qty: 2 }] }]),
    ).toBe(false);
  });

  it('counts units across several refunds', () => {
    expect(
      isFullyRefunded(lines, [
        { lines: [{ sale_line_id: 'l1', qty: 1 }] },
        { lines: [{ sale_line_id: 'l1', qty: 1 }, { sale_line_id: 'l2', qty: 1 }] },
      ]),
    ).toBe(true);
  });

  it('does not call a line-less legacy sale fully refunded', () => {
    expect(isFullyRefunded([], [])).toBe(false);
  });

  it('does not call a sale fully refunded when a line qty is unknown', () => {
    // qty is optional/nullable on the wire type: a legacy line whose unit
    // count is unknown has nothing countable to compare against, so the
    // refund action must stay available and the server stays the judge --
    // the same rule as the line-less sale above. Reading unknown as zero
    // hid Refund for a completed sale that was never refunded at all.
    expect(isFullyRefunded([{ id: 'l1', qty: null }], [])).toBe(false);
    expect(isFullyRefunded([{ id: 'l1' }], [])).toBe(false);
    expect(
      isFullyRefunded(
        [
          { id: 'l1', qty: 1 },
          { id: 'l2', qty: null },
        ],
        [{ lines: [{ sale_line_id: 'l1', qty: 1 }] }],
      ),
    ).toBe(false);
  });

  it('does not call a sale fully refunded when a line qty is negative', () => {
    expect(isFullyRefunded([{ id: 'l1', qty: -1 }], [])).toBe(false);
  });

  it('still counts a known zero-qty line as nothing left to return', () => {
    expect(
      isFullyRefunded(
        [
          { id: 'l1', qty: 0 },
          { id: 'l2', qty: 1 },
        ],
        [{ lines: [{ sale_line_id: 'l2', qty: 1 }] }],
      ),
    ).toBe(true);
  });
});
