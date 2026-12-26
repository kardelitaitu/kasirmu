// Reusable CSV export utility — generates a Blob, triggers download.

export interface CsvColumn {
  key: string;
  label: string;
}

/** Build a CSV string from columns and rows, then trigger a download. */
export function downloadCsv(filename: string, columns: CsvColumn[], rows: Record<string, unknown>[]): void {
  const header = columns.map((c) => escapeCsv(c.label)).join(',');
  const body = rows.map((row) =>
    columns.map((c) => escapeCsv(String(row[c.key] ?? ''))).join(','),
  ).join('\n');
  const blob = new Blob([`\uFEFF${header}\n${body}`], { type: 'text/csv;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

/**
 * Escape a single CSV cell per RFC 4180: fields containing commas, double
 * quotes, CR, or LF are quoted, and internal quotes are doubled.
 * Exported for unit tests (same precedent as `escapeCsvField` in
 * features/reports/csv.ts — the two must not drift).
 */
export function escapeCsv(value: string): string {
  const neutral = neutralizeFormula(value);
  if (neutral.includes(',') || neutral.includes('"') || neutral.includes('\n') || neutral.includes('\r')) {
    return `"${neutral.replace(/"/g, '""')}"`;
  }
  return neutral;
}

/**
 * CSV formula injection (OWASP): a cell beginning with `=`, `+`, `-`, `@`,
 * TAB or CR is evaluated by Excel / LibreOffice / Google Sheets as a formula.
 * Leading spaces/tabs do not help: spreadsheet apps trim that padding
 * before deciding, so ` =cmd` is a formula too and is neutralised the
 * same way. Neutralise by prefixing a single quote so the cell is always
 * text. Mirrored
 * in `ui/src/features/reports/csv.ts` — the two must not drift.
 */
function neutralizeFormula(s: string): string {
  return /^(?:[ \t]*[=+\-@]|[\t\r])/.test(s) ? `'${s}` : s;
}
