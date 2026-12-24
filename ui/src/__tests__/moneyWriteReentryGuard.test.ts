// ── Money writes must not be replayable ───────────────────────────────────────
//
// Rounds 82-86 of the UI bug hunt fixed the same shape five times: an operator
// action that CREDITS value and is triggered by a button, guarded only by React
// state (`disabled`, a loading flag). React renders after the handler returns, so
// two dispatches inside the first `await` both run the write:
//   · gift-card top-up credited twice (GIFT-CARD-DOUBLE-TOPUP-01)
//   · a vendor payment / bill / write-off written twice (VENDOR-BILL-DOUBLE-PAYMENT-01)
//   · two real card charges on one tap (EDC-DOUBLE-CHARGE-01)
//   · two kiosk orders from one tapped Pay (KIOSK-DOUBLE-ORDER-01)
//   · two pending sales from one Dynamic QR Pay (AUTOQR-DOUBLE-PENDING-SALE-01)
// Every one is now pinned by a deferred-promise test in its own suite. Those
// tests cannot see a NEW caller: this walker can.
//
// The rule: a production file that CALLS one of the additive money commands below
// must also take a synchronous latch (`someRef.current = true`) before its first
// await. Adding an additive command to the app means adding it to this list — that
// is the ratchet, and it is deliberately a curated list rather than a regex over
// every `*Scoped(` call, because most writes are refused or idempotent in the core
// and do not need one.

import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, sep } from 'node:path';

/** Commands that CREDIT or CREATE value each time they succeed. */
export const ADDITIVE_MONEY_WRITES = [
  'topUpGiftCard',
  'recordPayablePaymentScoped',
  'createPayableScoped',
  'writeOffPayableScoped',
  'edcSale',
  'completeSaleScoped',
  'qrisAutoChargeScoped',
  'holdCartScoped',
  'processRefundScoped',
] as const;

export interface SourceFile { path: string; source: string }

/** A taken latch: `xRef.current = true` (the idiom every fixed site uses). */
const TAKEN_LATCH = /Ref\.current = true/;

/**
 * Files that call an additive money write without taking a re-entry latch.
 * `api/` modules are skipped: they only wrap `loggedInvoke` and are not call sites.
 */
export function unguardedWriteCalls(files: SourceFile[]): string[] {
  const offenders: string[] = [];
  for (const file of files) {
    const normalised = file.path.split(sep).join('/');
    if (normalised.includes('/api/') || normalised.startsWith('api/')) continue;
    const called = ADDITIVE_MONEY_WRITES.filter((cmd) => new RegExp(`\\b${cmd}\\(`).test(file.source));
    if (called.length === 0) continue;
    if (TAKEN_LATCH.test(file.source)) continue;
    offenders.push(`${normalised}: ${called.join(', ')}`);
  }
  return offenders;
}

function productionSources(): SourceFile[] {
  // Same anchor the other walkers use (cssDeclarationBalance.test.ts:25):
  // vitest runs with the ui/ package as cwd.
  const root = join(process.cwd(), 'src');
  const out: SourceFile[] = [];
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir)) {
      const full = join(dir, entry);
      if (statSync(full).isDirectory()) {
        if (entry === '__tests__' || entry === 'node_modules' || entry === 'dev-mock') continue;
        walk(full);
        continue;
      }
      if (!/\.(ts|tsx)$/.test(entry) || /\.test\.(ts|tsx)$/.test(entry)) continue;
      out.push({ path: relative(root, full), source: readFileSync(full, 'utf8') });
    }
  };
  walk(root);
  return out;
}

describe('money writes are not replayable', () => {
  it('every additive money write takes a synchronous re-entry latch', () => {
    const offenders = unguardedWriteCalls(productionSources());
    expect(
      offenders,
      'these files call a value-crediting command with no Ref latch before the first await:',
    ).toEqual([]);
  });

  it('flags a file that calls a crediting command behind React state only', () => {
    const source = [
      'const handleTopUp = async () => {',
      '  if (busy) return;',
      '  setBusy(true);',
      '  await topUpGiftCard(token, number, amount);',
      '  setBusy(false);',
      '};',
    ].join('\n');
    expect(unguardedWriteCalls([{ path: 'features/gift-cards/Screen.tsx', source }])).toEqual([
      'features/gift-cards/Screen.tsx: topUpGiftCard',
    ]);
  });

  it('accepts a taken latch', () => {
    const source = [
      'const handleTopUp = async () => {',
      '  if (busyRef.current) return;',
      '  busyRef.current = true;',
      '  try { await topUpGiftCard(token, number, amount); } finally { busyRef.current = false; }',
      '};',
    ].join('\n');
    expect(unguardedWriteCalls([{ path: 'features/gift-cards/Screen.tsx', source }])).toEqual([]);
  });

  it('does not grade the api module that defines the wrapper', () => {
    const source = 'export const topUpGiftCard = (t: string) => loggedInvoke("top_up_gift_card", t);\n' +
      'topUpGiftCard("x");';
    expect(unguardedWriteCalls([{ path: 'api/giftCards.ts', source }])).toEqual([]);
  });

  it('would have caught the vendor-bill replay round 83 fixed', () => {
    // Proof on the REAL file, not a fixture: strip every taken latch from
    // VendorBillsScreen.tsx and the walker names all three of its crediting calls
    // (this is the pre-round-83 file shape, whose double-dispatch was measured).
    const path = join(process.cwd(), 'src/features/purchasing/VendorBillsScreen.tsx');
    const stripped = readFileSync(path, 'utf8').replace(/^.*Ref\.current = true;.*$/gm, '');
    expect(TAKEN_LATCH.test(stripped)).toBe(false);
    const offenders = unguardedWriteCalls([
      { path: 'src/features/purchasing/VendorBillsScreen.tsx', source: stripped },
    ]);
    expect(offenders).toHaveLength(1);
    expect(offenders[0]).toContain('recordPayablePaymentScoped');
    expect(offenders[0]).toContain('createPayableScoped');
    expect(offenders[0]).toContain('writeOffPayableScoped');
  });
});
