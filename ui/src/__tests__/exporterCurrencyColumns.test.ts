/**
 * A per-currency analytics export must be handed a CODE-AWARE formatter and
 * must name the row's code in its columns. Rounds 106-107 fixed four exports
 * by reading them: top items and low stock priced every row with the
 * workspace formatter and had no currency column, payments had no column at
 * all, and staff had a column that contradicted its own amounts. This walker
 * is the gate those findings earned: a call site that passes the workspace
 * `fmt` to a per-currency exporter, or an exporter that emits a row's
 * `currency` without a `currency` column, fails here.
 *
 * The exporter list is the ratchet: a new per-currency exporter joins it.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

export const PER_CURRENCY_EXPORTERS = [
  'exportStaffCsv',
  'exportTopItemsCsv',
  'exportPaymentsCsv',
  'exportPiutangCollectionsCsv',
  'exportCategoryCsv',
  'exportRefundsCsv',
  'exportLowStockCsv',
];

/** Return the argument text of the call whose opening paren sits at startIndex. */
function callArguments(source: string, startIndex: number): string | null {
  let depth = 0;
  for (let i = startIndex; i < source.length; i += 1) {
    const ch = source[i];
    if (ch === String.fromCharCode(39) || ch === '"' || ch === String.fromCharCode(96)) {
      const quote = ch;
      i += 1;
      while (i < source.length && source[i] !== quote) {
        if (source[i] === String.fromCharCode(92)) i += 1;
        i += 1;
      }
      continue;
    }
    if (ch === '(') depth += 1;
    else if (ch === ')') {
      depth -= 1;
      if (depth === 0) return source.slice(startIndex + 1, i);
    }
  }
  return null;
}

/** Name every per-currency exporter call that does not pass a code-aware formatter. */
export function callsWithoutCurrencyFormatter(source: string): string[] {
  const offenders: string[] = [];
  for (const name of PER_CURRENCY_EXPORTERS) {
    const re = new RegExp(String.fromCharCode(92) + 'b' + name + String.fromCharCode(92) + 's*' + String.fromCharCode(92) + '(', 'g');
    for (let match = re.exec(source); match !== null; match = re.exec(source)) {
      const at = match.index;
      // The declaration itself mentions the formatter in its signature.
      if (/function\s+$/.test(source.slice(Math.max(0, at - 9), at))) continue;
      const args = callArguments(source, at + match[0].length - 1);
      if (args === null) continue;
      if (!/\bfmtIn\b/.test(args)) offenders.push(name + ' without a code-aware formatter');
    }
  }
  return offenders;
}

/**
 * Name every exporter that emits a row's currency without a currency column.
 * Column builders live in their own helpers (e.g. staffCsvColumns), so a block
 * satisfies the rule by containing the key itself OR by calling a helper whose
 * own body does.
 */
export function currencyRowsWithoutColumn(source: string): string[] {
  const starts: Array<{ name: string; at: number }> = [];
  const re = /(?:export )?function (\w+)\s*\(/g;
  for (let match = re.exec(source); match !== null; match = re.exec(source)) {
    starts.push({ name: match[1] ?? '', at: match.index });
  }
  const blocks = starts.map((start, index) => ({
    name: start.name,
    body: source.slice(start.at, starts[index + 1]?.at ?? source.length),
  }));
  const columnHelpers = new Set(
    blocks.filter((block) => /key:\s*'currency'/.test(block.body)).map((block) => block.name),
  );
  const offenders: string[] = [];
  for (const block of blocks) {
    if (!/currency:\s*[A-Za-z_$][\w$]*\./.test(block.body)) continue;
    if (/key:\s*'currency'/.test(block.body)) continue;
    const callsHelper = Array.from(columnHelpers).some((helper) =>
      new RegExp(String.fromCharCode(92) + 'b' + helper + String.fromCharCode(92) + 's*' + String.fromCharCode(92) + '(').test(block.body),
    );
    if (!callsHelper) offenders.push(block.name);
  }
  return offenders;
}

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    if (entry === '__tests__' || entry === 'node_modules' || entry === 'test-utils') continue;
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) walk(full, out);
    else if (full.endsWith('.ts') || full.endsWith('.tsx')) out.push(full);
  }
  return out;
}

describe('per-currency analytics exports name their currency', () => {
  it('every exporter call site hands over a code-aware formatter', () => {
    const root = join(process.cwd(), 'src');
    const offenders = walk(root).flatMap((file) => {
      const source = readFileSync(file, 'utf8');
      return callsWithoutCurrencyFormatter(source).map((hit) => file + ': ' + hit);
    });
    expect(offenders).toEqual([]);
  });

  it('no exporter prices a per-currency row with the workspace formatter', () => {
    const source = readFileSync(join(process.cwd(), 'src/features/analytics/utils/analyticsCardCsv.ts'), 'utf8');
    expect(currencyRowsWithoutColumn(source)).toEqual([]);
  });

  it('names the pre-fix call shape and the pre-fix export shape', () => {
    const badCall = 'onClick={() => exportPaymentsCsv(rows, q.from, q.to, fmt, (id) => l10n.getString(id))}';
    expect(callsWithoutCurrencyFormatter(badCall)).toEqual(['exportPaymentsCsv without a code-aware formatter']);
    const goodCall = 'onClick={() => exportPaymentsCsv(rows, q.from, q.to, fmtIn, (id) => l10n.getString(id))}';
    expect(callsWithoutCurrencyFormatter(goodCall)).toEqual([]);

    const badExport = [
      'export function exportStaffCsv(',
      '  staff: StaffAnalyticsRow[],',
      ') {',
      '  const rows = staff.map((r) => ({ currency: r.currency, sale_total: fmt(r.sale_total_minor) }));',
      '  downloadCsv(name, [{ key: "sale_total" }], rows);',
      '}',
    ].join('\n');
    expect(currencyRowsWithoutColumn(badExport)).toEqual(['exportStaffCsv']);

    const goodExport = [
      'export function exportStaffCsv(',
      '  staff: StaffAnalyticsRow[],',
      ') {',
      '  const rows = staff.map((r) => ({ currency: r.currency, sale_total: r.sale_total_minor }));',
      '  downloadCsv(name, [{ key: ' + String.fromCharCode(39) + 'currency' + String.fromCharCode(39) + ' }, { key: ' + String.fromCharCode(39) + 'sale_total' + String.fromCharCode(39) + ' }], rows);',
      '}',
    ].join('\n');
    expect(currencyRowsWithoutColumn(goodExport)).toEqual([]);
  });
});