//! Direct pins for the pure helpers extracted out of TableManagementScreen.
//!
//! The screen tests exercise these only through the flows that happen to
//! reach them, and several extractions (modal geometry, reservation modal
//! state, section visibility, bill timing) have no caller wired up yet, so
//! nothing executed them at all. That is what dropped the features/tables
//! function coverage below its floor: the code moved, the tests did not
//! follow. Each case below pins the decision the helper exists to make, so
//! wiring a caller up later cannot silently change the behaviour.

import { describe, expect, it } from 'vitest';
import type { Table } from '@/api/tables';
import { rollbackRenamedSection } from '@/features/tables/sectionListOperations';
import { tableCustomerName } from '@/features/tables/tableBillLookup';
import { getTableBillTiming } from '@/features/tables/tableBillTiming';
import {
  geometryForNewTable,
  geometryForTableEdit,
  tablePositionForIndex,
} from '@/features/tables/tableModalGeometry';
import {
  createReservationModalState,
  normalizeReservationModalState,
} from '@/features/tables/tableModalState';
import { tablesForSection } from '@/features/tables/tableVisibility';

function makeTable(overrides: Partial<Table> = {}): Table {
  return {
    id: 't-1',
    name: 'Table 1',
    capacity: 4,
    pos_x: 10,
    pos_y: 20,
    shape: 'circle',
    width: 8,
    height: 8,
    status: 'available',
    active_sale_id: null,
    section: 'Main',
    active: true,
    sort_order: 1,
    created_at: '',
    updated_at: '',
    ...overrides,
  };
}

describe('getTableBillTiming', () => {
  const now = Date.parse('2027-01-02T12:00:00Z');
  const minutesAgo = (minutes: number) =>
    new Date(now - minutes * 60_000).toISOString();

  it('reports no elapsed time without a bill timestamp', () => {
    expect(getTableBillTiming(null, now)).toEqual({
      elapsedMinutes: null,
      isSlaWarn: false,
      isSlaCritical: false,
    });
    expect(getTableBillTiming(undefined, now).elapsedMinutes).toBeNull();
  });

  it('stays quiet before the warn threshold and warns at sixty minutes', () => {
    expect(getTableBillTiming(minutesAgo(59), now)).toEqual({
      elapsedMinutes: 59,
      isSlaWarn: false,
      isSlaCritical: false,
    });
    expect(getTableBillTiming(minutesAgo(60), now)).toEqual({
      elapsedMinutes: 60,
      isSlaWarn: true,
      isSlaCritical: false,
    });
  });

  it('turns critical at ninety minutes', () => {
    expect(getTableBillTiming(minutesAgo(90), now)).toEqual({
      elapsedMinutes: 90,
      isSlaWarn: true,
      isSlaCritical: true,
    });
  });

  it('clamps a future timestamp to zero instead of going negative', () => {
    expect(getTableBillTiming(minutesAgo(-5), now).elapsedMinutes).toBe(0);
  });
});

describe('geometryForTableEdit', () => {
  it('widens a round table switched to a rectangle', () => {
    expect(geometryForTableEdit('rectangle', 'circle', 8, 8)).toEqual({
      width: 18,
      height: 8,
    });
  });

  it('widens and deepens a round table switched to a booth', () => {
    expect(geometryForTableEdit('booth', 'square', 8, 8)).toEqual({
      width: 18,
      height: 14,
    });
  });

  it('keeps an already-wide footprint when moving between rectangle and booth', () => {
    expect(geometryForTableEdit('booth', 'rectangle', 22, 10)).toEqual({
      width: 22,
      height: 14,
    });
    expect(geometryForTableEdit('rectangle', 'booth', 22, 16)).toEqual({
      width: 22,
      height: 16,
    });
  });

  it('never shrinks a larger stored footprint to the minimum', () => {
    expect(geometryForTableEdit('rectangle', 'circle', 30, 20)).toEqual({
      width: 30,
      height: 20,
    });
  });

  it('defaults a missing stored footprint before applying shape minimums', () => {
    expect(geometryForTableEdit('booth', null, null, undefined)).toEqual({
      width: 18,
      height: 14,
    });
    expect(geometryForTableEdit('circle', null, null, null)).toEqual({
      width: 8,
      height: 8,
    });
  });
});

describe('geometryForNewTable', () => {
  it('sizes each shape for a freshly created table', () => {
    expect(geometryForNewTable('circle')).toEqual({ width: 12, height: 12 });
    expect(geometryForNewTable('square')).toEqual({ width: 12, height: 12 });
    expect(geometryForNewTable('rectangle')).toEqual({ width: 18, height: 12 });
    expect(geometryForNewTable('booth')).toEqual({ width: 18, height: 14 });
  });
});

describe('tablePositionForIndex', () => {
  it('lays new tables out four to a row', () => {
    expect(tablePositionForIndex(0)).toEqual({ pos_x: 10, pos_y: 10 });
    expect(tablePositionForIndex(1)).toEqual({ pos_x: 32, pos_y: 10 });
    expect(tablePositionForIndex(4)).toEqual({ pos_x: 10, pos_y: 30 });
    expect(tablePositionForIndex(7)).toEqual({ pos_x: 76, pos_y: 30 });
  });

  it('clamps rows past the floorplan edge instead of placing tables off it', () => {
    expect(tablePositionForIndex(40).pos_y).toBe(80);
  });
});

describe('createReservationModalState', () => {
  it('seeds the party size from the table capacity with blank guest fields', () => {
    const table = makeTable({ capacity: 6 });
    expect(createReservationModalState(table)).toEqual({
      table,
      guestName: '',
      phone: '',
      partySize: 6,
      time: '',
      notes: '',
    });
  });

  it('falls back to four guests when the table has no capacity', () => {
    expect(createReservationModalState(makeTable({ capacity: 0 })).partySize).toBe(4);
  });
});

describe('normalizeReservationModalState', () => {
  it('fills every omitted optional field with its empty default', () => {
    const table = makeTable();
    expect(normalizeReservationModalState({ table, guestName: 'Budi' })).toEqual({
      table,
      guestName: 'Budi',
      phone: '',
      partySize: 1,
      time: '',
      notes: '',
    });
  });

  it('keeps values the caller already collected', () => {
    const table = makeTable();
    const state = normalizeReservationModalState({
      table,
      guestName: 'Budi',
      phone: '0812',
      partySize: 0,
      time: '19:30',
      notes: 'window seat',
    });
    expect(state).toEqual({
      table,
      guestName: 'Budi',
      phone: '0812',
      partySize: 0,
      time: '19:30',
      notes: 'window seat',
    });
  });
});

describe('tablesForSection', () => {
  const main = makeTable({ id: 't-main', section: 'Main' });
  const patio = makeTable({ id: 't-patio', section: 'Patio' });
  const unsectioned = makeTable({ id: 't-none', section: '' });
  const tables = [main, patio, unsectioned];

  it('returns the whole pool when no section is selected', () => {
    expect(tablesForSection(tables, null)).toBe(tables);
  });

  it('keeps only the selected section', () => {
    expect(tablesForSection(tables, 'Patio')).toEqual([patio]);
  });

  it('counts a table with no section as Main', () => {
    expect(tablesForSection(tables, 'Main')).toEqual([main, unsectioned]);
  });
});

describe('tableCustomerName', () => {
  it('prefers the customer name when the tab carries one', () => {
    expect(tableCustomerName('Table 12', 'Budi')).toBe('Budi');
  });

  it('names the table without doubling the Table prefix', () => {
    expect(tableCustomerName('Table 12')).toBe('Table 12');
    expect(tableCustomerName('A5', '')).toBe('Table A5');
  });

  it('stays empty when neither a customer nor a table is known', () => {
    expect(tableCustomerName('')).toBe('');
  });
});

describe('rollbackRenamedSection', () => {
  it('renames the attempted name back when the old name is gone', () => {
    expect(rollbackRenamedSection(['Main', 'Terrace'], 'Patio', 'Terrace')).toEqual([
      'Main',
      'Patio',
    ]);
  });

  it('drops the attempted name when the old name is already back', () => {
    expect(
      rollbackRenamedSection(['Main', 'Patio', 'Terrace'], 'Patio', 'Terrace'),
    ).toEqual(['Main', 'Patio']);
  });

  it('leaves the list untouched when the attempted name never landed', () => {
    const sections = ['Main', 'Patio'];
    expect(rollbackRenamedSection(sections, 'Patio', 'Terrace')).toBe(sections);
  });
});
