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
// ── IPC contract tests for kds.ts ─────────────────────────────
//
// Verifies every exported function calls loggedInvoke with the
// correct IPC command name and argument shape.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  listKdsOrders,
  listKdsOrdersScoped,
  getKdsQueue,
  getKdsQueueScoped,
  updateKdsStatus,
  updateKdsStatusScoped,
  createKdsOrderFromSale,
  createKdsOrderFromSaleScoped,
  publishCourseFiredScoped,
  getKdsOrder,
  getKdsOrderScoped,
  updateKdsOrderItemsScoped,
  printKdsChitScoped,
  getKdsOrderLinesScoped,
  updateKdsLineItemStatusScoped,
  registerKdsDeviceScoped,
  listKdsDevicesScoped,
  getKdsDeviceScoped,
  updateKdsDeviceStatusScoped,
  deactivateKdsDeviceScoped,
  ackKdsOrderScoped,
  resolveKdsTargetsScoped,
} from '@/api/kds';

describe('kds.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  // ── List Orders (session-scoped — ADR #7) ───────────────────

  it('listKdsOrders → list_kds_orders_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await listKdsOrders('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_kds_orders_scoped', { sessionToken: 'tok', status: null });
  });

  it('listKdsOrders with status → list_kds_orders_scoped with status', async () => {
    mockInvoke.mockResolvedValue([]);
    await listKdsOrders('tok', 'pending');
    expect(mockInvoke).toHaveBeenCalledWith('list_kds_orders_scoped', { sessionToken: 'tok', status: 'pending' });
  });

  it('listKdsOrdersScoped → list_kds_orders_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await listKdsOrdersScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_kds_orders_scoped', { sessionToken: 'tok', status: null });
  });

  it('listKdsOrdersScoped with status → list_kds_orders_scoped with status', async () => {
    mockInvoke.mockResolvedValue([]);
    await listKdsOrdersScoped('tok', 'ready');
    expect(mockInvoke).toHaveBeenCalledWith('list_kds_orders_scoped', { sessionToken: 'tok', status: 'ready' });
  });

  // ── Queue (session-scoped — ADR #7) ─────────────────────────

  it('getKdsQueue → get_kds_queue_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await getKdsQueue('tok');
    expect(mockInvoke).toHaveBeenCalledWith('get_kds_queue_scoped', { sessionToken: 'tok', kdsZone: null });
  });

  it('getKdsQueue with zone → get_kds_queue_scoped with kdsZone', async () => {
    mockInvoke.mockResolvedValue([]);
    await getKdsQueue('tok', 'front');
    expect(mockInvoke).toHaveBeenCalledWith('get_kds_queue_scoped', { sessionToken: 'tok', kdsZone: 'front' });
  });

  it('getKdsQueueScoped → get_kds_queue_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await getKdsQueueScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('get_kds_queue_scoped', { sessionToken: 'tok', kdsZone: null });
  });

  // ── Update Status (session-scoped — ADR #7) ─────────────────

  it('updateKdsStatus → update_kds_status_scoped with sessionToken + id + status', async () => {
    mockInvoke.mockResolvedValue({ id: 'o1', status: 'preparing' });
    await updateKdsStatus('tok', 'o1', 'preparing');
    expect(mockInvoke).toHaveBeenCalledWith('update_kds_status_scoped', { sessionToken: 'tok', id: 'o1', status: 'preparing' });
  });

  it('updateKdsStatusScoped → update_kds_status_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue({ id: 'o1', status: 'ready' });
    await updateKdsStatusScoped('tok', 'o1', 'ready');
    expect(mockInvoke).toHaveBeenCalledWith('update_kds_status_scoped', { sessionToken: 'tok', id: 'o1', status: 'ready' });
  });

  // ── Create from Sale (session-scoped — ADR #7) ──────────────

  it('createKdsOrderFromSale → create_kds_order_from_sale_scoped', async () => {
    mockInvoke.mockResolvedValue([]);
    await createKdsOrderFromSale('tok', 's1');
    expect(mockInvoke).toHaveBeenCalledWith('create_kds_order_from_sale_scoped', { sessionToken: 'tok', saleId: 's1' });
  });

  it('createKdsOrderFromSaleScoped → create_kds_order_from_sale_scoped', async () => {
    mockInvoke.mockResolvedValue([]);
    await createKdsOrderFromSaleScoped('tok', 's1');
    expect(mockInvoke).toHaveBeenCalledWith('create_kds_order_from_sale_scoped', { sessionToken: 'tok', saleId: 's1' });
  });

  // ── Publish fired course (session-scoped — ADR #7) ─────────────

  it('publishCourseFiredScoped → publish_course_fired_scoped with sale + course + items', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await publishCourseFiredScoped('tok', {
      saleId: 's1',
      courseId: 'main',
      displayNumber: 7,
      items: [{ sku: 'STEAK', qty: 1, name: 'Ribeye' }],
    });
    expect(mockInvoke).toHaveBeenCalledWith('publish_course_fired_scoped', {
      sessionToken: 'tok',
      args: {
        saleId: 's1',
        courseId: 'main',
        displayNumber: 7,
        items: [{ sku: 'STEAK', qty: 1, name: 'Ribeye' }],
      },
    });
  });

  // ── Get Order (session-scoped — ADR #7) ─────────────────────

  it('getKdsOrder → get_kds_order_scoped with sessionToken + id', async () => {
    mockInvoke.mockResolvedValue(null);
    await getKdsOrder('tok', 'o1');
    expect(mockInvoke).toHaveBeenCalledWith('get_kds_order_scoped', { sessionToken: 'tok', id: 'o1' });
  });

  it('getKdsOrderScoped → get_kds_order_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue(null);
    await getKdsOrderScoped('tok', 'o1');
    expect(mockInvoke).toHaveBeenCalledWith('get_kds_order_scoped', { sessionToken: 'tok', id: 'o1' });
  });

  // ── Update Items (scoped — ADR #7) ──────────────────────────

  it('updateKdsOrderItemsScoped → update_kds_order_items_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue({ id: 'o1' });
    await updateKdsOrderItemsScoped('tok', { id: 'o1', items_summary: '1x Latte', item_count: 1 });
    expect(mockInvoke).toHaveBeenCalledWith('update_kds_order_items_scoped', { sessionToken: 'tok', args: { id: 'o1', items_summary: '1x Latte', item_count: 1 } });
  });

  // ── Print / Lines / Line Status ───────────────────────────

  it('printKdsChitScoped → print_kds_chit_scoped with sessionToken + orderId', async () => {
    mockInvoke.mockResolvedValue(true);
    await printKdsChitScoped('tok', 'o1');
    expect(mockInvoke).toHaveBeenCalledWith('print_kds_chit_scoped', { sessionToken: 'tok', orderId: 'o1' });
  });

  it('getKdsOrderLinesScoped → get_kds_order_lines_scoped with sessionToken + orderId', async () => {
    mockInvoke.mockResolvedValue([]);
    await getKdsOrderLinesScoped('tok', 'o1');
    expect(mockInvoke).toHaveBeenCalledWith('get_kds_order_lines_scoped', { sessionToken: 'tok', orderId: 'o1' });
  });

  it('updateKdsLineItemStatusScoped → update_kds_line_item_status_scoped', async () => {
    mockInvoke.mockResolvedValue({ id: 'li1', item_status: 'ready' });
    await updateKdsLineItemStatusScoped('tok', 'li1', 'ready');
    expect(mockInvoke).toHaveBeenCalledWith('update_kds_line_item_status_scoped', { sessionToken: 'tok', itemId: 'li1', status: 'ready' });
  });

  // ── Error propagation ─────────────────────────────────────

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('order not found'));
    await expect(listKdsOrders('tok')).rejects.toThrow('order not found');
  });

  // Seven KDS device doors were dark. Two of them decide whether a ticket ever
  // reaches a screen: resolveKdsTargetsScoped picks the receiving devices and
  // ackKdsOrderScoped is the acknowledgement the display reports back, so a
  // wrong command name here shows up as "orders never appear", not as an error.
  // The five device doors other than register/list are DESKTOP-only, and the
  // tablet's absence of them is deliberate (see the module header).
  it('drives the tablet KDS device doors', async () => {
    const device = { device_id: 'kds-1', name: 'Grill screen', status: 'online' };
    mockInvoke.mockResolvedValue(device);
    await expect(
      registerKdsDeviceScoped('tok', {
        name: 'Grill screen',
        restaurant_pos_id: 'resto-1',
        station_ids: ['Grill'],
      } as unknown as Parameters<typeof registerKdsDeviceScoped>[1]),
    ).resolves.toBe(device);
    expect(mockInvoke).toHaveBeenLastCalledWith('register_kds_device_scoped', {
      sessionToken: 'tok',
      input: { name: 'Grill screen', restaurant_pos_id: 'resto-1', station_ids: ['Grill'] },
    });

    const devices = [device];
    mockInvoke.mockResolvedValue(devices);
    await expect(listKdsDevicesScoped('tok')).resolves.toBe(devices);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_kds_devices_scoped', {
      sessionToken: 'tok',
    });
  });

  it('drives the desktop-only KDS device doors and the ack pair', async () => {
    const device = { device_id: 'kds-1', status: 'online' };
    mockInvoke.mockResolvedValue(device);
    await expect(getKdsDeviceScoped('tok', 'kds-1')).resolves.toBe(device);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_kds_device_scoped', {
      sessionToken: 'tok',
      deviceId: 'kds-1',
    });

    mockInvoke.mockResolvedValue(null);
    // The generated union is 'connected' | 'disconnected' | 'stale' — the
    // wrapper takes it verbatim, so choosing a member the union does not have
    // fails at typecheck rather than at runtime.
    await expect(updateKdsDeviceStatusScoped('tok', 'kds-1', 'connected')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('update_kds_device_status_scoped', {
      sessionToken: 'tok',
      deviceId: 'kds-1',
      status: 'connected',
    });

    await expect(deactivateKdsDeviceScoped('tok', 'kds-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('deactivate_kds_device_scoped', {
      sessionToken: 'tok',
      deviceId: 'kds-1',
    });

    mockInvoke.mockResolvedValue(true);
    await expect(ackKdsOrderScoped('tok', 'ord-1', 'kds-1')).resolves.toBe(true);
    expect(mockInvoke).toHaveBeenLastCalledWith('ack_kds_order_scoped', {
      sessionToken: 'tok',
      orderId: 'ord-1',
      deviceId: 'kds-1',
    });

    const targets = ['kds-1', 'kds-2'];
    mockInvoke.mockResolvedValue(targets);
    await expect(resolveKdsTargetsScoped('tok', 'ord-1')).resolves.toBe(targets);
    expect(mockInvoke).toHaveBeenLastCalledWith('resolve_kds_targets_scoped', {
      sessionToken: 'tok',
      orderId: 'ord-1',
    });
  });
});
