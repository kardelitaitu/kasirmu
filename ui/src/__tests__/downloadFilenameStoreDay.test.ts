// ── A download's filename names its day in the STORE calendar, never UTC ──
//
// Round 63 closed the last three instances of one class. SalesHistoryScreen.tsx built
// its export name from `new Date().toISOString().split('T')[0]`, and AuditLogScreen.tsx
// did the same for both of its evidence exports. `toISOString` is the UTC instant, so a
// +07:00 store exporting at 00:30 named the file with YESTERDAY's date — the shift's
// sales, and the audit evidence, filed under the day before the shift ended. Rounds 54
// and 55 already fixed the same reading on the printed report headers and the EOD sheet
// (EOD-REPORT-DAY-THREE-CALENDARS-01, PRINTED-REPORT-DATE-UTC-01); this walker is the
// invariant that keeps a NEW export from reintroducing it, because every future filename
// is one template literal away.
//
// The rule: the day a store files something under is the STORE's (REP-03), resolved by
// isoToday(storeTz) from features/analytics/analytics-data.ts. A UTC instant may still be
// sent over the wire (created_at, reviewedThroughCreatedAt) — that is not this rule and
// this walker only reads the filename expression, not every date in the file.

import { describe, it, expect } from 'vitest';
import fs from 'fs';
import path from 'path';

const UI_SRC = path.resolve(__dirname, '..');

/** Constructs that read a UTC calendar field. */
const UTC_MARKERS = /toISOString\(|getUTCDate\(|getUTCMonth\(|getUTCFullYear\(|getUTCHours\(/;

/** The filename assignment, in both shapes the tree uses. */
const DOWNLOAD_LINE = /\.download\s*=|['"]download['"]\s*,/;

/** A `const x = …` / `let x = …` declaration (optionally typed). */
function declarationLine(source: string, name: string): string | null {
  const re = new RegExp(`(?:const|let|var)\\s+${name}\\s*(?::[^=]+)?=`);
  return source.split('\n').find((line) => re.test(line)) ?? null;
}

/**
 * Every place this source names a download file with a UTC calendar field.
 *
 * Returns one entry per offending expression, with the line number, so a caller can
 * report where rather than only that.
 */
export function utcDownloadNames(source: string): string[] {
  const lines = source.split('\n');
  const found: string[] = [];
  lines.forEach((line, index) => {
    if (!DOWNLOAD_LINE.test(line)) return;
    const expressions = [line];
    // `${name}` — the day is usually held in a helper, not written inline.
    for (const match of line.matchAll(/\$\{\s*([A-Za-z_$][\w$]*)\s*\}/g)) {
      const decl = declarationLine(source, match[1]!);
      if (decl) expressions.push(decl);
    }
    // `a.download = stamp;`
    const bare = /\.download\s*=\s*([A-Za-z_$][\w$]*)\s*;/.exec(line);
    if (bare) {
      const decl = declarationLine(source, bare[1]!);
      if (decl) expressions.push(decl);
    }
    if (expressions.some((expr) => UTC_MARKERS.test(expr))) {
      found.push(`line ${index + 1}: ${line.trim()}`);
    }
  });
  return found;
}

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === '__tests__' || entry.name === 'node_modules' || entry.name.startsWith('.')) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else if (/\.(ts|tsx)$/.test(entry.name)) out.push(full);
  }
  return out;
}

describe('download filenames name the store day', () => {
  const files = walk(UI_SRC).filter((f) => !f.includes('__tests__'));

  it('has production files to scan', () => {
    expect(files.length).toBeGreaterThan(500);
  });

  it('no download filename is built from a UTC calendar field', () => {
    const violations: string[] = [];
    for (const file of files) {
      const rel = path.relative(UI_SRC, file).split(path.sep).join('/');
      const source = fs.readFileSync(file, 'utf-8');
      if (!DOWNLOAD_LINE.test(source)) continue;
      for (const hit of utcDownloadNames(source)) violations.push(`${rel} ${hit}`);
    }
    expect(violations, `names a UTC day in a file the operator files by date:\n${violations.join('\n')}`).toEqual([]);
  });

  // The detector is proven, not assumed: the exact shapes the three fixed sites had
  // must trip it, and the fixed shape must not.
  it('flags the pre-fix shapes and accepts the store-anchored one', () => {
    const inline = [
      "const a = document.createElement('a');",
      "a.download = `sales-export-${new Date().toISOString().split('T')[0]}.csv`;",
    ].join('\n');
    const viaHelper = [
      "const stamp = new Date().toISOString().slice(0, 10);",
      "a.download = `audit-log-${stamp}.csv`;",
    ].join('\n');
    const direct = [
      "const stamp = new Date().toISOString().split('T')[0];",
      'a.download = stamp;',
    ].join('\n');
    const fixed = [
      "a.download = `sales-export-${isoToday(storeTz)}.csv`;",
      "a.download = `security-events-${isoToday(storeTz)}.csv`;",
      "a.download = `sales-report-${startDate}-${endDate}.csv`;",
    ].join('\n');

    expect(utcDownloadNames(inline)).toHaveLength(1);
    expect(utcDownloadNames(viaHelper)).toHaveLength(1);
    expect(utcDownloadNames(direct)).toHaveLength(1);
    expect(utcDownloadNames(fixed)).toEqual([]);
  });
});
