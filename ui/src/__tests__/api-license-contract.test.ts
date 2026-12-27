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
// ── IPC contract tests for license.ts ─────────────────────────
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
  getLicenseStatus,
  checkLicenseStatusScoped,
  getMachineId,
  getHardwareFingerprint,
  activateLicense,
  renewLicenseScoped,
  pauseSubscriptionScoped,
  resumeSubscriptionScoped,
  testAuthConnection,
  linkDeviceGoogle,
  requestDeviceLinkCode,
  consumeDeviceLinkCode,
  requestEmailLoginCode,
  verifyEmailLoginCode,
  loginWithEmailPassword,
  startDevicePairing,
  pollDevicePairing,
} from '@/api/license';

describe('license.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('getLicenseStatus → get_license_status (no args)', async () => {
    mockInvoke.mockResolvedValue({ isActive: true, status: 'valid', tier: 'pro', payload: null, message: null });
    await getLicenseStatus();
    expect(mockInvoke).toHaveBeenCalledWith('get_license_status', undefined);
  });

  it('checkLicenseStatusScoped → check_license_status_scoped with sessionToken', async () => {
    // Gate-debt batch 2: the unscoped twin is deleted. It sent the stored
    // api_key to the license server and could drop every live session on a
    // revoked verdict, reachable with no session at all; its only caller
    // was the settings screen, which has a session.
    mockInvoke.mockResolvedValue({ tenantId: 't1', status: 'active', tier: 'pro', active: true, deviceRevoked: false, expiresAt: null, graceUntil: null, maxLocations: 5 });
    await checkLicenseStatusScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('check_license_status_scoped', { sessionToken: 'tok' });
  });

  it('getMachineId → get_machine_id (no args)', async () => {
    mockInvoke.mockResolvedValue('machine-123');
    await getMachineId();
    expect(mockInvoke).toHaveBeenCalledWith('get_machine_id', undefined);
  });

  it('getHardwareFingerprint → get_hardware_fingerprint (no args)', async () => {
    mockInvoke.mockResolvedValue('hw_abc123');
    await getHardwareFingerprint();
    expect(mockInvoke).toHaveBeenCalledWith('get_hardware_fingerprint', undefined);
  });

  it('activateLicense → activate_license with all required args', async () => {
    mockInvoke.mockResolvedValue(true);
    await activateLicense('KEY-123', 'test@example.com', 'machine-1', '+6281234567890');
    expect(mockInvoke).toHaveBeenCalledWith('activate_license', {
      key: 'KEY-123',
      email: 'test@example.com',
      machineId: 'machine-1',
      phone: '+6281234567890',
      trialVertical: null,
      bundleId: null,
      hardwareFingerprint: null,
    });
  });

  it('activateLicense with trialVertical → activate_license includes trialVertical', async () => {
    mockInvoke.mockResolvedValue(true);
    await activateLicense('KEY-123', 'test@example.com', 'm1', '+1234567890', 'restaurant');
    expect(mockInvoke).toHaveBeenCalledWith('activate_license', {
      key: 'KEY-123',
      email: 'test@example.com',
      machineId: 'm1',
      phone: '+1234567890',
      trialVertical: 'restaurant',
      bundleId: null,
      hardwareFingerprint: null,
    });
  });

  it('activateLicense with bundleId → activate_license includes bundleId', async () => {
    mockInvoke.mockResolvedValue(true);
    await activateLicense('KEY-123', 'test@example.com', 'm1', '+1234567890', undefined, 'restaurant_starter');
    expect(mockInvoke).toHaveBeenCalledWith('activate_license', {
      key: 'KEY-123',
      email: 'test@example.com',
      machineId: 'm1',
      phone: '+1234567890',
      trialVertical: null,
      bundleId: 'restaurant_starter',
      hardwareFingerprint: null,
    });
  });

  it('activateLicense with hardwareFingerprint → activate_license includes hardwareFingerprint', async () => {
    mockInvoke.mockResolvedValue(true);
    await activateLicense('KEY-123', 'test@example.com', 'm1', '+1234567890', undefined, undefined, 'hw_fp');
    expect(mockInvoke).toHaveBeenCalledWith('activate_license', {
      key: 'KEY-123',
      email: 'test@example.com',
      machineId: 'm1',
      phone: '+1234567890',
      trialVertical: null,
      bundleId: null,
      hardwareFingerprint: 'hw_fp',
    });
  });

  it('renewLicenseScoped → renew_license_scoped with sessionToken + newKey', async () => {
    mockInvoke.mockResolvedValue(true);
    await renewLicenseScoped('tok_lic', 'NEW-KEY-456');
    expect(mockInvoke).toHaveBeenCalledWith('renew_license_scoped', { sessionToken: 'tok_lic', newKey: 'NEW-KEY-456' });
  });

  it('pauseSubscriptionScoped → pause_subscription_scoped with sessionToken + pauseMonths', async () => {
    mockInvoke.mockResolvedValue({ status: 'paused', tierKey: 'pro', pausedAt: null, pausedUntil: null });
    await pauseSubscriptionScoped('tok_lic', 2);
    expect(mockInvoke).toHaveBeenCalledWith('pause_subscription_scoped', { sessionToken: 'tok_lic', pauseMonths: 2 });
  });

  it('resumeSubscriptionScoped → resume_subscription_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue({ status: 'active', tierKey: 'pro', pausedAt: null, pausedUntil: null });
    await resumeSubscriptionScoped('tok_lic');
    expect(mockInvoke).toHaveBeenCalledWith('resume_subscription_scoped', { sessionToken: 'tok_lic' });
  });

  it('testAuthConnection → test_auth_connection (no args)', async () => {
    mockInvoke.mockResolvedValue({ ok: true, status: 'healthy', latencyMs: 42, state: 'operational', cause: null });
    await testAuthConnection();
    expect(mockInvoke).toHaveBeenCalledWith('test_auth_connection', undefined);
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('invalid license key'));
    await expect(activateLicense('BAD', 'e@m.com', 'm1', '+1234567890')).rejects.toThrow('invalid license key');
  });

  // ── Device linking and email sign-in (ADR #54 §2.5 / §2.6) ────
  //
  // These doors have no screen of their own: the setup wizard calls them, so a
  // wrong command name here shows up as "the tablet never links" rather than as
  // a failing screen test.

  it('linkDeviceGoogle → link_device_google (no args) and returns the linked account', async () => {
    const account = { accountId: 'acc-1', email: 'owner@example.com', linkedAt: '2026-12-27T00:00:00Z' };
    mockInvoke.mockResolvedValue(account);
    await expect(linkDeviceGoogle()).resolves.toEqual(account);
    expect(mockInvoke).toHaveBeenCalledWith('link_device_google', undefined);
  });

  it('requestDeviceLinkCode → link_device_email_request with email and resolves to void', async () => {
    // The Rust command answers null; the wrapper is typed Promise<void>.
    mockInvoke.mockResolvedValue(null);
    await expect(requestDeviceLinkCode('owner@example.com')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('link_device_email_request', {
      email: 'owner@example.com',
    });
  });

  it('consumeDeviceLinkCode → link_device_email_consume with the emailed code', async () => {
    const verified = { accountId: 'acc-1', email: 'owner@example.com', verifiedAt: null };
    mockInvoke.mockResolvedValue(verified);
    await expect(consumeDeviceLinkCode('482913')).resolves.toEqual(verified);
    expect(mockInvoke).toHaveBeenCalledWith('link_device_email_consume', { code: '482913' });
  });

  it('requestEmailLoginCode → request_email_login_code with email and resolves to void', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(requestEmailLoginCode('owner@example.com')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('request_email_login_code', {
      email: 'owner@example.com',
    });
  });

  it('verifyEmailLoginCode → verify_email_login_code with email + code', async () => {
    const session = { token: 'sess-1', email: 'owner@example.com', expiresAt: null };
    mockInvoke.mockResolvedValue(session);
    await expect(verifyEmailLoginCode('owner@example.com', '123456')).resolves.toEqual(session);
    expect(mockInvoke).toHaveBeenCalledWith('verify_email_login_code', {
      email: 'owner@example.com',
      code: '123456',
    });
  });

  it('loginWithEmailPassword → login_with_email_password with both credentials', async () => {
    const session = { token: 'sess-2', email: 'owner@example.com', expiresAt: null };
    mockInvoke.mockResolvedValue(session);
    await expect(loginWithEmailPassword('owner@example.com', 'hunter2')).resolves.toEqual(session);
    expect(mockInvoke).toHaveBeenCalledWith('login_with_email_password', {
      email: 'owner@example.com',
      password: 'hunter2',
    });
  });

  it('startDevicePairing sends null when no device name is given, the name otherwise', async () => {
    // deviceName is required-nullable on the wire, so an omitted name must still
    // travel as an explicit null rather than as a missing field.
    mockInvoke.mockResolvedValue({ pollToken: 'poll-1', deviceCode: 'ABCD-1234', expiresAt: null });
    await startDevicePairing();
    expect(mockInvoke).toHaveBeenLastCalledWith('start_device_pairing', { deviceName: null });

    await startDevicePairing('Expo tablet');
    expect(mockInvoke).toHaveBeenLastCalledWith('start_device_pairing', {
      deviceName: 'Expo tablet',
    });
  });

  it('pollDevicePairing → poll_device_pairing and passes a claimed session through', async () => {
    mockInvoke.mockResolvedValue({ status: 'claimed', tenantId: 't1', email: 'owner@example.com' });
    const poll = await pollDevicePairing('poll-1');
    expect(mockInvoke).toHaveBeenCalledWith('poll_device_pairing', { pollToken: 'poll-1' });
    expect(poll.status).toBe('claimed');
  });
});
