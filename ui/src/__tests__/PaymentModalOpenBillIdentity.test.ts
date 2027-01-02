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
// ── An open bill must be identifiable by the cashier who saved it ────────
//
// A CONSEQUENCE OF THE ROUND-44 FIX (795fc18d4), which is why it belongs here.
//
// That fix stopped a non-dine-in open bill PERSISTING a table number. But
// `canComplete` for the open_bill tender still read:
//
//   return customerName.trim().length > 0
//       || (tableNumber != null && tableNumber.trim().length > 0);
//
// so on a TAKEAWAY with a stray table number and no name, Complete stayed
// ENABLED — while the payload dropped the table. The tab that resulted had
// neither a name nor a table, so the only thing identifying it was
// `heldCartLabel`'s fallback, "Open Bill #<timestamp>". The cashier returned to
// /open bills and could not tell whose it was.
//
// The pre-fix behaviour at least named the table, wrongly. The fix made the
// record HONEST and, in this path, ANONYMOUS — a real cost that has to be paid
// by tightening the gate, not by putting the wrong table back.
//
// The rule: the table arm of the predicate applies only when the table is one
// this order may claim (dine-in).

import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const SRC = readFileSync(resolve(__dirname, '../features/sales/PaymentModal.tsx'), 'utf-8');

describe('PaymentModal open-bill gate', () => {
  it('does not accept a table number as the tab identity for a non-dine-in order', () => {
    // Find the open_bill arm of canComplete — extracted to
    // openBillCanComplete (CodeFactor complexity), dispatched from
    // canCompletePayment's `method === 'open_bill'` arm.
    const idx = SRC.indexOf('function openBillCanComplete(');
    expect(idx, 'the open_bill arm must exist').toBeGreaterThan(-1);
    const arm = SRC.slice(idx, SRC.indexOf('\n}\n', idx));

    expect(
      /orderType === 'dine_in'/.test(arm),
      'the table arm of the open-bill predicate must be gated on dine-in: a ' +
        'takeaway cannot use a table as its identity, and without the gate a ' +
        'stray number enables a tab that ends up with no name AND no table. ' +
        'Arm found: ' + arm.split('\n')[0],
    ).toBe(true);
  });

  it('still accepts a customer name on any order type', () => {
    // The name arm is order-type independent — a takeaway still has a customer —
    // so the tightening must not remove it. Asserted so a future edit cannot
    // "fix" this by requiring dine-in outright.
    const idx = SRC.indexOf('function openBillCanComplete(');
    const arm = SRC.slice(idx, SRC.indexOf('\n}\n', idx));
    expect(
      /customerName\.trim\(\)\.length > 0/.test(arm),
      'the customer-name arm must survive — a takeaway tab is identified by name',
    ).toBe(true);
  });
});
