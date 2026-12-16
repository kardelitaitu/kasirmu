/**
 * @vitest-environment node
 *
 * Round 56 audit of the post-sale ReceiptPreview shown inside the Store POS
 * payment dialog: the Skip / Issue Tax Invoice / Print Receipt buttons were
 * shared .btn--md 28.3px tall; the ASCII separator runs (coloured with
 * --color-border) failed axe color-contrast at 1.09:1 dark / 1.13:1 light; the
 * light-theme thank-you footer was 3.26:1; and the white-on-accent primary
 * fill used by Print Receipt (and by Complete Sale in the payment footer)
 * measured 3.88:1. This guard pins the floors and the colour mixes so a
 * revert fails loudly.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SHEET = readFileSync(
  resolve(__dirname, '..', 'features/sales/ReceiptPreview.css'),
  'utf-8',
);
const PAYMENT = readFileSync(
  resolve(__dirname, '..', 'features/sales/PaymentModal.css'),
  'utf-8',
);
const TSX = readFileSync(
  resolve(__dirname, '..', 'features/sales/ReceiptPreview.tsx'),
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

describe('ReceiptPreview action buttons sit on the 44px touch floor', () => {
  it('floors the scoped shared .btn in the action bar', () => {
    expect(ruleBody(SHEET, '.receipt-preview-actions .btn')).toMatch(
      /min-height:\s*var\(--touch-target-min\)/,
    );
  });
});

describe('ReceiptPreview and payment primary fills clear AA', () => {
  it('mixes the Print Receipt accent fill with ink, and its hover', () => {
    expect(ruleBody(SHEET, '.receipt-preview-actions .btn--primary')).toMatch(
      /background-color:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
    expect(ruleBody(SHEET, '.receipt-preview-actions .btn--primary:hover:not(:disabled)')).toMatch(
      /background-color:\s*color-mix\(in srgb, var\(--color-accent-hover\) 82%, var\(--color-ink\)\)/,
    );
  });

  it('mixes the Complete Sale accent fill with ink, and its hover', () => {
    expect(ruleBody(PAYMENT, '.payment-actions .btn--primary')).toMatch(
      /background-color:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
    expect(ruleBody(PAYMENT, '.payment-actions .btn--primary:hover:not(:disabled)')).toMatch(
      /background-color:\s*color-mix\(in srgb, var\(--color-accent-hover\) 82%, var\(--color-ink\)\)/,
    );
  });

  it('mixes the thank-you footer with the foreground for the light theme', () => {
    expect(ruleBody(SHEET, '.receipt-preview-footer')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-fg-tertiary\) 70%, var\(--color-fg\)\)/,
    );
  });
});

describe('ReceiptPreview scrolls inside the modal and keeps its actions pinned', () => {
  it('makes the section the scrollport of a long basket', () => {
    const body = ruleBody(SHEET, '.receipt-preview');
    expect(body).toMatch(/min-height:\s*0;/);
    expect(body).toMatch(/overflow-y:\s*auto;/);
  });

  it('keeps the paper from shrinking and clipping its own tail', () => {
    expect(ruleBody(SHEET, '.receipt-preview-paper')).toMatch(/flex-shrink:\s*0;/);
  });

  it('sticks the action row to the bottom of that scrollport', () => {
    const body = ruleBody(SHEET, '.receipt-preview-actions');
    expect(body).toMatch(/position:\s*sticky;/);
    expect(body).toMatch(/bottom:\s*0;/);
    expect(body).toMatch(/background:\s*var\(--color-pos-modal-bg\)/);
  });
});

describe('ReceiptPreview separators are decorative rules, not text', () => {
  it('draws both separators as zero-height borders', () => {
    expect(ruleBody(SHEET, '.receipt-preview-separator')).toMatch(/height:\s*0;/);
    expect(ruleBody(SHEET, '.receipt-preview-separator')).toMatch(/border-top:\s*1px dashed var\(--color-border\)/);
    expect(ruleBody(SHEET, '.receipt-preview-separator-thin')).toMatch(/height:\s*0;/);
    expect(ruleBody(SHEET, '.receipt-preview-separator-thin')).toMatch(/border-top:\s*1px dotted var\(--color-border\)/);
  });

  it('keeps the separator markup empty and hidden from assistive tech', () => {
    expect(TSX).not.toMatch(/const separator =/);
    expect(TSX).not.toMatch(/const thinSep =/);
    const separators = TSX.match(/className="receipt-preview-separator(-thin)?"/g) ?? [];
    expect(separators.length).toBeGreaterThanOrEqual(4);
    expect(TSX).not.toMatch(/receipt-preview-separator[^>]*>\s*[─·]/);
    expect(TSX.match(/className="receipt-preview-separator[^"]*" aria-hidden="true"/g)?.length).toBe(separators.length);
  });

  it('keeps the action row out of the landmark set (a div, not a footer)', () => {
    expect(TSX).not.toMatch(/<footer className="receipt-preview-actions">/);
    expect(TSX).toMatch(/<div className="receipt-preview-actions">/);
  });
});
