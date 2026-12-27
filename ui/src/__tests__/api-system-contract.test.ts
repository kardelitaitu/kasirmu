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
// ── IPC contract tests for system.ts ────────────────────────────
//
// Verifies every exported function calls loggedInvoke with the
// correct IPC command name and argument shape, and that the value
// resolved by the backend is passed through untouched.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke, mockListen, mockSave, mockCachePathFor } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
  mockListen: vi.fn(),
  mockSave: vi.fn(),
  mockCachePathFor: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

vi.mock('@tauri-apps/api/event', () => ({ listen: mockListen }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ save: mockSave }));

// file-bridge is mocked down to the two helpers this wrapper uses; its own
// behaviour (content-URI parsing, cache copy) is graded by its own suite.
vi.mock('@/api/file-bridge', () => ({
  cachePathFor: mockCachePathFor,
  isContentUri: (value: string) => value.startsWith('content://'),
}));

import {
  ping,
  getVersion,
  getVersionScoped,
  getLocalIp,
  getDeviceId,
  getStorageHealth,
  exportDiagnostics,
  recordCrashReport,
  onAppReconnect,
  pickDiagnosticExportPath,
  notifyMemoryPressure,
} from '@/api/system';

const VERSION = {
  name: 'kasirmu-app',
  version: '0.0.37',
  rustVersion: '1.82.0',
  target: 'x86_64-pc-windows-msvc',
};

describe('system.ts IPC contract', () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockSave.mockReset();
    mockCachePathFor.mockReset();
  });

  it('ping → ping (no args) and passes "pong" through', async () => {
    mockInvoke.mockResolvedValue('pong');
    const result = await ping();
    expect(mockInvoke).toHaveBeenCalledWith('ping', undefined);
    expect(result).toBe('pong');
  });

  it('getVersion → version (no args) and passes the build info through', async () => {
    mockInvoke.mockResolvedValue(VERSION);
    const result = await getVersion();
    expect(mockInvoke).toHaveBeenCalledWith('version', undefined);
    expect(result).toEqual(VERSION);
  });

  it('getVersionScoped → version_scoped with sessionToken (ADR #7)', async () => {
    mockInvoke.mockResolvedValue(VERSION);
    const result = await getVersionScoped('tok_sys');
    expect(mockInvoke).toHaveBeenCalledWith('version_scoped', { sessionToken: 'tok_sys' });
    expect(result.version).toBe('0.0.37');
  });

  it('getVersionScoped falls back to getVersion when version_scoped is not found', async () => {
    mockInvoke
      .mockRejectedValueOnce(new Error('Command version_scoped not found'))
      .mockResolvedValueOnce(VERSION);
    const result = await getVersionScoped('tok_sys');
    expect(mockInvoke).toHaveBeenCalledWith('version_scoped', { sessionToken: 'tok_sys' });
    expect(mockInvoke).toHaveBeenCalledWith('version', undefined);
    expect(result.version).toBe('0.0.37');
  });


  it('getLocalIp → get_local_ip (no args)', async () => {
    mockInvoke.mockResolvedValue('192.168.1.100');
    const result = await getLocalIp();
    expect(mockInvoke).toHaveBeenCalledWith('get_local_ip', undefined);
    expect(result).toBe('192.168.1.100');
  });

  it('getDeviceId → get_device_id (no args)', async () => {
    mockInvoke.mockResolvedValue('device-abc');
    const result = await getDeviceId();
    expect(mockInvoke).toHaveBeenCalledWith('get_device_id', undefined);
    expect(result).toBe('device-abc');
  });

  it('getStorageHealth → get_storage_health (no args)', async () => {
    const health = {
      availableBytes: 1000000000,
      totalBytes: 50000000000,
      isLowSpace: false,
      thresholdBytes: 524288000,
    };
    mockInvoke.mockResolvedValue(health);
    const result = await getStorageHealth();
    expect(mockInvoke).toHaveBeenCalledWith('get_storage_health', undefined);
    expect(result).toEqual(health);
  });

  it('every unscoped helper forwards exactly one argument', async () => {
    mockInvoke.mockResolvedValue(null);
    await Promise.all([ping(), getVersion(), getLocalIp(), getDeviceId(), getStorageHealth()]);
    for (const call of mockInvoke.mock.calls) {
      expect(call?.[1]).toBeUndefined();
    }
    expect(mockInvoke).toHaveBeenCalledTimes(5);
  });

  it('exportDiagnostics → export_diagnostics with sessionToken and outputPath', async () => {
    const exportResult = {
      path: '/tmp/diag.zip',
      sizeBytes: 1024,
      filesIncluded: ['system_info.json'],
    };
    mockInvoke.mockResolvedValue(exportResult);
    const result = await exportDiagnostics('tok_test', '/tmp/diag.zip');
    expect(mockInvoke).toHaveBeenCalledWith('export_diagnostics', {
      sessionToken: 'tok_test',
      outputPath: '/tmp/diag.zip',
    });
    expect(result).toEqual(exportResult);
  });

  it('recordCrashReport → record_crash_report with report payload', async () => {
    mockInvoke.mockResolvedValue(null);
    const reportPayload = {
      timestamp: '2026-10-07T03:30:00Z',
      kind: 'window_error' as const,
      message: 'Uncaught TypeError: test',
      stack: 'at App.tsx:1:1',
      appVersion: '0.0.41',
      shell: 'desktop',
    };
    await recordCrashReport(reportPayload);
    expect(mockInvoke).toHaveBeenCalledWith('record_crash_report', {
      report: { ...reportPayload, componentStack: null, location: null },
    });
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('session expired'));
    await expect(getVersionScoped('tok_sys')).rejects.toThrow('session expired');
  });

  // ── Reconnect broadcast ───────────────────────────────────────
  //
  // SettingsContext registers this on mount; without it a tablet that resumes
  // from the background keeps showing the pre-suspend numbers until the user
  // navigates. The catch arm is the web/dev build, where the event bridge is
  // absent — it must hand back a callable no-op, not throw during mount.

  it('onAppReconnect subscribes to the reconnect broadcast and forwards it to the handler', async () => {
    const unlisten = vi.fn();
    mockListen.mockResolvedValue(unlisten);
    const handler = vi.fn();

    const release = await onAppReconnect(handler);
    expect(mockListen).toHaveBeenCalledWith('kasirmu://reconnect', expect.any(Function));

    const cb = mockListen.mock.calls[0]![1] as () => void;
    cb();
    expect(handler).toHaveBeenCalledTimes(1);
    expect(release).toBe(unlisten);
  });

  it('onAppReconnect returns a no-op unsubscribe when the event bridge is unavailable', async () => {
    mockListen.mockRejectedValueOnce(new Error('event api unavailable'));
    const handler = vi.fn();

    const release = await onAppReconnect(handler);
    expect(() => release()).not.toThrow();
    expect(handler).not.toHaveBeenCalled();
  });

  it('notifyMemoryPressure → notify_memory_pressure with the level and resolves to void', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(notifyMemoryPressure(10)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('notify_memory_pressure', { level: 10 });
  });

  it('notifyMemoryPressure propagates a backend rejection', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('unsupported on desktop'));
    await expect(notifyMemoryPressure(5)).rejects.toThrow('unsupported on desktop');
  });

  // ── Diagnostic export destination ─────────────────────────────

  it('pickDiagnosticExportPath returns null when the operator cancels the save dialog', async () => {
    mockSave.mockResolvedValue(null);
    await expect(pickDiagnosticExportPath()).resolves.toBeNull();
    expect(mockSave).toHaveBeenCalledWith({
      defaultPath: expect.stringMatching(/^kasirmu_diagnostics_\d{4}-\d{2}-\d{2}\.zip$/),
      filters: [{ name: 'Zip Archive', extensions: ['zip'] }],
    });
    expect(mockCachePathFor).not.toHaveBeenCalled();
  });

  it('pickDiagnosticExportPath returns a plain filesystem path untouched', async () => {
    mockSave.mockResolvedValue('/Users/merchant/Desktop/diag.zip');
    await expect(pickDiagnosticExportPath()).resolves.toBe('/Users/merchant/Desktop/diag.zip');
    expect(mockCachePathFor).not.toHaveBeenCalled();
  });

  it('pickDiagnosticExportPath redirects a content:// answer to an app cache path', async () => {
    // Android hands back a content:// document URI, which the archive writer
    // cannot open directly; the wrapper substitutes a path it can write to.
    mockSave.mockResolvedValue('content://com.android.providers.downloads/document/42');
    mockCachePathFor.mockResolvedValue('/data/user/0/mu.kasir/cache/diagnostics-42.zip');
    await expect(pickDiagnosticExportPath()).resolves.toBe(
      '/data/user/0/mu.kasir/cache/diagnostics-42.zip',
    );
    expect(mockCachePathFor).toHaveBeenCalledWith('diagnostics', '.zip');
  });
});

