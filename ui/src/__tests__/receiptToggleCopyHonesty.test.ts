/**
 * @vitest-environment node
 *
 * This file's entire import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// ── The receipt toggles must not promise the PAPER (F22) ──────────────
//
// D6 proves six of this screen's twelve toggles cannot reach the printer: their
// switch reaches only the on-screen preview. The `-desc` copy nevertheless said
// "Print …" for all of them, on a screen titled "Receipt & Printer Settings".
//
// For `showStaffName` that was the strongest form of the lie — the printer has NO
// staff field at all, so "Print serving staff or cashier name" described a line that
// can never appear on paper. For `showReceiptCode` / `showDateTime` / `showItemNotes`
// the lines DO print, but UNCONDITIONALLY, so switching the toggle off hides them from
// the preview while the paper keeps them — the preview and the paper move in OPPOSITE
// directions.
//
// This guard reads the two sources of truth directly rather than restating them: the
// printer's own field list (`ReceiptConfig`, `crates/kasirmu-hal/src/drivers/receipt.rs`),
// and the FTL. A toggle whose description promises printing must have a printer field
// that can honour it — otherwise the copy is the defect.

import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';

// Found by walking up until both anchors exist — the approach the EOD drift pin uses,
// and never anchored to a checkout path. `__dirname` is NOT usable here: under this
// suite's jsdom environment the module URL is not a `file:` scheme.
function findRoot(): string {
  const markers = [
    'shared-ui/locales/products.ftl',
    'crates/kasirmu-hal/src/drivers/receipt.rs',
  ];
  let dir = process.cwd();
  for (let up = 0; up < 6; up += 1) {
    if (markers.every((m) => fs.existsSync(path.join(dir, m)))) return dir;
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  throw new Error('could not locate the repo root from ' + process.cwd());
}

const ROOT = findRoot();
const EN = 'shared-ui/locales/products.ftl';
const ID = 'shared-ui/locales/products.id.ftl';
const PRINTER = 'crates/kasirmu-hal/src/drivers/receipt.rs';

const read = (rel: string) => fs.readFileSync(path.join(ROOT, rel), 'utf-8');

/** One `key = value` line from an FTL file, or null when absent. */
function ftl(rel: string, key: string): string | null {
  const m = read(rel).match(new RegExp(`^${key}\\s*=\\s*(.*)$`, 'm'));
  return m ? m[1]!.trim() : null;
}

/**
 * Toggles the D6 measurement shows the printer cannot honour, each with the reason.
 * Mirrors `receiptPreviewPrintAgreement.test.ts`; kept explicit so a NEW unhonourable
 * toggle must be added here deliberately rather than passing by omission.
 */
const CANNOT_REACH_PAPER: Record<string, string> = {
  'restaurant-toggle-staff': 'the printer has no staff field at all',
  'restaurant-toggle-receipt-code': 'the printer prints the number unconditionally',
  'restaurant-toggle-datetime': 'the printer prints the date unconditionally',
  'restaurant-toggle-item-notes': 'the printer prints notes unconditionally',
  'restaurant-toggle-thousands-sep': 'the printer has no grouping at all',
  'restaurant-toggle-decimals': 'the printer renders the canonical exponent, not a preference',
};

/**
 * The body of `format_sales_receipt` — the ONE formatter these toggles govern.
 *
 * Scoped on 2026-10-21 because the unscoped read went red for a reason that did not
 * falsify the copy: `160734e90` added `cashier_name` to `KasbonSettlementReceipt`,
 * a DIFFERENT slip rendered by `format_kasbon_settlement_slip` (:898). The sale
 * receipt the toggles control still has no staff line — measured, not assumed — but a
 * whole-file grep cannot tell the two formatters apart, so it read the kasbon slip's
 * new field as the sale receipt gaining one. A guard-the-guard test has to read the
 * thing its claim is actually about.
 */
function salesReceiptBody(): string {
  const src = read(PRINTER);
  const start = src.indexOf('pub fn format_sales_receipt');
  if (start === -1) return '';
  // Next top-level formatter bounds the body; so does EOF.
  const nextFn = src.indexOf('pub fn format_', start + 1);
  const body = src.slice(start, nextFn === -1 ? undefined : nextFn);
  // COMMENTS ARE NOT PRINTED. The first version of this guard matched the raw
  // slice, so a `//` note that happened to use the word "cashier" turned the
  // suite red for a comment and a reader had to edit prose to get green — the
  // guard was then policing wording, not the document. Strip whole-line
  // comments (doc and ordinary) before matching, so only code and printed
  // string literals can trip it.
  return body
    .split('\n')
    .filter((line) => {
      const t = line.trimStart();
      return !(t.startsWith('//') || t.startsWith('/*') || t.startsWith('*'));
    })
    .join('\n');
}

describe('receipt toggle copy does not promise the paper (F22)', () => {
  it('the printer really has no staff line (guards the guard)', () => {
    // If this ever changes, the staff entry above must be revisited rather than
    // silently constraining copy that became accurate.
    // The paper is bilingual in practice: the Indonesian staff label is
    // "Kasir", and a guard that only knew the English word would pass a real
    // staff line on every Indonesian receipt. Same words, both locales.
    expect(/staff|cashier|kasir|operator/i.test(salesReceiptBody())).toBe(false);
  });

  it('every toggle description naming printing belongs to a printer field', () => {
    const offenders: string[] = [];
    for (const [key, why] of Object.entries(CANNOT_REACH_PAPER)) {
      for (const [locale, file] of [['en', EN], ['id', ID]] as const) {
        const desc = ftl(file, `${key}-desc`);
        expect(desc, `${key}-desc missing from ${locale}`).not.toBeNull();
        // The defect is a sentence that OPENS by claiming the switch prints something
        // — "Print serving staff…" / "Cetak nama staf…". An accurate sentence may still
        // MENTION the printer ("…The printer always prints it."), so match the IMPERATIVE
        // at the start rather than any occurrence of the verb.
        if (/^\s*(print|cetak)\b/i.test(desc!)) {
          offenders.push(`${locale} ${key}-desc: "${desc}" (${why})`);
        }
      }
    }
    expect(
      offenders,
      'these descriptions promise printing, but the printer cannot honour them ' +
        '(D6). Say what the switch actually does — it drives the PREVIEW: ' +
        offenders.join(' | '),
    ).toEqual([]);
  });
});