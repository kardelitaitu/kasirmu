// ── Behaviour tests for inventory.ts ───────────────────────────────
//
// Specta migration (2026-12-25): the wire shape (command names, argument
// names, DTO fields for all 24 inventory commands) is generated from
// Rust and pinned by the verify-ipc-bindings drift gate, so the hand
// shape pins that used to live here are deleted. What remains is wrapper
// behaviour: results pass through untouched, void wrappers normalize
// the generated `null` to `undefined`, and backend errors propagate.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  createInventoryLocation,
  listInventoryLocations,
  updateInventoryLocation,
  deactivateInventoryLocation,
  setWorkspaceInventoryLocations,
  startInventoryShift,
  endInventoryShift,
  createInventoryTransaction,
  listInventoryTransactionsForShift,
  setStockThreshold,
  deleteStockThreshold,
  invalidateLocationCache,
  acknowledgeStockAlert,
  getWorkspaceInventoryLocations,
  listInventoryShifts,
  listInventoryTransactions,
  getStockThresholds,
  getWorkspaceLocations,
  getLowStockAlertsAtLocation,
  getActiveStockAlerts,
  getActiveInventoryShift,
  getInventoryTransaction,
  voidPendingSale,
  finalizeSale,
} from '@/api/inventory';

describe('inventory.ts wrapper behaviour', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('returns backend results untouched', async () => {
    mockInvoke.mockResolvedValue('loc-1');
    await expect(createInventoryLocation('tok', 'Warehouse A', 'warehouse', 'Main')).resolves.toBe(
      'loc-1',
    );
    const locations = [{ id: 'loc-1', name: 'Warehouse A', type: 'warehouse' }];
    mockInvoke.mockResolvedValue(locations);
    await expect(listInventoryLocations('tok')).resolves.toEqual(locations);
  });

  it('passes through null for absent shift / transaction', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(getActiveInventoryShift('tok')).resolves.toBeNull();
    mockInvoke.mockResolvedValue(null);
    await expect(getInventoryTransaction('tok', 'txn-1')).resolves.toBeNull();
  });

  it('void wrappers resolve undefined, not the generated null', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(updateInventoryLocation('tok', 'loc-1', 'Renamed', 'warehouse', '')).resolves.toBeUndefined();
    mockInvoke.mockResolvedValue(null);
    await expect(finalizeSale('tok', 'sale-1')).resolves.toBeUndefined();
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('not found'));
    await expect(listInventoryLocations('tok')).rejects.toThrow('not found');
  });

  // Every door below had never been called by any suite: 11 of the 24
  // inventory wrappers were dark (api/inventory.ts 68% -> measured after
  // this case). Each is asserted on the door it opens AND on the shape it
  // hands back, because a void wrapper's only own logic is normalising the
  // generated `null` to `undefined` (a caller that awaited a non-undefined
  // value would compile and then misbehave).
  it('drives the remaining doors and normalises every void wrapper', async () => {
    mockInvoke.mockResolvedValue(null);

    await expect(deactivateInventoryLocation('tok', 'loc-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('deactivate_inventory_location', {
      sessionToken: 'tok',
      id: 'loc-1',
    });

    await expect(setWorkspaceInventoryLocations('tok', 'inst-1', [])).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('set_workspace_inventory_locations', {
      sessionToken: 'tok',
      instanceId: 'inst-1',
      locations: [],
    });

    const shift = { id: 'shift-1', location_id: 'loc-1', status: 'open', notes: 'morning' };
    mockInvoke.mockResolvedValue(shift);
    await expect(startInventoryShift('tok', 'loc-1', 'morning')).resolves.toBe(shift);
    expect(mockInvoke).toHaveBeenLastCalledWith('start_inventory_shift', {
      sessionToken: 'tok',
      locationId: 'loc-1',
      notes: 'morning',
    });

    mockInvoke.mockResolvedValue(null);
    await expect(endInventoryShift('tok', 'shift-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('end_inventory_shift', {
      sessionToken: 'tok',
      shiftId: 'shift-1',
    });

    mockInvoke.mockResolvedValue('txn-1');
    await expect(createInventoryTransaction('tok', 'adjustment', 'loc-1', 'cycle', [])).resolves.toBe(
      'txn-1',
    );
    expect(mockInvoke).toHaveBeenLastCalledWith('create_inventory_transaction', {
      sessionToken: 'tok',
      typeStr: 'adjustment',
      locationId: 'loc-1',
      notes: 'cycle',
      lines: [],
    });

    const txnRows = [{ id: 'txn-1' }];
    mockInvoke.mockResolvedValue(txnRows);
    await expect(
      listInventoryTransactionsForShift('tok', 'loc-1', '2026-12-27T00:00:00Z'),
    ).resolves.toBe(txnRows);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_inventory_transactions_for_shift', {
      sessionToken: 'tok',
      locationId: 'loc-1',
      since: '2026-12-27T00:00:00Z',
    });

    mockInvoke.mockResolvedValue(null);
    await expect(setStockThreshold('tok', 'sku-1', null, 5, true)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('set_stock_threshold', {
      sessionToken: 'tok',
      productId: 'sku-1',
      locationId: null,
      threshold: 5,
      enabled: true,
    });

    await expect(deleteStockThreshold('tok', 'th-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('delete_stock_threshold', {
      sessionToken: 'tok',
      id: 'th-1',
    });

    await expect(invalidateLocationCache('tok')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('invalidate_location_cache_scoped', {
      sessionToken: 'tok',
    });

    await expect(acknowledgeStockAlert('tok', 'alert-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('acknowledge_stock_alert_scoped', {
      sessionToken: 'tok',
      alertId: 'alert-1',
    });

    await expect(voidPendingSale('tok', 'sale-9')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('void_pending_sale', {
      sessionToken: 'tok',
      saleId: 'sale-9',
    });
  });

  // The read half of the same surface. Each of these is a one-line
  // pass-through, and all seven were dark: a wrapper that quietly dropped
  // its argument (or answered undefined) would leave a screen showing an
  // empty list with no error anywhere.
  it('drives the remaining read doors', async () => {
    const bindings = [{ location_id: 'loc-1', name: 'Warehouse A' }];
    mockInvoke.mockResolvedValue(bindings);
    await expect(getWorkspaceInventoryLocations('tok', 'inst-1')).resolves.toBe(bindings);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_workspace_inventory_locations', {
      sessionToken: 'tok',
      instanceId: 'inst-1',
    });

    const shifts = [{ id: 'shift-1' }];
    mockInvoke.mockResolvedValue(shifts);
    await expect(listInventoryShifts('tok')).resolves.toBe(shifts);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_inventory_shifts', { sessionToken: 'tok' });

    const txns = [{ id: 'txn-1' }];
    mockInvoke.mockResolvedValue(txns);
    await expect(listInventoryTransactions('tok')).resolves.toBe(txns);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_inventory_transactions', {
      sessionToken: 'tok',
    });

    const thresholds = [{ id: 'th-1', threshold: 5 }];
    mockInvoke.mockResolvedValue(thresholds);
    await expect(getStockThresholds('tok', null)).resolves.toBe(thresholds);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_stock_thresholds', {
      sessionToken: 'tok',
      locationId: null,
    });

    const resolved = [{ id: 'loc-1' }];
    mockInvoke.mockResolvedValue(resolved);
    await expect(getWorkspaceLocations('tok', 'inst-1', 'restaurant-pos')).resolves.toBe(resolved);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_workspace_locations_scoped', {
      sessionToken: 'tok',
      instanceId: 'inst-1',
      typeKey: 'restaurant-pos',
    });

    const lowStock = [{ sku: 'SKU-1', qty: 1 }];
    mockInvoke.mockResolvedValue(lowStock);
    await expect(getLowStockAlertsAtLocation('tok', 'loc-1', 3)).resolves.toBe(lowStock);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_low_stock_alerts_at_location_scoped', {
      sessionToken: 'tok',
      locationId: 'loc-1',
      defaultThreshold: 3,
    });

    const alerts = [{ id: 'alert-1', status: 'active' }];
    mockInvoke.mockResolvedValue(alerts);
    await expect(getActiveStockAlerts('tok', 'loc-1')).resolves.toBe(alerts);
    expect(mockInvoke).toHaveBeenLastCalledWith('active_stock_alerts_scoped', {
      sessionToken: 'tok',
      locationId: 'loc-1',
    });
  });
});
