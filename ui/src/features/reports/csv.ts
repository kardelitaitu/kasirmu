/**
 * RFC 4180 CSV escaping utility.
 * 
 * Rules (RFC 4180):
 * - Fields containing commas, double quotes, or newlines MUST be quoted
 * - Double quotes inside quoted fields are escaped by doubling them ("" -> "")
 * - Fields without special characters may be unquoted
 * - A BOM (U+FEFF) should be prepended for UTF-8 identification
 */

export function escapeCsvField(field: string): string {
  const s = String(field);
  const neutral = neutralizeFormula(s);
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
 * in `ui/src/utils/export-csv.ts` — the two must not drift.
 */
function neutralizeFormula(s: string): string {
  return /^(?:[ \t]*[=+\-@]|[\t\r])/.test(s) ? `'${s}` : s;
}

/**
 * Convert array of rows (each row is array of cells) to CSV string with BOM.
 * Headers are escaped the same way as data cells.
 */
export function buildCsv(
  headers: readonly string[],
  rows: readonly (readonly string[])[],
): string {
  const headerLine = headers.map(escapeCsvField).join(',');
  const dataLines = rows.map((row) => row.map(escapeCsvField).join(','));
  return '\uFEFF' + [headerLine, ...dataLines].join('\n');
}

/**
 * Trigger CSV download in browser.
 */
export function downloadCsv(
  csvContent: string,
  filename: string,
): void {
  const blob = new Blob([csvContent], { type: 'text/csv;charset=utf-8;' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}