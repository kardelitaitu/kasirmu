//! Deleting a section moves its table rows to Main BEFORE the section
//! list is persisted without it. A refusal after rows have landed must
//! move them back, the same rollback `handleRenameSection` performs:
//! rolling back only the list restored the section chip while its tables
//! stayed in Main, so the operator was told the delete failed yet the
//! section came back empty on reload — and abandoning the retry left the
//! tables permanently re-homed by a delete that never persisted. The
//! row-move phase used `Promise.all`, so one refused row also stranded
//! every sibling that had already landed in Main while the section
//! itself was never deleted.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen } from '@testing-library/react';
import { renderWithWorkspace } from '@/test-utils';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import TableManagementScreen from './TableManagementScreen';
import tablesFtl from '@/locales/tables.ftl?raw';
import type { Table } from '@/api/tables';
import type * as SalesApi from '@/api/sales';
import { resetMemoryLeasesForTest } from '@/features/sales/hooks/useTabLeases';

const { mockListTables, mockListSections, mockUpdateTable, mockSetSetting } = vi.hoisted(() => ({
  mockListTables: vi.fn(),
  mockListSections: vi.fn(),
  mockUpdateTable: vi.fn(),
  mockSetSetting: vi.fn(),
}));

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return {
    ...actual,
    listOpenBillsScoped: () => Promise.resolve([]),
    getHeldCartScoped: () => Promise.resolve(null),
    holdCartScoped: () => Promise.resolve({ id: 'held-1' }),
    deleteHeldCartScoped: () => Promise.resolve(undefined),
    printSalesReceipt: () => Promise.resolve({ printed: true }),
  };
});

vi.mock('@/api/tables', () => ({
  listTablesScoped: (_token: string, section?: string) => mockListTables(section),
  listSectionsScoped: () => mockListSections(),
  updateTableStatusScoped: (_token: string, id: string, status: string) =>
    Promise.resolve(makeTable({ id, status: status as Table['status'] })),
  releaseTableScoped: (_token: string, id: string) =>
    Promise.resolve(makeTable({ id, status: 'cleaning' })),
  createTableScoped: (_token: string, table: Table) => Promise.resolve(table),
  updateTableScoped: (_token: string, table: Table) => mockUpdateTable(table),
  deleteTableScoped: () => Promise.resolve(undefined),
}));

vi.mock('@/api/settings', () => ({
  getSettingScoped: () => Promise.resolve(null),
  setSettingScoped: (...args: unknown[]) => mockSetSetting(...args),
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
    section: 'Terrace',
    active: true,
    sort_order: 1,
    created_at: '',
    updated_at: '',
    ...overrides,
  };
}

function persistedSectionLists(): string[] {
  return mockSetSetting.mock.calls
    .filter((c) => c[1] === 'restaurant.table_sections')
    .map((c) => c[2] as string);
}

function moves(): string[] {
  return mockUpdateTable.mock.calls.map(
    (c) => `${(c[0] as Table).id}:${(c[0] as Table).section}`,
  );
}

async function renderAndOpenManageSections() {
  renderWithWorkspace(
    <LocalizationProvider l10n={l10n}>
      <TableManagementScreen />
    </LocalizationProvider>,
  );
  await userEvent.click(await screen.findByTestId('tables-manage-sections-btn'));
}

async function deleteSection(name: string) {
  await userEvent.click(await screen.findByTestId(`tables-delete-section-${name}`));
  await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
}

describe('TableManagementScreen section delete', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    for (const mock of [mockListTables, mockListSections, mockUpdateTable, mockSetSetting]) {
      mock.mockReset();
    }
    mockListTables.mockResolvedValue([makeTable()]);
    mockListSections.mockResolvedValue(['Main', 'Terrace']);
    mockUpdateTable.mockImplementation((table: Table) => Promise.resolve(table));
    mockSetSetting.mockResolvedValue(undefined);
  });

  it('moves table rows back when the section-list write is refused after the rows moved', async () => {
    mockSetSetting.mockRejectedValueOnce(new Error('setting refused'));
    await renderAndOpenManageSections();

    await deleteSection('Terrace');

    // The section chip is restored by the list rollback; its rows must
    // come back with it, or the restored section is empty and the tables
    // sit in Main despite the delete having been refused.
    expect(
      screen.getByTestId('tables-manage-section-Terrace'),
      'a refused delete did not restore the section',
    ).toBeInTheDocument();
    expect(
      moves(),
      'a refused delete left its table rows in Main under a restored section',
    ).toEqual(['t-1:Main', 't-1:Terrace']);

    // The retry still converges: rows move again, list persists without it.
    await deleteSection('Terrace');
    expect(moves()).toEqual(['t-1:Main', 't-1:Terrace', 't-1:Main']);
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main"]');
    expect(screen.queryByTestId('tables-manage-section-Terrace')).toBeNull();
  });

  it('moves already-moved rows back when one row update is refused mid-delete', async () => {
    mockListTables.mockResolvedValue([
      makeTable(),
      makeTable({ id: 't-2', name: 'Table 2', sort_order: 2 }),
    ]);
    let failT2 = true;
    mockUpdateTable.mockImplementation((table: Table) => {
      if (table.id === 't-2' && table.section === 'Main' && failT2) {
        failT2 = false;
        return Promise.reject(new Error('row refused'));
      }
      return Promise.resolve(table);
    });
    await renderAndOpenManageSections();

    await deleteSection('Terrace');

    // t-1 landed in Main before t-2 was refused. The section was never
    // deleted, so without a compensating move it silently loses t-1.
    expect(
      moves(),
      'a mid-delete row refusal left already-moved rows in Main',
    ).toEqual(['t-1:Main', 't-2:Main', 't-1:Terrace']);
    expect(
      persistedSectionLists(),
      'a delete whose rows did not all move persisted the section list anyway',
    ).toEqual([]);
    expect(screen.getByTestId('tables-manage-section-Terrace')).toBeInTheDocument();

    // Retry converges once the refusal clears.
    await deleteSection('Terrace');
    expect(moves()).toEqual([
      't-1:Main',
      't-2:Main',
      't-1:Terrace',
      't-1:Main',
      't-2:Main',
    ]);
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main"]');
  });

  it('keeps a section added while the delete row move is in flight (snapshot-before-await clobber)', async () => {
    // Same window as rename: confirmDeleteSection awaits the row
    // moves to Main before computing the list without the deleted
    // section. A pre-await snapshot does not name a section added
    // inside that window, and replacing the list from it dropped
    // the new section with no message.
    let releaseMove: () => void = () => {};
    mockUpdateTable.mockImplementation(
      (table: Table) =>
        new Promise<Table>((resolve) => {
          releaseMove = () => resolve(table);
        }),
    );
    await renderAndOpenManageSections();

    await userEvent.click(await screen.findByTestId('tables-delete-section-Terrace'));
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    // Row move still in flight: nothing persisted yet.
    expect(persistedSectionLists()).toEqual([]);

    const addInput = screen.getByTestId('tables-new-section-input');
    await userEvent.type(addInput, 'Teras');
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));
    expect(screen.getByTestId('tables-manage-section-Teras')).toBeInTheDocument();

    await act(async () => {
      releaseMove();
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    expect(
      screen.getByTestId('tables-manage-section-Teras'),
      'a section added during the delete row move was clobbered by the pre-await snapshot',
    ).toBeInTheDocument();
    expect(screen.queryByTestId('tables-manage-section-Terrace')).toBeNull();
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main","Teras"]');
  });
});
