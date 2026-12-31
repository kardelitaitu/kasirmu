//! A superseded sections load must not resurrect the previous session's
//! sections after a session/store switch.
//!
//! `loadTables` is sequence-guarded (TBL-02), but `loadSections` was not:
//! it runs on every session-token change, so a switch starts a second load
//! while the first is still in flight, and whichever answered LAST won. A
//! slower first load therefore replaced the new session's section chips
//! with the previous store's — and the damage is not just cosmetic, because
//! `handleAddSection` computes the persisted
//! `restaurant.table_sections` array from the sections in state: adding a
//! section after the stale answer landed would write the OLD store's
//! section list into the NEW store's setting under the new token. Same
//! stale-read class the shifts/terminals screens guard with a sequence ref.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import TableManagementScreen from './TableManagementScreen';
import tablesFtl from '@/locales/tables.ftl?raw';
import type { Table } from '@/api/tables';
import type * as SalesApi from '@/api/sales';
import { resetMemoryLeasesForTest } from '@/features/sales/hooks/useTabLeases';

const { mockListSections, workspaceState } = vi.hoisted(() => ({
  mockListSections: vi.fn(),
  workspaceState: { token: 'tok-1' },
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: workspaceState.token }),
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
  listSectionsScoped: (token: string) => mockListSections(token),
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
  setSettingScoped: () => Promise.resolve(undefined),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(tablesFtl));
const l10n = new ReactLocalization([bundle]);

const screenElement = () => (
  <LocalizationProvider l10n={l10n}>
    <TableManagementScreen />
  </LocalizationProvider>
);

describe('TableManagementScreen stale sections load', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    workspaceState.token = 'tok-1';
    mockListSections.mockReset();
  });

  it('ignores a superseded sections load that answers after a session switch', async () => {
    let resolveFirst: ((v: string[]) => void) | undefined;
    mockListSections.mockImplementation((token: string) =>
      token === 'tok-2'
        ? Promise.resolve(['Main', 'NewStoreSection'])
        : new Promise<string[]>((resolve) => {
            resolveFirst = resolve;
          }),
    );

    const result = render(screenElement());
    await waitFor(() => expect(mockListSections).toHaveBeenCalledWith('tok-1'));

    // Store/cashier switch: a second sections load starts for tok-2 and
    // lands first, so its chips are what the operator sees.
    workspaceState.token = 'tok-2';
    result.rerender(screenElement());
    expect(
      await screen.findByText('NewStoreSection'),
    ).toBeInTheDocument();
    expect(mockListSections).toHaveBeenCalledWith('tok-2');

    // The superseded tok-1 load finally answers with the old store's list.
    await act(async () => {
      resolveFirst?.(['Main', 'OldStoreSection']);
    });

    expect(
      screen.getByText('NewStoreSection'),
      'the stale sections load replaced the new session section chips',
    ).toBeInTheDocument();
    expect(screen.queryByText('OldStoreSection')).toBeNull();
  });
});
