/**
 * rehype-table-design — markdown tables join the README table design
 * system (assets/comparison.svg, assets/pricing.svg; owner ruling
 * 2026-12-26, CSS in global.css `.oz-table`).
 *
 * What authors keep writing: plain markdown tables, `✓` / `✗` / `—`
 * cells, an optional `¹ …` footnote paragraph after the table.
 * What renders: the table carries `.oz-table`; a column headed
 * exactly `kasir.mu` or `Pro` (the featured column in the reference
 * SVGs) is highlighted down its full height; leading ✓/✗ become
 * Lucide check/cross SVGs (brand blue / muted) with the glyph kept
 * for screen readers; a lone `—` is muted; a footnote paragraph
 * directly after a table gets `.oz-table-note`.
 *
 * Dependency-free hand walk, like rehype-callouts.
 */

const HIGHLIGHT_HEADERS = new Set(['kasir.mu', 'Pro']);

function textOf(node) {
  if (!node) return '';
  if (node.type === 'text') return node.value;
  return (node.children ?? []).map(textOf).join('');
}

function addClass(node, cls) {
  const props = (node.properties ??= {});
  const cur = Array.isArray(props.className) ? props.className : [];
  if (!cur.includes(cls)) props.className = [...cur, cls];
}

function icon(kind) {
  const paths =
    kind === 'check'
      ? [{ type: 'element', tagName: 'path', properties: { d: 'M20 6 9 17l-5-5' }, children: [] }]
      : [
          { type: 'element', tagName: 'path', properties: { d: 'M18 6 6 18' }, children: [] },
          { type: 'element', tagName: 'path', properties: { d: 'm6 6 12 12' }, children: [] },
        ];
  return {
    type: 'element',
    tagName: 'svg',
    properties: {
      className: [kind === 'check' ? 'oz-check' : 'oz-cross'],
      viewBox: '0 0 24 24',
      fill: 'none',
      stroke: 'currentColor',
      strokeWidth: '2.5',
      strokeLinecap: 'round',
      strokeLinejoin: 'round',
      ariaHidden: 'true',
      focusable: 'false',
    },
    children: paths,
  };
}

function srOnly(text) {
  return {
    type: 'element',
    tagName: 'span',
    properties: { className: ['sr-only'] },
    children: [{ type: 'text', value: text }],
  };
}

/** Leading ✓/✗ in a cell becomes the Lucide icon; rest of cell kept. */
function markCell(cell) {
  const first = cell.children?.[0];
  if (!first || first.type !== 'text') return;
  const m = first.value.match(/^\s*(✓|✗|✘)\s*/);
  if (m) {
    const glyph = m[1] === '✓' ? '✓' : '✗';
    first.value = first.value.slice(m[0].length);
    cell.children = [
      icon(glyph === '✓' ? 'check' : 'cross'),
      srOnly(glyph),
      ...(first.value ? [{ type: 'text', value: ` ${first.value}` }] : []),
      ...cell.children.slice(1),
    ];
    return;
  }
  if (textOf(cell).trim() === '—') {
    cell.children = [
      {
        type: 'element',
        tagName: 'span',
        properties: { className: ['oz-dash'] },
        children: [{ type: 'text', value: '—' }],
      },
    ];
  }
}

function rowsOf(section) {
  return (section?.children ?? []).filter(
    (c) => c.type === 'element' && c.tagName === 'tr',
  );
}
function cellsOf(row) {
  return (row.children ?? []).filter(
    (c) => c.type === 'element' && (c.tagName === 'th' || c.tagName === 'td'),
  );
}

function styleTable(table) {
  addClass(table, 'oz-table');
  const sections = (table.children ?? []).filter((c) => c.type === 'element');
  const head = sections.find((c) => c.tagName === 'thead');
  const headCells = head ? cellsOf(rowsOf(head)[0] ?? { children: [] }) : [];
  const highlight = headCells.findIndex((c) =>
    HIGHLIGHT_HEADERS.has(textOf(c).trim()),
  );
  for (const section of sections) {
    for (const row of rowsOf(section)) {
      cellsOf(row).forEach((cell, i) => {
        if (i === highlight) addClass(cell, 'oz-table-highlight');
        if (cell.tagName === 'td') markCell(cell);
      });
    }
  }
}

function walk(node) {
  if (!node || typeof node !== 'object') return;
  const children = node.children;
  if (Array.isArray(children)) {
    let prevWasTable = false;
    for (const child of children) {
      if (child.type === 'element' && child.tagName === 'table') {
        styleTable(child);
        prevWasTable = true;
        continue;
      }
      // Footnote paragraph directly after a table (¹ … / * …).
      if (
        prevWasTable &&
        child.type === 'element' &&
        child.tagName === 'p' &&
        /^[¹²³*]/.test(textOf(child).trim())
      ) {
        addClass(child, 'oz-table-note');
      }
      if (child.type === 'element') prevWasTable = false;
      walk(child);
    }
  }
}

export default function rehypeTableDesign() {
  return (tree) => walk(tree);
}
