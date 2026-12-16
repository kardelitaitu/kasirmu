/**
 * @vitest-environment node
 *
 * The Store POS sub-views (Sales History and Stock Inquiry) host their own
 * toolbars and controls inside the retail header shell. Round 26 raised the
 * Store POS main toolbar to the 44px touch floor (--touch-target-min) and
 * commit 0bb6628dd pinned that shape; the sub-view controls were still
 * 26-39px under a fine pointer, which put them below the same floor on the
 * exact screens a cashier taps on a tablet. This guard reads the shipped
 * sheets and asserts each control declares the token floor, so a revert of
 * any row fails loudly instead of silently shrinking the tap target.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const UI_SRC = resolve(__dirname, '..');
const HISTORY = readFileSync(resolve(UI_SRC, 'features/sales/SalesHistoryScreen.css'), 'utf-8');
const LOOKUP = readFileSync(resolve(UI_SRC, 'features/products/ProductLookupScreen.css'), 'utf-8');
const RETAIL = readFileSync(resolve(UI_SRC, 'features/retail/RetailPosScreen.css'), 'utf-8');
const REFUND = readFileSync(resolve(UI_SRC, 'features/sales/RefundModal.css'), 'utf-8');
const PRICE_OVERRIDE = readFileSync(resolve(UI_SRC, 'features/sales/PriceOverrideModal.css'), 'utf-8');

/** The first rule block (brace-matched) for a selector, whitespace-collapsed. */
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

const HISTORY_CONTROLS = [
  '.sales-history-export-btn',
  '.sales-history-chip',
  '.sales-history-date-range',
  '.sales-history-filter-date',
  '.sales-history-filter-select',
  '.sales-history-clear-filters-btn',
  '.sales-history-filter-input',
  '.sales-history-search-clear-btn',
  '.sales-history-action-btn',
  '.sales-history-page-btn',
  '.sales-history-sort-btn',
  '.sales-history-page-size-select',
];

const LOOKUP_CONTROLS = [
  '.product-search-input',
  '.product-barcode-input',
  '.product-scan-btn',
  '.product-retry-btn',
  '.product-empty-clear-search',
];

describe('Sales History sub-view controls sit on the 44px touch floor', () => {
  it.each(HISTORY_CONTROLS)('%s declares a touch-target floor', (selector) => {
    const body = ruleBody(HISTORY, selector);
    expect(body, selector + ' lost its 44px floor — see round 33 (0bb6628dd sibling)').toMatch(
      /(min-height|height|width):\s*var\(--touch-target-min\)/,
    );
  });
});

// Round 51: the Sales History detail modal's action row (Close, Refund, Reprint,
// e-Faktur) and the Refund dialog's own controls were still shared .btn--md /
// space-11 sizes under a fine pointer — 28px buttons, 34px inputs, 39px close —
// while the history toolbar around them already sat on the 44px floor.
describe('Sales History detail modal actions sit on the 44px touch floor', () => {
  it('floors every shared .btn inside the history modal', () => {
    expect(HISTORY).toMatch(/\.sales-history-modal \.btn\s*\{[^}]*min-height:\s*var\(--touch-target-min\)/);
  });

  it('floors the e-Faktur stamp fields', () => {
    const stamp = ruleBody(HISTORY, '.sales-history-stamp-select,\n.sales-history-stamp-input');
    expect(stamp).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });

  it('pins the action row to the scroll port bottom so the 44px buttons stay in view', () => {
    const actions = ruleBody(HISTORY, '.sales-history-modal-actions');
    expect(actions).toMatch(/position:\s*sticky/);
    expect(actions).toMatch(/bottom:\s*0/);
    expect(actions).toMatch(/background:\s*var\(--color-bg-elevated\)/);
  });
});

describe('Refund dialog controls sit on the 44px touch floor', () => {
  it.each([
    ['.refund-close', /min-height:\s*var\(--touch-target-min\)/],
    ['.refund-line-label', /min-height:\s*var\(--touch-target-min\)/],
    ['.refund-qty-btn', /height:\s*var\(--touch-target-min\)/],
    ['.refund-input', /min-height:\s*var\(--touch-target-min\)/],
  ])('%s declares a touch-target floor', (selector, floor) => {
    expect(ruleBody(REFUND, selector)).toMatch(floor);
  });

  it('floors the Cancel / Process Refund and Done buttons', () => {
    expect(REFUND).toMatch(/\.refund-actions \.btn,\s*\.refund-done \.btn\s*\{[^}]*min-height:\s*var\(--touch-target-min\)/);
  });

  it('pins the refund actions to the scroll port bottom so the commit stays in view', () => {
    const actions = ruleBody(REFUND, '.refund-actions');
    expect(actions).toMatch(/position:\s*sticky/);
    expect(actions).toMatch(/bottom:\s*0/);
    expect(actions).toMatch(/background:\s*var\(--color-pos-modal-bg\)/);
  });

  it('mixes the danger text toward the foreground so it clears AA in light theme', () => {
    expect(ruleBody(REFUND, '.refund-total-amount')).toContain(
      'color-mix(in srgb, var(--color-danger) 65%, var(--color-fg))',
    );
    expect(ruleBody(REFUND, '.refund-error')).toContain(
      'color-mix(in srgb, var(--color-danger) 65%, var(--color-fg))',
    );
  });
});

describe('Stock Inquiry sub-view controls sit on the 44px touch floor', () => {
  it.each(LOOKUP_CONTROLS)('%s declares a touch-target floor', (selector) => {
    const body = ruleBody(LOOKUP, selector);
    expect(body, selector + ' lost its 44px floor — see round 33').toMatch(
      /(min-height|height):\s*var\(--touch-target-min\)/,
    );
  });
});

// Round 36: the Store POS cart action row (Discount / Hold / Clear) and the
// shortcuts modal Close were the last retail-owned controls measured under the
// 44px floor (32px), while the Restaurant POS keeps its counterpart at 49px.
// The action row now declares the token, and the shortcuts help modal grew its
// keycaps from 7.875px to the 10.5px caption size with a viewport-bounded list.
describe('Store POS cart action row sits on the 44px touch floor', () => {
  it.each(['.retail-cart-action-btn', '.retail-cart-action-btn--pay'])('%s declares a touch-target floor', (selector) => {
    const body = ruleBody(RETAIL, selector);
    expect(body, selector + ' lost its 44px floor — see round 36').toMatch(
      /(min-height|height):\s*var\(--touch-target-min\)/,
    );
  });
});

describe('Store POS shortcuts help modal fits a short window', () => {
  it('scrolls the shortcut list inside the dialog', () => {
    const grid = ruleBody(RETAIL, '.retail-shortcuts-grid');
    expect(grid).toMatch(/max-height:/);
    expect(grid).toMatch(/overflow-y:\s*auto/);
  });
  it('keeps the Close button on the touch floor', () => {
    const close = ruleBody(RETAIL, '.retail-shortcuts-close');
    expect(close).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });
  it('keycaps use the xs size and a 24px-tall chip instead of text-2xs', () => {
    const key = ruleBody(RETAIL, '.retail-shortcuts-key');
    expect(key).toMatch(/font-size:\s*var\(--text-xs\)/);
    expect(key).toContain('min-height: var(--space-6)');
  });
});

// Round 41: with a coarse pointer (tablet) the reminder popup rows inherited
// their own 28px min-height over the global 44px button catch-all, the price
// override link stayed 21px, and the dismiss control grew to 44px over the
// first row (which only reserved space-8). All three are fixed in the coarse
// media block; the popup's clearance band grows with the rows.
describe('Store POS touch (coarse) overrides reach the popup and the override link', () => {
  const coarse = (() => {
    const at = RETAIL.indexOf('@media (pointer: coarse) {');
    if (at === -1) throw new Error('no coarse block');
    const open = RETAIL.indexOf('{', at);
    let depth = 0;
    for (let i = open; i < RETAIL.length; i++) {
      if (RETAIL[i] === '{') depth++;
      else if (RETAIL[i] === '}') { depth--; if (depth === 0) return RETAIL.slice(open + 1, i); }
    }
    throw new Error('unbalanced coarse block');
  })();

  it('raises the price override link to the touch floor', () => {
    expect(coarse).toMatch(/\.retail-cart-line-override\s*\{[^}]*min-height:\s*var\(--touch-target-min\)/);
  });

  it('raises the reminder rows to the touch floor and reserves the larger dismiss column', () => {
    expect(coarse).toMatch(/\.retail-reminder-row\s*\{[^}]*min-height:\s*var\(--touch-target-min\)/);
    expect(coarse).toMatch(
      /\.retail-reminder-popup > \.retail-reminder-row:first-of-type\s*\{[^}]*padding-right:\s*var\(--touch-target-min\)/,
    );
  });

  it('grows the popup clearance band with the coarse rows', () => {
    expect(coarse).toMatch(
      /body:has\(\.retail-reminder-popup\):not\(:has\(\.memo-stack\)\) \.retail-grid,\s*body:has\(\.retail-reminder-popup\):not\(:has\(\.memo-stack\)\) \.retail-grid > \[role="grid"\]\s*\{[^}]*calc\(\s*var\(--space-10\)\s*\+\s*var\(--space-6\)\s*\+\s*3\s*\*\s*var\(--touch-target-min\)/,
    );
  });
});

// Round 42: at the 960x600 minimum window the Add/Edit Product form is 673px
// tall in a 504px scroll pane, so its Cancel / Save action row (y 693-737) sat
// below the fold until the form was scrolled. The action bar now sticks to the
// bottom of the scroll port, with the form's bottom padding moved onto the bar
// so the last field still clears it at scroll end (measured: 190px max scroll,
// last field bottom 474 vs bar top 495 at 960x600).
describe('Store POS product dialogs keep their action bar in view', () => {
  it('sticks the modal action bar to the bottom of the scrolling form', () => {
    const actions = ruleBody(RETAIL, '.retail-edit-modal-actions');
    expect(actions).toMatch(/position:\s*sticky/);
    expect(actions).toMatch(/bottom:\s*0/);
    expect(actions).toMatch(/background:\s*var\(--color-pos-modal-bg\)/);
  });

  it('moves the form bottom padding onto the sticky bar so the last field clears it', () => {
    const form = ruleBody(RETAIL, '.retail-edit-modal-form');
    expect(form).toMatch(/padding:\s*var\(--space-4\) var\(--space-5\) 0/);
    const actions = ruleBody(RETAIL, '.retail-edit-modal-actions');
    expect(actions).toContain('var(--space-3) var(--space-5) var(--space-5)');
  });
});

// Round 45: the function bar must stay one row at the 960px minimum window.
// The original comment claimed the compact tier below 1180 was what kept all
// 13 buttons on-screen; with quick-return and table-management both enabled
// (the real-backend feature set; the dev mock returns five unrelated keys) the
// bar measured scrollWidth 1121 vs clientWidth 960 at 960, 97px overflow at
// 1024, 17px at 1280. The compact tier now starts at 1320 and the keycap
// chips fold below 1120, where the extra empty margin used to hide the last
// button.
describe('Store POS function bar keeps all 13 buttons in one row', () => {
  const containerBlock = (limit: number): string => {
    const at = RETAIL.indexOf('@container (max-width: ' + limit + 'px) {');
    if (at === -1) throw new Error('no @container (max-width: ' + limit + 'px) block');
    const open = RETAIL.indexOf('{', at);
    let depth = 0;
    for (let i = open; i < RETAIL.length; i++) {
      if (RETAIL[i] === '{') depth++;
      else if (RETAIL[i] === '}') { depth--; if (depth === 0) return RETAIL.slice(open + 1, i); }
    }
    throw new Error('unbalanced container block at ' + limit);
  };

  it('compacts the buttons at 1320 (the 13-button bar overflows at 1280 otherwise)', () => {
    const block = containerBlock(1320);
    expect(block).toMatch(/\.retail-fn-btn\s*\{[^}]*font-size:\s*var\(--text-xs\)/);
  });

  it('folds the keycap chips below 1120 so the last button fits', () => {
    const block = containerBlock(1120);
    expect(block).toMatch(/\.retail-fn-btn \.retail-fn-key\s*\{[^}]*display:\s*none/);
  });
});

// Round 52: the two-step price override dialog (shared by retail and restaurant
// POS, opened from a cart line's Override link) still sized its close 39px,
// price input 42px, username input 34px and Cancel/Next 28px at 960x600. Its
// Next/Confirm button was white on raw --color-success-pos (#10b981) = 2.53:1
// in both themes, and the light-theme key legend was 3.26:1.
describe('PriceOverride dialog controls sit on the 44px touch floor', () => {
  const FLOORED = [
    '.price-override-close',
    '.price-override-input',
    '.price-override-username-input',
    '.price-override-cancel-btn',
    '.price-override-next-btn',
  ];
  it.each(FLOORED)('%s declares a touch-target floor', (selector) => {
    const body = ruleBody(PRICE_OVERRIDE, selector);
    expect(body, selector + ' lost its 44px floor — see round 52').toMatch(
      /(min-height|height|width):\s*var\(--touch-target-min\)/,
    );
  });

  it('darkens the green Next fill so white text clears AA, with a matching hover', () => {
    const next = ruleBody(PRICE_OVERRIDE, '.price-override-next-btn');
    expect(next).toMatch(/background:\s*color-mix\(in srgb, var\(--color-success-pos\) 70%, var\(--color-ink\)\)/);
    const hover = ruleBody(PRICE_OVERRIDE, '.price-override-next-btn:hover:not(:disabled)');
    expect(hover).toMatch(/background:\s*color-mix\(in srgb, var\(--color-success-pos-darker\) 70%, var\(--color-ink\)\)/);
  });

  it('keeps the light-theme Clear/Backspace legend above AA', () => {
    const clear = ruleBody(PRICE_OVERRIDE, '.price-override-pin-key--clear,\n.price-override-pin-key--backspace');
    expect(clear).toMatch(/color:\s*color-mix\(in srgb, var\(--color-fg-tertiary\) 70%, var\(--color-fg\)\)/);
  });
});

// Round 55: the low-stock filter could only be toggled by Ctrl+L or the
// dismissible reminder popup — the strip that announced the filter was a
// passive status div. Its fixed #2e578c fill (--color-primary-pos-light,
// defined once, does not flip per theme) also left light-theme --color-fg at
// 2.29:1 and the dark Clear button at 2.37:1. The Clear control and the
// theme-aware accent tint are pinned here.
describe('Store POS low-stock filter strip can be cleared without the keyboard', () => {
  it('floors the Clear button on the 44px touch target', () => {
    const body = ruleBody(RETAIL, '.retail-filter-clear-btn');
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });

  it('tints the strip with the theme accent instead of the fixed blue fill', () => {
    const body = ruleBody(RETAIL, '.retail-filter-indicator');
    expect(body).toMatch(/background:\s*color-mix\(in srgb, var\(--color-accent\) 14%, var\(--color-bg\)\)/);
    expect(body).not.toMatch(/--color-primary-pos-light/);
  });

  it('tints the active reminder row to match the strip in both themes', () => {
    const active = ruleBody(RETAIL, '.retail-reminder-row--active');
    expect(active).toMatch(/background:\s*color-mix\(in srgb, var\(--color-accent\) 16%, var\(--color-bg-popover\)\)/);
    const hover = ruleBody(RETAIL, '.retail-reminder-row--active:hover');
    expect(hover).toMatch(/color-mix\(in srgb, var\(--color-accent\) 22%, var\(--color-bg-popover\)\)/);
  });
});

// Round 61: the quantity picker's −/+ buttons measured 23.6x31.5 (rem-based
// space-9 shrinks with the zoom clamp), and a legacy '.retail-qty-modal input'
// width:100% rule outranked .retail-qty-input and squeezed them to 31px wide.
describe('Store POS quantity picker steppers sit on the 44px touch floor', () => {
  it('floors the − / + steppers on both axes', () => {
    const body = ruleBody(RETAIL, '.retail-qty-btn');
    expect(body).toMatch(/width:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/height:\s*var\(--touch-target-min\)/);
  });

  it('floors the numeric field so the stepper row stays 44px tall', () => {
    const body = ruleBody(RETAIL, '.retail-qty-input');
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });
});

// Round 62: a serial-tracked cart line rendered its serial field 18.6px tall
// at 8.75px text; only the coarse-pointer catch-all grew it. Floor it base-wide
// so desktop terminal staff can read and tap it too.
describe('Store POS serial-capture field sits on the 44px touch floor', () => {
  it('floors the field and lifts its text to the small body size', () => {
    const body = ruleBody(RETAIL, '.retail-cart-serial-input');
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/font-size:\s*var\(--text-sm\)/);
  });
});

// Round 63: removing the last cart line swaps in the empty state; the undo
// bar has to survive that swap, and its dismiss control must match the 44px
// floor of the other dialog dismiss buttons.
describe('Store POS undo bar keeps its affordances over the empty cart', () => {
  it('floors the dismiss control on both axes', () => {
    const body = ruleBody(RETAIL, '.retail-undo-bar-dismiss');
    expect(body).toMatch(/width:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/height:\s*var\(--touch-target-min\)/);
  });

  it('leaves a bottom gutter when the bar follows the empty state', () => {
    const body = ruleBody(RETAIL, '.retail-cart-empty + .retail-undo-bar');
    expect(body).toMatch(/margin-bottom:\s*var\(--space-2\)/);
  });
});

