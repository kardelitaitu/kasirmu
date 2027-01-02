//! Direct pins for the pure helpers extracted out of TableManagementScreen.
//!
//! The screen tests exercise these only through the flows that happen to
//! reach them, and several extractions (modal geometry, reservation modal
//! state, section visibility, bill timing) have no caller wired up yet, so
//! nothing executed them at all. That is what dropped the features/tables
//! function coverage below its floor: the code moved, the tests did not
//! follow. Each case below pins the decision the helper exists to make, so
//! wiring a caller up later cannot silently change the behaviour.

import { describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import type { Table } from '@/api/tables';
import type { CartLine } from '@/types/domain';
import {
  combinedGuestCount,
  heldCartLines,
  reservationSeatMetadata,
  seatedCartRecord,
  walkInCartRecord,
} from '@/features/tables/parseHeldCartRecord';
import {
  appendJoinedTableTag,
  mergedTableCustomerName,
  reservationBillLabel,
} from '@/features/tables/tableBillLookup';
import {
  cartLinesMinorUnits,
  combinedIncludedTaxMinor,
  deductionLocationField,
  heldCartCurrency,
  heldCartReceiptAmounts,
} from '@/features/tables/tableReceiptAmounts';
import {
  mergeReservationDetailsFromCartData,
  reservationCartData,
} from '@/features/tables/tableReservationDetails';
import {
  appendTableToCollections,
  removeTableFromCollections,
  replaceTableInCollections,
  restoreTableDimensionsIfUnchanged,
  restoreTableGeometryIfUnchanged,
  restoreTablePositionIfUnchanged,
} from '@/features/tables/tableStateOperations';
import { occupyTableWithFallback } from '@/features/tables/tableStatusMutation';
import { useTableDetailPanel } from '@/features/tables/useTableDetailPanel';
import { useTableEditorModal } from '@/features/tables/useTableEditorModal';
import { useTableReservationModal } from '@/features/tables/useTableReservationModal';
import { useTableTransferModals } from '@/features/tables/useTableTransferModals';
import { useTableViewData } from '@/features/tables/useTableViewData';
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
  normalizeTableModalState,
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

describe('held cart record helpers', () => {
  it('reads lines only when the record carries an array', () => {
    expect(heldCartLines({ lines: [{ sku: 'a' }] })).toEqual([{ sku: 'a' }]);
    expect(heldCartLines({ lines: 'nope' as unknown as unknown[] })).toEqual(
      [],
    );
    expect(heldCartLines({})).toEqual([]);
  });

  it('keeps only well-typed seat metadata and derives guestCount from partySize', () => {
    expect(
      reservationSeatMetadata({ partySize: 4, notes: 'window', phone: '0812' }),
    ).toEqual({
      partySize: 4,
      guestCount: '4',
      notes: 'window',
      phone: '0812',
    });
    expect(
      reservationSeatMetadata({
        partySize: '4' as unknown as number,
        guestCount: '2',
        notes: 7 as unknown as string,
      }),
    ).toEqual({
      partySize: undefined,
      guestCount: '2',
      notes: undefined,
      phone: undefined,
    });
    expect(reservationSeatMetadata({})).toEqual({
      partySize: undefined,
      guestCount: undefined,
      notes: undefined,
      phone: undefined,
    });
  });

  it('builds walk-in and seated cart records, omitting empty metadata', () => {
    expect(walkInCartRecord('Table 3', 2)).toEqual({
      lines: [],
      customerName: 'Walk-in [2p]',
      tableNumber: 'Table 3',
      partySize: 2,
    });
    expect(
      seatedCartRecord([{ sku: 'a' }], 'Budi', 'Table 3', {
        guestCount: '2',
        phone: '0812',
      }),
    ).toEqual({
      lines: [{ sku: 'a' }],
      customerName: 'Budi',
      tableNumber: 'Table 3',
      orderType: 'dine_in',
      guestCount: '2',
      phone: '0812',
    });
    expect(seatedCartRecord([], 'Budi', 'Table 3', {})).toEqual({
      lines: [],
      customerName: 'Budi',
      tableNumber: 'Table 3',
      orderType: 'dine_in',
    });
  });

  it('combines guest counts only from a positive source', () => {
    expect(combinedGuestCount('2', '3')).toBe('5');
    expect(combinedGuestCount('2', undefined)).toBe('2');
    expect(combinedGuestCount('2', 'x')).toBe('2');
    expect(combinedGuestCount('0', '3')).toBeUndefined();
    expect(combinedGuestCount(undefined, '3')).toBeUndefined();
  });
});

describe('joined-table bill labels', () => {
  it('appends the joined tag once and trims an empty name', () => {
    expect(appendJoinedTableTag('Budi', 'Table 5')).toBe('Budi [+T5]');
    expect(appendJoinedTableTag('Budi [+T5]', 'Table 5')).toBe('Budi [+T5]');
    expect(appendJoinedTableTag('', '5')).toBe('[+T5]');
  });

  it('merges the customer name with the source table tag', () => {
    expect(mergedTableCustomerName('Table 3', 'Budi', 'Table 5')).toBe(
      'Budi [+T5]',
    );
    expect(mergedTableCustomerName('Table 3', undefined, 'Table 5')).toBe(
      'Table 3 [+T5]',
    );
  });

  it('labels a reservation bill with time and party size only when present', () => {
    expect(reservationBillLabel('Table 3', 'Budi', '19:00', 4)).toBe(
      'Table 3 · Res: Budi (19:00) [4p]',
    );
    expect(reservationBillLabel('Table 3', 'Budi', '', 0)).toBe(
      'Table 3 · Res: Budi',
    );
  });
});

describe('normalizeTableModalState', () => {
  it('trims and falls back for blank capacity, section and shape', () => {
    expect(
      normalizeTableModalState({
        name: '  A1 ',
        capacity: 6,
        section: ' Patio ',
        shape: 'square',
      }),
    ).toEqual({
      name: 'A1',
      capacity: 6,
      section: 'Patio',
      shape: 'square',
    });
    expect(
      normalizeTableModalState({
        name: 'A1',
        capacity: 0,
        section: '  ',
        shape: '',
      }),
    ).toEqual({
      name: 'A1',
      capacity: 4,
      section: 'Main',
      shape: 'circle',
    });
  });
});

describe('held cart receipt amounts', () => {
  const line = (minor: number, qty: number) =>
    ({
      unit_price: { minor_units: minor, currency: 'IDR' },
      qty,
    }) as unknown as CartLine;

  it('sums line prices in minor units, treating missing price or qty as zero', () => {
    expect(cartLinesMinorUnits([line(1500, 2), line(500, 1)])).toBe(3500);
    expect(
      cartLinesMinorUnits([
        { qty: 3 } as unknown as CartLine,
        {
          unit_price: { minor_units: 9, currency: 'IDR' },
        } as unknown as CartLine,
      ]),
    ).toBe(0);
    expect(cartLinesMinorUnits([])).toBe(0);
  });

  it('builds the deduction location field only when a location is known', () => {
    expect(deductionLocationField('loc-1')).toEqual({
      deduction_location_id: 'loc-1',
    });
    expect(deductionLocationField(null)).toEqual({});
    expect(deductionLocationField(undefined)).toEqual({});
  });

  it('falls back to the store currency and clamps negative tax addends', () => {
    expect(heldCartCurrency('USD', 'IDR')).toBe('USD');
    expect(heldCartCurrency('', 'IDR')).toBe('IDR');
    expect(heldCartCurrency(null, 'IDR')).toBe('IDR');
    expect(combinedIncludedTaxMinor(100, -40, 25)).toBe(125);
    expect(combinedIncludedTaxMinor()).toBe(0);
  });

  it('derives the receipt breakdown and reports whether it reconciles', () => {
    const settings = {
      discountPercent: 10,
      tipPercent: 5,
      serviceChargeEnabled: true,
      serviceChargePercent: 10,
      includedTaxMinor: 200,
    };
    // 10000 -10% = 9000; service 900; tip 450; tax 200 -> 10550.
    expect(heldCartReceiptAmounts(10000, 'IDR', settings, 10550)).toEqual({
      lines: { minor_units: 10000, currency: 'IDR' },
      discountMinor: 1000,
      serviceChargeMinor: 900,
      tipMinor: 450,
      taxMinor: 200,
      reconciles: true,
    });
    expect(
      heldCartReceiptAmounts(10000, 'IDR', settings, 9999).reconciles,
    ).toBe(false);
    expect(heldCartReceiptAmounts(0, 'IDR', settings, 200).reconciles).toBe(
      false,
    );
  });
});

describe('reservation cart data', () => {
  it('stamps the reservation shape the held-cart writer stores', () => {
    expect(
      reservationCartData({
        guestName: 'Budi',
        phone: '0812',
        partySize: 4,
        time: '19:00',
        notes: 'window',
        tableName: 'Table 3',
      }),
    ).toEqual({
      lines: [],
      customerName: 'Budi',
      phone: '0812',
      partySize: 4,
      reservationTime: '19:00',
      notes: 'window',
      isReservation: true,
      tableNumber: 'Table 3',
    });
  });

  it('falls back on malformed cart data instead of throwing', () => {
    expect(
      mergeReservationDetailsFromCartData('{broken', { guestName: 'Sari' }),
    ).toEqual({ guestName: 'Sari' });
    expect(mergeReservationDetailsFromCartData('{broken', null)).toEqual({
      guestName: 'Guest',
    });
  });
});

describe('table collection operations', () => {
  const a = makeTable({ id: 'a', name: 'Table A' });
  const b = makeTable({ id: 'b', name: 'Table B' });

  it('appends, replaces and removes in both collections at once', () => {
    expect(appendTableToCollections([a], [a, b], b)).toEqual({
      tables: [a, b],
      tablePool: [a, b, b],
    });
    const moved = { ...a, pos_x: 99 };
    expect(replaceTableInCollections([a, b], [a], moved)).toEqual({
      tables: [moved, b],
      tablePool: [moved],
    });
    expect(removeTableFromCollections([a, b], [a, b], 'a')).toEqual({
      tables: [b],
      tablePool: [b],
    });
  });

  it('restores position or dimensions only when nothing else changed meanwhile', () => {
    const current = makeTable({
      id: 'a',
      pos_x: 50,
      pos_y: 60,
      width: 10,
      height: 12,
    });
    expect(
      restoreTablePositionIfUnchanged(current, current, {
        pos_x: 10,
        pos_y: 20,
      }),
    ).toEqual({
      ...current,
      pos_x: 10,
      pos_y: 20,
    });
    const resized = { ...current, width: 20 };
    expect(
      restoreTablePositionIfUnchanged(resized, current, {
        pos_x: 10,
        pos_y: 20,
      }),
    ).toBe(resized);
    expect(
      restoreTableDimensionsIfUnchanged(current, current, {
        width: 8,
        height: 8,
      }),
    ).toEqual({
      ...current,
      width: 8,
      height: 8,
    });
    const moved = { ...current, pos_x: 1 };
    expect(
      restoreTableDimensionsIfUnchanged(moved, current, {
        width: 8,
        height: 8,
      }),
    ).toBe(moved);
  });

  it('restores geometry only when the optimistic shape is still in place', () => {
    const before = makeTable({ id: 'a', shape: 'circle', width: 8, height: 8 });
    const optimistic = makeTable({
      id: 'a',
      shape: 'square',
      width: 12,
      height: 12,
    });
    expect(
      restoreTableGeometryIfUnchanged(optimistic, before, optimistic),
    ).toEqual({
      ...optimistic,
      shape: 'circle',
      width: 8,
      height: 8,
    });
    const other = makeTable({
      id: 'b',
      shape: 'square',
      width: 12,
      height: 12,
    });
    expect(restoreTableGeometryIfUnchanged(other, before, optimistic)).toBe(
      other,
    );
  });
});

describe('occupyTableWithFallback', () => {
  it('occupies when the status write succeeds', async () => {
    const table = makeTable({ status: 'occupied' });
    const updateStatus = vi.fn(async () => table);
    await expect(
      occupyTableWithFallback('tok', 't-1', updateStatus),
    ).resolves.toBe(table);
    expect(updateStatus).toHaveBeenCalledTimes(1);
    expect(updateStatus).toHaveBeenCalledWith('tok', 't-1', 'occupied');
  });

  it('falls back to available when occupying is refused', async () => {
    const table = makeTable({ status: 'available' });
    const updateStatus = vi.fn(
      async (_token: string, _id: string, status: string) => {
        if (status === 'occupied') throw new Error('refused');
        return table;
      },
    );
    await expect(
      occupyTableWithFallback('tok', 't-1', updateStatus),
    ).resolves.toBe(table);
    expect(updateStatus).toHaveBeenNthCalledWith(2, 'tok', 't-1', 'available');
  });
});

describe('table modal hooks', () => {
  it('opens add/edit editor modals with section and shape fallbacks', () => {
    const setTableModal = vi.fn();
    const setTableModalError = vi.fn();
    const { result } = renderHook(() =>
      useTableEditorModal({
        section: null,
        sections: [],
        setTableModal,
        setTableModalError,
      }),
    );
    act(() => result.current.openAddTableModal());
    expect(setTableModal).toHaveBeenCalledWith({
      name: '',
      capacity: 4,
      section: 'Main',
      shape: 'circle',
    });
    expect(setTableModalError).toHaveBeenCalledWith(null);
    act(() =>
      result.current.openEditTableModal(makeTable({ section: '', shape: '' })),
    );
    expect(setTableModal).toHaveBeenLastCalledWith({
      id: 't-1',
      name: 'Table 1',
      capacity: 4,
      section: 'Main',
      shape: 'circle',
    });

    const patio = renderHook(() =>
      useTableEditorModal({
        section: 'Patio',
        sections: ['Main', 'Patio'],
        setTableModal,
        setTableModalError,
      }),
    );
    act(() => patio.result.current.openAddTableModal());
    expect(setTableModal).toHaveBeenLastCalledWith({
      name: '',
      capacity: 4,
      section: 'Patio',
      shape: 'circle',
    });
  });

  it('opens move/merge modals preselecting the first eligible destination', () => {
    const source = makeTable({
      id: 'src',
      name: 'Table 1',
      status: 'occupied',
    });
    const free = makeTable({
      id: 'free',
      name: 'Table 2',
      status: 'available',
    });
    const billed = makeTable({
      id: 'billed',
      name: 'Table 3',
      status: 'occupied',
    });
    const setSelectedDestTableId = vi.fn();
    const setMoveTableModal = vi.fn();
    const setSelectedMergeDestTableId = vi.fn();
    const setMergeTableModal = vi.fn();
    const { result } = renderHook(() =>
      useTableTransferModals({
        activeTables: [source, free, billed],
        getTableBill: (name) => (name === 'Table 3' ? { id: 'bill-1' } : null),
        setSelectedDestTableId,
        setMoveTableModal,
        setSelectedMergeDestTableId,
        setMergeTableModal,
      }),
    );
    act(() => result.current.openMoveTable(source));
    expect(setSelectedDestTableId).toHaveBeenCalledWith('free');
    expect(setMoveTableModal).toHaveBeenCalledWith(source);
    act(() => result.current.openMergeTable(source));
    expect(setSelectedMergeDestTableId).toHaveBeenCalledWith('billed');
    expect(setMergeTableModal).toHaveBeenCalledWith(source);
  });

  it('preselects nothing when no destination is eligible', () => {
    const source = makeTable({ id: 'src', status: 'occupied' });
    const setSelectedDestTableId = vi.fn();
    const setSelectedMergeDestTableId = vi.fn();
    const { result } = renderHook(() =>
      useTableTransferModals({
        activeTables: [source],
        getTableBill: () => null,
        setSelectedDestTableId,
        setMoveTableModal: vi.fn(),
        setSelectedMergeDestTableId,
        setMergeTableModal: vi.fn(),
      }),
    );
    act(() => result.current.openMoveTable(source));
    act(() => result.current.openMergeTable(source));
    expect(setSelectedDestTableId).toHaveBeenCalledWith('');
    expect(setSelectedMergeDestTableId).toHaveBeenCalledWith('');
  });

  it('opens, updates and closes the reservation modal', () => {
    const setReserveModal = vi.fn();
    const table = makeTable({ capacity: 6 });
    const { result } = renderHook(() =>
      useTableReservationModal({ setReserveModal }),
    );
    act(() => result.current.openReservation(table));
    expect(setReserveModal).toHaveBeenCalledWith({
      table,
      guestName: '',
      phone: '',
      partySize: 6,
      time: '',
      notes: '',
    });
    act(() => result.current.updateReservation({ table, guestName: 'Budi' }));
    expect(setReserveModal).toHaveBeenLastCalledWith({
      table,
      guestName: 'Budi',
      phone: '',
      partySize: 1,
      time: '',
      notes: '',
    });
    act(() => result.current.closeReservation());
    expect(setReserveModal).toHaveBeenLastCalledWith(null);
  });

  it('opens the detail panel clearing stale state and closes restoring focus', () => {
    const setSelected = vi.fn();
    const setActionError = vi.fn();
    const setShowReleaseConfirm = vi.fn();
    const setShowDeleteConfirm = vi.fn();
    const focus = vi.fn();
    const triggerRef = { current: { focus } as unknown as HTMLElement };
    const table = makeTable();
    const { result } = renderHook(() =>
      useTableDetailPanel({
        setSelected,
        setActionError,
        setShowReleaseConfirm,
        setShowDeleteConfirm,
        triggerRef,
      }),
    );
    act(() => result.current.openDetail(table));
    expect(setActionError).toHaveBeenCalledWith(null);
    expect(setShowReleaseConfirm).toHaveBeenCalledWith(false);
    expect(setShowDeleteConfirm).toHaveBeenCalledWith(false);
    expect(setSelected).toHaveBeenCalledWith(table);
    // openDetail captured document.activeElement as the trigger; point the
    // ref at a focusable stand-in so close can restore focus to it.
    triggerRef.current = { focus } as unknown as HTMLElement;
    act(() => result.current.closeDetail());
    expect(setSelected).toHaveBeenLastCalledWith(null);
    expect(focus).toHaveBeenCalledTimes(1);
  });

  it('derives visible tables, the active pool and the empty state', () => {
    const main = makeTable({ id: 'a', section: 'Main' });
    const patio = makeTable({ id: 'b', section: 'Patio' });
    const { result, rerender } = renderHook(
      ({
        section,
        loading,
        error,
      }: {
        section: string | null;
        loading: boolean;
        error: string | null;
      }) => useTableViewData([main, patio], [], section, loading, error),
      {
        initialProps: {
          section: 'Patio' as string | null,
          loading: false,
          error: null as string | null,
        },
      },
    );
    expect(result.current.visibleTables).toEqual([patio]);
    expect(result.current.activeTableList).toEqual([main, patio]);
    expect(result.current.showEmpty).toBe(false);
    rerender({ section: 'Terrace', loading: false, error: null });
    expect(result.current.visibleTables).toEqual([]);
    expect(result.current.showEmpty).toBe(true);
    rerender({ section: 'Terrace', loading: true, error: null });
    expect(result.current.showEmpty).toBe(false);
    rerender({ section: 'Terrace', loading: false, error: 'boom' });
    expect(result.current.showEmpty).toBe(false);
  });
});
