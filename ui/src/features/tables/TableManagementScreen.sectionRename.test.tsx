//! Renaming a section onto an existing section's name must be refused.
//!
//! `handleAddSection` treats a duplicate name as "select the existing
//! section" and persists nothing, but `handleRenameSection` had no duplicate
//! check at all: renaming Terrace to Main moved Terrace's tables into Main
//! and persisted the section list as ["Main", "Main"] — two chips with the
//! same React key, double counts, and a later delete of "Main" filtering
//! both entries out at once. The merge was silent and irreversible from the
//! manage-sections dialog that offered it.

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
});
