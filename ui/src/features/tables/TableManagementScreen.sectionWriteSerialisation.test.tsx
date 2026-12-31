//! Concurrent section-list writes must land in the order the operator made
//! them.
//!
//! Every section mutation persists the WHOLE `restaurant.table_sections`
//! array, computed from the live list at mutation time. The add/rename/
//! delete handlers each awaited their own `setSettingScoped` with nothing
//! serialising them against each other, so two mutations in flight at once
//! raced at the backend: whichever write LANDED last won, regardless of
//! order. Add "Patio" (slow write), then add "Teras" (fast write) and the
//! persisted list ends as the first snapshot — Teras is on screen, toasted
//! as added, and gone on reload. The same shape resurrects a deleted
//! section when a rename's earlier snapshot lands after the delete's.
//!
//! A refused write must converge too: if the first add is refused after a
//! second add already queued a snapshot containing the refused name, the
//! rollback has to re-persist the corrected list or the phantom section
//! survives in the setting even though it left the screen.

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

const { mockListSections, mockSetSetting } = vi.hoisted(() => ({
  mockListSections: vi.fn(),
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
  listTablesScoped: () => Promise.resolve([]),
  listSectionsScoped: () => mockListSections(),
  updateTableStatusScoped: (_token: string, id: string, status: string) =>
    Promise.resolve({ id, status } as Table),
  releaseTableScoped: (_token: string, id: string) =>
    Promise.resolve({ id, status: 'cleaning' } as Table),
  createTableScoped: (_token: string, table: Table) => Promise.resolve(table),
  updateTableScoped: (_token: string, table: Table) => Promise.resolve(table),
  deleteTableScoped: () => Promise.resolve(undefined),
}));

vi.mock('@/api/settings', () => ({
  getSettingScoped: () => Promise.resolve(null),
  setSettingScoped: (...args: unknown[]) => mockSetSetting(...args),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(tablesFtl));
const l10n = new ReactLocalization([bundle]);

interface DeferredWrite {
  value: string;
  resolve: () => void;
  reject: (err: Error) => void;
}

let writes: DeferredWrite[] = [];

function persistedValues(): string[] {
  return mockSetSetting.mock.calls
    .filter((c) => c[1] === 'restaurant.table_sections')
    .map((c) => c[2] as string);
}

async function addSection(name: string) {
  const input = screen.getByTestId('tables-new-section-input');
  await userEvent.clear(input);
  await userEvent.type(input, name);
  await userEvent.click(screen.getByTestId('tables-add-section-btn'));
}

describe('TableManagementScreen section write serialisation', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    mockListSections.mockReset();
    mockSetSetting.mockReset();
    mockListSections.mockResolvedValue(['Main']);
    writes = [];
    mockSetSetting.mockImplementation(
      (_token: string, _key: string, value: string) =>
        new Promise<void>((resolve, reject) => {
          writes.push({ value, resolve: () => resolve(), reject });
        }),
    );
  });

  it('does not issue a second section-list write until the first settles, so the later snapshot lands last', async () => {
    renderWithWorkspace(
      <LocalizationProvider l10n={l10n}>
        <TableManagementScreen />
      </LocalizationProvider>,
    );
    await userEvent.click(await screen.findByTestId('tables-manage-sections-btn'));

    await addSection('Patio');
    expect(persistedValues()).toEqual(['["Main","Patio"]']);

    // A different section added while the first write is still in flight
    // (the keyed add guard deliberately allows this).
    await addSection('Teras');

    expect(
      persistedValues(),
      'the second section-list write was issued while the first was still in flight; ' +
        'if it lands first, the stale first snapshot overwrites it and Teras vanishes on reload',
    ).toEqual(['["Main","Patio"]']);

    // First write settles: only now may the second be issued, carrying the
    // list that includes both sections.
    await act(async () => {
      writes[0]!.resolve();
    });
    expect(persistedValues()).toEqual(['["Main","Patio"]', '["Main","Patio","Teras"]']);

    await act(async () => {
      writes[1]!.resolve();
    });
    expect(screen.getByTestId('tables-manage-section-Teras')).toBeInTheDocument();
  });

  it('re-persists the corrected list when an earlier add is refused after a later add queued its snapshot', async () => {
    renderWithWorkspace(
      <LocalizationProvider l10n={l10n}>
        <TableManagementScreen />
      </LocalizationProvider>,
    );
    await userEvent.click(await screen.findByTestId('tables-manage-sections-btn'));

    await addSection('Patio');
    await addSection('Teras');

    // The Patio write is refused; Teras was already accepted on screen and
    // its queued snapshot still names Patio.
    await act(async () => {
      writes[0]!.reject(new Error('setting refused'));
    });
    // Let the queued Teras write (and any corrective write) be issued.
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
    // Resolve a corrective write issued after the loop above, if any.
    for (const write of writes.slice(1)) {
      await act(async () => {
        write.resolve();
      });
    }

    const values = persistedValues();
    expect(
      values[values.length - 1],
      'the last persisted section list still names the refused section',
    ).toBe('["Main","Teras"]');
    expect(screen.queryByTestId('tables-manage-section-Patio')).toBeNull();
    expect(screen.getByTestId('tables-manage-section-Teras')).toBeInTheDocument();
  });
});
