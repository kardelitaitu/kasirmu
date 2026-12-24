// ── CSV leaves the app through an escaper, never through a template string ──
//
// Round 58 found SalesHistoryScreen.tsx building its CSV by hand:
//   rows.map((r) => r.map((c) => \`"${c}"\`).join(','))
// which wraps each cell in quotes but never DOUBLES a quote inside one. A product
// named `Monitor 24" FHD` closed its cell early and shifted every later column of
// that row; a cashier display name starting with `=` reached the spreadsheet as a
// live formula (OWASP CSV injection). The repo already had both fixes —
// ui/src/features/reports/csv.ts escapeCsvField (doubling + formula neutralisation)
// and ui/src/utils/export-csv.ts escapeCsv — and every other exporter used one.
// SalesReportScreen even carries a comment saying its "private copy missed CR and did
// not neutralise leading formula characters".
//
// This walker is the invariant that would have caught it: any file that emits a
// text/csv payload must route its cells through one of the shared escapers, unless it
// is one of the escapers themselves or is handing through a CSV the BACKEND built.

import { describe, it, expect } from 'vitest';
import fs from 'fs';
import path from 'path';

const UI_SRC = path.resolve(__dirname, '..');

/** Files allowed to touch text/csv without calling an escaper, with the reason. */
const ALLOWED = new Map<string, string>([
  // The two escapers. They are the destination.
  ['features/reports/csv.ts', 'is the RFC 4180 escaper (escapeCsvField / buildCsv)'],
  ['utils/export-csv.ts', 'is the RFC 4180 escaper (escapeCsv / downloadCsv)'],
  // Backend-built CSV, passed through byte-for-byte.
  ['features/audit/AuditLogScreen.tsx', 'downloads result.csv built and escaped by the Rust audit exporter'],
]);

const ESCAPE_CALLS = ['buildCsv(', 'escapeCsvField(', 'escapeCsv(', 'downloadCsv('];

/** True when this source line joins cells with hand-written quotes. */
/** The defect shape: a cell quoted by hand in a template literal, i.e. backtick + "' + '${. */
const HAND_QUOTED_CELL = '`"${';

export function hasHandQuotedCsvJoin(source: string): boolean {
  return source.includes(HAND_QUOTED_CELL) && source.includes("join(',')");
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

describe('CSV escaping compliance', () => {
  const files = walk(UI_SRC).filter((f) => !f.includes('__tests__'));

  it('has production files to scan', () => {
    expect(files.length).toBeGreaterThan(500);
  });

  it('every text/csv payload is built through a shared escaper', () => {
    const violations: string[] = [];
    for (const file of files) {
      const rel = path.relative(UI_SRC, file).split(path.sep).join('/');
      const source = fs.readFileSync(file, 'utf-8');
      if (!source.includes('text/csv')) continue;
      if (ALLOWED.has(rel)) continue;
      const callsEscaper = ESCAPE_CALLS.some((call) => source.includes(call));
      if (!callsEscaper) violations.push(`${rel}: emits text/csv without escapeCsvField/buildCsv/downloadCsv`);
      if (hasHandQuotedCsvJoin(source)) violations.push(`${rel}: joins CSV cells with hand-written quotes`);
    }
    expect(violations).toEqual([]);
  });

  it('the detector flags the shape the round-58 defect had', () => {
    // Proves the walker would have failed on the old SalesHistoryScreen line, so a
    // green run means something.
    const defective = 'const csv = rows.map((r) => r.map((c) => `"$' + '{c}"`).join(\',\')).join("\\n");';
    expect(hasHandQuotedCsvJoin(defective)).toBe(true);
    const fixed = 'const csv = buildCsv(headers, rows);';
    expect(hasHandQuotedCsvJoin(fixed)).toBe(false);
  });
});
