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
// ── IPC contract tests for terminals.ts ────────────────────────────
//
// Verifies the Tauri command name and argument shape for every
// exported function in ui/src/api/terminals.ts (33 invoke calls, 0
// prior tests).

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  listTerminals,
  listTerminalsScoped,
  getTerminal,
  getTerminalScoped,
  registerTerminal,
  registerTerminalScoped,
  updateTerminal,
  updateTerminalScoped,
  pingTerminal,
  pingTerminalScoped,
  deleteTerminal,
  deleteTerminalScoped,
  listTerminalOverridesScoped,
  setTerminalOverrideScoped,
  deleteTerminalOverrideScoped,
  getTerminalProfileScoped,
  setTerminalProfileScoped,
  listTerminalProfilesScoped,
  deleteTerminalProfileScoped,
  getDeviceBindingScoped,
  setDeviceBindingScoped,
  clearDeviceBindingScoped,
} from '@/api/terminals';

describe('terminals.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('listTerminals invokes "list_terminals_scoped" with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await listTerminals('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_terminals_scoped', { sessionToken: 'tok' });
  });

  it('listTerminalsScoped invokes "list_terminals_scoped" with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await listTerminalsScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_terminals_scoped', { sessionToken: 'tok' });
  });

  it('getTerminalScoped invokes "get_terminal_scoped" with sessionToken + id', async () => {
    mockInvoke.mockResolvedValue(null);
    await getTerminalScoped('tok', 'term-1');
    expect(mockInvoke).toHaveBeenCalledWith('get_terminal_scoped', {
      sessionToken: 'tok',
      id: 'term-1',
    });
  });

  it('registerTerminalScoped invokes "register_terminal_scoped" with sessionToken + args', async () => {
    mockInvoke.mockResolvedValue({ id: 't1' });
    await registerTerminalScoped('tok', { name: 'Register 1', deviceId: 'dev-1' });
    expect(mockInvoke).toHaveBeenCalledWith('register_terminal_scoped', {
      sessionToken: 'tok',
      args: { name: 'Register 1', deviceId: 'dev-1' },
    });
  });

  it('updateTerminalScoped invokes "update_terminal_scoped" with sessionToken + args', async () => {
    mockInvoke.mockResolvedValue({ id: 't1' });
    await updateTerminalScoped('tok', { id: 't1', name: 'Renamed', deviceId: 'dev-1', isActive: true });
    expect(mockInvoke).toHaveBeenCalledWith('update_terminal_scoped', {
      sessionToken: 'tok',
      args: { id: 't1', name: 'Renamed', deviceId: 'dev-1', isActive: true },
    });
  });

  it('pingTerminalScoped invokes "ping_terminal_scoped" with sessionToken + id', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await pingTerminalScoped('tok', 'term-1');
    expect(mockInvoke).toHaveBeenCalledWith('ping_terminal_scoped', {
      sessionToken: 'tok',
      id: 'term-1',
    });
  });

  it('deleteTerminalScoped invokes "delete_terminal_scoped" with sessionToken + id', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await deleteTerminalScoped('tok', 'term-1');
    expect(mockInvoke).toHaveBeenCalledWith('delete_terminal_scoped', {
      sessionToken: 'tok',
      id: 'term-1',
    });
  });

  it('listTerminalOverridesScoped invokes "list_terminal_overrides_scoped" with sessionToken + terminalId', async () => {
    mockInvoke.mockResolvedValue([]);
    await listTerminalOverridesScoped('tok', 'term-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_terminal_overrides_scoped', {
      sessionToken: 'tok',
      terminalId: 'term-1',
    });
  });

  it('setTerminalOverrideScoped invokes "set_terminal_override_scoped" with sessionToken + terminalId + feature + enabled', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await setTerminalOverrideScoped('tok', 'term-1', 'cloud_sync', true);
    expect(mockInvoke).toHaveBeenCalledWith('set_terminal_override_scoped', {
      sessionToken: 'tok',
      terminalId: 'term-1',
      feature: 'cloud_sync',
      enabled: true,
    });
  });

  it('deleteTerminalOverrideScoped invokes "delete_terminal_override_scoped" with sessionToken + terminalId + feature', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await deleteTerminalOverrideScoped('tok', 'term-1', 'cloud_sync');
    expect(mockInvoke).toHaveBeenCalledWith('delete_terminal_override_scoped', {
      sessionToken: 'tok',
      terminalId: 'term-1',
      feature: 'cloud_sync',
    });
  });

  it('getTerminalProfileScoped invokes "get_terminal_profile_scoped" with sessionToken + terminalId', async () => {
    mockInvoke.mockResolvedValue(null);
    await getTerminalProfileScoped('tok', 'term-1');
    expect(mockInvoke).toHaveBeenCalledWith('get_terminal_profile_scoped', {
      sessionToken: 'tok',
      terminalId: 'term-1',
    });
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('permission denied'));
    await expect(listTerminalsScoped('tok')).rejects.toThrow('permission denied');
  });

  // Eleven doors had never been opened by any suite: the five unscoped twins,
  // the three desktop-only terminal-profile doors, and the whole ADR #4
  // device-binding trio. The profile writer is the interesting one — its
  // argument is an OBJECT ({ terminalId, profileType, lockedScreen }) while
  // every other profile door takes positional arguments, so a reader who
  // "fixes" it to match the others breaks the wire silently.
  it('drives the unscoped twins', async () => {
    const terminal = { id: 't-1', name: 'Till 1' };
    mockInvoke.mockResolvedValue(terminal);
    await expect(getTerminal('tok', 't-1')).resolves.toBe(terminal);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_terminal_scoped', { sessionToken: 'tok', id: 't-1' });

    const regArgs = { name: 'Till 1', deviceId: 'dev-1', terminalSecret: 's3cret' } as unknown as Parameters<
      typeof registerTerminal
    >[1];
    mockInvoke.mockResolvedValue({ terminalId: 't-1' });
    await expect(registerTerminal('tok', regArgs)).resolves.toEqual({ terminalId: 't-1' });
    expect(mockInvoke).toHaveBeenLastCalledWith('register_terminal_scoped', {
      sessionToken: 'tok',
      args: regArgs,
    });

    const updArgs = { id: 't-1', name: 'Till One' } as unknown as Parameters<typeof updateTerminal>[1];
    mockInvoke.mockResolvedValue({ updated: true });
    await expect(updateTerminal('tok', updArgs)).resolves.toEqual({ updated: true });
    expect(mockInvoke).toHaveBeenLastCalledWith('update_terminal_scoped', {
      sessionToken: 'tok',
      args: updArgs,
    });

    mockInvoke.mockResolvedValue(null);
    await expect(pingTerminal('tok', 't-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('ping_terminal_scoped', {
      sessionToken: 'tok',
      id: 't-1',
    });

    await expect(deleteTerminal('tok', 't-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('delete_terminal_scoped', {
      sessionToken: 'tok',
      id: 't-1',
    });
  });

  it('drives the desktop-only terminal-profile doors', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(
      setTerminalProfileScoped('tok', 't-1', 'kiosk', null),
    ).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('set_terminal_profile_scoped', {
      sessionToken: 'tok',
      args: { terminalId: 't-1', profileType: 'kiosk', lockedScreen: null },
    });

    const profiles = [{ terminal_id: 't-1', profile_type: 'kiosk' }];
    mockInvoke.mockResolvedValue(profiles);
    await expect(listTerminalProfilesScoped('tok')).resolves.toBe(profiles);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_terminal_profiles_scoped', {
      sessionToken: 'tok',
    });

    mockInvoke.mockResolvedValue(null);
    await expect(deleteTerminalProfileScoped('tok', 't-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('delete_terminal_profile_scoped', {
      sessionToken: 'tok',
      terminalId: 't-1',
    });
  });

  it('drives the device-binding trio (ADR #4 phase 3)', async () => {
    const binding = { bound: true, signature_valid: true };
    mockInvoke.mockResolvedValue(binding);
    await expect(getDeviceBindingScoped('tok', 't-1')).resolves.toBe(binding);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_device_binding_scoped', {
      sessionToken: 'tok',
      terminalId: 't-1',
    });

    mockInvoke.mockResolvedValue(null);
    await expect(
      setDeviceBindingScoped('tok', 't-1', 'store-1', 'inst-1'),
    ).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('set_device_binding_scoped', {
      sessionToken: 'tok',
      args: { terminalId: 't-1', boundStoreId: 'store-1', boundInstanceId: 'inst-1' },
    });

    await expect(clearDeviceBindingScoped('tok', 't-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('clear_device_binding_scoped', {
      sessionToken: 'tok',
      terminalId: 't-1',
    });
  });
});
