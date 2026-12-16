/**
 * @vitest-environment node
 *
 * Round 53 audit of the shared ItemModifierModal opened from a Store POS cart
 * line (seeded with modifier groups): at 960x600 the close button was 25x25,
 * each option 34px high and Cancel/Add to Order 32px; white on raw
 * --color-accent read 3.88:1 (dark) and --color-success/danger text on their
 * 12% tints measured 3.01:1 (light). This guard pins the floors and the colour
 * mixes so a revert fails loudly.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SHEET = readFileSync(
  resolve(__dirname, '..', 'features/sales/components/ItemModifierModal.css'),
  'utf-8',
);

function ruleBody(selector: string): string {
  // The sheet has both a combined selector (".modifier-cancel-btn,\n.modifier-confirm-btn {")
  // and a standalone ".modifier-confirm-btn {" rule. Take the first occurrence
  // that actually STARTS a rule (previous non-space char is "}" or the sheet
  // opens there), so a selector that only appears after a comma is skipped.
  const needle = selector + ' {';
  let at = -1;
  let from = 0;
  for (;;) {
    const i = SHEET.indexOf(needle, from);
    if (i === -1) break;
    let j = i - 1;
    while (j >= 0 && /\s/.test(SHEET[j]!)) j--;
    if (j < 0 || SHEET[j] === '}') { at = i; break; }
    from = i + needle.length;
  }
  if (at === -1) throw new Error('selector not found: ' + selector);
  const open = SHEET.indexOf('{', at);
  let depth = 0;
  for (let i = open; i < SHEET.length; i++) {
    if (SHEET[i] === '{') depth++;
    else if (SHEET[i] === '}') { depth--; if (depth === 0) return SHEET.slice(open + 1, i); }
  }
  throw new Error('unbalanced block: ' + selector);
}

describe('ItemModifierModal controls sit on the 44px touch floor', () => {
  it.each(['.modifier-close-btn', '.modifier-option'])('%s declares a touch-target floor', (selector) => {
    expect(ruleBody(selector), selector + ' lost its 44px floor — see round 53').toMatch(
      /(min-height|height|width):\s*var\(--touch-target-min\)/,
    );
  });

  it('floors both action buttons', () => {
    const body = ruleBody('.modifier-cancel-btn,\n.modifier-confirm-btn');
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });
});

describe('ItemModifierModal text clears AA in both themes', () => {
  it('mixes the valid and invalid group counters with the foreground', () => {
    expect(ruleBody('.modifier-group-count--valid')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-success\) 65%, var\(--color-fg\)\)/,
    );
    expect(ruleBody('.modifier-group-count--invalid')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-danger\) 65%, var\(--color-fg\)\)/,
    );
  });

  it('mixes the free-price and surcharge texts with the foreground', () => {
    expect(ruleBody('.modifier-option-price--free')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-success\) 65%, var\(--color-fg\)\)/,
    );
    expect(ruleBody('.modifier-price-value--surcharge')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-accent\) 72%, var\(--color-fg\)\)/,
    );
  });

  it('darkens the confirm fill and its hover so white text clears AA', () => {
    expect(ruleBody('.modifier-confirm-btn')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
    expect(ruleBody('.modifier-confirm-btn:hover:not(:disabled)')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-accent-hover\) 82%, var\(--color-ink\)\)/,
    );
  });
});
