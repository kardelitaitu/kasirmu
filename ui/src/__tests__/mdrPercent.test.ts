//! The MDR field must not store a rate the QRIS fee engine cannot read.
//!
//! `parseMdrPercent` mirrors the grammar of `calculate_percentage_fee`
//! (crates/qris-core/src/amount.rs), but grammar alone is not readability:
//! that engine parses the percent scaled by 10^4 into a u64, so a long
//! digit string the regex accepts overflows and is refused there. The
//! wire form of a percentage (tag 57, `is_valid_wire_percent` in the same
//! file) additionally caps the value at 100 — a fee above 100% is more
//! than the sale itself. These cases pin both bounds without floats.

import { describe, expect, it } from 'vitest';
import { parseMdrPercent } from '@/features/restaurant/screens/mdrPercent';

describe('parseMdrPercent', () => {
  it('accepts ordinary rates and trims surrounding space', () => {
    expect(parseMdrPercent('0.7')).toBe('0.7');
    expect(parseMdrPercent(' 0.75 ')).toBe('0.75');
    expect(parseMdrPercent('0')).toBe('0');
    expect(parseMdrPercent('1.')).toBe('1.');
  });

  it('accepts exactly 100, with or without a zero fraction', () => {
    expect(parseMdrPercent('100')).toBe('100');
    expect(parseMdrPercent('100.0000')).toBe('100.0000');
    // Leading zeros do not change the value the engine reads.
    expect(parseMdrPercent('000100.00')).toBe('000100.00');
  });

  it('refuses a rate above 100 percent', () => {
    // A fee larger than the sale: the wire percent grammar caps at 100,
    // and storing more hands the engine a rate no QRIS payload can carry.
    expect(parseMdrPercent('100.0001')).toBeNull();
    expect(parseMdrPercent('101')).toBeNull();
    expect(parseMdrPercent('250.5')).toBeNull();
  });

  it('refuses a digit string the fee engine would overflow on', () => {
    // calculate_percentage_fee scales by 10^4 into a u64; this integer
    // part alone is past that, so the engine refuses what the regex
    // alone would have stored.
    expect(parseMdrPercent('99999999999999999999')).toBeNull();
    expect(parseMdrPercent('1844674407370956')).toBeNull();
  });

  it('still refuses text outside the engine grammar', () => {
    expect(parseMdrPercent('')).toBeNull();
    expect(parseMdrPercent('-0.5')).toBeNull();
    expect(parseMdrPercent('0.12345')).toBeNull();
    expect(parseMdrPercent('abc')).toBeNull();
    expect(parseMdrPercent('1e2')).toBeNull();
  });
});
