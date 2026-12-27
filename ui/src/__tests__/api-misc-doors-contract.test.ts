/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals, so it runs under the
 * node environment like the other api-* contract suites.
 *
 * Covers the five API modules that had no per-module contract file and whose
 * doors no other suite had ever called: qris-listener, receipt-format,
 * payment-gateways, lanPeers and qris-auto. Each case pins the command name
 * AND the wire object the generated binding builds, because a wrapper's only
 * own logic is that argument mapping (the generated layer does the invoke).
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  getQrisListenerStatusScoped,
  openQrisListenerSettingsScoped,
  simulateQrisNotificationScoped,
} from '@/api/qris-listener';
import {
  getReceiptFormatScoped,
  setReceiptLayoutScoped,
  setReceiptContentScoped,
} from '@/api/receipt-format';
import {
  getPaymentGatewayConfigScoped,
  listPaymentGatewaysScoped,
  setPaymentGatewayConfigScoped,
  deletePaymentGatewayScoped,
} from '@/api/payment-gateways';
import {
  listPendingLanPeersScoped,
  approveLanPeerScoped,
  rejectLanPeerScoped,
} from '@/api/lanPeers';
import { qrisAutoChargeScoped, qrisAutoStatusScoped } from '@/api/qris-auto';

describe('api — the doors that had no contract suite', () => {
  const TOKEN = 'tok_misc';

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('openQrisListenerSettingsScoped opens the Android settings screen', async () => {
    mockInvoke.mockResolvedValue(null);
    await openQrisListenerSettingsScoped(TOKEN);
    expect(mockInvoke).toHaveBeenCalledWith('open_qris_listener_settings_scoped', { sessionToken: TOKEN });
  });

  it('simulateQrisNotificationScoped forwards the simulated alert and can answer null', async () => {
    mockInvoke.mockResolvedValue(null);
    const args = { packageName: 'com.bca', text: 'QRIS Masuk: Rp 50.000 dari BUDI' };
    const result = await simulateQrisNotificationScoped(TOKEN, args);
    expect(mockInvoke).toHaveBeenCalledWith('simulate_qris_notification_scoped', { sessionToken: TOKEN, args });
    // null is the honest 'the parser found no payment' answer, not a throw.
    expect(result).toBeNull();
  });

  it('getReceiptFormatScoped scopes by terminal and workspace', async () => {
    mockInvoke.mockResolvedValue({ layout: {}, content: {} });
    await getReceiptFormatScoped(TOKEN, 'term-1', 'ws-1');
    expect(mockInvoke).toHaveBeenCalledWith('get_receipt_format_scoped', {
      terminalId: 'term-1',
      workspaceId: 'ws-1',
      sessionToken: TOKEN,
    });
  });

  it('getReceiptFormatScoped sends explicit nulls for an unscoped read', async () => {
    mockInvoke.mockResolvedValue({ layout: {}, content: {} });
    await getReceiptFormatScoped(TOKEN, null, null);
    // Both scopes must cross as null, not be dropped: the backend resolves
    // the store's default terminal/workspace only when they are absent.
    expect(mockInvoke).toHaveBeenCalledWith('get_receipt_format_scoped', {
      terminalId: null,
      workspaceId: null,
      sessionToken: TOKEN,
    });
  });

  it('setReceiptLayoutScoped writes the whole layout record', async () => {
    mockInvoke.mockResolvedValue({ layout: {}, content: {} });
    const layout = { paperWidthMm: 58, marginTopMm: 4 };
    await setReceiptLayoutScoped(TOKEN, 'ws-1', layout);
    expect(mockInvoke).toHaveBeenCalledWith('set_receipt_layout_scoped', {
      layout,
      workspaceId: 'ws-1',
      sessionToken: TOKEN,
    });
  });

  it('setReceiptContentScoped writes the statutory half', async () => {
    mockInvoke.mockResolvedValue({ layout: {}, content: {} });
    const content = { taxIdLabel: 'NPWP', requiredFields: ['taxId'] };
    await setReceiptContentScoped(TOKEN, content as Parameters<typeof setReceiptContentScoped>[1]);
    expect(mockInvoke).toHaveBeenCalledWith('set_receipt_content_scoped', { content, sessionToken: TOKEN });
  });

  it('listPaymentGatewaysScoped lists the store gateways', async () => {
    mockInvoke.mockResolvedValue([]);
    await listPaymentGatewaysScoped(TOKEN);
    expect(mockInvoke).toHaveBeenCalledWith('list_payment_gateways_scoped', { sessionToken: TOKEN });
  });

  it('setPaymentGatewayConfigScoped sends the args object, not positional fields', async () => {
    const args = { gateway_name: 'midtrans', is_active: true, config_json: '{}' };
    mockInvoke.mockResolvedValue({ gatewayName: 'midtrans' });
    await setPaymentGatewayConfigScoped(TOKEN, args as Parameters<typeof setPaymentGatewayConfigScoped>[1]);
    expect(mockInvoke).toHaveBeenCalledWith('set_payment_gateway_config_scoped', { args, sessionToken: TOKEN });
  });

  it('deletePaymentGatewayScoped answers the boolean the backend computed', async () => {
    mockInvoke.mockResolvedValue(false);
    const removed = await deletePaymentGatewayScoped(TOKEN, 'stripe');
    expect(mockInvoke).toHaveBeenCalledWith('delete_payment_gateway_scoped', {
      gatewayName: 'stripe',
      sessionToken: TOKEN,
    });
    expect(removed).toBe(false);
  });

  it('approveLanPeerScoped pins a pending key', async () => {
    mockInvoke.mockResolvedValue([]);
    await approveLanPeerScoped(TOKEN, 'key-1');
    expect(mockInvoke).toHaveBeenCalledWith('approve_lan_peer_scoped', {
      sessionToken: TOKEN,
      args: { key: 'key-1' },
    });
  });

  it('rejectLanPeerScoped drops a pending key', async () => {
    mockInvoke.mockResolvedValue([]);
    await rejectLanPeerScoped(TOKEN, 'key-2');
    expect(mockInvoke).toHaveBeenCalledWith('reject_lan_peer_scoped', {
      sessionToken: TOKEN,
      args: { key: 'key-2' },
    });
  });

  it('qrisAutoStatusScoped wraps the order id in an args object', async () => {
    mockInvoke.mockResolvedValue({ orderId: 'order-1', status: 'settled', settled: true });
    const result = await qrisAutoStatusScoped(TOKEN, 'order-1');
    expect(mockInvoke).toHaveBeenCalledWith('qris_auto_status_scoped', {
      sessionToken: TOKEN,
      args: { orderId: 'order-1' },
    });
    expect(result.settled).toBe(true);
  });

  it('listPendingLanPeersScoped lists the pending peer keys', async () => {
    mockInvoke.mockResolvedValue([{ key: 'key-3' }]);
    const peers = await listPendingLanPeersScoped(TOKEN);
    expect(mockInvoke).toHaveBeenCalledWith('list_pending_lan_peers_scoped', { sessionToken: TOKEN });
    expect(peers).toHaveLength(1);
  });

  it('getPaymentGatewayConfigScoped scopes by gateway name and can answer null', async () => {
    mockInvoke.mockResolvedValue(null);
    const config = await getPaymentGatewayConfigScoped(TOKEN, 'midtrans');
    expect(mockInvoke).toHaveBeenCalledWith('get_payment_gateway_config_scoped', {
      gatewayName: 'midtrans',
      sessionToken: TOKEN,
    });
    expect(config).toBeNull();
  });

  it('getQrisListenerStatusScoped reads the listener status', async () => {
    mockInvoke.mockResolvedValue({ enabled: true, running: false });
    await getQrisListenerStatusScoped(TOKEN);
    expect(mockInvoke).toHaveBeenCalledWith('get_qris_listener_status_scoped', { sessionToken: TOKEN });
  });

  it('qrisAutoChargeScoped issues a dynamic charge and reports qr_issued, not paid', async () => {
    const args = { saleId: 'sale-9', amountMinor: 50000 };
    mockInvoke.mockResolvedValue({ orderId: 'sale-9', status: 'qr_issued', qrString: 'QR' });
    const result = await qrisAutoChargeScoped(TOKEN, args);
    expect(mockInvoke).toHaveBeenCalledWith('qris_auto_charge_scoped', { sessionToken: TOKEN, args });
    // PAY-6: the charge resolves when the QR EXISTS; nobody has paid yet.
    expect(result.status).toBe('qr_issued');
  });
});
