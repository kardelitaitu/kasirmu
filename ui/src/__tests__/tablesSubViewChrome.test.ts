/**
 * @vitest-environment node
 *
 * Round 57 audit of the Store POS Tables sub-view (reached through the
 * sidebar once table-management is enabled): at 960x600 the header actions
 * (Legend 17.8px, Arrange / Add Table 19.5px), section pills and Manage
 * Sections (28.3px) and the 12 table cards (35.4px) sat below the 44px touch
 * floor; white on raw --color-accent / --color-danger measured 3.88:1 /
 * 2.77-3.58:1; and the add-table modal's close, fields, chips and buttons
 * were 16-34px with accent text on --color-accent-subtle at 2.64:1. This
 * guard pins the floors and colour mixes so a revert fails loudly.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SHEET = readFileSync(
  resolve(__dirname, '..', 'features/tables/TableManagementScreen.css'),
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

describe('Tables sub-view controls sit on the 44px touch floor', () => {
  it('floors the header actions, section pills and table cards', () => {
    const block = ruleBody(
      SHEET,
      '.tables-header-actions .btn,\n.tables-sections .btn,\n.tables-section-btn,\n.tables-manage-sections-btn,\n.tables-legend-toggle,\n.tables-arrange-toggle,\n.tables-table',
    );
    expect(block).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });
});

describe('Tables sub-view accent and status fills clear AA', () => {
  it('darkens the active section pill toward ink', () => {
    const body = ruleBody(SHEET, '.tables-section-btn.active');
    expect(body).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
    expect(body).toMatch(
      /border-color:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
  });

  it('darkens the active section badge wash instead of lightening it', () => {
    expect(ruleBody(SHEET, '.tables-section-btn.active .tables-section-badge')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-ink\) 25%, transparent\)/,
    );
  });

  it('darkens the primary button fill and its hover', () => {
    expect(ruleBody(SHEET, '.tables .btn--primary')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
    expect(ruleBody(SHEET, '.tables .btn--primary:hover:not(:disabled)')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-accent-hover\) 82%, var\(--color-ink\)\)/,
    );
  });

  it('darkens the active toggle toward ink', () => {
    const body = ruleBody(SHEET, '.tables-arrange-toggle.active');
    expect(body).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-accent\) 82%, var\(--color-ink\)\)/,
    );
  });

  it('mixes the occupied badges so both themes clear AA', () => {
    expect(ruleBody(SHEET, '.tables-section-badge--occupied')).toMatch(
      /color:\s*color-mix\(in srgb, var\(--color-danger\) 65%, var\(--color-fg\)\)/,
    );
    expect(ruleBody(SHEET, '.tables-section-btn.active .tables-section-badge--occupied')).toMatch(
      /background:\s*color-mix\(in srgb, var\(--color-danger\) 70%, var\(--color-ink\)\)/,
    );
  });
});

describe('Tables add/edit modal controls sit on the 44px touch floor', () => {
  it('floors the close button on both axes', () => {
    const body = ruleBody(SHEET, '.tables-modal-close-btn');
    expect(body).toMatch(/min-width:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
  });

  it('floors the form inputs and selects', () => {
    expect(ruleBody(SHEET, '.tables-modal-field input,\n.tables-modal-field select')).toMatch(
      /min-height:\s*var\(--touch-target-min\)/,
    );
  });

  it('floors the section chips on both axes', () => {
    const body = ruleBody(SHEET, '.tables-modal-chip');
    expect(body).toMatch(/min-height:\s*var\(--touch-target-min\)/);
    expect(body).toMatch(/min-width:\s*var\(--touch-target-min\)/);
  });

  it('floors the footer buttons', () => {
    expect(ruleBody(SHEET, '.tables-modal-footer .btn')).toMatch(
      /min-height:\s*var\(--touch-target-min\)/,
    );
  });

  it('uses the subtle foreground on the active section chip', () => {
    expect(ruleBody(SHEET, '.tables-modal-chip.active')).toMatch(
      /color:\s*var\(--color-accent-subtle-fg\)/,
    );
  });
});
