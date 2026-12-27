// ── The sale-detail DTO's non-optional numbers ──────────────────────────
//
// `crates/kasirmu-reporting/src/history.rs` declares three fields as NON-optional with
// `#[serde(default)]`:
//
//     pub discount_percent: i64        // "0 means no discount"
//     pub tip_minor: i64               // "(default 0)"
//     pub service_charge_minor: i64    // "(default 0)"
//
// `#[serde(default)]` is what `Option` is often assumed to be: an absent JSON key
// deserialises to 0 and the serialiser always emits it. There is no OUTBOUND wire
// state in which these are missing, which is why the UI must not carry `?? 0`
// guards and `!` assertions around them — that defensiveness hid the real
// difference between "0" and "never arrived".
//
// Since the Specta POS slice (2026-12-26) `SaleDetail` is no longer a hand-written
// interface: `ui/src/api/sales.ts:326` aliases it to `SaleDetail_Serialize` from
// `generated/tablet.ts`. Generation writes TWO shapes, and they differ here on
// purpose:
//
//   SaleDetail_Serialize    discountPercent: number      <- outbound, required
//   SaleDetail_Deserialize  discountPercent?: number     <- inbound, optional
//
// The inbound optionality is CORRECT (serde default tolerates absence), so this
// guard pins both directions instead of asserting one rule across both: the
// outbound shape must stay required, the inbound shape must stay optional, and
// the alias must keep routing at the generated shape rather than a hand type
// reappearing beside it.

import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const REPO = resolve(__dirname, '../../..');
const RUST = readFileSync(resolve(REPO, 'crates/kasirmu-reporting/src/history.rs'), 'utf-8');
const TS = readFileSync(resolve(REPO, 'ui/src/api/sales.ts'), 'utf-8');
const GENERATED = readFileSync(resolve(REPO, 'ui/src/api/generated/tablet.ts'), 'utf-8');

/** The Rust field declaration line for a snake_case name. */
function rustField(name: string): string {
  const m = RUST.match(new RegExp('pub ' + name + ': [^,\n]+'));
  expect(m, 'no Rust field ' + name + ' — repoint this guard').not.toBeNull();
  return m![0];
}

/**
 * The body of one generated type, located by NAME in the generated bindings.
 *
 * Scoped to the shape rather than searched file-wide: `discountPercent` appears on
 * many generated types (checkout args, refunds, previews), so a file-wide search
 * finds whichever comes first and reports on the wrong struct.
 */
function generatedShape(shape: 'SaleDetail_Serialize' | 'SaleDetail_Deserialize'): string {
  const at = GENERATED.indexOf('export type ' + shape + ' = {');
  expect(at, 'no generated ' + shape + ' — regenerate the bindings').toBeGreaterThan(-1);
  return GENERATED.slice(at, GENERATED.indexOf('\n};', at));
}

/** The generated property line for a camelCase name inside one shape. */
function tsProperty(shape: string, name: string): string {
  const at = shape.search(new RegExp('\n\t' + name + '\\??:'));
  expect(at, 'the generated shape has no property ' + name + ' — repoint this guard').toBeGreaterThan(-1);
  return shape.slice(at, shape.indexOf(',', at) + 1);
}

const PAIRS: Array<[rust: string, ts: string]> = [
  ['discount_percent', 'discountPercent'],
  ['tip_minor', 'tipMinor'],
  ['service_charge_minor', 'serviceChargeMinor'],
];

describe('sale-detail numbers are non-optional outbound and tolerant inbound', () => {
  it('the UI reads the generated outbound shape, not a hand-written interface', () => {
    expect(TS).toMatch(/export type SaleDetail = SaleDetail_Serialize;/);
    expect(TS, 'a hand-written SaleDetail interface is back — it will drift from Rust').not.toMatch(
      /export interface SaleDetail\b/,
    );
  });

  it.each(PAIRS)('%s is a plain i64 in Rust, so %s is required outbound', (rustName, tsName) => {
    const field = rustField(rustName);
    expect(field, rustName + ' became optional in Rust: ' + field).not.toMatch(/Option</);
    expect(field).toMatch(/: i64/);

    const prop = tsProperty(generatedShape('SaleDetail_Serialize'), tsName);
    expect(prop, tsName + ' became optional on the outbound shape: ' + prop).not.toMatch(/\?/);
    expect(prop).toMatch(/: number,/);
  });

  it.each(PAIRS)('%s stays optional on the inbound shape, because serde default tolerates absence', (rustName, tsName) => {
    // The inbound tolerance is a property of the SAME Rust field, not of a
    // hand-typed DTO: pin that the field is still there before grading it.
    expect(rustField(rustName)).toContain(rustName);
    const prop = tsProperty(generatedShape('SaleDetail_Deserialize'), tsName);
    expect(prop, tsName + ' is required inbound, so a payload that omits it fails to type-check: ' + prop).toMatch(
      /\?: number,/,
    );
  });
});
