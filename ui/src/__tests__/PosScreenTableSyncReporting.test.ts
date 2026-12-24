// ── A stale floor plan must not be silent ───────────────────────────────────
//
// Two PosScreen paths update table state fire-and-forget, which is correct: a
// floor-plan hiccup must never fail the sale that just completed. Both used an
// EMPTY catch, which is not:
//
//   releaseTableScoped on sale-complete — the table keeps reading 'Occupied'
//     with no sale behind it, so the cashier seats someone at a table the
//     system believes is taken.
//   updateTableStatusScoped('reserved') when a table is picked from
//     management — two terminals then disagree about whether it is taken.
//
// Neither may block, so the fix is a warning toast, not a thrown error. This
// guard reads the source because the difference IS the callback, and a render
// test would have to mock the whole sale-complete path to reach it.

import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SRC = readFileSync(resolve(__dirname, '../features/sales/PosScreen.tsx'), 'utf-8');

const RELEASE = 'releaseTableScoped(sessionToken, match.id)';
const RESERVE = "updateTableStatusScoped(sessionToken, match.id, 'reserved')";

/**
 * The characters after a call covering its continuation and attached catch.
 *
 * 900, not 400: the catch sits past the explanatory comment the fix carries, and a
 * window sized to the code alone silently truncates before the toast — which is how
 * this guard first reported a fix that was already applied.
 */
function chainAfter(call: string): string {
  const at = SRC.indexOf(call);
  return at === -1 ? '' : SRC.slice(at, at + 900);
}

describe('PosScreen floor-plan sync failure reporting', () => {
  // ── An unreadable open-bills list is UNKNOWN, not empty ──────────────────
  //
  // The sale-complete release has a precondition: do not free a table that still
  // has an open bill behind it (a second party's tab; the waiter resumes it from
  // that list). That precondition was satisfied by
  //
  //   const remainingBills = await listOpenBillsScoped(sessionToken).catch(() => []);
  //
  // which conflates "there are no open bills" with "I could not find out": a
  // transient failure of that read makes `some(...)` false, the release proceeds,
  // and the floor plan shows a free table while a bill is still open on it. The
  // next guest is seated there, and the tab that was never closed is reachable
  // only by whoever remembers it. The enclosing chain ALREADY has a warning path
  // ("a floor-plan hiccup must never fail the sale that just completed", above),
  // so the failure has somewhere honest to go — the read just must not answer for
  // it. This guard reads the source for the same reason the suite above does: the
  // difference IS the catch arm, and reaching it through a render test needs the
  // whole checkout.
  it('does not read a failed open-bills query as "no open bills"', () => {
    const readAt = SRC.indexOf('const remainingBills = await listOpenBillsScoped(sessionToken)');
    expect(
      readAt,
      'the open-bills read moved — re-point this guard at the release precondition',
    ).toBeGreaterThan(-1);
    const chain = SRC.slice(readAt, readAt + 200);
    expect(
      chain,
      'the open-bills read is caught into an empty array, so an unreadable list ' +
        'passes the "table still has a bill" check as if it were empty and the ' +
        'release frees a table whose tab is still open. Let the rejection reach ' +
        'the warning path the chain already carries. Read: ' + chain.split('\n')[0],
    ).not.toMatch(/\.catch\(\s*\(\s*\)\s*=>\s*\[\s*\]\s*\)/);
  });

  it('never swallows a table release or reservation failure', () => {
    const cases: Array<[string, string]> = [
      ['sale-complete release', chainAfter(RELEASE)],
      ['management-pick reserve', chainAfter(RESERVE)],
    ];
    for (const [label, chain] of cases) {
      expect(chain.length, label + ': the call moved — re-point this guard').toBeGreaterThan(0);
      expect(
        chain,
        label +
          ' catches with an empty handler, so a failed table write leaves the' +
          ' floor plan stale and says nothing. Keep it fire-and-forget (do not' +
          ' throw) but report it.',
      ).toContain('tables-action-error');
    }
  });
});
