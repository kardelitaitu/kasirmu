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
// ── IPC contract tests for localApi.ts ──────────────────────────
//
// Verifies every exported function calls loggedInvoke with the
// correct IPC command name and argument shape, and that the value
// resolved by the backend is passed through untouched.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  getLocalApiStatusScoped,
  setLocalApiEnabledScoped,
  setLocalApiPortScoped,
  setLocalApiStoreScoped,
  rotateLocalApiSecretScoped,
  mintLocalApiTokenScoped,
  createLocalApiKeyScoped,
  listLocalApiKeysScoped,
  revokeLocalApiKeyScoped,
  revokeAllLocalApiKeysScoped,
  createLocalApiWebhookScoped,
  listLocalApiWebhooksScoped,
  updateLocalApiWebhookScoped,
  setLocalApiWebhookActiveScoped,
  rotateLocalApiWebhookSecretScoped,
  deleteLocalApiWebhookScoped,
  pingLocalApiWebhookScoped,
  listLocalApiWebhookDeliveriesScoped,
  requeueLocalApiWebhookDeliveryScoped,
  getLocalApiLanStatusScoped,
  updateLocalApiLanConfigScoped,
  rotateLocalApiLanIdentityScoped,
  exportLocalApiLanCertScoped,
  type LocalApiStatusDto,
  type LocalApiTokenDto,
} from '@/api/localApi';

const STATUS: LocalApiStatusDto = {
  enabled: true,
  running: true,
  port: 3099,
  baseUrl: 'http://127.0.0.1:3099/api/v1',
  storeId: 'store-1',
};

const TOKEN_DTO: LocalApiTokenDto = {
  token: 'jwt-like-token',
  expires_at: '2027-01-01T00:00:00Z',
  token_id: 'tok-1',
};

describe('localApi.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('getLocalApiStatusScoped → local_api_status_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue(STATUS);
    const result = await getLocalApiStatusScoped('tok_api');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_status_scoped', { sessionToken: 'tok_api' });
    expect(result).toEqual(STATUS);
  });

  it('setLocalApiEnabledScoped(true) → local_api_set_enabled_scoped with top-level enabled', async () => {
    mockInvoke.mockResolvedValue(STATUS);
    const result = await setLocalApiEnabledScoped('tok_api', true);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_set_enabled_scoped', {
      sessionToken: 'tok_api',
      enabled: true,
    });
    expect(result).toEqual(STATUS);
  });

  it('setLocalApiEnabledScoped(false) sends the boolean, never a string', async () => {
    mockInvoke.mockResolvedValue({ ...STATUS, enabled: false, running: false });
    await setLocalApiEnabledScoped('tok_api', false);
    const call = mockInvoke.mock.calls[0];
    expect(call?.[1]).toEqual({ sessionToken: 'tok_api', enabled: false });
  });

  it('setLocalApiPortScoped → local_api_set_port_scoped with top-level port', async () => {
    mockInvoke.mockResolvedValue({ ...STATUS, port: 4000 });
    const result = await setLocalApiPortScoped('tok_api', 4000);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_set_port_scoped', {
      sessionToken: 'tok_api',
      port: 4000,
    });
    expect(result.port).toBe(4000);
  });

  it('setLocalApiStoreScoped → local_api_set_store_scoped with top-level storeId', async () => {
    mockInvoke.mockResolvedValue({ ...STATUS, storeId: 'store-2' });
    const result = await setLocalApiStoreScoped('tok_api', 'store-2');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_set_store_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-2',
    });
    expect(result.storeId).toBe('store-2');
  });

  it('setLocalApiStoreScoped sends the empty string that means "primary store"', async () => {
    mockInvoke.mockResolvedValue({ ...STATUS, storeId: 'default' });
    await setLocalApiStoreScoped('tok_api', '');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_set_store_scoped', {
      sessionToken: 'tok_api',
      storeId: '',
    });
  });

  it('rotateLocalApiSecretScoped → local_api_rotate_secret_scoped with sessionToken only', async () => {
    const rotated = { status: STATUS, revokedApiKeys: 3 };
    mockInvoke.mockResolvedValue(rotated);
    const result = await rotateLocalApiSecretScoped('tok_api');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_rotate_secret_scoped', {
      sessionToken: 'tok_api',
    });
    expect(result).toEqual(rotated);
    expect(result.revokedApiKeys).toBe(3);
  });

  it('mintLocalApiTokenScoped with expiryHours → local_api_mint_token_scoped with null scope fields', async () => {
    mockInvoke.mockResolvedValue(TOKEN_DTO);
    const result = await mintLocalApiTokenScoped('tok_api', 'reporting cron', { expiryHours: 720 });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_mint_token_scoped', {
      sessionToken: 'tok_api',
      label: 'reporting cron',
      expiryHours: 720,
      preset: null,
      fullAccess: null,
    });
    expect(result).toEqual(TOKEN_DTO);
  });

  it('mintLocalApiTokenScoped without expiryHours sends null (generated door)', async () => {
    mockInvoke.mockResolvedValue(TOKEN_DTO);
    await mintLocalApiTokenScoped('tok_api', 'backup script');
    const call = mockInvoke.mock.calls[0];
    expect(call?.[1]).toEqual({
      sessionToken: 'tok_api',
      label: 'backup script',
      expiryHours: null,
      preset: null,
      fullAccess: null,
    });
  });

  it('mintLocalApiTokenScoped keeps expiryHours 0 (an explicit value, not "absent")', async () => {
    mockInvoke.mockResolvedValue(TOKEN_DTO);
    await mintLocalApiTokenScoped('tok_api', 'session only', { expiryHours: 0 });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_mint_token_scoped', {
      sessionToken: 'tok_api',
      label: 'session only',
      expiryHours: 0,
      preset: null,
      fullAccess: null,
    });
  });

  it('mintLocalApiTokenScoped with preset → preset passes, fullAccess null', async () => {
    mockInvoke.mockResolvedValue(TOKEN_DTO);
    await mintLocalApiTokenScoped('tok_api', 'accounting sync', { preset: 'accounting' });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_mint_token_scoped', {
      sessionToken: 'tok_api',
      label: 'accounting sync',
      expiryHours: null,
      preset: 'accounting',
      fullAccess: null,
    });
  });

  it('mintLocalApiTokenScoped with fullAccess → explicit legacy opt-in passes', async () => {
    mockInvoke.mockResolvedValue(TOKEN_DTO);
    await mintLocalApiTokenScoped('tok_api', 'legacy script', { fullAccess: true, expiryHours: 12 });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_mint_token_scoped', {
      sessionToken: 'tok_api',
      label: 'legacy script',
      expiryHours: 12,
      preset: null,
      fullAccess: true,
    });
  });

  it('passes the snake_case token dto through unchanged', async () => {
    mockInvoke.mockResolvedValue(TOKEN_DTO);
    const result = await mintLocalApiTokenScoped('tok_api', 'l', { expiryHours: 1 });
    expect(result).toHaveProperty('expires_at');
    expect(result).toHaveProperty('token_id');
    expect(result).not.toHaveProperty('expiresAt');
  });

  it('createLocalApiKeyScoped with preset → local_api_create_key_scoped, null permissions', async () => {
    const created = { key: { id: 'k1' }, plaintext: 'kasir_x' };
    mockInvoke.mockResolvedValue(created);
    const result = await createLocalApiKeyScoped('tok_api', {
      name: 'accounting',
      storeId: 'store-1',
      preset: 'dashboard',
    });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_create_key_scoped', {
      sessionToken: 'tok_api',
      name: 'accounting',
      storeId: 'store-1',
      preset: 'dashboard',
      permissions: null,
      neverExpires: false,
      expiresInDays: null,
    });
    expect(result).toEqual(created);
  });

  it('createLocalApiKeyScoped explicit permissions + neverExpires pass through', async () => {
    mockInvoke.mockResolvedValue({ key: { id: 'k2' }, plaintext: 'kasir_y' });
    await createLocalApiKeyScoped('tok_api', {
      name: 'sync',
      storeId: 'store-1',
      permissions: ['sales:view'],
      neverExpires: true,
    });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_create_key_scoped', {
      sessionToken: 'tok_api',
      name: 'sync',
      storeId: 'store-1',
      preset: null,
      permissions: ['sales:view'],
      neverExpires: true,
      expiresInDays: null,
    });
  });

  it('createLocalApiKeyScoped with expiresInDays 90 → wire shape carries it', async () => {
    mockInvoke.mockResolvedValue({ key: { id: 'k3' }, plaintext: 'kasir_z' });
    await createLocalApiKeyScoped('tok_api', {
      name: 'quarterly',
      storeId: 'store-1',
      preset: 'accounting',
      expiresInDays: 90,
    });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_create_key_scoped', {
      sessionToken: 'tok_api',
      name: 'quarterly',
      storeId: 'store-1',
      preset: 'accounting',
      permissions: null,
      neverExpires: false,
      expiresInDays: 90,
    });
  });

  it('list/revoke/revoke-all key wrappers map to their commands', async () => {
    mockInvoke.mockResolvedValue([]);
    await listLocalApiKeysScoped('tok_api', 'store-1');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_list_keys_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-1',
    });
    mockInvoke.mockResolvedValue(true);
    await expect(revokeLocalApiKeyScoped('tok_api', 'k1')).resolves.toBe(true);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_revoke_key_scoped', {
      sessionToken: 'tok_api',
      keyId: 'k1',
    });
    mockInvoke.mockResolvedValue(2);
    await expect(revokeAllLocalApiKeysScoped('tok_api', 'store-1')).resolves.toBe(2);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_revoke_all_keys_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-1',
    });
  });

  it('webhook wrappers map to their commands with exact wire shapes', async () => {
    const created = { endpoint: { id: 'wh-1', host: 'example.com' }, secret: 'whsec_x' };
    mockInvoke.mockResolvedValue(created);
    const result = await createLocalApiWebhookScoped('tok_api', {
      storeId: 'store-1',
      name: 'accounting',
      url: 'https://example.com/hooks',
      eventTypes: ['sale.completed'],
    });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_create_webhook_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-1',
      name: 'accounting',
      url: 'https://example.com/hooks',
      destinationClass: 'public_https',
      eventTypes: ['sale.completed'],
    });
    expect(result).toEqual(created);

    mockInvoke.mockResolvedValue([]);
    await listLocalApiWebhooksScoped('tok_api', 'store-1');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_list_webhooks_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-1',
    });

    mockInvoke.mockResolvedValue({ id: 'wh-1' });
    await updateLocalApiWebhookScoped('tok_api', 'wh-1', {
      name: 'renamed',
      url: 'http://localhost:8080/hook',
      destinationClass: 'private',
      eventTypes: ['ping'],
    });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_update_webhook_scoped', {
      sessionToken: 'tok_api',
      endpointId: 'wh-1',
      name: 'renamed',
      url: 'http://localhost:8080/hook',
      destinationClass: 'private',
      eventTypes: ['ping'],
    });

    await setLocalApiWebhookActiveScoped('tok_api', 'wh-1', false, 'pause');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_set_webhook_active_scoped', {
      sessionToken: 'tok_api',
      endpointId: 'wh-1',
      active: false,
      pauseReason: 'pause',
    });
    await setLocalApiWebhookActiveScoped('tok_api', 'wh-1', true);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_set_webhook_active_scoped', {
      sessionToken: 'tok_api',
      endpointId: 'wh-1',
      active: true,
      pauseReason: null,
    });

    mockInvoke.mockResolvedValue(created);
    await rotateLocalApiWebhookSecretScoped('tok_api', 'wh-1');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_rotate_webhook_secret_scoped', {
      sessionToken: 'tok_api',
      endpointId: 'wh-1',
    });

    mockInvoke.mockResolvedValue(true);
    await expect(deleteLocalApiWebhookScoped('tok_api', 'wh-1')).resolves.toBe(true);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_delete_webhook_scoped', {
      sessionToken: 'tok_api',
      endpointId: 'wh-1',
    });

    const ping = { endpointId: 'wh-1', validated: true, delivered: true, reason: 'delivered' };
    mockInvoke.mockResolvedValue(ping);
    await expect(pingLocalApiWebhookScoped('tok_api', 'wh-1')).resolves.toEqual(ping);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_ping_webhook_scoped', {
      sessionToken: 'tok_api',
      endpointId: 'wh-1',
    });
  });

  it('webhook delivery wrappers map to their commands with exact wire shapes', async () => {
    const delivery = {
      id: 'del-1', endpointId: 'wh-1', eventId: 'evt-1', eventType: 'sale.completed',
      entityId: 'sale-1', status: 'dead_letter', attempts: 9, nextAttemptAt: null,
      lastError: 'http_500', createdAt: '2026-12-20T10:00:00Z', updatedAt: '2026-12-27T10:00:00Z',
    };
    mockInvoke.mockResolvedValue([delivery]);
    await expect(
      listLocalApiWebhookDeliveriesScoped('tok_api', 'store-1', null, 50),
    ).resolves.toEqual([delivery]);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_list_webhook_deliveries_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-1',
      endpointId: null,
      limit: 50,
    });

    await listLocalApiWebhookDeliveriesScoped('tok_api', 'store-1', 'wh-1');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_list_webhook_deliveries_scoped', {
      sessionToken: 'tok_api',
      storeId: 'store-1',
      endpointId: 'wh-1',
      limit: null,
    });

    const requeued = { ...delivery, status: 'pending', attempts: 0 };
    mockInvoke.mockResolvedValue(requeued);
    await expect(requeueLocalApiWebhookDeliveryScoped('tok_api', 'del-1')).resolves.toEqual(requeued);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_requeue_webhook_delivery_scoped', {
      sessionToken: 'tok_api',
      deliveryId: 'del-1',
    });
  });

  it('LAN wrappers → local_api_lan_*_scoped with exact shapes (ADR-88)', async () => {
    const lanStatus = {
      enabled: true,
      running: true,
      discoveryEnabled: true,
      discoveryRunning: true,
      discoveryError: null,
      bind: '192.168.1.50',
      port: 3100,
      suggestedBind: '192.168.1.50',
      baseUrl: 'https://192.168.1.50:3100/api/v1',
      storeId: 'store-1',
      fingerprint: 'AA:BB',
      fingerprintSha256: 'aabb',
      certExpiresAt: '2031-01-01T00:00:00Z',
      certExpiryState: 'ok',
      identityError: null,
      lastError: null,
      tier: 'pro',
      tierAccess: 'read_write',
      tierRefusal: null,
    };
    mockInvoke.mockResolvedValue(lanStatus);
    await expect(getLocalApiLanStatusScoped('tok_api')).resolves.toEqual(lanStatus);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_lan_status_scoped', {
      sessionToken: 'tok_api',
    });

    await updateLocalApiLanConfigScoped('tok_api', {
      enabled: true,
      bind: '192.168.1.50',
      port: 3100,
      discoveryEnabled: true,
    });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_lan_update_config_scoped', {
      sessionToken: 'tok_api',
      enabled: true,
      bind: '192.168.1.50',
      port: 3100,
      discoveryEnabled: true,
    });

    await updateLocalApiLanConfigScoped('tok_api', { enabled: false, port: 3100 });
    expect(mockInvoke).toHaveBeenCalledWith('local_api_lan_update_config_scoped', {
      sessionToken: 'tok_api',
      enabled: false,
      bind: null,
      port: 3100,
      // Omitted discoveryEnabled keeps the persisted toggle (null).
      discoveryEnabled: null,
    });

    await rotateLocalApiLanIdentityScoped('tok_api');
    expect(mockInvoke).toHaveBeenCalledWith('local_api_lan_rotate_identity_scoped', {
      sessionToken: 'tok_api',
    });

    const cert = {
      certPem: '-----BEGIN CERTIFICATE-----\nX\n-----END CERTIFICATE-----\n',
      fingerprint: 'AA:BB',
      fingerprintSha256: 'aabb',
      certExpiresAt: '2031-01-01T00:00:00Z',
    };
    mockInvoke.mockResolvedValue(cert);
    await expect(exportLocalApiLanCertScoped('tok_api')).resolves.toEqual(cert);
    expect(mockInvoke).toHaveBeenCalledWith('local_api_lan_export_cert_scoped', {
      sessionToken: 'tok_api',
    });
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('missing permission: settings.edit'));
    await expect(setLocalApiEnabledScoped('tok_api', true)).rejects.toThrow(
      'missing permission: settings.edit',
    );
  });
});
