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
  getActiveInventoryShift,
  getInventoryTransaction,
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
});
