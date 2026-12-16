/**
 * @vitest-environment node
 *
 * Round 59 audit of the PaymentModal customer surface (reached from Store POS):
 * the search overlay declared a second unnamed role=dialog (axe
 * aria-dialog-name); the badge Change/Remove buttons were 39x16 and 9x14; the
 * search input 34px and Cancel 30px; the loyalty Redeem button 23px high with
 * white on --color-warning at 3.84:1 in light; the redeem input/cancel 21-22px;
 * and the PayLater warning line read 1.18:1 in dark because warning-fg resolves
 * near-black there. This guard pins the floors, the contrast pairings and the
 * single-dialog structure.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SHEET = readFileSync(
  resolve(__dirname, '..', 'features/sales/PaymentModal.css'),
  'utf-8',
);
const MODAL = readFileSync(
  resolve(__dirname, '..', 'features/sales/PaymentModal.tsx'),
  'utf-8',
);

function ruleBody(sheet: string, selector: string): string {
  const at = sheet.indexOf(selector + ' {');
  if (at === -1) throw new Error('selector not found: ' + selector);
  const open = sheet.indexOf('{', at);
  let depth = 0;
  for (let i = open; i < sheet.length; i++) {
    if (sheet[i] === '{') depth++;
    else if (sheet[i] === '}') { depth--; if (depth === 0) return sheet.slice(open + 1, i); }
  }
  throw new Error('unbalanced block: ' + selector);
}

const HEIGHT_FLOORS = [
  '.payment-customer-search-input',
  '.payment-customer-search-close',
  '.payment-loyalty-redeem-btn',
  '.payment-loyalty-cancel-btn',
  '.payment-loyalty-input',
];

describe('Payment customer and loyalty controls sit on the 44px touch floor', () => {
  for (const selector of HEIGHT_FLOORS) {
    it('floors ' + selector, () => {
      expect(ruleBody(SHEET, selector)).toMatch(
        /min-height:\s*var\(--touch-target-min\)/,
      );
    });
  }

  for (const selector of ['.payment-customer-change', '.payment-customer-remove']) {
    it('floors ' + selector + ' on both axes', () => {
      const body = ruleBody(SHEET, selector);
      expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
      expect(body).toMatch(/min-width:\s*var\(--touch-target-min\)/);
    });
  }
});

describe('Payment customer and loyalty contrast fixes', () => {
  it('mixes the loyalty redeem fill toward ink at rest and on hover', () => {
    expect(ruleBody(SHEET, '.payment-loyalty-redeem-btn')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-warning\) 75%, var\(--color-ink\)\)/,
    );
    expect(ruleBody(SHEET, '.payment-loyalty-redeem-btn:hover')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-warning\) 70%, var\(--color-ink\)\)/,
    );
  });

  it('mixes the PayLater warning line with the foreground instead of warning-fg', () => {
    const body = ruleBody(SHEET, '.payment-pay-later-warning');
    expect(body).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-warning\) 65%, var\(--color-fg\)\)/,
    );
    expect(body).not.toMatch(/color:\s*var\(--color-warning-fg\)/);
  });
});

describe('The customer search overlay is a backdrop, not a second dialog', () => {
  it('leaves role=dialog on the panel only', () => {
    const at = MODAL.indexOf('className="payment-customer-search-overlay"');
    expect(at).toBeGreaterThan(-1);
    const openTag = MODAL.slice(at, MODAL.indexOf('>', at));
    expect(openTag).toContain('role="presentation"');
    expect(openTag).not.toContain('role="dialog"');
    const panelAt = MODAL.indexOf('className="payment-customer-search-modal"');
    expect(panelAt).toBeGreaterThan(-1);
    expect(MODAL.slice(panelAt, MODAL.indexOf('>', panelAt))).toContain('role="dialog"');
  });
});
