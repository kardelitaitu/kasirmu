/**
 * @vitest-environment node
 *
 * Round 58 audit of the PaymentModal tender states reached from the Store POS:
 * Card showed 19.5px terminal chips (white on raw accent 3.88:1) and a label
 * hardcoded to #333 on the dark modal (1.57:1); QRIS buttons measured 39.4px;
 * the Credit open-bill input 37.9px; the PayLater select button 29.8px; and
 * the split section's way buttons (23x19), Split Evenly / + Add Split (22px,
 * accent/ink on accent-subtle 1.92:1), other/amount inputs (20-25px) and
 * remove button (38.5px) were all below the 44px floor. This guard pins the
 * floors and the contrast pairings so a revert fails loudly.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SHEET = readFileSync(
  resolve(__dirname, '..', 'features/sales/PaymentModal.css'),
  'utf-8',
);
const CARD = readFileSync(
  resolve(__dirname, '..', 'features/sales/payment/CardTenderPanel.tsx'),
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

const FLOORS = [
  '.payment-edc-btn',
  '.payment-qris-btn',
  '.payment-customer-input',
  '.payment-pay-later-select-btn',
  '.payment-split-way-btn',
  '.payment-split-btn',
  '.payment-split-other-input',
  '.payment-split-amount-input',
];

describe('Payment tender controls sit on the 44px touch floor', () => {
  for (const selector of FLOORS) {
    it('floors ' + selector, () => {
      expect(ruleBody(SHEET, selector)).toMatch(
        /min-height:\s*var\(--touch-target-min\)/,
      );
    });
  }

  it('floors the EDC terminal chips on both axes', () => {
    const body = ruleBody(SHEET, '.payment-edc-terminals .btn');
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/min-width:\s*var\(--touch-target-min\)/);
  });

  it('floors the split remove button on both axes', () => {
    const body = ruleBody(SHEET, '.payment-split-remove');
    expect(body).toMatch(/min-width:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });
});

describe('Payment tender contrast fixes', () => {
  it('moves the EDC terminal selector label off the hardcoded #333 fallback', () => {
    expect(CARD).not.toContain('var(--text-color, #333)');
    expect(CARD).toContain('className="payment-edc-terminals-label"');
    expect(ruleBody(SHEET, '.payment-edc-terminals-label')).toMatch(
      /color:\s*var\(--color-fg-secondary\)/,
    );
  });

  it('mixes the EDC terminal primary fill and its hover toward ink', () => {
    expect(ruleBody(SHEET, '.payment-edc-terminals .btn--primary')).toMatch(
      /background-color:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
    expect(ruleBody(SHEET, '.payment-edc-terminals .btn--primary:hover:not(:disabled)')).toMatch(
      /background-color:\s*color-mix\(in srgb, var\(--color-accent-hover\) 82%, var\(--color-ink\)\)/,
    );
  });

  it('mixes the muted EDC description and split ways label with the foreground', () => {
    expect(ruleBody(SHEET, '.payment-edc-description')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-fg-muted\) 70%, var\(--color-fg\)\)/,
    );
    expect(ruleBody(SHEET, '.payment-split-ways-label')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-fg-muted\) 70%, var\(--color-fg\)\)/,
    );
  });

  it('uses the subtle foreground on the split buttons and their hover', () => {
    const btn = ruleBody(SHEET, '.payment-split-btn');
    expect(btn).toMatch(/color:\s*var\(--color-accent-subtle-fg\)/);
    expect(btn).toMatch(/background:\s*var\(--color-accent-subtle\)/);
    expect(ruleBody(SHEET, '.payment-split-way-btn:hover')).toMatch(
      /color:\s*var\(--color-accent-subtle-fg\)/,
    );
  });
});
