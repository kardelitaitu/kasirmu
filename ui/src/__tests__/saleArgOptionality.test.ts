// ── A TS field must match the RUST STRUCT IT ACTUALLY MAPS TO ───────────
//
// Round 57 fixed three genuinely-optional TS fields on `SaleDetail` and, in the same
// pass, made `CompleteSaleArgs.tipMinor` REQUIRED — citing `history.rs:194-199`.
//
// Those line numbers are real: `SaleDetail` does carry a bare `i64` there. But
// `CompleteSaleArgs` maps to a DIFFERENT struct, `pos/checkout.rs:46`, where
// `tip_minor` is `Option<i64>` (:73). Two structs, the same field name, opposite
// contracts — and a comment citing the wrong one is exactly how the error survived
// review.
//
// The lesson is about the guard, not just the fix: "the Rust side" is not one thing.
// A check that greps the bridge for a field name will find SOME declaration of it and
// pass, whichever struct it came from. So this file resolves each TS interface to its
// own Rust struct BY NAME and reads the field only there.
//
// The structs below are the ones the POS checkout path touches. Each row pairs
// a TS shape with the Rust struct it is the wire shape of. Since the Specta POS
// slice (2026-12-26) the checkout arg shapes are generated
// (`CompleteSaleScopedArgs_Deserialize` /
// `CompleteSaleWithResolvedShortfallsArgs_Deserialize` in generated/tablet.ts),
// so those rows read the generated type. SaleDetail joined them in the
// history slice: sales.ts aliases it to `SaleDetail_Serialize`, the wire
// shape the backend emits, so its row reads the Serialize variant — the
// Deserialize twin makes `#[serde(default)]` fields optional, which is the
// inaccuracy the SaleDetail row exists to catch. The guard stays: it now
// also pins that generation did not flatten Option fields into required
// ones, nor required fields into optional ones.

import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const REPO = resolve(__dirname, '../../..');
const TS = readFileSync(resolve(REPO, 'ui/src/api/sales.ts'), 'utf-8');
const GENERATED = readFileSync(resolve(REPO, 'ui/src/api/generated/tablet.ts'), 'utf-8');
// SaleDetail and its mapper moved out of the bridge in 0fd4aab74 (history DTOs to
// kasirmu-reporting), so the struct is read where it now lives.
const REPORTING_HISTORY = readFileSync(resolve(REPO, 'crates/kasirmu-reporting/src/history.rs'), 'utf-8');
const CHECKOUT = readFileSync(resolve(REPO, 'crates/kasirmu-bridge/src/pos/checkout.rs'), 'utf-8');

/** The body of a Rust struct, from its header to the matching close brace. */
function rustStruct(src: string, name: string): string {
  const at = src.indexOf('pub struct ' + name);
  expect(at, 'no Rust struct ' + name + ' — repoint this guard').toBeGreaterThan(-1);
  let depth = 0;
  for (let i = src.indexOf('{', at); i < src.length; i++) {
    if (src[i] === '{') depth++;
    else if (src[i] === '}') {
      depth--;
      if (depth === 0) return src.slice(at, i + 1);
    }
  }
  throw new Error('unbalanced braces in ' + name);
}

/**
 * The direction a TS shape travels in, which decides WHICH generated shape it is.
 *
 * Since the Specta POS slice generation writes two shapes per struct and they differ
 * on Option fields: `_Serialize` (what the bridge emits — Option becomes `T | null`,
 * still required) and `_Deserialize` (what the bridge accepts — Option becomes
 * optional AND nullable, because an absent key is allowed too).
 *
 * A guard that always reads `_Deserialize` therefore reports a false failure on every
 * non-Option field of a returned DTO, and one that always reads `_Serialize` would
 * accept a required field the sender may omit. So the row states the direction.
 */
type Direction = 'serialize' | 'deserialize';

/** The body of a TS shape: hand interface in sales.ts, or the generated shape for the row's direction. */
function tsInterface(name: string, direction: Direction): string {
  const hand = TS.match(new RegExp('export interface ' + name + ' \\{[\\s\\S]*?\\n\\}'));
  if (hand) return hand[0];
  const suffix = direction === 'serialize' ? '_Serialize' : '_Deserialize';
  const gen = GENERATED.match(
    new RegExp('export type ' + name + suffix + ' = \\{[\\s\\S]*?\\n\\};'),
  );
  expect(gen, 'no TS shape ' + name + suffix + ' — repoint this guard').not.toBeNull();
  return gen![0];
}

/**
 * [TS interface, Rust struct, its source, field pairs].
 *
 * The pairs are the fields whose nullability has actually been got wrong at least
 * once. A row is added when a mistake teaches it, so every row is load-bearing.
 */
const CONTRACTS: Array<{
  ts: string;
  rust: string;
  src: string;
  /** `SaleDetail` is returned to the UI, so it is the `_Serialize` shape; the arg
   *  shapes are SENT by the UI, so they are `_Deserialize`. */
  direction: Direction;
  fields: Array<[rustField: string, tsField: string]>;
}> = [
  {
    ts: 'SaleDetail',
    // sales.ts: `export type SaleDetail = SaleDetail_Serialize`.
    rust: 'SaleDetail',
    src: REPORTING_HISTORY,
    direction: 'serialize',
    // Bare i64 with #[serde(default)]: always present, so required in TS.
    fields: [
      ['tip_minor', 'tipMinor'],
      ['service_charge_minor', 'serviceChargeMinor'],
      ['discount_percent', 'discountPercent'],
    ],
  },
  {
    ts: 'CompleteSaleScopedArgs',
    rust: 'CompleteSaleScopedArgs',
    src: CHECKOUT,
    direction: 'deserialize',
    // Option<i64>: genuinely nullable, so optional AND | null in TS.
    fields: [
      ['tip_minor', 'tipMinor'],
      ['service_charge_minor', 'serviceChargeMinor'],
    ],
  },
  {
    ts: 'CompleteSaleWithResolvedShortfallsArgs',
    rust: 'CompleteSaleWithResolvedShortfallsArgs',
    src: CHECKOUT,
    direction: 'deserialize',
    fields: [
      ['tip_minor', 'tipMinor'],
      ['service_charge_minor', 'serviceChargeMinor'],
    ],
  },
];

describe('each TS field matches the Rust struct it maps to', () => {
  it('every contract row resolves on both sides', () => {
    // Non-vacuity: a renamed struct or field must fail here rather than let the
    // per-field cases below pass against nothing.
    for (const row of CONTRACTS) {
      const rust = rustStruct(row.src, row.rust);
      const ts = tsInterface(row.ts, row.direction);
      for (const [rf, tf] of row.fields) {
        expect(rust, row.rust + ' lost ' + rf).toMatch(new RegExp('pub ' + rf + ':'));
        expect(ts, row.ts + ' lost ' + tf).toMatch(new RegExp(tf + '\\??:'));
      }
    }
  });

  it.each(
    CONTRACTS.flatMap((row) =>
      row.fields.map((f) => ({ ts: row.ts, rust: row.rust, src: row.src, direction: row.direction, rustField: f[0], tsField: f[1] })),
    ),
  )(
    '$ts.$tsField matches $rust.$rustField',
    ({ ts: tsName, rust: rustName, src, direction, rustField, tsField }) => {
      const rust = rustStruct(src, rustName);
      const ts = tsInterface(tsName, direction);
      const rustDecl = rust.match(new RegExp('pub ' + rustField + ': ([^,\\n]+)'))![1]!;
      const tsDecl = ts.match(new RegExp('\\b' + tsField + '(\\??): ([^;,\\n]+)'))!;
      const rustOptional = /Option</.test(rustDecl);
      const tsOptional = tsDecl[1] === '?';
      const tsNullable = /null/.test(tsDecl[2]!);

      expect(
        tsOptional,
        tsName + '.' + tsField + ' is ' + (tsOptional ? 'optional' : 'required') + ' but ' +
          rustName + '.' + rustField + ' is ' + rustDecl.trim() + '. An inaccurate optional ' +
          'hides a real distinction; an inaccurate required makes the null case unrepresentable.',
      ).toBe(rustOptional);

      // An Option means BOTH an absent key and an explicit null are accepted, so the
      // TS side must admit null too — '?' alone leaves the second case unspellable.
      if (rustOptional) {
        expect(
          tsNullable,
          tsName + '.' + tsField + ' must include "| null": ' + rustName + '.' + rustField +
            ' is an Option, so the wire accepts an explicit null as well as an absent key.',
        ).toBe(true);
      }
    },
  );
});
