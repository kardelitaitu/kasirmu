/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, expect, it } from 'vitest';
import {
  parseMoneyInput,
  formatMoneyInput,
  minorUnitsToInputString,
  parseBalanceInput,
} from '@/types/domain';

describe('parseMoneyInput across all currencies', () => {
  describe('IDR (exponent 0)', () => {
    it('parses plain rupiah integers', () => {
      expect(parseMoneyInput('5000', 'IDR')).toBe(5000);
      expect(parseMoneyInput('50000', 'IDR')).toBe(50000);
      expect(parseMoneyInput('100000', 'IDR')).toBe(100000);
      expect(parseMoneyInput('0', 'IDR')).toBe(0);
    });

    it('strips thousands grouping dots correctly', () => {
      expect(parseMoneyInput('5.000', 'IDR')).toBe(5000);
      expect(parseMoneyInput('50.000', 'IDR')).toBe(50000);
      expect(parseMoneyInput('100.000', 'IDR')).toBe(100000);
      expect(parseMoneyInput('1.234.567', 'IDR')).toBe(1234567);
      expect(parseMoneyInput('50.123', 'IDR')).toBe(50123);
    });

    it('strips thousands grouping commas and underscores', () => {
      expect(parseMoneyInput('50,000', 'IDR')).toBe(50000);
      expect(parseMoneyInput('1,234,567', 'IDR')).toBe(1234567);
      expect(parseMoneyInput(' 50_000 ', 'IDR')).toBe(50000);
      expect(parseMoneyInput('1_234_567', 'IDR')).toBe(1234567);
    });

    it('accepts trailing zero decimals without error', () => {
      expect(parseMoneyInput('5000.00', 'IDR')).toBe(5000);
      expect(parseMoneyInput('5000,00', 'IDR')).toBe(5000);
      expect(parseMoneyInput('0.00', 'IDR')).toBe(0);
      expect(parseMoneyInput('0,00', 'IDR')).toBe(0);
    });

    it('rejects non-zero fractional cents that IDR cannot represent', () => {
      expect(parseMoneyInput('50.5', 'IDR')).toBeNull();
      expect(parseMoneyInput('50.50', 'IDR')).toBeNull();
      expect(parseMoneyInput('50,5', 'IDR')).toBeNull();
      expect(parseMoneyInput('50.1234', 'IDR')).toBeNull();
    });

    it('rejects negative, empty, and invalid strings', () => {
      expect(parseMoneyInput('-5000', 'IDR')).toBeNull();
      expect(parseMoneyInput('', 'IDR')).toBeNull();
      expect(parseMoneyInput('   ', 'IDR')).toBeNull();
      expect(parseMoneyInput('abc', 'IDR')).toBeNull();
      expect(parseMoneyInput('5o00', 'IDR')).toBeNull();
    });
  });

  describe('Other zero-exponent currencies (JPY, KRW, VND)', () => {
    it('parses integers and strips grouping without multiplying', () => {
      expect(parseMoneyInput('1000', 'JPY')).toBe(1000);
      expect(parseMoneyInput('1,000', 'JPY')).toBe(1000);
      expect(parseMoneyInput('50000', 'KRW')).toBe(50000);
      expect(parseMoneyInput('50,000', 'KRW')).toBe(50000);
      expect(parseMoneyInput('100000', 'VND')).toBe(100000);
      expect(parseMoneyInput('100.000', 'VND')).toBe(100000);
    });
  });

  describe('USD / EUR / SGD (exponent 2)', () => {
    it('scales major units to cents', () => {
      expect(parseMoneyInput('50', 'USD')).toBe(5000);
      expect(parseMoneyInput('100', 'USD')).toBe(10000);
      expect(parseMoneyInput('0', 'USD')).toBe(0);
    });

    it('parses decimal values to cents', () => {
      expect(parseMoneyInput('50.50', 'USD')).toBe(5050);
      expect(parseMoneyInput('50.5', 'USD')).toBe(5050);
      expect(parseMoneyInput('0.05', 'USD')).toBe(5);
      expect(parseMoneyInput('0.99', 'USD')).toBe(99);
    });

    it('handles European comma decimal and grouping', () => {
      expect(parseMoneyInput('50,50', 'EUR')).toBe(5050);
      expect(parseMoneyInput('1.234,50', 'EUR')).toBe(123450);
      expect(parseMoneyInput('1,234.50', 'USD')).toBe(123450);
    });

    it('rejects over-precision beyond 2 decimals', () => {
      expect(parseMoneyInput('50.123', 'USD')).toBeNull();
      expect(parseMoneyInput('50.1234', 'USD')).toBeNull();
    });

    it('rejects negative, empty, and invalid values', () => {
      expect(parseMoneyInput('-50', 'USD')).toBeNull();
      expect(parseMoneyInput('', 'USD')).toBeNull();
      expect(parseMoneyInput('xyz', 'USD')).toBeNull();
    });
  });

  describe('KWD (exponent 3)', () => {
    it('scales major units to 3 decimal places', () => {
      expect(parseMoneyInput('5', 'KWD')).toBe(5000);
      expect(parseMoneyInput('5.123', 'KWD')).toBe(5123);
      expect(parseMoneyInput('5.12', 'KWD')).toBe(5120);
      expect(parseMoneyInput('5.1234', 'KWD')).toBeNull();
    });

    // MONEY-PARSE-EXP3-GROUPING-01, pinned rather than repaired because the
    // repair is a MONEY semantics ruling, not a code choice. The SAME typed
    // string means different amounts depending on the currency's exponent:
    //   "1,234"  KWD -> 1234 minor (read as 1.234, comma = decimal)
    //   "1,234"  USD -> null      (the same shape is refused)
    //   "1,234"  IDR -> 1234 minor (read as grouping, comma = thousands)
    // A KWD till expecting an en-US grouped integer therefore books 1.234 KWD
    // where the cashier meant 1,234 KWD -- 1000x under. Two comma groups are
    // unambiguous and are read as grouping on every exponent.
    it('reads a single comma group at exponent 3 as a decimal fraction', () => {
      expect(parseMoneyInput('1,234', 'KWD')).toBe(1234);
      expect(parseMoneyInput('5,123', 'KWD')).toBe(5123);
      expect(parseMoneyInput('1,234.5', 'KWD')).toBe(1234500);
    });

    it('reads two or more comma groups as thousands separators', () => {
      expect(parseMoneyInput('1,234,567', 'KWD')).toBe(1234567000);
      expect(parseMoneyInput('1.234,56', 'KWD')).toBe(1234560);
    });
  });
});

describe('formatMoneyInput', () => {
  it('formats exponent-0 currencies as clean whole digits', () => {
    expect(formatMoneyInput(5000, 'IDR')).toBe('5000');
    expect(formatMoneyInput(0, 'IDR')).toBe('0');
    expect(formatMoneyInput(35000, 'IDR')).toBe('35000');
    expect(formatMoneyInput(1000, 'JPY')).toBe('1000');
  });

  it('formats exponent-2 currencies with trimmed decimals', () => {
    expect(formatMoneyInput(5000, 'USD')).toBe('50');
    expect(formatMoneyInput(5050, 'USD')).toBe('50.50');
    expect(formatMoneyInput(5005, 'USD')).toBe('50.05');
    expect(formatMoneyInput(5, 'USD')).toBe('0.05');
    expect(formatMoneyInput(0, 'USD')).toBe('0');
  });

  it('formats exponent-3 currencies with up to 3 decimals', () => {
    expect(formatMoneyInput(5000, 'KWD')).toBe('5');
    expect(formatMoneyInput(5123, 'KWD')).toBe('5.123');
    expect(formatMoneyInput(5120, 'KWD')).toBe('5.120');
  });

  it('returns empty string for negative or non-finite numbers', () => {
    expect(formatMoneyInput(-1, 'IDR')).toBe('');
    expect(formatMoneyInput(Number.NaN, 'IDR')).toBe('');
    expect(formatMoneyInput(Number.POSITIVE_INFINITY, 'IDR')).toBe('');
  });
});

describe('minorUnitsToInputString', () => {
  it('formats exact decimals for inputs requiring full padded decimals', () => {
    expect(minorUnitsToInputString(5000, 0)).toBe('5000');
    expect(minorUnitsToInputString(5000, 2)).toBe('50.00');
    expect(minorUnitsToInputString(5050, 2)).toBe('50.50');
    expect(minorUnitsToInputString(5, 2)).toBe('0.05');
    expect(minorUnitsToInputString(0, 2)).toBe('0.00');
  });
});

describe('parseBalanceInput', () => {
  it('parses opening/closing balances in IDR including grouped thousands', () => {
    expect(parseBalanceInput('100000', 'IDR')).toBe(100000);
    expect(parseBalanceInput('100.000', 'IDR')).toBe(100000);
    expect(parseBalanceInput('0', 'IDR')).toBe(0);
    expect(parseBalanceInput('', 'IDR')).toBe(0);
  });

  it('parses balances in USD', () => {
    expect(parseBalanceInput('100', 'USD')).toBe(10000);
    expect(parseBalanceInput('100.50', 'USD')).toBe(10050);
  });
});

describe('two-way round-trip stability', () => {
  it('round-trips all representative amounts in IDR', () => {
    const samples = [0, 1, 100, 500, 5000, 25000, 50000, 100000, 1234567];
    for (const minor of samples) {
      const formatted = formatMoneyInput(minor, 'IDR');
      expect(parseMoneyInput(formatted, 'IDR')).toBe(minor);
    }
  });

  it('round-trips all representative amounts in USD', () => {
    const samples = [0, 5, 50, 100, 500, 5000, 5050, 123450];
    for (const minor of samples) {
      const formatted = formatMoneyInput(minor, 'USD');
      expect(parseMoneyInput(formatted, 'USD')).toBe(minor);
    }
  });
});

// ── The exponent sweep. Two separate defects in this family were only caught
//    by hand-probing a currency whose exponent was not 2 (4-digit grouping
//    swallowed as thousands at exp 3 — round 9 — and the zero phantom —
//    round 12). This pins the whole class instead of the two values.

const EXPONENT_SAMPLES: Array<[string, number]> = [
  ['IDR', 0],
  ['USD', 2],
  ['KWD', 3],
];

describe('exponent sweep: minorUnitsToInputString ⇄ parseMoneyInput', () => {
  it('round-trips the samples that triggered past defects, per exponent', () => {
    const minors = [
      0, 1, 2, 5, 9, 10, 99, 100, 101, 999, 1000, 1001, 1234, 9999, 10_000,
      123_456, 1_000_000, 9_999_999,
    ];
    for (const [currency, exp] of EXPONENT_SAMPLES) {
      for (const minor of minors) {
        const text = minorUnitsToInputString(minor, exp);
        expect(parseMoneyInput(text, currency)).toBe(minor);
      }
    }
  });

  it('never treats a 4-digit group as thousands for a 3-exponent currency', () => {
    // KWD 1.234 is one dinar and 234 fils, NOT 1234 dinars.
    expect(parseMoneyInput('1.234', 'KWD')).toBe(1234);
    expect(minorUnitsToInputString(1234, 3)).toBe('1.234');
    expect(minorUnitsToInputString(1000, 3)).toBe('1.000');
    expect(parseMoneyInput('1.000', 'KWD')).toBe(1000);
  });

  it('keeps the zero phantom out of the exp-3 and exp-0 inputs', () => {
    expect(parseMoneyInput(minorUnitsToInputString(0, 3), 'KWD')).toBe(0);
    expect(parseMoneyInput('0', 'KWD')).toBe(0);
    expect(parseMoneyInput('', 'KWD')).toBeNull();
    expect(parseMoneyInput('0', 'IDR')).toBe(0);
    expect(parseMoneyInput('', 'IDR')).toBeNull();
  });

  it('formatMoneyInput round-trips through parseMoneyInput for every exponent', () => {
    for (const [currency] of EXPONENT_SAMPLES) {
      for (const minor of [0, 7, 70, 700, 1234, 543_210]) {
        expect(parseMoneyInput(formatMoneyInput(minor, currency), currency)).toBe(minor);
      }
    }
  });
});

describe('minorUnitsToInputString rejects non-finite input', () => {
  // A read that answers NaN or Infinity (a corrupt row, a JSON number that
  // overflowed) must not paint 'NaN' into an <input>: the operator would then
  // save the literal text back. The guard returns an empty field instead.
  it('returns an empty string rather than NaN text', () => {
    expect(minorUnitsToInputString(Number.NaN, 2)).toBe('');
    expect(minorUnitsToInputString(Number.POSITIVE_INFINITY, 0)).toBe('');
    expect(minorUnitsToInputString(Number.NEGATIVE_INFINITY, 3)).toBe('');
  });
});
