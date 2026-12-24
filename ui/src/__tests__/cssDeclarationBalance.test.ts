// ── CSS declaration paren balance walker ────────────────────────────────
//
// No linter in this repo sees a .css file. ESLint is not wired to them, and the
// browser's error recovery makes a malformed declaration INVISIBLE at runtime:
// it drops the declaration and keeps parsing, so a stylesheet with a stray
// parenthesis looks fine in the source, loads without an error, and simply
// renders without the property it declared.
//
// Two shipped that way (measured 2026-12-24, 157 files):
//   features/customers/KasbonSettlementModal.css:4   background: var(--color-bg-overlay))
//   features/reports/DashboardScreen.css:420          background: var(--color-warning-subtle))
// Both voids a `background` -- the Kasbon modal's dimming layer and the dashboard
// debt card's warning badge. Counting parentheses per declaration is enough to
// catch the class: every real value balances, and the one string in the tree that
// contains parens (theme/components.css:335, an inline SVG data URI with
// `url(%23n)` inside it) balances too.
//
// Scope is deliberately the whole stylesheet tree, not the two files that were
// broken, so the next stray paren fails here instead of shipping silently.

import { describe, it, expect } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';

const SRC = join(process.cwd(), 'src');

function cssFiles(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const abs = join(dir, entry.name);
    if (entry.isDirectory()) cssFiles(abs, out);
    else if (entry.name.endsWith('.css')) out.push(abs);
  }
  return out;
}

/** Declaration segments of a stylesheet: the ;-separated pieces inside any block. */
function declarations(css: string): string[] {
  const withoutComments = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const out: string[] = [];
  for (const block of withoutComments.matchAll(/\{([^{}]*)\}/g)) {
    const body = block[1];
    if (body === undefined) continue;
    for (const part of body.split(';')) {
      const colon = part.indexOf(':');
      if (colon === -1) continue;
      out.push(part.slice(colon + 1).trim());
    }
  }
  return out;
}

describe('CSS declarations balance their parentheses', () => {
  const files = cssFiles(SRC);

  it('reads the stylesheet tree rather than an empty list', () => {
    // A walker that finds nothing passes every other assertion vacuously.
    expect(files.length).toBeGreaterThan(100);
  });

  it('has no declaration the browser would drop for an unbalanced parenthesis', () => {
    const broken: string[] = [];
    for (const file of files) {
      for (const value of declarations(readFileSync(file, 'utf8'))) {
        let depth = 0;
        let unbalanced = false;
        for (const ch of value) {
          if (ch === '(') depth += 1;
          else if (ch === ')') {
            depth -= 1;
            if (depth < 0) { unbalanced = true; break; }
          }
        }
        if (unbalanced || depth !== 0) {
          broken.push(`${relative(process.cwd(), file)}: ${value}`);
        }
      }
    }
    expect(broken, broken.join(' | ')).toEqual([]);
  });
});
