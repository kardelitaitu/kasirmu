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

