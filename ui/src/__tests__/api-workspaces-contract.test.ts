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
  resolveBootStore,
  listWorkspacesScoped,
  listWorkspaceScreensScoped,
  listWorkspaces,
  listAllWorkspacesScoped,
  getWorkspaceInstanceScoped,
  setUserWorkspaceInstancesScoped,
  getUserWorkspaceInstancesScoped,
  createWorkspaceInstanceScoped,
  updateWorkspaceInstanceScoped,
  archiveWorkspaceInstanceScoped,
  listWorkspacesForStoreScoped,
  listWorkspaceScreens as listWorkspaceScreensNoAuth,
  suspendSurplusWorkspaceInstancesScoped,
  recoverWorkspaceInstancesScoped,
  DEFAULT_WORKSPACE_TYPES,
} from '@/api/workspaces';

describe('workspaces.ts API contract', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('resolveBootStore calls correct command', async () => {
    mockInvoke.mockResolvedValue({ isBound: true, storeId: 'store-1', instanceId: 'ws1' });
    await resolveBootStore('device-1');
    expect(mockInvoke).toHaveBeenCalledWith('resolve_boot_store', { deviceId: 'device-1' });
  });

  it('resolveBootStore with no args defaults to null', async () => {
    mockInvoke.mockResolvedValue({ isBound: false, storeId: 'store-1', instanceId: null });
    await resolveBootStore();
    expect(mockInvoke).toHaveBeenCalledWith('resolve_boot_store', { deviceId: null });
  });

  it('listWorkspacesScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listWorkspacesScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_workspaces_scoped', { sessionToken: 'tok' });
  });

  it('listWorkspaceScreensScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listWorkspaceScreensScoped('tok', 'pos');
    expect(mockInvoke).toHaveBeenCalledWith('list_workspace_screens_scoped', { sessionToken: 'tok', typeKey: 'pos' });
  });

  it('listWorkspaces calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listWorkspaces('ticket-1', 'store-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_workspaces', { ticket: 'ticket-1', storeId: 'store-1' });
  });

  it('listAllWorkspacesScoped calls list_all_workspaces_scoped when available', async () => {
    const customTypes = [{ key: 'custom', name: 'Custom', description: '', icon: '' }];
    mockInvoke.mockResolvedValue(customTypes);
    const result = await listAllWorkspacesScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_all_workspaces_scoped', { sessionToken: 'tok' });
    expect(result).toEqual(customTypes);
  });

  it('listAllWorkspacesScoped falls back to DEFAULT_WORKSPACE_TYPES on command not found', async () => {
    mockInvoke.mockRejectedValue(new Error('Command list_all_workspaces_scoped not found'));
    const result = await listAllWorkspacesScoped('tok');
    expect(result).toEqual(DEFAULT_WORKSPACE_TYPES);
  });

  it('listAllWorkspacesScoped propagates unexpected errors', async () => {
    mockInvoke.mockRejectedValue(new Error('boom'));
    await expect(listAllWorkspacesScoped('tok')).rejects.toThrow('boom');
  });

  it('propagates errors', async () => {
    mockInvoke.mockRejectedValue(new Error('workspace not found'));
    await expect(listWorkspacesScoped('bad')).rejects.toThrow('workspace not found');
  });

  it('getWorkspaceInstanceScoped reads one instance', async () => {
    mockInvoke.mockResolvedValue({ instanceId: 'ws-1' });
    await getWorkspaceInstanceScoped('tok_ws', 'ws-1');
    expect(mockInvoke).toHaveBeenCalledWith('get_workspace_instance_scoped', {
      sessionToken: 'tok_ws',
      instanceId: 'ws-1',
    });
  });

  it('setUserWorkspaceInstancesScoped omits the default as null, not undefined', async () => {
    mockInvoke.mockResolvedValue(null);
    await setUserWorkspaceInstancesScoped('tok_ws', 'user-1', ['ws-1', 'ws-2']);
    // An explicit null tells the backend 'clear any default', while an absent
    // key would leave a stale default assigned.
    expect(mockInvoke).toHaveBeenCalledWith('set_user_workspace_instances_scoped', {
      sessionToken: 'tok_ws',
      userId: 'user-1',
      instanceIds: ['ws-1', 'ws-2'],
      defaultInstanceId: null,
    });
  });

  it('getUserWorkspaceInstancesScoped reads one user\'s assignment', async () => {
    mockInvoke.mockResolvedValue(['ws-1']);
    const ids = await getUserWorkspaceInstancesScoped('tok_ws', 'user-1');
    expect(mockInvoke).toHaveBeenCalledWith('get_user_workspace_instances_scoped', {
      sessionToken: 'tok_ws',
      userId: 'user-1',
    });
    expect(ids).toEqual(['ws-1']);
  });

  it('createWorkspaceInstanceScoped sends the request object', async () => {
    const req = { id: 'ws-2', type_key: 'store-pos', store_id: 'store-1', name: 'POS 2' };
    mockInvoke.mockResolvedValue({ instanceId: 'ws-2' });
    await createWorkspaceInstanceScoped('tok_ws', req);
    expect(mockInvoke).toHaveBeenCalledWith('create_workspace_instance_scoped', {
      sessionToken: 'tok_ws',
      req,
    });
  });

  it('updateWorkspaceInstanceScoped flattens the fields and sends missing ones as null', async () => {
    mockInvoke.mockResolvedValue(null);
    await updateWorkspaceInstanceScoped('tok_ws', 'ws-1', { name: 'Front Counter' });
    // description/colour are OPTIONAL on the caller side but an explicit null
    // on the wire: absent would leave the stored value instead of clearing it.
    expect(mockInvoke).toHaveBeenCalledWith('update_workspace_instance_scoped', {
      sessionToken: 'tok_ws',
      instanceId: 'ws-1',
      name: 'Front Counter',
      description: null,
      colour: null,
    });
  });

  it('archiveWorkspaceInstanceScoped soft-deletes one instance', async () => {
    mockInvoke.mockResolvedValue(null);
    await archiveWorkspaceInstanceScoped('tok_ws', 'ws-1');
    expect(mockInvoke).toHaveBeenCalledWith('archive_workspace_instance_scoped', {
      sessionToken: 'tok_ws',
      instanceId: 'ws-1',
    });
  });

  it('listWorkspacesForStoreScoped keeps the read on ONE store', async () => {
    mockInvoke.mockResolvedValue([]);
    await listWorkspacesForStoreScoped('tok_ws', 'store-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_workspaces_for_store_scoped', {
      sessionToken: 'tok_ws',
      storeId: 'store-1',
    });
  });

  it('listWorkspaceScreens uses the PICKER ticket during pre-session selection', async () => {
    mockInvoke.mockResolvedValue([]);
    await listWorkspaceScreensNoAuth('ticket-1', 'store-pos', 'store-1');
    // A picker ticket, never a session token: this call runs before any
    // session exists and the wire key is the proof.
    expect(mockInvoke).toHaveBeenCalledWith('list_workspace_screens', {
      ticket: 'ticket-1',
      typeKey: 'store-pos',
      storeId: 'store-1',
    });
  });

  it('suspendSurplusWorkspaceInstancesScoped defaults the store id to null', async () => {
    mockInvoke.mockResolvedValue(2);
    const suspended = await suspendSurplusWorkspaceInstancesScoped('tok_ws');
    expect(mockInvoke).toHaveBeenCalledWith('suspend_surplus_workspace_instances_scoped', {
      sessionToken: 'tok_ws',
      storeId: null,
    });
    expect(suspended).toBe(2);
  });

  it('recoverWorkspaceInstancesScoped forwards an explicit store id', async () => {
    mockInvoke.mockResolvedValue(1);
    await recoverWorkspaceInstancesScoped('tok_ws', 'store-2');
    expect(mockInvoke).toHaveBeenCalledWith('recover_workspace_instances_scoped', {
      sessionToken: 'tok_ws',
      storeId: 'store-2',
    });
  });
});
