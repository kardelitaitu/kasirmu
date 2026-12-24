// ── A zero money figure still has a currency, and it is not hardcoded ──────
//
// Round 73 found two production sites building a ZERO `Money` out of a literal code:
//   ui/src/features/customers/KasbonSettlementModal.tsx:254
//     formatMoney({ minor_units: 0, currency: 'IDR' })
//   ui/src/features/reports/InventoryReportScreen.tsx:128-133
//     { minorUnits: 0, currency: 'USD' }  (the printed sheet's subtotal/total/unit prices)
// The first made a USD store's empty kasbon pill read 'Total Owed: Rp 0'; the second
// stamped a USD footer on an IDR store's printed stock sheet, because the HAL receipt
// prints SUBTOTAL:/TOTAL: from exactly those values (crates/kasirmu-hal/src/drivers/receipt.rs:773-783).
//
// Both were plausible-looking fallbacks, which is why neither was caught: the screen had
// the right currency for every populated row and invented one only where there was
// nothing to read. This walker fails any money literal that fixes a code on a zero, so a
// future placeholder has to name the currency it is standing in for.

import { describe, it, expect } from 'vitest';
import fs from 'fs';
import path from 'path';

const UI_SRC = path.resolve(__dirname, '..');

/** A money literal with zero minor units and a hardcoded ISO code. */
const ZERO_MONEY_LITERAL = /\bminor_?[Uu]nits:\s*0\s*,\s*currency:\s*['"][A-Za-z]{3}['"]/;

/**
 * The CALL form of the same mistake, added by round 88 after
 * DASHBOARD-ZERO-DAY-USD-01: formatTotal(0, 'USD') in the daily-total widget. A
 * zero passed as a NUMBER argument with a literal code is the same claim as the
 * object literal above, and the first pattern cannot see it.
 */
const ZERO_MONEY_CALL = /\bformat\w*\(\s*0\s*,\s*['"][A-Za-z]{3}['"]/;

/** Files allowed to build a zero money from a literal code, with the reason. */
const ALLOWED = new Map<string, string>([]);

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === '__tests__' || entry.name === 'node_modules' || entry.name === 'dev-mock' || entry.name.startsWith('.')) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else if (/\.(ts|tsx)$/.test(entry.name)) out.push(full);
  }
  return out;
}

export function hasHardcodedZeroCurrency(source: string): boolean {
  return ZERO_MONEY_LITERAL.test(source) || ZERO_MONEY_CALL.test(source);
}

describe('zero money figures name a real currency', () => {
  const files = walk(UI_SRC);

  it('has production files to scan', () => {
    expect(files.length).toBeGreaterThan(500);
  });

  it('never builds a zero Money from a hardcoded currency code', () => {
    const violations: string[] = [];
    for (const file of files) {
      const rel = path.relative(UI_SRC, file).split(path.sep).join('/');
      if (ALLOWED.has(rel)) continue;
      const source = fs.readFileSync(file, 'utf-8');
      if (hasHardcodedZeroCurrency(source)) {
        violations.push(`${rel}: builds a zero Money with a hardcoded currency code`);
      }
    }
    expect(violations).toEqual([]);
  });

  it('the detector flags the CALL form round 88 found', () => {
    // Interpolated so the source of this test does not itself trip the walker.
    const zeroWithCode = 'formatTotal(0, ' + String.fromCharCode(39) + 'USD' + String.fromCharCode(39) + ')';
    expect(hasHardcodedZeroCurrency(zeroWithCode)).toBe(true);
    expect(hasHardcodedZeroCurrency('formatMoney(0, ' + String.fromCharCode(39) + 'IDR' + String.fromCharCode(39) + ')')).toBe(true);
    // The fixed shape names a variable, and stays green.
    expect(hasHardcodedZeroCurrency('formatTotal(0, storeCurrency)')).toBe(false);
  });

  it('the detector flags the two shapes round 73 found', () => {
    expect(hasHardcodedZeroCurrency(`formatMoney({ minor_units: 0, currency: 'IDR' } as Money)`)).toBe(true);
    expect(hasHardcodedZeroCurrency(`subtotal: { minorUnits: 0, currency: 'USD' },`)).toBe(true);
    // And the fixed shapes stay green.
    expect(hasHardcodedZeroCurrency(`formatMoney({ minor_units: 0, currency: owedCurrency } as Money)`)).toBe(false);
    expect(hasHardcodedZeroCurrency(`subtotal: { minorUnits: 0, currency: sheetCurrency },`)).toBe(false);
  });
});
