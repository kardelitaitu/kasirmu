import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// ── A store event stamped on the DEVICE calendar ─────────────────────
//
// Rounds 95, 96, 97 and 114 fixed this class one surface at a time, and every
// round searched for the call shape it already knew: sales history, the void
// queue, open bills, the shift rows, the EOD sheet, the refund dialog, the three
// receipt builders. Round 123 found two survivors that the searches could not
// reach — a receipt payload BUILT IN PLACE (the stock-shortfall retry) and a
// SEPARATE COPY of an already-fixed dialog (RetailModals). This walker is the
// class detector: a store instant rendered through the device zone is never
// correct, because the store's trading day is the one the merchant, the tax
// document and the shift reconciliation all read.
//
// The shape it grades is the literal one:
//
//     new Date(<something>.created_at).toLocaleDateString(numLocale)
//
// which reads the HOST zone. The house helpers (formatStoreTimestamp,
// formatStoreTimestamp-short, isoToday, storeDayOf) shift by the store offset and
// pin the read to UTC, so they never match this pattern.
//
// HONEST LIMITS, recorded as passing cases below so a green here is not overread:
//   * a stamp assembled through a variable — const d = new Date(x.created_at);
//     d.toLocaleDateString() — is invisible to a source walk, and nothing in the
//     suite would catch it either;
//   * a field name this set does not list (a new *At column) is not graded;
//   * the WALL CLOCK is not a store event and is correctly formatted from the
//     device sometimes (RetailPosScreen.tsx:1874 prints the current date, and
//     KdsScreenFooter.tsx:19 the current time) — those never match, because they
//     do not read a record.

const STORE_FIELDS = new Set([
  'createdAt', 'created_at',
  'openedAt', 'opened_at',
  'closedAt', 'closed_at',
  'settledAt', 'settled_at',
  'refundedAt', 'refunded_at',
  'served_at', 'requested_at', 'updated_at',
]);

const STAMP = /new Date\(\s*([A-Za-z_$][A-Za-z0-9_$.?]*)\.([A-Za-z_][A-Za-z0-9_]*)\s*\)\s*\.toLocale(?:Date|Time)?String/g;

export interface DeviceZoneStamp {
  readonly field: string;
  readonly line: number;
  readonly text: string;
}

/** Every device-zone rendering of a store instant in one module's source. */
export function findDeviceZoneStamps(source: string): DeviceZoneStamp[] {
  const hits: DeviceZoneStamp[] = [];
  const lines = source.split('\n');
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? '';
    if (line.trimStart().startsWith('//') || line.trimStart().startsWith('*')) continue;
    STAMP.lastIndex = 0;
    let m: RegExpExecArray | null = STAMP.exec(line);
    while (m) {
      const field = m[2] ?? '';
      if (STORE_FIELDS.has(field)) {
        hits.push({ field, line: i + 1, text: line.trim() });
      }
      m = STAMP.exec(line);
    }
  }
  return hits;
}

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === '__tests__' || entry.name === 'test-utils' || entry.name === 'node_modules') continue;
      walk(full, out);
    } else if (/\.(ts|tsx)$/.test(entry.name)) {
      out.push(full);
    }
  }
  return out;
}

describe('store instants are never stamped on the device calendar', () => {
  it('finds no production module rendering a store event through the host zone', () => {
    const offenders: string[] = [];
    for (const file of walk(join(process.cwd(), 'src'))) {
      const source = readFileSync(file, 'utf8');
      for (const hit of findDeviceZoneStamps(source)) {
        offenders.push(file.replace(join(process.cwd(), 'src'), 'src') + ':' + hit.line + ' (' + hit.field + ')');
      }
    }
    expect(offenders).toEqual([]);
  });

  it('grades the literal shapes, and says which ones it cannot see', () => {
    // The real pre-round-123 shapes, verbatim from the two files it fixed plus
    // the inventory sites it left behind.
    expect(findDeviceZoneStamps("new Date(c.createdAt).toLocaleDateString(numLocale)")).toHaveLength(1);
    expect(findDeviceZoneStamps("new Date(shift.activeShift.openedAt).toLocaleString(numLocale)")).toHaveLength(1);
    expect(findDeviceZoneStamps("new Date(count.created_at).toLocaleDateString(numLocale)")).toHaveLength(1);
    // The house helpers never match: they take the store zone explicitly.
    expect(findDeviceZoneStamps('formatStoreTimestamp(c.createdAt, storeTz, numLocale)')).toHaveLength(0);
    expect(findDeviceZoneStamps('storeDayOf(c.created_at, storeTz)')).toHaveLength(0);
    // The wall clock is not a store event.
    expect(findDeviceZoneStamps('clock.toLocaleDateString(id-ID)')).toHaveLength(0);
    // HONEST LIMIT: a stamp assembled through a variable is invisible here.
    expect(findDeviceZoneStamps('const d = new Date(c.created_at);\nconst s = d.toLocaleDateString(numLocale);')).toHaveLength(0);
  });
});
