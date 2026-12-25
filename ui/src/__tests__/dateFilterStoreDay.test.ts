import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * A date-filter bound parsed as an INSTANT.
 *
 * Rounds 53, 54, 55, 63 and 94 each fixed one surface that read a day off a
 * different calendar than the day it printed: the due-soon window, the printed
 * report, the export filename and finally the sales-history date RANGE. That last
 * one was the subtle case, because the range looked store-anchored: the upper bound
 * was pushed to the LOCAL end of day with to.setHours(23, 59, 59, 999) while the
 * lower bound was new Date('YYYY-MM-DD') -- and JavaScript parses a bare date as
 * UTC midnight, which is 07:00 local in a +07:00 store. A range naming its own day
 * therefore started seven hours late and hid every sale rung in between.
 *
 * The rule this file guards: a bound that came from an <input type="date"> is a
 * DAY, so it must be compared to a day (storeDayOf(...)), never converted into an
 * instant and compared to one. Reported here rather than in the app so a future
 * screen cannot reintroduce it silently.
 */
export function hasInstantDateBound(source: string): boolean {
  const code = source
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/^\s*\/\/.*$/gm, '');
  const patterns = [
    /new Date\(\s*(dateFrom|dateTo|date_from|date_to|from|to|startDate|endDate)\s*\)/,
    /\.setHours\(\s*23\s*,/,
  ];
  return patterns.some((pattern) => pattern.test(code));
}

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    const info = statSync(path);
    if (info.isDirectory()) {
      if (entry === '__tests__' || entry === 'dev-mock') continue;
      walk(path, out);
      continue;
    }
    if (/\.(ts|tsx)$/.test(entry)) out.push(path);
  }
  return out;
}

/**
 * Day inputs that are legitimately parsed as instants, with the reason each one is
 * not the defect above. A map (not a prefix rule) so a rename makes the
 * stale-exemption case go red instead of quietly exempting a new file.
 */
const EXEMPT: Record<string, string> = {
  'src/features/kds/KdsCompletedView.tsx':
    'duration label: subtracts two day inputs to print how long the window was; no row instant is compared',
  'src/features/reports/SalesReportScreen.tsx':
    'previous-range arithmetic: day inputs are parsed to compute a prior window and re-serialised as YYYY-MM-DD; no row instant is compared',
};

describe('the exemption list is honest', () => {
  it('still names only files that match the pattern', () => {
    const root = process.cwd();
    const stale = Object.keys(EXEMPT).filter(
      (path) => !hasInstantDateBound(readFileSync(join(root, path), 'utf8')),
    );
    expect(stale).toEqual([]);
  });
});
describe('date-filter bounds compare store days, not instants', () => {
  it('finds none in production UI code', () => {
    const root = process.cwd();
    const offenders = walk(join(root, 'src'))
      .filter((path) => hasInstantDateBound(readFileSync(path, 'utf8')))
      .map((path) => path.slice(root.length + 1))
      .filter((path) => !(path in EXEMPT));
    expect(offenders).toEqual([]);
  });

  it('names the shape that hid a day of sales (the pre-fix sales-history filter)', () => {
    const preFix = [
      'if (dateFrom) {',
      '  const from = new Date(dateFrom);',
      '  if (saleDate < from) return false;',
      '}',
      'if (dateTo) {',
      '  const to = new Date(dateTo);',
      '  to.setHours(23, 59, 59, 999);',
      '  if (saleDate > to) return false;',
      '}',
    ].join('\n');
    expect(hasInstantDateBound(preFix)).toBe(true);
  });

  it('accepts the store-day comparison that replaced it', () => {
    const fixed = [
      'if (dateFrom || dateTo) {',
      '  const saleDay = storeDayOf(new Date(s.createdAt), storeTz);',
      '  if (dateFrom && saleDay < dateFrom) return false;',
      '  if (dateTo && saleDay > dateTo) return false;',
      '}',
    ].join('\n');
    expect(hasInstantDateBound(fixed)).toBe(false);
  });

  it('ignores a comment that quotes the retired shape', () => {
    const comment = [
      '// The old bound was new Date(dateFrom), i.e. UTC midnight.',
      'const untouched = 1;',
    ].join('\n');
    expect(hasInstantDateBound(comment)).toBe(false);
  });
});
