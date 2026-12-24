// ── Withdrawn-route doors ─────────────────────────────────────────────
//
// A screen can be WITHDRAWN on a shell while its route stays registered:
// TopologyScreen renders TopologyTabletNotice on a tablet, VendorBillsScreen
// renders VendorBillsTabletNotice, and both keep their routes so the desktop deep
// links still resolve. The routes are live on paper and dead in practice on the
// tablet -- which is exactly the shape that lets another panel keep advertising
// them. Round 101 measured two such panels: DebtRemindersCard's 'View Vendor Bills'
// and MultiStoreDashboardScreen's Add location / Configure topology, each of which
// walked a tablet merchant into a notice instead of a screen.
//
// This walker is the ratchet. Any production module that ASSIGNS
// window.location.hash to a withdrawn route must name the shell it can do that
// from (isTabletShell / isDesktopShell / getShellKind). Naming the shell is the
// cheap proof that the author considered the tablet; the walker refuses the
// silent default.
//
// HONEST LIMIT, measured against the two pre-fix blobs: the gate is 'the module
// names the shell SOMEWHERE'. DebtRemindersCard had carried a shell read since
// round 52 (canExportApAging) and still offered the vendor-bills door, so this
// walker named only MultiStoreDashboardScreen. A module that gates one control
// therefore passes the walker for every other control it grows -- which is why the
// per-screen Red cases, not this file, are what pinned round 101. The walker's job
// is the module that never thought about the tablet at all.
import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, sep } from 'node:path';

const SRC_ROOT = join(process.cwd(), 'src');

/** Routes whose screen withdraws itself on the tablet, as the prefix each door writes. */
export const WITHDRAWN_ROUTE_PREFIXES = [
  {
    door: '#vendor-bills',
    withdrawnBy: 'VendorBillsTabletNotice (features/purchasing/VendorBillsScreen.tsx)',
  },
  {
    door: '#/settings/topology',
    withdrawnBy: 'TopologyTabletNotice (features/locations/TopologyScreen.tsx)',
  },
  {
    door: '#topology',
    withdrawnBy: 'TopologyTabletNotice (features/locations/TopologyScreen.tsx)',
  },
] as const;

/** Every hash assignment in a module, whatever quoting style it uses. */
const HASH_ASSIGN = /location\.hash\s*=\s*[^;\n]{0,120}/g;

/**
 * True when this source assigns a hash route the tablet withdraws, from a module
 * that never names the shell kind.
 */
export function hasUngatedWithdrawnDoor(source: string): boolean {
  if (/\bisTabletShell\b|\bisDesktopShell\b|\bgetShellKind\b/.test(source)) return false;
  const assignments = source.match(HASH_ASSIGN) ?? [];
  return WITHDRAWN_ROUTE_PREFIXES.some(({ door }) =>
    assignments.some((assignment) => assignment.includes(door)),
  );
}

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    if (entry === '__tests__' || entry === 'node_modules' || entry === 'test-utils') continue;
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      walk(full, out);
    } else if (/\.tsx?$/.test(entry)) {
      out.push(full);
    }
  }
  return out;
}

describe('withdrawn route doors', () => {
  it('every production door onto a tablet-withdrawn route names the shell', () => {
    const offenders = walk(SRC_ROOT)
      .map((file) => ({ file, source: readFileSync(file, 'utf8') }))
      .filter(({ source }) => hasUngatedWithdrawnDoor(source))
      .map(({ file }) => relative(SRC_ROOT, file).split(sep).join('/'));
    expect(offenders, 'these modules link a route the tablet withdraws without naming the shell').toEqual([]);
  });

  it('flags the pre-fix shape both panels had', () => {
    // The arms as they stood before round 101 (DebtRemindersCard.tsx:431-433,
    // MultiStoreDashboardScreen.tsx:181-186 and :191-193): a plain assignment
    // with no shell read anywhere in the module.
    expect(hasUngatedWithdrawnDoor("window.location.hash = '#vendor-bills';")).toBe(true);
    expect(hasUngatedWithdrawnDoor('window.location.hash = `#/settings/topology?branch=x`;')).toBe(true);
    expect(hasUngatedWithdrawnDoor("window.location.hash = '#/settings/topology?create=1';")).toBe(true);
  });

  it('accepts a gated door and an unrelated route', () => {
    expect(
      hasUngatedWithdrawnDoor("const canAuthor = !isTabletShell();\nwindow.location.hash = '#vendor-bills';"),
    ).toBe(false);
    expect(hasUngatedWithdrawnDoor("window.location.hash = '#customers';")).toBe(false);
    expect(hasUngatedWithdrawnDoor("window.location.hash = '#/settings/topology';")).toBe(true);
  });

  it('documents its limit: a module gating a different control still passes', () => {
    // This is the real pre-round-101 DebtRemindersCard shape in miniature: the file
    // reads the shell for its AP-aging export (round 52) and left the vendor-bills
    // door unconditional. The walker cannot see the difference, so the tablet Door
    // cases in DebtRemindersCard.test.tsx and MultiStoreDashboardScreen.test.tsx are
    // the detectors for that shape -- recorded here so the green is not overread.
    expect(
      hasUngatedWithdrawnDoor(
        "const canExportApAging = !isTabletShell();\nwindow.location.hash = '#vendor-bills';",
      ),
    ).toBe(false);
  });
});
