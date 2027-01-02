//! Renaming a section onto an existing section's name must be refused.
//!
//! `handleAddSection` treats a duplicate name as "select the existing
//! section" and persists nothing, but `handleRenameSection` had no duplicate
//! check at all: renaming Terrace to Main moved Terrace's tables into Main
//! and persisted the section list as ["Main", "Main"] — two chips with the
//! same React key, double counts, and a later delete of "Main" filtering
//! both entries out at once. The merge was silent and irreversible from the
//! manage-sections dialog that offered it.
//!
//! A rename whose section-list write is REFUSED must roll back too. The
//! handler replaced the section list optimistically before awaiting the
//! settings write and its catch only toasted, so a refused write left the
//! new name on screen with nothing persisted — and the edit row vanished
//! with the old name, so the only retry on offer was renaming the phantom
//! section to itself, which closes the edit without ever persisting. The
//! The table ROWS move before the list write, so a refusal after they
//! landed (a sibling row, or the list itself) must move them back too:
//! rolling back only the list split the section across two names, and on
//! reload the old section came back empty with its tables under no chip.
//!
//! add/delete handlers already roll back (and re-persist a corrected list
//! when a later snapshot queued behind the refusal still names the
//! rolled-back section); rename was the one path that did neither.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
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

async function renderAndOpenManageSections() {
  renderWithWorkspace(
    <LocalizationProvider l10n={l10n}>
      <TableManagementScreen />
    </LocalizationProvider>,
  );
  await userEvent.click(await screen.findByTestId('tables-manage-sections-btn'));
}

async function renameSection(oldName: string, newName: string) {
  await userEvent.click(await screen.findByTestId(`tables-rename-section-${oldName}`));
  const item = screen.getByTestId(`tables-manage-section-${oldName}`);
  const input = item.querySelector('input')!;
  await userEvent.clear(input);
  await userEvent.type(input, newName);
  const save = Array.from(item.querySelectorAll('button')).find(
    (b) => b.textContent?.trim() === 'Save',
  )!;
  await userEvent.click(save);
}

describe('TableManagementScreen section rename', () => {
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

  it('refuses to rename a section onto an existing section name, before any write', async () => {
    renderWithWorkspace(
      <LocalizationProvider l10n={l10n}>
        <TableManagementScreen />
      </LocalizationProvider>,
    );

    await userEvent.click(await screen.findByTestId('tables-manage-sections-btn'));
    await userEvent.click(await screen.findByTestId('tables-rename-section-Terrace'));

    const item = screen.getByTestId('tables-manage-section-Terrace');
    const input = item.querySelector('input')!;
    await userEvent.clear(input);
    await userEvent.type(input, 'Main');

    const save = Array.from(item.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Save',
    )!;
    expect(
      (save as HTMLButtonElement).disabled,
      'Save stayed enabled for a name another section already carries',
    ).toBe(true);

    // Even clearing the attribute and dispatching cannot reach the handler:
    // React suppresses clicks on a button whose disabled PROP is set
    // (measured -- a native listener fires, the React onClick does not).
    // So this pins the operator-facing refusal; the handler's own duplicate
    // guard is the second line for a section list that changes under an
    // open edit, and is not reachable through this button to pin here.
    (save as HTMLButtonElement).disabled = false;
    fireEvent.click(save);

    // Give any (wrong) async writes a chance to land before asserting none
    // did: the rename's writes sit behind awaits, so a same-tick assertion
    // could pass before they landed.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(
      mockUpdateTable.mock.calls.length,
      'renaming onto an existing section moved its tables anyway',
    ).toBe(0);
    expect(
      mockSetSetting.mock.calls.length,
      'renaming onto an existing section persisted a duplicated section list',
    ).toBe(0);
    // The edit stays open so the operator can pick a different name.
    expect(item.querySelector('input')).not.toBeNull();
  });

  it('rolls the section name back when the rename write is refused, and the retry persists', async () => {
    mockSetSetting.mockRejectedValueOnce(new Error('setting refused'));
    await renderAndOpenManageSections();

    await renameSection('Terrace', 'Patio');

    // The refused name must not stay on screen: the old section is back,
    // with the edit still open carrying the attempted name so the operator
    // can retry the same rename the error toast invites.
    const item = await screen.findByTestId('tables-manage-section-Terrace');
    expect(
      screen.queryByTestId('tables-manage-section-Patio'),
      'a refused rename left the new section name on screen with nothing persisted',
    ).toBeNull();
    const input = item.querySelector('input');
    expect(input, 'the rename edit closed on a refused write, leaving no retry').not.toBeNull();
    expect((input as HTMLInputElement).value).toBe('Patio');

    // Retry: the same Save must now reach the settings write and persist
    // the renamed list (before the rollback it hit the duplicate-name
    // guard against the phantom optimistic entry and silently did nothing).
    const save = Array.from(item.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Save',
    )!;
    expect((save as HTMLButtonElement).disabled).toBe(false);
    await userEvent.click(save);

    expect(await screen.findByTestId('tables-manage-section-Patio')).toBeInTheDocument();
    expect(screen.queryByTestId('tables-manage-section-Terrace')).toBeNull();
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main","Patio"]');
  });

  it('re-persists the corrected list when a refused rename has a later add queued behind it', async () => {
    interface DeferredWrite {
      resolve: () => void;
      reject: (err: Error) => void;
    }
    const writes: DeferredWrite[] = [];
    mockSetSetting.mockImplementation(
      () =>
        new Promise<void>((resolve, reject) => {
          writes.push({ resolve: () => resolve(), reject });
        }),
    );
    await renderAndOpenManageSections();

    // Rename Terrace -> Patio; its section-list write stays in flight.
    await renameSection('Terrace', 'Patio');
    expect(persistedSectionLists()).toEqual(['["Main","Patio"]']);

    // A different section added while the rename write is in flight queues
    // a snapshot that still names the not-yet-persisted Patio.
    const addInput = screen.getByTestId('tables-new-section-input');
    await userEvent.type(addInput, 'Teras');
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));
    expect(persistedSectionLists()).toEqual(['["Main","Patio"]']);

    // The rename write is refused. The queued Teras snapshot lands next;
    // without a corrective write it would persist the refused Patio name
    // even though the screen rolled back to Terrace.
    await act(async () => {
      writes[0]!.reject(new Error('setting refused'));
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    for (const write of writes.slice(1)) {
      await act(async () => {
        write.resolve();
      });
    }
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    for (const write of writes.slice(1)) {
      await act(async () => {
        write.resolve();
      });
    }

    const lists = persistedSectionLists();
    expect(
      lists[lists.length - 1],
      'the last persisted section list still names the refused rename',
    ).toBe('["Main","Terrace","Teras"]');
    expect(screen.queryByTestId('tables-manage-section-Patio')).toBeNull();
    expect(screen.getByTestId('tables-manage-section-Terrace')).toBeInTheDocument();
    expect(screen.getByTestId('tables-manage-section-Teras')).toBeInTheDocument();
  });

  it('moves table rows back when the section-list write is refused after the rows moved', async () => {
    mockSetSetting.mockRejectedValueOnce(new Error('setting refused'));
    await renderAndOpenManageSections();

    await renameSection('Terrace', 'Patio');
    const item = await screen.findByTestId('tables-manage-section-Terrace');
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    // The rows were written to the new name BEFORE the refused list write.
    // Rolling back only the list leaves them in a section that does not
    // exist in the persisted list: on reload Terrace comes back empty and
    // its tables sit under no chip. The refusal must move them back.
    const moves = () =>
      mockUpdateTable.mock.calls.map(
        (c) => `${(c[0] as Table).id}:${(c[0] as Table).section}`,
      );
    expect(
      moves(),
      'a refused rename left its table rows in the refused section name',
    ).toEqual(['t-1:Patio', 't-1:Terrace']);

    // And the retry still converges: rows move again, list persists.
    const save = Array.from(item.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Save',
    )!;
    await userEvent.click(save);
    expect(await screen.findByTestId('tables-manage-section-Patio')).toBeInTheDocument();
    expect(moves()).toEqual(['t-1:Patio', 't-1:Terrace', 't-1:Patio']);
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main","Patio"]');
  });

  it('moves already-moved rows back when one row update is refused mid-rename', async () => {
    mockListTables.mockResolvedValue([
      makeTable(),
      makeTable({ id: 't-2', name: 'Table 2', sort_order: 2 }),
    ]);
    let failT2 = true;
    mockUpdateTable.mockImplementation((table: Table) => {
      if (table.id === 't-2' && table.section === 'Patio' && failT2) {
        failT2 = false;
        return Promise.reject(new Error('row refused'));
      }
      return Promise.resolve(table);
    });
    await renderAndOpenManageSections();

    await renameSection('Terrace', 'Patio');
    const item = await screen.findByTestId('tables-manage-section-Terrace');
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    // t-1 landed in Patio before t-2 was refused. Without a compensating
    // move the section is split across two names while the persisted list
    // still says Terrace, and abandoning the edit strands t-1.
    const moves = () =>
      mockUpdateTable.mock.calls.map(
        (c) => `${(c[0] as Table).id}:${(c[0] as Table).section}`,
      );
    expect(
      moves(),
      'a mid-rename row refusal left already-moved rows in the new section',
    ).toEqual(['t-1:Patio', 't-2:Patio', 't-1:Terrace']);
    expect(
      persistedSectionLists(),
      'a rename whose rows did not all move persisted the section list anyway',
    ).toEqual([]);
    const input = item.querySelector('input');
    expect(input, 'the rename edit closed on a refused row write').not.toBeNull();
    expect((input as HTMLInputElement).value).toBe('Patio');

    const save = Array.from(item.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Save',
    )!;
    await userEvent.click(save);
    expect(await screen.findByTestId('tables-manage-section-Patio')).toBeInTheDocument();
    expect(moves()).toEqual([
      't-1:Patio',
      't-2:Patio',
      't-1:Terrace',
      't-1:Patio',
      't-2:Patio',
    ]);
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main","Patio"]');
  });

  it('keeps a section added while the rename row move is in flight (snapshot-before-await clobber)', async () => {
    // The rename awaits a row write per table before it computes the
    // new section list. A snapshot taken before that await (the
    // render closure) does not name a section added inside the
    // window, and replacing the list from it dropped the new section
    // with no message -- add Teras mid-rename and it vanished.
    let releaseMove: () => void = () => {};
    mockUpdateTable.mockImplementation(
      (table: Table) =>
        new Promise<Table>((resolve) => {
          releaseMove = () => resolve(table);
        }),
    );
    await renderAndOpenManageSections();

    await renameSection('Terrace', 'Patio');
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
      'a section added during the rename row move was clobbered by the pre-await snapshot',
    ).toBeInTheDocument();
    expect(screen.getByTestId('tables-manage-section-Patio')).toBeInTheDocument();
    expect(screen.queryByTestId('tables-manage-section-Terrace')).toBeNull();
    const lists = persistedSectionLists();
    expect(lists[lists.length - 1]).toBe('["Main","Patio","Teras"]');
  });
});
