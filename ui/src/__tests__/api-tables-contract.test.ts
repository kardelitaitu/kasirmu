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
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  listTables,
  listTablesScoped,
  getTable,
  getTableScoped,
  createTable,
  createTableScoped,
  updateTable,
  updateTableScoped,
  deleteTable,
  deleteTableScoped,
  claimTableLeaseScoped,
  releaseTableLeaseScoped,
  updateTableStatus,
  updateTableStatusScoped,
  assignTableOrder,
  assignTableOrderScoped,
  releaseTable,
  releaseTableScoped,
  listSections,
  listSectionsScoped,
} from '@/api/tables';

describe('tables.ts API contract', () => {
  const TOKEN = 'tok_tables';

  beforeEach(() => {
    vi.clearAllMocks();
  });

  const table = {
    id: 't1', name: 'Table 1', capacity: 4, pos_x: 100, pos_y: 200,
    shape: 'rect', width: 80, height: 60, status: 'available',
    active_sale_id: null, section: 'main', active: true, sort_order: 1,
  };

  it('listTables calls correct command (session-scoped)', async () => {
    mockInvoke.mockResolvedValue([]);
    await listTables(TOKEN);
    expect(mockInvoke).toHaveBeenCalledWith('list_tables_scoped', { sessionToken: TOKEN, section: null });
  });

  it('listTablesScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listTablesScoped(TOKEN);
    expect(mockInvoke).toHaveBeenCalledWith('list_tables_scoped', { sessionToken: TOKEN, section: null });
  });

  it('createTable calls correct command (session-scoped)', async () => {
    mockInvoke.mockResolvedValue(table);
    const result = await createTable(TOKEN, table);
    expect(mockInvoke).toHaveBeenCalledWith('create_table_scoped', { sessionToken: TOKEN, table });
    expect(result.id).toBe('t1');
  });

  it('createTableScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(table);
    await createTableScoped(TOKEN, table);
    expect(mockInvoke).toHaveBeenCalledWith('create_table_scoped', { sessionToken: TOKEN, table });
  });

  it('updateTable calls correct command (session-scoped)', async () => {
    mockInvoke.mockResolvedValue(table);
    await updateTable(TOKEN, table);
    expect(mockInvoke).toHaveBeenCalledWith('update_table_scoped', { sessionToken: TOKEN, table });
  });

  it('deleteTable calls correct command (session-scoped)', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await deleteTable(TOKEN, 't1');
    expect(mockInvoke).toHaveBeenCalledWith('delete_table_scoped', { sessionToken: TOKEN, id: 't1' });
  });

  it('updateTableStatus calls correct command (session-scoped)', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await updateTableStatus(TOKEN, 't1', 'occupied');
    expect(mockInvoke).toHaveBeenCalledWith('update_table_status_scoped', { sessionToken: TOKEN, id: 't1', status: 'occupied' });
  });

  it('updateTableStatusScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await updateTableStatusScoped(TOKEN, 't1', 'cleaning');
    expect(mockInvoke).toHaveBeenCalledWith('update_table_status_scoped', { sessionToken: TOKEN, id: 't1', status: 'cleaning' });
  });

  it('propagates errors', async () => {
    mockInvoke.mockRejectedValue(new Error('table in use'));
    await expect(updateTableStatus(TOKEN, 't1', 'occupied')).rejects.toThrow('table in use');
  });

  // api/tables.ts carried 13 dark statements: nine doors no suite had ever
  // opened (get/update scoped, the delete twin, the two ADR #7 tab-lease
  // wrappers, assign/release, listSections). The lease pair matters beyond
  // coverage: both are void wrappers and both take a NULLABLE table number,
  // so a refactor that dropped the null would typecheck and then pin every
  // lease to a real table.
  it('reads one table through both doors and passes an absent row through', async () => {
    mockInvoke.mockResolvedValue(table);
    await expect(getTable(TOKEN, 't1')).resolves.toEqual(table);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_table_scoped', { sessionToken: TOKEN, id: 't1' });
    await expect(getTableScoped(TOKEN, 't1')).resolves.toEqual(table);
    mockInvoke.mockResolvedValue(null);
    await expect(getTable(TOKEN, 'missing')).resolves.toBeNull();
  });

  it('updates through the scoped door', async () => {
    mockInvoke.mockResolvedValue(table);
    await expect(updateTableScoped(TOKEN, table)).resolves.toEqual(table);
    expect(mockInvoke).toHaveBeenLastCalledWith('update_table_scoped', {
      sessionToken: TOKEN,
      table,
    });
  });

  it('normalises the tab-lease and delete wrappers to undefined', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(claimTableLeaseScoped(TOKEN, 'tab-1', 'T1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('claim_table_lease_scoped', {
      sessionToken: TOKEN,
      tabId: 'tab-1',
      tableNumber: 'T1',
    });
    await expect(claimTableLeaseScoped(TOKEN, 'tab-1', null)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('claim_table_lease_scoped', {
      sessionToken: TOKEN,
      tabId: 'tab-1',
      tableNumber: null,
    });
    await expect(releaseTableLeaseScoped(TOKEN, 'tab-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('release_table_lease_scoped', {
      sessionToken: TOKEN,
      tabId: 'tab-1',
    });
    await expect(deleteTableScoped(TOKEN, 't1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('delete_table_scoped', {
      sessionToken: TOKEN,
      id: 't1',
    });
  });

  it('assigns and releases a table order through both doors', async () => {
    mockInvoke.mockResolvedValue(table);
    await expect(assignTableOrder(TOKEN, 't1', 'sale-1')).resolves.toEqual(table);
    expect(mockInvoke).toHaveBeenLastCalledWith('assign_table_order_scoped', {
      sessionToken: TOKEN,
      tableId: 't1',
      saleId: 'sale-1',
    });
    mockInvoke.mockResolvedValue(table);
    await expect(releaseTable(TOKEN, 't1')).resolves.toEqual(table);
    expect(mockInvoke).toHaveBeenLastCalledWith('release_table_scoped', {
      sessionToken: TOKEN,
      tableId: 't1',
    });
    mockInvoke.mockResolvedValue(table);
    await expect(releaseTableScoped(TOKEN, 't1')).resolves.toEqual(table);
  });

  it('lists the floor-plan sections', async () => {
    mockInvoke.mockResolvedValue(['main', 'Patio']);
    await expect(listSections(TOKEN)).resolves.toEqual(['main', 'Patio']);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_sections_scoped', { sessionToken: TOKEN });
  });

  it('drives the scoped twins of the assign and sections doors', async () => {
    mockInvoke.mockResolvedValue(table);
    await expect(assignTableOrderScoped(TOKEN, 't1', 'sale-1')).resolves.toEqual(table);
    expect(mockInvoke).toHaveBeenLastCalledWith('assign_table_order_scoped', {
      sessionToken: TOKEN,
      tableId: 't1',
      saleId: 'sale-1',
    });
    mockInvoke.mockResolvedValue(['main']);
    await expect(listSectionsScoped(TOKEN)).resolves.toEqual(['main']);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_sections_scoped', { sessionToken: TOKEN });
  });
});
