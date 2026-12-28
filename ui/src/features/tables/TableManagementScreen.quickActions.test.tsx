//! The detail panel's quick actions must not run twice at once.
//!
//! Seat Guests, Quick Seat and Mark Cleaned were the three detail actions with
//! neither a re-entry guard in the handler nor a processing/disabled state on
//! the button — every sibling mutation on this screen (save, delete, status,
//! move, merge, reserve) has one. The panel only closes after the writes
//! resolve, so a double tap on a tablet, or a second tap while IPC is slow,
//! dispatched the handler again: Quick Seat and Seat Guests each CREATE an
//! open bill (`holdCartScoped`), so the table ended up with two running tabs,
//! and Seat Guests also deleted the reservation twice.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen, waitFor, fireEvent } from '@testing-library/react';
import { renderWithWorkspace } from '@/test-utils';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import TableManagementScreen from './TableManagementScreen';
import tablesFtl from '@/locales/tables.ftl?raw';
import type { Table } from '@/api/tables';
import type * as SalesApi from '@/api/sales';
import { resetMemoryLeasesForTest } from '@/features/sales/hooks/useTabLeases';

const {
  mockListTables,
  mockListSections,
  mockUpdateTableStatus,
  mockListOpenBills,
  mockGetHeldCart,
  mockHoldCart,
  mockDeleteHeldCart,
  mockGetSetting,
} = vi.hoisted(() => ({
  mockListTables: vi.fn(),
  mockListSections: vi.fn(),
  mockUpdateTableStatus: vi.fn(),
  mockListOpenBills: vi.fn(),
  mockGetHeldCart: vi.fn(),
  mockHoldCart: vi.fn(),
  mockDeleteHeldCart: vi.fn(),
  mockGetSetting: vi.fn(),
}));

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return {
    ...actual,
    listOpenBillsScoped: () => mockListOpenBills(),
    getHeldCartScoped: (_token: string, id: string) => mockGetHeldCart(id),
    holdCartScoped: (_token: string, args: unknown) => mockHoldCart(args),
    deleteHeldCartScoped: (_token: string, id: string) => mockDeleteHeldCart(id),
    printSalesReceipt: () => Promise.resolve({ printed: true }),
  };
});

vi.mock('@/api/tables', () => ({
  listTablesScoped: (_token: string, section?: string) => mockListTables(section),
  listSectionsScoped: () => mockListSections(),
  updateTableStatusScoped: (_token: string, id: string, status: string) =>
    mockUpdateTableStatus(_token, id, status),
  releaseTableScoped: (_token: string, id: string) =>
    Promise.resolve(makeTable({ id, status: 'cleaning' })),
  createTableScoped: (_token: string, table: Table) => Promise.resolve(table),
  updateTableScoped: (_token: string, table: Table) => Promise.resolve(table),
  deleteTableScoped: () => Promise.resolve(undefined),
}));

vi.mock('@/api/settings', () => ({
  getSettingScoped: (...args: unknown[]) => mockGetSetting(...args),
  setSettingScoped: () => Promise.resolve(undefined),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(tablesFtl));
const l10n = new ReactLocalization([bundle]);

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

async function openDetail(tableName: string) {
  await waitFor(() => expect(screen.getByText(tableName)).toBeDefined());
  await userEvent.click(screen.getByText(tableName).closest('button')!);
  await waitFor(() => expect(document.querySelector('.tables-detail')).not.toBeNull());
}

function renderScreen() {
  return renderWithWorkspace(
    <LocalizationProvider l10n={l10n}>
      <TableManagementScreen />
    </LocalizationProvider>,
  );
}

/**
 * Dispatch a click the way a second tap queued before the re-render lands:
 * straight at the handler, past the button's processing/disabled state. A
 * plain fireEvent.click on the now-disabled button would be swallowed by
 * jsdom and would prove only the disabled attribute, not the handler guard
 * that also covers keyboard and programmatic dispatch.
 */
function tap(el: HTMLElement) {
  act(() => {
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  });
}

/** A promise the test resolves by hand, so the first dispatch stays in flight. */
function gate<T>(value: T) {
  let release!: () => void;
  const promise = new Promise<T>((res) => {
    release = () => res(value);
  });
  return { promise, release };
}

describe('TableManagementScreen quick-action re-entry', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    for (const mock of [
      mockListTables,
      mockListSections,
      mockUpdateTableStatus,
      mockListOpenBills,
      mockGetHeldCart,
      mockHoldCart,
      mockDeleteHeldCart,
      mockGetSetting,
    ]) {
      mock.mockReset();
    }
    mockListTables.mockResolvedValue([]);
    mockListSections.mockResolvedValue([]);
    mockListOpenBills.mockResolvedValue([]);
    mockHoldCart.mockResolvedValue({ id: 'new-held-id' });
    mockDeleteHeldCart.mockResolvedValue(undefined);
    mockGetSetting.mockResolvedValue(null);
    mockUpdateTableStatus.mockImplementation((_token: string, id: string, status: string) =>
      Promise.resolve(makeTable({ id, status: status as Table['status'] })),
    );
  });

  it('creates only ONE open bill when Quick Seat is tapped twice', async () => {
    mockListTables.mockResolvedValue([makeTable()]);
    const held = gate({ id: 'held-1' });
    mockHoldCart.mockImplementation(() => held.promise);

    renderScreen();
    await openDetail('Table 1');

    const chip = screen.getByTestId('tables-quick-seat-2');
    tap(chip);
    tap(chip);

    await waitFor(() => expect(mockHoldCart).toHaveBeenCalled());
    expect(
      mockHoldCart.mock.calls.length,
      'a double tap on Quick Seat created more than one open bill',
    ).toBe(1);

    held.release();
    await waitFor(() => expect(document.querySelector('.tables-detail')).toBeNull());
  });

  it('seats a reservation only once when Seat Guests is tapped twice', async () => {
    mockListTables.mockResolvedValue([makeTable({ status: 'reserved' })]);
    mockListOpenBills.mockResolvedValue([
      {
        id: 'bill-9',
        label: 'Table 1 Res: Budi (12:30) [4p]',
        table_name: 'Table 1',
        item_count: 0,
        total_minor: 0,
        currency: 'IDR',
        held_at: '2026-10-12T00:00:00Z',
        customer_name: 'Budi',
      },
    ]);
    mockGetHeldCart.mockResolvedValue({
      id: 'bill-9',
      cart_data: JSON.stringify({ lines: [], customerName: 'Budi', partySize: 4 }),
      item_count: 0,
      total_minor: 0,
      currency: 'IDR',
      customer_name: 'Budi',
      deduction_location_id: null,
    });
    const held = gate({ id: 'held-seated' });
    mockHoldCart.mockImplementation(() => held.promise);

    renderScreen();
    await openDetail('Table 1');

    const seat = await screen.findByTestId('tables-seat-guests-btn');
    tap(seat);
    tap(seat);

    await waitFor(() => expect(mockHoldCart).toHaveBeenCalled());
    expect(
      mockHoldCart.mock.calls.length,
      'a double tap on Seat Guests created more than one seated tab',
    ).toBe(1);

    held.release();
    await waitFor(() => expect(mockDeleteHeldCart).toHaveBeenCalledTimes(1));
    expect(mockDeleteHeldCart).toHaveBeenCalledWith('bill-9');
  });

  it('marks cleaned once per tap burst, and again for the next table', async () => {
    mockListTables.mockResolvedValue([
      makeTable({ id: 't-1', name: 'Table 1', status: 'cleaning' }),
      makeTable({ id: 't-2', name: 'Table 2', status: 'cleaning', sort_order: 2 }),
    ]);
    const written = gate(makeTable({ status: 'available' }));
    mockUpdateTableStatus.mockImplementation(() => written.promise);

    renderScreen();
    await openDetail('Table 1');

    const cleaned = screen.getByTestId('tables-mark-cleaned-btn');
    tap(cleaned);
    tap(cleaned);

    await waitFor(() => expect(mockUpdateTableStatus).toHaveBeenCalled());
    expect(
      mockUpdateTableStatus.mock.calls.length,
      'a double tap on Mark Cleaned wrote the status twice',
    ).toBe(1);

    // The guard must clear when the write settles: the next table's Mark
    // Cleaned is a new action, not a replay of this one.
    written.release();
    await waitFor(() => expect(document.querySelector('.tables-detail')).toBeNull());
    mockUpdateTableStatus.mockImplementation((_token: string, id: string, status: string) =>
      Promise.resolve(makeTable({ id, status: status as Table['status'] })),
    );
    await openDetail('Table 2');
    fireEvent.click(screen.getByTestId('tables-mark-cleaned-btn'));
    await waitFor(() => expect(mockUpdateTableStatus).toHaveBeenCalledTimes(2));
  });
});
