/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, expect, it } from 'vitest';
import { bareTableNumber, heldCartLabel, matchesTableBill, extractCustomerNameFromTableBill } from '@/features/sales/utils/tableLabel';

/**
 * The regression these guard: the product stores table names that ALREADY read
 * "Table 12", and both render sites also prepend the word — so a real restaurant
 * order showed "Table Table 12". Measured on the tablet's store db, 2026-10-09:
 *   tbl-1 | Table 1 | 2 | Main Area
 *   tbl-12 | Table 12 | 6 | VIP Room
 */
describe('bareTableNumber', () => {
  it('strips a leading "Table" or "Meja" word, which is what the stored names carry', () => {
    expect(bareTableNumber('Table 12')).toBe('12');
    expect(bareTableNumber('Table 1')).toBe('1');
    expect(bareTableNumber('Meja 12')).toBe('12');
    expect(bareTableNumber('meja 5')).toBe('5');
    expect(bareTableNumber('Meja: 3')).toBe('3');
  });

  it('leaves an identifier that never carried the word alone', () => {
    expect(bareTableNumber('A5')).toBe('A5');
    expect(bareTableNumber('VIP 2')).toBe('VIP 2');
    expect(bareTableNumber('12')).toBe('12');
  });

  it('strips the word case-insensitively and with a separator', () => {
    expect(bareTableNumber('table 7')).toBe('7');
    expect(bareTableNumber('TABLE 7')).toBe('7');
    expect(bareTableNumber('Table: 7')).toBe('7');
    expect(bareTableNumber('Table-7')).toBe('7');
  });

  it('trims surrounding whitespace', () => {
    expect(bareTableNumber('  Table 12  ')).toBe('12');
  });

  it('does NOT mangle an identifier that merely starts with those letters', () => {
    // "Tabletop 3" is a table named Tabletop, not table 3.
    expect(bareTableNumber('Tabletop 3')).toBe('Tabletop 3');
  });

  it('never returns an empty label', () => {
    // A table literally named "Table" would strip to nothing; the badge must not
    // render blank, so the original is kept.
    expect(bareTableNumber('Table')).toBe('Table');
    expect(bareTableNumber('')).toBe('');
    expect(bareTableNumber('   ')).toBe('');
  });
});

describe('heldCartLabel', () => {
  it('does not double the word for a stored name that already carries it', () => {
    // The persisted label is what the open-bill list shows, so this is the one
    // that outlives the screen: it was saved as "Table Table 12".
    expect(heldCartLabel('Table 12', null)).toBe('Table 12');
    expect(heldCartLabel('Table 12', 'Ana')).toBe('Table 12 (Ana)');
  });

  it('still prefixes a table that never carried the word', () => {
    expect(heldCartLabel('A5', null)).toBe('Table A5');
    expect(heldCartLabel('A5', 'Ana')).toBe('Table A5 (Ana)');
  });

  it('falls back to the customer, then to null (the Open Bill #<ts> branch)', () => {
    expect(heldCartLabel(null, 'Ana')).toBe('Ana');
    expect(heldCartLabel('', 'Ana')).toBe('Ana');
    expect(heldCartLabel(null, null)).toBeNull();
    expect(heldCartLabel(undefined, '   ')).toBeNull();
  });

  it('trims the customer name it embeds', () => {
    expect(heldCartLabel('Table 3', '  Ana  ')).toBe('Table 3 (Ana)');
  });
});

describe('matchesTableBill', () => {
  it('matches open bill labels with stored table names', () => {
    expect(matchesTableBill({ label: 'Table 2 (Bapak Budi)' }, 'Table 2')).toBe(true);
    expect(matchesTableBill({ label: 'Table 2' }, 'Table 2')).toBe(true);
    expect(matchesTableBill({ label: 'Table 2 (Bapak Budi)' }, '2')).toBe(true);
  });

  it('prevents substring collisions between similar table numbers', () => {
    expect(matchesTableBill({ label: 'Table 20 (Bapak Budi)' }, 'Table 2')).toBe(false);
    expect(matchesTableBill({ label: 'Table 2 (Bapak Budi)' }, 'Table 20')).toBe(false);
  });

  it('does not claim a table from a number elsewhere in the label', () => {
    // Every producer puts the table first (heldCartLabel, the reservation
    // label, a table-tagged customer_name), so a bare number later in the
    // string is something else: a reservation time, a party note, a bill
    // number, part of a customer name. Matching it anywhere attached that
    // bill to the wrong table -- table 20 "held" table 1's 20:00
    // reservation, and seating it would have consumed the other party's
    // pre-order.
    expect(matchesTableBill({ label: 'Table 1 · Res: Sarah Connor (20:00) [4p]' }, 'Table 20')).toBe(false);
    expect(matchesTableBill({ label: 'Table 2 (1 guest)' }, 'Table 1')).toBe(false);
    expect(matchesTableBill({ label: 'Bill #2' }, 'Table 2')).toBe(false);
    expect(matchesTableBill({ label: 'Budi 2', customer_name: 'Budi 2' }, 'Table 2')).toBe(false);
    // The table-first shapes the producers actually write still match.
    expect(matchesTableBill({ label: 'Table 20 (Budi)' }, 'Table 20')).toBe(true);
    expect(matchesTableBill({ label: '20 · Res: Budi (19:30) [6p]' }, 'Table 20')).toBe(true);
  });

  it('does not claim a hyphen-suffixed table bill for the shorter table name', () => {
    // A-1 and 2-1 are distinct tables from A and 2 (the extractor already
    // treats an unspaced hyphen as part of the identifier). The boundary
    // check only refused a following word character, so '-' let the
    // shorter name claim the longer table's bill -- Print Bill / seat
    // reserved guests would then act on the wrong table's money.
    expect(matchesTableBill({ label: 'Table A-1 (Ana)' }, 'A')).toBe(false);
    expect(matchesTableBill({ label: 'Table 2-1 (Ana)' }, 'Table 2')).toBe(false);
    expect(matchesTableBill({ label: 'A-1 \u00b7 Res: Ana (19:30) [2p]' }, 'A')).toBe(false);
    // The hyphenated table itself, and the spaced-dash customer form, still match.
    expect(matchesTableBill({ label: 'Table A-1 (Ana)' }, 'A-1')).toBe(true);
    expect(matchesTableBill({ label: 'Table 2 - Budi' }, 'Table 2')).toBe(true);
  });

  it('does not claim a space-suffixed table bill for the shorter table name', () => {
    // VIP and VIP 1 (likewise Booth and Booth B1) are distinct custom
    // tables, and every producer separates a customer/reservation suffix
    // with a parenthesis, a spaced dash, a middle dot, or a bracket tag --
    // never a bare digit-bearing token. A bare digit-bearing token after
    // the matched name is therefore part of a LONGER table identifier, so
    // the shorter name must not claim that bill: getTableBill's first
    // match drives Print Bill / move / merge / seat-reservation, which
    // would act on the wrong table's money.
    expect(matchesTableBill({ label: 'Table VIP 1 (Ana)' }, 'VIP')).toBe(false);
    expect(matchesTableBill({ label: 'VIP 1 \u00b7 Res: Ana (19:30) [2p]' }, 'VIP')).toBe(false);
    expect(matchesTableBill({ label: 'Table Booth B1 (Ana)' }, 'Booth')).toBe(false);
    // The longer table itself, and every producer separator, still match.
    expect(matchesTableBill({ label: 'Table VIP 1 (Ana)' }, 'VIP 1')).toBe(true);
    expect(matchesTableBill({ label: 'Table VIP (Ana)' }, 'VIP')).toBe(true);
    expect(matchesTableBill({ label: 'Table 2 - Budi' }, 'Table 2')).toBe(true);
    expect(matchesTableBill({ label: 'Table 2 \u00b7 Res: Budi (19:30) [4p]' }, 'Table 2')).toBe(true);
    expect(matchesTableBill({ label: 'Bill #101', customer_name: 'Table 2 [+T5]' }, 'Table 2')).toBe(true);
  });

  it('matches customer_name if tab label is custom but customer is table-tagged', () => {
    expect(matchesTableBill({ label: 'Bill #101', customer_name: 'Table 2' }, 'Table 2')).toBe(true);
  });

  it('matches custom table names like VIP 1 or Patio 5', () => {
    expect(matchesTableBill({ label: 'Table VIP 1 (Ana)' }, 'VIP 1')).toBe(true);
    expect(matchesTableBill({ label: 'VIP 1' }, 'VIP 1')).toBe(true);
    expect(matchesTableBill({ label: 'Booth B1 · Res: Pak Budi (19:30) [6p]' }, 'Booth B1')).toBe(true);
    expect(matchesTableBill({ label: '1 · Res: Pak Budi (19:30) [6p]' }, '1')).toBe(true);
    expect(matchesTableBill({ label: 'Booth B10 · Res: Pak Budi (19:30) [6p]' }, 'Booth B1')).toBe(false);
  });

  it('matches Indonesian table names with Meja prefix or bare numbers', () => {
    expect(matchesTableBill({ label: 'Meja 2 (Bapak Budi)' }, 'Meja 2')).toBe(true);
    expect(matchesTableBill({ label: 'Table 2' }, 'Meja 2')).toBe(true);
    expect(matchesTableBill({ label: 'Meja 2' }, 'Table 2')).toBe(true);
    expect(matchesTableBill({ label: '2' }, 'Table 2')).toBe(true);
    expect(matchesTableBill({ label: '2' }, 'Meja 2')).toBe(true);
  });

  it('returns false for falsy or empty inputs', () => {
    expect(matchesTableBill(null, 'Table 2')).toBe(false);
    expect(matchesTableBill({ label: 'Table 2' }, '')).toBe(false);
    expect(matchesTableBill({}, 'Table 2')).toBe(false);
  });
});

describe('extractCustomerNameFromTableBill', () => {
  it('extracts customer name from Table-prefixed bills', () => {
    expect(extractCustomerNameFromTableBill('Table 2 (Budi)')).toBe('Budi');
    expect(extractCustomerNameFromTableBill('Table 2 - Budi')).toBe('Budi');
    expect(extractCustomerNameFromTableBill('Table 12 (Siti Aminah)')).toBe('Siti Aminah');
  });

  it('extracts customer name from Meja-prefixed bills', () => {
    expect(extractCustomerNameFromTableBill('Meja 2 (Budi)')).toBe('Budi');
    expect(extractCustomerNameFromTableBill('Meja 5 - Pak Joko')).toBe('Pak Joko');
    expect(extractCustomerNameFromTableBill('meja 10 (Dewi)')).toBe('Dewi');
  });

  it('returns null for table-only strings with no customer name', () => {
    expect(extractCustomerNameFromTableBill('Table 2')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table 12')).toBeNull();
    expect(extractCustomerNameFromTableBill('Meja 5')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table')).toBeNull();
    expect(extractCustomerNameFromTableBill('Meja')).toBeNull();
  });

  it('returns plain customer name when no table prefix is present', () => {
    expect(extractCustomerNameFromTableBill('Budi')).toBe('Budi');
    expect(extractCustomerNameFromTableBill('Ibu Ratna')).toBe('Ibu Ratna');
  });

  it('returns null for empty, whitespace, or null inputs', () => {
    expect(extractCustomerNameFromTableBill(null)).toBeNull();
    expect(extractCustomerNameFromTableBill(undefined)).toBeNull();
    expect(extractCustomerNameFromTableBill('')).toBeNull();
    expect(extractCustomerNameFromTableBill('   ')).toBeNull();
  });
});

describe('extractCustomerNameFromTableBill with multi-word table names', () => {
  // Producers write customer_name as `Table ${bareTableNumber(name)}` when no
  // customer is attached, and custom table names are multi-word (VIP 1,
  // Booth B1, Patio 5 -- the shapes matchesTableBill already supports). The
  // extractor must read those back as table-only, not invent a customer
  // named after the identifier's last fragment ("1", "B1") on tab resume.
  it('returns null for a table-only tag whose identifier is multi-word', () => {
    expect(extractCustomerNameFromTableBill('Table VIP 1')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table Booth B1')).toBeNull();
    expect(extractCustomerNameFromTableBill('Meja Patio 5')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table A-1')).toBeNull();
  });

  it('extracts the customer after a multi-word table identifier', () => {
    expect(extractCustomerNameFromTableBill('Table VIP 1 (Budi)')).toBe('Budi');
    expect(extractCustomerNameFromTableBill('Table A-1 (Siti Aminah)')).toBe('Siti Aminah');
    expect(extractCustomerNameFromTableBill('Table A-1 - Budi')).toBe('Budi');
    expect(extractCustomerNameFromTableBill('Meja Booth B1 (Dewi)')).toBe('Dewi');
  });

  it('refuses an extracted name that itself reads as a table tag', () => {
    // A table name parked in the customer slot must not become the
    // customer on resume, whichever separator carried it.
    expect(extractCustomerNameFromTableBill('Table 5 (Table 7)')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table 5 - Meja 7')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table 5 Table Budi')).toBeNull();
  });

  it('returns null when the parenthesised customer is blank', () => {
    expect(extractCustomerNameFromTableBill('Table 2 ()')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table VIP 1 (   )')).toBeNull();
    expect(extractCustomerNameFromTableBill('Table ()')).toBeNull();
  });
});
