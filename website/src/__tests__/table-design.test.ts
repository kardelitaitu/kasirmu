import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import rehypeTableDesign from '../plugins/rehype-table-design.mjs';

/**
 * README table design system (assets/comparison.svg, pricing.svg;
 * owner ruling 2026-12-26): no outer box / vertical rules / zebra,
 * strong slate header rule, hairlines between rows only, one
 * highlighted column on soft blue tint with rounded ends, brand
 * blue accent, Lucide checks, muted footnote inside the block.
 * Every table inherits: markdown via rehype-table-design,
 * marketing by carrying .oz-table.
 */
const CSS = readFileSync(join(import.meta.dirname, '..', 'styles', 'global.css'), 'utf-8');
const read = (p: string) => readFileSync(join(import.meta.dirname, '..', p), 'utf-8');

describe('table design system — CSS', () => {
  it('defines slate rule, hairline and tint tokens in both themes', () => {
    expect(CSS).toContain('--color-table-rule: #334155');
    expect(CSS).toContain('--color-table-hairline: #E2E8F0');
    expect(CSS).toContain('--color-table-tint: #EFF6FF');
    expect(CSS).toMatch(/:root\[data-theme="dark"\]\s*\{[\s\S]*?--color-table-tint:/);
  });
  it('strong header rule, hairlines between rows, no box or verticals', () => {
    expect(CSS).toMatch(/\.oz-table thead th \{[^}]*border-bottom: 2px solid var\(--color-table-rule\)/);
    expect(CSS).toMatch(/tbody tr:not\(:last-child\)[^}]*border-bottom: 1px solid var\(--color-table-hairline\)/);
    const oz = CSS.slice(CSS.indexOf('.oz-table {'), CSS.indexOf('.docs-content table'));
    expect(oz).not.toMatch(/border-left|border-right|nth-child\(even\)/);
    expect(oz).toMatch(/\.oz-table :is\(th, td\) \{[^}]*border: 0;/);
  });
  it('highlight column tinted with rounded ends, checks brand blue', () => {
    expect(CSS).toMatch(/\.oz-table-highlight \{[^}]*background: var\(--color-table-tint\)/);
    expect(CSS).toMatch(/thead th\.oz-table-highlight \{[^}]*border-radius: 1rem 1rem 0 0/);
    expect(CSS).toMatch(/\.oz-check \{[^}]*color: var\(--color-blue\)/);
    expect(CSS).toMatch(/\.oz-table-note \{[^}]*color: var\(--color-muted\)/);
  });
  it('docs tables no longer use the boxed grid', () => {
    expect(CSS).not.toMatch(/\.docs-content :is\(th, td\) \{[^}]*border: 1px/);
  });
});

describe('table design system — markdown plugin', () => {
  const el = (tagName: string, children: unknown[] = []) => ({
    type: 'element', tagName, properties: {}, children,
  });
  const text = (value: string) => ({ type: 'text', value });
  function tree() {
    return {
      type: 'root',
      children: [
        el('table', [
          el('thead', [el('tr', [el('th', [text('Capability')]), el('th', [text('Pro')]), el('th', [text('Free')])])]),
          el('tbody', [
            el('tr', [el('td', [text('Cloud sync')]), el('td', [text('✓')]), el('td', [text('—')])]),
            el('tr', [el('td', [text('QRIS')]), el('td', [text('✓ (static) ¹')]), el('td', [text('✗')])]),
          ]),
        ]),
        el('p', [text('¹ Footnote text')]),
        el('p', [text('Ordinary paragraph')]),
      ],
    };
  }
  it('classes the table, highlights only the featured column, icons the marks', () => {
    const t = tree();
    rehypeTableDesign()(t);
    const table = t.children[0] as any;
    expect(table.properties.className).toContain('oz-table');
    const head = table.children[0].children[0].children;
    expect(head[1].properties.className).toContain('oz-table-highlight');
    expect(head[0].properties.className ?? []).not.toContain('oz-table-highlight');
    expect(head[2].properties.className ?? []).not.toContain('oz-table-highlight');
    const rows = table.children[1].children;
    expect(rows[0].children[1].properties.className).toContain('oz-table-highlight');
    const check = rows[0].children[1].children[0];
    expect(check.tagName).toBe('svg');
    expect(check.properties.className).toContain('oz-check');
    expect(check.children[0].properties.d).toBe('M20 6 9 17l-5-5');
    expect(rows[0].children[2].children[0].properties.className).toContain('oz-dash');
    expect(rows[1].children[2].children[0].properties.className).toContain('oz-cross');
    // Trailing cell text survives the icon swap.
    expect(JSON.stringify(rows[1].children[1])).toContain('(static)');
  });
  it('footnote paragraph after a table gets the note class, others do not', () => {
    const t = tree();
    rehypeTableDesign()(t);
    expect((t.children[1] as any).properties.className).toContain('oz-table-note');
    expect((t.children[2] as any).properties.className ?? []).not.toContain('oz-table-note');
  });
  it('is wired into the markdown processor', () => {
    const cfg = readFileSync(join(import.meta.dirname, '..', '..', 'astro.config.mjs'), 'utf-8');
    expect(cfg).toContain('rehypeTableDesign');
  });
});

describe('table design system — marketing tables inherit', () => {
  it.each([
    'components/FeatureTable.astro',
    'pages/[locale]/features.astro',
    'pages/[locale]/perbandingan.astro',
    'pages/[locale]/about.astro',
  ])('%s carries .oz-table with no boxed wrapper', (file) => {
    const src = read(file);
    expect(src).toContain('oz-table');
    const tableAt = src.indexOf('<table');
    expect(src.slice(Math.max(0, tableAt - 400), tableAt)).not.toMatch(/rounded-2xl border/);
  });
});
