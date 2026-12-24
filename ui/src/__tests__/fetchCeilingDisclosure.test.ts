/**
 * A bounded read rendered as complete.
 *
 * SalesHistoryScreen and VoidOrdersScreen both ask the bridge for the newest N rows
 * (SALES_FETCH_LIMIT / VOID_ORDERS_FETCH_LIMIT = 500) and then filter, sort, paginate —
 * and in the history screen's case EXPORT — that one array. `list_sales_with_history_cap_bounded`
 * appends `ORDER BY created_at DESC, id DESC LIMIT n` (crates/kasirmu-core/src/db/sales_crud.rs:466-488),
 * and the response carries no "there are more" flag: `salesHistoryCapped` reports the tier's
 * DATE window instead. So an over-ceiling store read a count, a filter result and a CSV that
 * all described a truncated set while reading as complete — and the void trail's whole
 * purpose is the OLD rows the ceiling drops first.
 *
 * Pinning the rule here rather than in either screen's suite:
 *
 *   A module that declares a *_FETCH_LIMIT ceiling must also DISCLOSE it — the constant
 *   alone is invisible to the operator, and a ceiling nobody can see is a silent cap.
 *
 * Deliberately narrow: only names ending in FETCH_LIMIT are graded. FALLBACK_TAB_LIMIT
 * (ui/src/app/tablet/TabletAppLayout.tsx) is a layout fallback and PAGE_LIMIT
 * (ui/src/features/audit/SecurityTrailScreen.tsx) is a real page window with a cursor —
 * neither can truncate a rendered result set without saying so.
 */
import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

const ROOT = resolve(process.cwd(), 'src');
const SKIP = new Set(['__tests__', 'dev-mock', 'node_modules']);

/** `const SALES_FETCH_LIMIT = 500` and friends. */
const FETCH_LIMIT_DECL = /\b([A-Z][A-Z0-9_]*FETCH_LIMIT)\s*=\s*\d+/g;

/**
 * A disclosure is a RENDERED one: a data-testid or a Fluent id that names the truncation.
 *
 * The first version accepted any `truncat` in the file — and the pre-fix SalesHistoryScreen
 * already contained the word in an unrelated comment ("to a truncated id, with nothing on
 * screen to say so"), so the walker passed the very file it was written to catch. Prose is
 * not a disclosure; a node the operator can see, and a test can query, is.
 */
const DISCLOSURE = /(?:testid|id)=["'][^"']*truncat[^"']*["']/i;

/** Names of the ceilings a source file declares but never discloses. */
export function undisclosedCeilings(source: string): string[] {
  const declared = Array.from(source.matchAll(FETCH_LIMIT_DECL), (m) => m[1] as string);
  if (declared.length === 0) return [];
  if (DISCLOSURE.test(source)) return [];
  return declared;
}

function productionFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    if (SKIP.has(entry)) continue;
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) { out.push(...productionFiles(full)); continue; }
    if (!/\.(ts|tsx)$/.test(entry)) continue;
    if (/\.test\.(ts|tsx)$/.test(entry)) continue;
    out.push(full);
  }
  return out;
}

describe('a fetch ceiling is disclosed to the operator', () => {
  it('fails a module that caps a rendered list without saying so', () => {
    expect(undisclosedCeilings('const SALES_FETCH_LIMIT = 500;')).toEqual(['SALES_FETCH_LIMIT']);
    // The shape the two screens now have: the ceiling plus a visible note.
    expect(
      undisclosedCeilings(
        'const VOID_ORDERS_FETCH_LIMIT = 500;\n' +
          '<p data-testid="void-orders-truncated">Only the most recent 500 are loaded.</p>',
      ),
    ).toEqual([]);
    // Prose is NOT a disclosure: a comment saying "truncated" describes the hazard, not the note.
    expect(
      undisclosedCeilings(
        'const SALES_FETCH_LIMIT = 500;\n' +
          '// userId.slice(0, 8) turns a full id into a truncated one, with nothing to say so.',
      ),
    ).toEqual(['SALES_FETCH_LIMIT']);
    // A page window and a layout fallback are not ceilings.
    expect(undisclosedCeilings('const PAGE_LIMIT = 50;')).toEqual([]);
    expect(undisclosedCeilings('export const FALLBACK_TAB_LIMIT = 7;')).toEqual([]);
  });

  it('holds across every production module that declares one', () => {
    const silent: string[] = [];
    for (const file of productionFiles(ROOT)) {
      const source = readFileSync(file, 'utf8');
      for (const name of undisclosedCeilings(source)) {
        silent.push(relative(ROOT, file).split('\\').join('/') + ' :: ' + name);
      }
    }
    expect(
      silent.sort(),
      'a module caps a read at a *_FETCH_LIMIT without telling the operator, so the list '
        + 'reads as complete:\n  ' + silent.join('\n  '),
    ).toEqual([]);
  });
});
